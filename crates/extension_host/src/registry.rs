//! Extension registries: where extensions are listed, updated and downloaded from.

use std::collections::BTreeSet;
use std::str::FromStr as _;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use cloud_api_types::{
    ExtensionMetadata, ExtensionProvides, GetExtensionsResponse, StaticExtensionIndex,
};
use collections::HashMap;
use futures::AsyncReadExt as _;
use http_client::{AsyncBody, HttpClient as _, HttpClientWithUrl};
use release_channel::ReleaseChannel;
use semver::Version;
use settings::ExtensionRegistryKind;
use url::Url;

use crate::extension_settings::{ExtensionRegistryConfig, is_allowed_registry_url};
use crate::wasm_host::wit::wasm_api_version_range;
use crate::{is_version_compatible, schema_version_range};
use extension::SchemaVersion;

/// The id of the registry that extensions belong to when no origin is recorded:
/// the one derived from `server_url`, and anything installed before registries existed.
pub const DEFAULT_REGISTRY_ID: &str = "zed";

/// Where an extension archive can be fetched from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionDownload {
    pub url: Url,
    /// Lowercase hex SHA-256 the archive must match, if the registry provides one.
    pub sha256: Option<String>,
}

#[async_trait(?Send)]
pub trait ExtensionRegistry {
    /// The configured id of this registry.
    fn id(&self) -> &Arc<str>;

    /// The origin recorded on extensions that come from this registry. `None` for
    /// the implicit default registry, so that upstream behavior is unchanged.
    fn origin(&self) -> Option<Arc<str>>;

    /// Extensions matching the query, one entry per extension (its latest compatible version).
    async fn list(
        &self,
        search: Option<&str>,
        provides: Option<&BTreeSet<ExtensionProvides>>,
    ) -> Result<Vec<ExtensionMetadata>>;

    /// The latest compatible version of each of `ids` this registry knows.
    async fn updates(&self, ids: &[Arc<str>]) -> Result<Vec<ExtensionMetadata>>;

    /// Every version of an extension.
    async fn versions(&self, id: &str) -> Result<Vec<ExtensionMetadata>>;

    /// Where to download an extension version (the latest compatible one if `version` is `None`).
    /// `Ok(None)` if the registry does not have it.
    async fn download(&self, id: &str, version: Option<&str>) -> Result<Option<ExtensionDownload>>;
}

/// Builds the registries to use, in priority order. Without configured registries
/// this is only the default one.
pub fn build_registries(
    configs: &[ExtensionRegistryConfig],
    http_client: Arc<HttpClientWithUrl>,
    release_channel: ReleaseChannel,
) -> Vec<Arc<dyn ExtensionRegistry>> {
    if configs.is_empty() {
        return vec![Arc::new(ZedApiRegistry {
            id: DEFAULT_REGISTRY_ID.into(),
            implicit: true,
            base_url: None,
            http_client,
            release_channel,
        })];
    }
    configs
        .iter()
        .map(|config| -> Arc<dyn ExtensionRegistry> {
            match config.kind {
                ExtensionRegistryKind::ZedApi => Arc::new(ZedApiRegistry {
                    id: config.id.clone(),
                    implicit: false,
                    base_url: Some(config.url.clone()),
                    http_client: http_client.clone(),
                    release_channel,
                }),
                ExtensionRegistryKind::StaticIndex => Arc::new(StaticIndexRegistry {
                    id: config.id.clone(),
                    index_url: config.url.clone(),
                    http_client: http_client.clone(),
                    release_channel,
                }),
            }
        })
        .collect()
}

async fn get_bytes(http_client: &HttpClientWithUrl, url: &Url) -> Result<Vec<u8>> {
    let mut response = http_client
        .get(url.as_ref(), AsyncBody::empty(), true)
        .await?;
    let mut body = Vec::new();
    response
        .body_mut()
        .read_to_end(&mut body)
        .await
        .context("error reading extension registry response")?;
    if response.status().is_client_error() || response.status().is_server_error() {
        let text = String::from_utf8_lossy(body.as_slice());
        bail!(
            "status error {}, response: {text:?}",
            response.status().as_u16()
        );
    }
    Ok(body)
}

/// Zed's extension API, at `server_url` (when `base_url` is `None`) or at a configured base URL.
pub struct ZedApiRegistry {
    id: Arc<str>,
    implicit: bool,
    base_url: Option<Url>,
    http_client: Arc<HttpClientWithUrl>,
    release_channel: ReleaseChannel,
}

impl ZedApiRegistry {
    fn url(&self, path: &str, query: &[(&str, &str)]) -> Result<Url> {
        match &self.base_url {
            None => self.http_client.build_zed_api_url(path, query),
            Some(base_url) => {
                let base = base_url.as_str().trim_end_matches('/');
                Ok(Url::parse_with_params(&format!("{base}{path}"), query)?)
            }
        }
    }

    async fn fetch(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<ExtensionMetadata>> {
        let url = self.url(path, query)?;
        let body = get_bytes(&self.http_client, &url).await?;
        let response: GetExtensionsResponse = serde_json::from_slice(&body)?;
        Ok(response.data)
    }

    fn compatibility_query(&self) -> [(&'static str, String); 4] {
        let schema_versions = schema_version_range();
        let wasm_api_versions = wasm_api_version_range(self.release_channel);
        [
            ("min_schema_version", schema_versions.start().to_string()),
            ("max_schema_version", schema_versions.end().to_string()),
            (
                "min_wasm_api_version",
                wasm_api_versions.start().to_string(),
            ),
            ("max_wasm_api_version", wasm_api_versions.end().to_string()),
        ]
    }
}

#[async_trait(?Send)]
impl ExtensionRegistry for ZedApiRegistry {
    fn id(&self) -> &Arc<str> {
        &self.id
    }

    fn origin(&self) -> Option<Arc<str>> {
        (!self.implicit).then(|| self.id.clone())
    }

    async fn list(
        &self,
        search: Option<&str>,
        provides: Option<&BTreeSet<ExtensionProvides>>,
    ) -> Result<Vec<ExtensionMetadata>> {
        let version = SchemaVersion::CURRENT.to_string();
        let mut query = vec![("max_schema_version", version.as_str())];
        if let Some(search) = search {
            query.push(("filter", search));
        }
        let provides = provides.map(|provides| {
            provides
                .iter()
                .map(|provides| provides.to_string())
                .collect::<Vec<_>>()
                .join(",")
        });
        if let Some(provides) = provides.as_deref() {
            query.push(("provides", provides));
        }
        self.fetch("/extensions", &query).await
    }

    async fn updates(&self, ids: &[Arc<str>]) -> Result<Vec<ExtensionMetadata>> {
        let ids = ids
            .iter()
            .map(|id| id.as_ref())
            .collect::<Vec<_>>()
            .join(",");
        let compatibility = self.compatibility_query();
        let mut query: Vec<(&str, &str)> = compatibility
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect();
        query.push(("ids", &ids));
        self.fetch("/extensions/updates", &query).await
    }

    async fn versions(&self, id: &str) -> Result<Vec<ExtensionMetadata>> {
        self.fetch(&format!("/extensions/{id}"), &[]).await
    }

    async fn download(&self, id: &str, version: Option<&str>) -> Result<Option<ExtensionDownload>> {
        let url = match version {
            Some(version) => self.url(&format!("/extensions/{id}/{version}/download"), &[])?,
            None => {
                let compatibility = self.compatibility_query();
                let query: Vec<(&str, &str)> = compatibility
                    .iter()
                    .map(|(key, value)| (*key, value.as_str()))
                    .collect();
                self.url(&format!("/extensions/{id}/download"), &query)?
            }
        };
        Ok(Some(ExtensionDownload { url, sha256: None }))
    }
}

/// A single JSON index listing extension versions and archive URLs with checksums.
pub struct StaticIndexRegistry {
    id: Arc<str>,
    index_url: Url,
    http_client: Arc<HttpClientWithUrl>,
    release_channel: ReleaseChannel,
}

impl StaticIndexRegistry {
    async fn load_index(&self) -> Result<StaticExtensionIndex> {
        let body = get_bytes(&self.http_client, &self.index_url).await?;
        serde_json::from_slice(&body)
            .with_context(|| format!("parsing extension index {}", self.index_url))
    }

    /// Compatible entries, tagged with this registry, newest version first per extension.
    async fn compatible_entries(&self) -> Result<Vec<cloud_api_types::StaticExtensionIndexEntry>> {
        let mut entries = self.load_index().await?.extensions;
        entries.retain(|entry| is_version_compatible(self.release_channel, &entry.metadata));
        entries.sort_by(|a, b| {
            a.metadata.id.cmp(&b.metadata.id).then_with(|| {
                parse_version(&b.metadata.manifest.version)
                    .cmp(&parse_version(&a.metadata.manifest.version))
            })
        });
        Ok(entries)
    }

    fn tag(&self, mut metadata: ExtensionMetadata) -> ExtensionMetadata {
        metadata.registry = Some(self.id.clone());
        metadata
    }
}

fn parse_version(version: &str) -> Option<Version> {
    Version::from_str(version).ok()
}

/// The newest entry per extension id; `entries` must be sorted newest first per id.
fn latest_per_id(
    entries: Vec<cloud_api_types::StaticExtensionIndexEntry>,
) -> Vec<cloud_api_types::StaticExtensionIndexEntry> {
    let mut latest: Vec<cloud_api_types::StaticExtensionIndexEntry> = Vec::new();
    for entry in entries {
        if latest
            .last()
            .is_none_or(|last| last.metadata.id != entry.metadata.id)
        {
            latest.push(entry);
        }
    }
    latest
}

#[async_trait(?Send)]
impl ExtensionRegistry for StaticIndexRegistry {
    fn id(&self) -> &Arc<str> {
        &self.id
    }

    fn origin(&self) -> Option<Arc<str>> {
        Some(self.id.clone())
    }

    async fn list(
        &self,
        search: Option<&str>,
        provides: Option<&BTreeSet<ExtensionProvides>>,
    ) -> Result<Vec<ExtensionMetadata>> {
        let search = search.map(str::to_lowercase);
        Ok(latest_per_id(self.compatible_entries().await?)
            .into_iter()
            .map(|entry| entry.metadata)
            .filter(|metadata| {
                search.as_deref().is_none_or(|search| {
                    metadata.id.to_lowercase().contains(search)
                        || metadata.manifest.name.to_lowercase().contains(search)
                        || metadata
                            .manifest
                            .description
                            .as_deref()
                            .is_some_and(|description| description.to_lowercase().contains(search))
                })
            })
            .filter(|metadata| {
                provides.is_none_or(|provides| {
                    metadata
                        .manifest
                        .provides
                        .iter()
                        .any(|provided| provides.contains(provided))
                })
            })
            .map(|metadata| self.tag(metadata))
            .collect())
    }

    async fn updates(&self, ids: &[Arc<str>]) -> Result<Vec<ExtensionMetadata>> {
        Ok(latest_per_id(self.compatible_entries().await?)
            .into_iter()
            .map(|entry| entry.metadata)
            .filter(|metadata| ids.contains(&metadata.id))
            .map(|metadata| self.tag(metadata))
            .collect())
    }

    async fn versions(&self, id: &str) -> Result<Vec<ExtensionMetadata>> {
        Ok(self
            .compatible_entries()
            .await?
            .into_iter()
            .map(|entry| entry.metadata)
            .filter(|metadata| metadata.id.as_ref() == id)
            .map(|metadata| self.tag(metadata))
            .collect())
    }

    async fn download(&self, id: &str, version: Option<&str>) -> Result<Option<ExtensionDownload>> {
        let entries = self.compatible_entries().await?;
        let entry = entries.into_iter().find(|entry| {
            entry.metadata.id.as_ref() == id
                && version.is_none_or(|version| entry.metadata.manifest.version.as_ref() == version)
        });
        let Some(entry) = entry else {
            return Ok(None);
        };
        let url = self
            .index_url
            .join(&entry.download_url)
            .with_context(|| format!("invalid download url {:?}", entry.download_url))?;
        anyhow::ensure!(
            is_allowed_registry_url(&url),
            "refusing to download {id} from {url}: only https (or loopback http) is allowed"
        );
        Ok(Some(ExtensionDownload {
            url,
            sha256: Some(entry.sha256.to_lowercase()),
        }))
    }
}

/// Merges per-registry results, given in priority order: the first registry that
/// offers an extension (or an extension version, for `by_version`) wins.
pub fn merge_by_priority(
    results: Vec<Vec<ExtensionMetadata>>,
    by_version: bool,
) -> Vec<ExtensionMetadata> {
    let mut seen: HashMap<(Arc<str>, Option<Arc<str>>), ()> = HashMap::default();
    let mut merged = Vec::new();
    for metadata in results.into_iter().flatten() {
        let key = (
            metadata.id.clone(),
            by_version.then(|| metadata.manifest.version.clone()),
        );
        if seen.insert(key, ()).is_none() {
            merged.push(metadata);
        }
    }
    merged
}

/// Verifies an archive against the checksum a registry advertised.
pub fn verify_sha256(bytes: &[u8], expected: &str) -> Result<()> {
    use sha2::{Digest as _, Sha256};
    let actual = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    anyhow::ensure!(
        actual.eq_ignore_ascii_case(expected),
        "extension archive checksum mismatch: expected {expected}, got {actual}"
    );
    Ok(())
}
