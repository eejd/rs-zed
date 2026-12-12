//! Builds a static extension registry (`index.json` plus archives) from extensions that were
//! packaged with `zed-extension`.
//!
//! Each packaged extension is a directory `<packaged-dir>/<id>/` holding `archive.tar.gz` and
//! `manifest.json`, which is what `zed-extension --output-dir <packaged-dir>/<id>` produces.
//! The registry can be served from any static host and used with an
//! `extension_registries` entry of kind `static_index`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use clap::{Parser, Subcommand};
use cloud_api_types::{
    ExtensionApiManifest, ExtensionMetadata, StaticExtensionIndex, StaticExtensionIndexEntry,
};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

#[derive(Parser, Debug)]
#[command(name = "zed-extension-registry")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Collect packaged extensions into a static registry.
    Build {
        /// Directory with one `<id>/{archive.tar.gz,manifest.json}` per packaged extension.
        #[arg(long)]
        packaged_dir: PathBuf,
        /// Registry directory: `index.json` is written here, archives go to
        /// `<id>/<version>/archive.tar.gz`. An existing index is extended.
        #[arg(long)]
        output_dir: PathBuf,
        /// URL the output directory will be served from. Without it, download URLs are
        /// relative to `index.json`.
        #[arg(long)]
        base_url: Option<String>,
        /// The `extensions.toml` of the zed-industries/extensions repository (or one of the
        /// same shape). When given, every packaged extension must be listed there with the
        /// version that was packaged.
        #[arg(long)]
        extensions_toml: Option<PathBuf>,
    },
}

#[derive(Debug, Deserialize)]
struct ExtensionsTomlEntry {
    version: String,
}

fn main() -> Result<()> {
    match Args::parse().command {
        Command::Build {
            packaged_dir,
            output_dir,
            base_url,
            extensions_toml,
        } => {
            let declared = extensions_toml
                .map(|path| read_extensions_toml(&path))
                .transpose()?;
            let count = build_registry(
                &packaged_dir,
                &output_dir,
                base_url.as_deref(),
                declared.as_ref(),
            )?;
            println!("registry now lists {count} extension versions");
            Ok(())
        }
    }
}

fn read_extensions_toml(path: &Path) -> Result<BTreeMap<String, ExtensionsTomlEntry>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Adds every packaged extension under `packaged_dir` to the registry in `output_dir`.
/// Returns the number of extension versions the registry lists afterwards.
fn build_registry(
    packaged_dir: &Path,
    output_dir: &Path,
    base_url: Option<&str>,
    declared: Option<&BTreeMap<String, ExtensionsTomlEntry>>,
) -> Result<usize> {
    std::fs::create_dir_all(output_dir)?;
    let index_path = output_dir.join("index.json");
    let mut index: StaticExtensionIndex = if index_path.exists() {
        serde_json::from_slice(&std::fs::read(&index_path)?)
            .with_context(|| format!("parsing {}", index_path.display()))?
    } else {
        StaticExtensionIndex::default()
    };

    let mut packaged = std::fs::read_dir(packaged_dir)
        .with_context(|| format!("reading {}", packaged_dir.display()))?
        .collect::<std::io::Result<Vec<_>>>()?;
    packaged.sort_by_key(|entry| entry.file_name());

    for entry in packaged {
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        let dir = entry.path();
        let manifest: ExtensionApiManifest = serde_json::from_slice(
            &std::fs::read(dir.join("manifest.json"))
                .with_context(|| format!("{id}: missing manifest.json"))?,
        )
        .with_context(|| format!("{id}: invalid manifest.json"))?;
        let archive = std::fs::read(dir.join("archive.tar.gz"))
            .with_context(|| format!("{id}: missing archive.tar.gz"))?;

        if let Some(declared) = declared {
            let Some(declared) = declared.get(&id) else {
                bail!("{id} was packaged but is not listed in extensions.toml");
            };
            if declared.version != *manifest.version {
                bail!(
                    "{id}: extensions.toml declares version {} but version {} was packaged",
                    declared.version,
                    manifest.version
                );
            }
        }

        let relative_path = format!("{id}/{}/archive.tar.gz", manifest.version);
        let destination = output_dir.join(&relative_path);
        std::fs::create_dir_all(destination.parent().unwrap())?;
        std::fs::write(&destination, &archive)?;
        let download_url = match base_url {
            Some(base_url) => format!("{}/{relative_path}", base_url.trim_end_matches('/')),
            None => relative_path,
        };

        let published_at = index
            .extensions
            .iter()
            .find(|existing| {
                existing.metadata.id.as_ref() == id
                    && existing.metadata.manifest.version == manifest.version
            })
            .map(|existing| existing.metadata.published_at)
            .unwrap_or_else(|| SystemTime::now().into());
        index.extensions.retain(|existing| {
            !(existing.metadata.id.as_ref() == id
                && existing.metadata.manifest.version == manifest.version)
        });
        index.extensions.push(StaticExtensionIndexEntry {
            metadata: ExtensionMetadata {
                id: id.as_str().into(),
                manifest,
                published_at,
                download_count: 0,
                registry: None,
            },
            download_url,
            sha256: sha256_hex(&archive),
        });
    }

    index.extensions.sort_by(|a, b| {
        a.metadata.id.cmp(&b.metadata.id).then_with(|| {
            a.metadata
                .manifest
                .version
                .cmp(&b.metadata.manifest.version)
        })
    });
    std::fs::write(&index_path, serde_json::to_vec_pretty(&index)?)?;
    Ok(index.extensions.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(dir: &Path, id: &str, version: &str, archive: &[u8]) {
        let dir = dir.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("archive.tar.gz"), archive).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::json!({
                "name": id, "version": version, "description": null, "authors": [],
                "repository": "https://example.test/repo", "schema_version": 1,
                "wasm_api_version": null, "provides": []
            })
            .to_string(),
        )
        .unwrap();
    }

    fn read_index(output: &Path) -> StaticExtensionIndex {
        serde_json::from_slice(&std::fs::read(output.join("index.json")).unwrap()).unwrap()
    }

    #[test]
    fn index_has_checksums_and_urls_and_keeps_other_versions() {
        let temp = tempfile::tempdir().unwrap();
        let (packaged, output) = (temp.path().join("packaged"), temp.path().join("out"));
        package(&packaged, "ext", "1.0.0", b"one");
        build_registry(&packaged, &output, Some("https://r.test/reg/"), None).unwrap();

        std::fs::remove_dir_all(&packaged).unwrap();
        package(&packaged, "ext", "2.0.0", b"two");
        package(&packaged, "other", "0.1.0", b"other");
        let count = build_registry(&packaged, &output, Some("https://r.test/reg/"), None).unwrap();
        assert_eq!(count, 3);

        let index = read_index(&output);
        let summary = index
            .extensions
            .iter()
            .map(|entry| {
                (
                    entry.metadata.id.to_string(),
                    entry.metadata.manifest.version.to_string(),
                    entry.download_url.clone(),
                    entry.sha256.clone(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            summary,
            vec![
                (
                    "ext".into(),
                    "1.0.0".into(),
                    "https://r.test/reg/ext/1.0.0/archive.tar.gz".into(),
                    sha256_hex(b"one")
                ),
                (
                    "ext".into(),
                    "2.0.0".into(),
                    "https://r.test/reg/ext/2.0.0/archive.tar.gz".into(),
                    sha256_hex(b"two")
                ),
                (
                    "other".into(),
                    "0.1.0".into(),
                    "https://r.test/reg/other/0.1.0/archive.tar.gz".into(),
                    sha256_hex(b"other")
                ),
            ]
        );
        assert_eq!(
            std::fs::read(output.join("ext/1.0.0/archive.tar.gz")).unwrap(),
            b"one"
        );
    }

    #[test]
    fn rebuilding_a_version_replaces_it_and_keeps_its_publish_time() {
        let temp = tempfile::tempdir().unwrap();
        let (packaged, output) = (temp.path().join("packaged"), temp.path().join("out"));
        package(&packaged, "ext", "1.0.0", b"first build");
        build_registry(&packaged, &output, None, None).unwrap();
        let published_at = read_index(&output).extensions[0].metadata.published_at;

        package(&packaged, "ext", "1.0.0", b"second build");
        let count = build_registry(&packaged, &output, None, None).unwrap();
        assert_eq!(count, 1);
        let entry = &read_index(&output).extensions[0];
        assert_eq!(entry.sha256, sha256_hex(b"second build"));
        assert_eq!(entry.download_url, "ext/1.0.0/archive.tar.gz");
        assert_eq!(entry.metadata.published_at, published_at);
    }

    #[test]
    fn packaged_version_must_match_extensions_toml() {
        let temp = tempfile::tempdir().unwrap();
        let (packaged, output) = (temp.path().join("packaged"), temp.path().join("out"));
        package(&packaged, "ext", "1.0.0", b"one");
        let declared: BTreeMap<String, ExtensionsTomlEntry> =
            toml::from_str("[ext]\nsubmodule = \"extensions/ext\"\nversion = \"1.1.0\"\n").unwrap();
        let error = build_registry(&packaged, &output, None, Some(&declared)).unwrap_err();
        assert!(
            error.to_string().contains("declares version 1.1.0"),
            "{error}"
        );

        let declared: BTreeMap<String, ExtensionsTomlEntry> =
            toml::from_str("[ext]\nsubmodule = \"extensions/ext\"\nversion = \"1.0.0\"\n").unwrap();
        build_registry(&packaged, &output, None, Some(&declared)).unwrap();
    }
}
