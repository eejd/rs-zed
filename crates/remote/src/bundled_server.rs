//! Locating a remote server binary that ships with the client installation, so
//! that remote development does not have to download one.

use std::{
    future::Future,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, anyhow, ensure};
use gpui::BackgroundExecutor;
use object::{
    Architecture, BinaryFormat, FileKind, Object as _, ObjectSection as _,
    read::{
        ReadCache, ReadRef,
        macho::{FatArch, FatArch32, FatArch64, MachOFatFile},
    },
};

use crate::{RemoteArch, RemoteOs, RemotePlatform, transport::server_version::ServerVersion};

/// Directory that, when set, overrides every other search location.
pub const OVERRIDE_ENV_VAR: &str = "ZED_REMOTE_SERVER_DIR";

const SERVER_DIR_NAME: &str = "remote-server";

/// File name of the bundled server for `platform`.
fn server_file_name(platform: &RemotePlatform) -> &'static str {
    if platform.os.is_windows() {
        "remote-server.exe"
    } else {
        "remote-server"
    }
}

/// The directories searched for `platform`'s server, in priority order:
///
/// 1. `override_dir` (`$ZED_REMOTE_SERVER_DIR`)
/// 2. `<exe_dir>/../Resources/remote-server` (macOS app bundle)
/// 3. `<exe_dir>/../libexec/<exe name>/remote-server` (prefix installs)
/// 4. `build_time_dir` (the `REMOTE_SERVER_DIR` set when compiling)
///
/// Each directory holds `<os>-<arch>/remote-server`.
fn candidate_paths(
    platform: &RemotePlatform,
    override_dir: Option<&Path>,
    exe_path: Option<&Path>,
    build_time_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    roots.extend(override_dir.map(Path::to_path_buf));
    if let Some(exe_path) = exe_path
        && let Some(exe_dir) = exe_path.parent()
    {
        roots.push(exe_dir.join("../Resources").join(SERVER_DIR_NAME));
        if let Some(product) = exe_path.file_stem() {
            roots.push(
                exe_dir
                    .join("../libexec")
                    .join(product)
                    .join(SERVER_DIR_NAME),
            );
        }
    }
    roots.extend(build_time_dir.map(Path::to_path_buf));

    let platform_dir = format!("{}-{}", platform.os.as_str(), platform.arch.as_str());
    roots
        .into_iter()
        .map(|root| root.join(&platform_dir).join(server_file_name(platform)))
        .collect()
}

fn current_candidates(platform: &RemotePlatform) -> Vec<PathBuf> {
    let override_dir = std::env::var_os(OVERRIDE_ENV_VAR).map(PathBuf::from);
    let exe_path = std::env::current_exe().ok();
    let build_time_dir = option_env!("REMOTE_SERVER_DIR").map(PathBuf::from);
    candidate_paths(
        platform,
        override_dir.as_deref(),
        exe_path.as_deref(),
        build_time_dir.as_deref(),
    )
}

/// The first existing bundled remote server binary for `platform`.
pub fn bundled_remote_server(platform: &RemotePlatform) -> Option<PathBuf> {
    current_candidates(platform)
        .into_iter()
        .find(|path| path.is_file())
}

/// Largest accepted size of the version section.
const MAX_VERSION_SECTION_SIZE: u64 = 4096;

/// The identity embedded in the bundled server at `path`, built for `platform`.
///
/// The artifact is only parsed, never executed, since it targets a foreign
/// OS or architecture. A missing or malformed record is an error: the client
/// must not guess the version of a selected artifact.
pub(crate) async fn bundled_server_version(
    path: &Path,
    platform: RemotePlatform,
) -> Result<ServerVersion> {
    let owned_path = path.to_path_buf();
    smol::unblock(move || read_bundled_server_version(&owned_path, platform))
        .await
        .context("install matching WS12-capable client and remote-server artifacts")
        .with_context(|| {
            format!(
                "reading bundled remote-server version from {}",
                path.display()
            )
        })
}

/// Whether the server cached on the remote is runnable and at least as new as
/// the bundled artifact at `bundled_path`. `run` executes the cached server.
pub(crate) async fn cached_server_matches_bundle<F, Fut>(
    bundled_path: &Path,
    platform: RemotePlatform,
    executor: &BackgroundExecutor,
    run: F,
) -> Result<bool>
where
    F: FnMut(&'static [&'static str]) -> Fut,
    Fut: Future<Output = Result<String>>,
{
    let bundled = bundled_server_version(bundled_path, platform).await?;
    // A bundle is authoritative: a legacy server cannot be compared with it.
    Ok(
        crate::transport::server_version::cached_server_is_current(&bundled, false, executor, run)
            .await,
    )
}

fn read_bundled_server_version(path: &Path, platform: RemotePlatform) -> Result<ServerVersion> {
    let architecture = match platform.arch {
        RemoteArch::Aarch64 => Architecture::Aarch64,
        RemoteArch::X86_64 => Architecture::X86_64,
    };
    let format = match platform.os {
        RemoteOs::MacOs => BinaryFormat::MachO,
        RemoteOs::Linux => BinaryFormat::Elf,
        RemoteOs::Windows => BinaryFormat::Pe,
    };
    let file = std::fs::File::open(path).context("opening file")?;
    let cache = ReadCache::new(file);
    match FileKind::parse(&cache).context("unrecognised executable format")? {
        // Only macOS bundles may be universal binaries.
        FileKind::MachOFat32 if platform.os == RemoteOs::MacOs => {
            read_fat_slice::<FatArch32>(&cache, architecture, format)
        }
        FileKind::MachOFat64 if platform.os == RemoteOs::MacOs => {
            read_fat_slice::<FatArch64>(&cache, architecture, format)
        }
        _ => read_version_section(&cache, architecture, format),
    }
}

fn read_fat_slice<Fat: FatArch>(
    cache: &ReadCache<std::fs::File>,
    architecture: Architecture,
    format: BinaryFormat,
) -> Result<ServerVersion> {
    let fat = MachOFatFile::<Fat>::parse(cache).context("invalid universal binary")?;
    let slice = fat
        .arches()
        .iter()
        .find(|arch| arch.architecture() == architecture)
        .with_context(|| format!("universal binary has no {architecture:?} slice"))?;
    let (offset, size) = slice.file_range();
    let file_len = ReadRef::len(cache).map_err(|()| anyhow!("cannot determine file size"))?;
    ensure!(
        offset.checked_add(size).is_some_and(|end| end <= file_len),
        "universal binary slice extends past the end of the file"
    );
    read_version_section(cache.range(offset, size), architecture, format)
}

fn read_version_section<'data, R: ReadRef<'data>>(
    data: R,
    architecture: Architecture,
    format: BinaryFormat,
) -> Result<ServerVersion> {
    let file = object::File::parse(data).context("invalid executable")?;
    ensure!(
        file.format() == format,
        "executable format is {:?}, expected {format:?}",
        file.format()
    );
    ensure!(
        file.architecture() == architecture,
        "executable architecture is {:?}, expected {architecture:?}",
        file.architecture()
    );
    let section_name = if format == BinaryFormat::MachO {
        "__zedver"
    } else {
        ".zedver"
    };
    let section = file
        .section_by_name(section_name)
        .with_context(|| format!("no {section_name} section"))?;
    let size = section.size();
    ensure!(
        size > 0 && size <= MAX_VERSION_SECTION_SIZE,
        "{section_name} section has invalid size {size}"
    );
    let bytes = section.data().context("reading version section")?;
    let end = bytes
        .iter()
        .rposition(|byte| *byte != 0)
        .map_or(0, |last| last + 1);
    let record = std::str::from_utf8(&bytes[..end]).context("version record is not UTF-8")?;
    ServerVersion::parse(record).with_context(|| format!("malformed version record {record:?}"))
}

/// Error for when a server download is needed but not allowed. Names the
/// platform and the locations a bundled server was searched for.
pub fn server_download_disabled_error(platform: &RemotePlatform) -> anyhow::Error {
    let searched = current_candidates(platform)
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    anyhow::anyhow!(
        "No remote server is bundled for {}-{} and downloading one is disabled \
         (set `allow_remote_server_download` to true to allow it). Searched: {}",
        platform.os.as_str(),
        platform.arch.as_str(),
        searched
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RemoteArch, RemoteOs};

    fn linux_arm() -> RemotePlatform {
        RemotePlatform {
            os: RemoteOs::Linux,
            arch: RemoteArch::Aarch64,
        }
    }

    #[test]
    fn search_order() {
        let paths = candidate_paths(
            &linux_arm(),
            Some(Path::new("/override")),
            Some(Path::new("/app/Zed.app/Contents/MacOS/zed")),
            Some(Path::new("/build")),
        );
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/override/linux-aarch64/remote-server"),
                PathBuf::from(
                    "/app/Zed.app/Contents/MacOS/../Resources/remote-server/linux-aarch64/remote-server"
                ),
                PathBuf::from(
                    "/app/Zed.app/Contents/MacOS/../libexec/zed/remote-server/linux-aarch64/remote-server"
                ),
                PathBuf::from("/build/linux-aarch64/remote-server"),
            ]
        );
    }

    #[test]
    fn windows_binary_has_exe_suffix() {
        let platform = RemotePlatform {
            os: RemoteOs::Windows,
            arch: RemoteArch::X86_64,
        };
        let paths = candidate_paths(&platform, Some(Path::new("/o")), None, None);
        assert_eq!(
            paths,
            vec![PathBuf::from("/o/windows-x86_64/remote-server.exe")]
        );
    }

    #[test]
    fn download_disabled_error_names_platform_and_paths() {
        let message = server_download_disabled_error(&linux_arm()).to_string();
        assert!(message.contains("linux-aarch64"), "{message}");
        assert!(
            message.contains("remote-server/linux-aarch64/remote-server"),
            "{message}"
        );
    }

    use gpui::TestDispatcher;
    use object::{Endianness, SectionKind, write};
    use release_channel::ReleaseChannel;
    use semver::Version;
    use std::sync::Arc;

    const RECORD: &[u8] = b"zed-remote-version-v1\tstable\t1.32.0";

    fn object_with_section(
        format: BinaryFormat,
        architecture: Architecture,
        segment: &str,
        section: Option<(&str, &[u8])>,
    ) -> Vec<u8> {
        let mut object = write::Object::new(format, architecture, Endianness::Little);
        if let Some((name, data)) = section {
            let id = object.add_section(
                segment.as_bytes().to_vec(),
                name.as_bytes().to_vec(),
                SectionKind::ReadOnlyData,
            );
            object.append_section_data(id, data, 1);
        }
        object.write().unwrap()
    }

    fn elf(architecture: Architecture, section: Option<(&str, &[u8])>) -> Vec<u8> {
        object_with_section(BinaryFormat::Elf, architecture, "", section)
    }

    fn read(bytes: &[u8], platform: RemotePlatform) -> Result<ServerVersion> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remote-server");
        std::fs::write(&path, bytes).unwrap();
        smol::block_on(bundled_server_version(&path, platform))
    }

    fn stable_1_32_0() -> ServerVersion {
        ServerVersion {
            channel: ReleaseChannel::Stable,
            version: Version::new(1, 32, 0),
        }
    }

    #[test]
    fn reads_version_of_a_foreign_elf_without_executing_it() {
        let mut padded = RECORD.to_vec();
        padded.extend_from_slice(&[0; 16]);
        let bytes = elf(Architecture::Aarch64, Some((".zedver", &padded)));
        assert_eq!(read(&bytes, linux_arm()).unwrap(), stable_1_32_0());
    }

    #[test]
    fn bundled_artifact_decides_reuse_not_the_app_version() {
        let bytes = elf(Architecture::Aarch64, Some((".zedver", RECORD)));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remote-server");
        std::fs::write(&path, bytes).unwrap();
        let report = |version: &'static str| {
            let output = format!("zed-remote-version-v1\tstable\t{version}\n");
            move |_args: &'static [&'static str]| std::future::ready(Ok(output.clone()))
        };
        let executor = BackgroundExecutor::new(Arc::new(TestDispatcher::new(0)));
        let matches = |version| {
            futures::executor::block_on(cached_server_matches_bundle(
                &path,
                linux_arm(),
                &executor,
                report(version),
            ))
            .unwrap()
        };
        assert!(!matches("1.31.9"));
        assert!(matches("1.32.0"));
        assert!(matches("1.32.1"));
    }

    #[test]
    fn rejects_missing_or_invalid_metadata() {
        let missing = elf(Architecture::Aarch64, None);
        assert!(read(&missing, linux_arm()).is_err());

        let misnamed = elf(Architecture::Aarch64, Some((".other", RECORD)));
        assert!(read(&misnamed, linux_arm()).is_err());

        for payload in [
            &b""[..],
            b"1.32.0",
            b"zed-remote-version-v1\tstable\t1.32.0\textra",
            b"zed-remote-version-v1\tbeta\t1.32.0",
            b"\xff\xfe",
            &[0u8; 8],
        ] {
            let bytes = elf(Architecture::Aarch64, Some((".zedver", payload)));
            assert!(read(&bytes, linux_arm()).is_err(), "{payload:?}");
        }

        // The record itself is valid; only the section size decides.
        let padded = |size: usize| {
            let mut data = RECORD.to_vec();
            data.resize(size, 0);
            elf(Architecture::Aarch64, Some((".zedver", &data)))
        };
        assert!(read(&padded(4096), linux_arm()).is_ok());
        assert!(read(&padded(4097), linux_arm()).is_err());
        assert!(read(b"not an executable", linux_arm()).is_err());
    }

    #[test]
    fn rejects_the_wrong_target() {
        let bytes = elf(Architecture::Aarch64, Some((".zedver", RECORD)));
        let x86_linux = RemotePlatform {
            os: RemoteOs::Linux,
            arch: RemoteArch::X86_64,
        };
        assert!(read(&bytes, x86_linux).is_err());
        let arm_mac = RemotePlatform {
            os: RemoteOs::MacOs,
            arch: RemoteArch::Aarch64,
        };
        assert!(read(&bytes, arm_mac).is_err());
    }

    #[test]
    fn selects_the_matching_universal_binary_slice() {
        let slice = |architecture, record: &[u8]| {
            object_with_section(
                BinaryFormat::MachO,
                architecture,
                "__TEXT",
                Some(("__zedver", record)),
            )
        };
        let arm = slice(
            Architecture::Aarch64,
            b"zed-remote-version-v1\tstable\t1.32.0",
        );
        let x86 = slice(
            Architecture::X86_64,
            b"zed-remote-version-v1\tstable\t1.40.0",
        );

        // fat32: magic, nfat_arch, then (cputype, cpusubtype, offset, size, align) per slice.
        let header_len: usize = 8 + 2 * 20;
        let arm_offset = header_len.next_multiple_of(16);
        let x86_offset = (arm_offset + arm.len()).next_multiple_of(16);
        let mut fat = Vec::new();
        let mut push = |value: u32| fat.extend_from_slice(&value.to_be_bytes());
        push(0xcafebabe);
        push(2);
        for (cputype, offset, size) in [
            (0x0100000c, arm_offset, arm.len()),
            (0x01000007, x86_offset, x86.len()),
        ] {
            push(cputype);
            push(0);
            push(offset as u32);
            push(size as u32);
            push(4);
        }
        fat.resize(arm_offset, 0);
        fat.extend_from_slice(&arm);
        fat.resize(x86_offset, 0);
        fat.extend_from_slice(&x86);

        let mac = |arch| RemotePlatform {
            os: RemoteOs::MacOs,
            arch,
        };
        assert_eq!(
            read(&fat, mac(RemoteArch::Aarch64)).unwrap().version,
            Version::new(1, 32, 0)
        );
        assert_eq!(
            read(&fat, mac(RemoteArch::X86_64)).unwrap().version,
            Version::new(1, 40, 0)
        );
        // Thin Mach-O files are accepted too.
        assert_eq!(
            read(&arm, mac(RemoteArch::Aarch64)).unwrap().version,
            Version::new(1, 32, 0)
        );
        assert!(read(&arm, mac(RemoteArch::X86_64)).is_err());
        // A fat binary with no slice for the platform is an error.
        let only_arm = {
            let mut thin_fat = Vec::new();
            for value in [0xcafebabe_u32, 1, 0x0100000c, 0, 32, arm.len() as u32, 4] {
                thin_fat.extend_from_slice(&value.to_be_bytes());
            }
            thin_fat.resize(32, 0);
            thin_fat.extend_from_slice(&arm);
            thin_fat
        };
        assert!(read(&only_arm, mac(RemoteArch::X86_64)).is_err());
    }

    fn fat32(slices: &[(u32, &[u8])]) -> Vec<u8> {
        let mut offsets = Vec::new();
        let mut next = (8 + 20 * slices.len()).next_multiple_of(16);
        for (_, slice) in slices {
            offsets.push(next);
            next = (next + slice.len()).next_multiple_of(16);
        }
        let mut fat = Vec::new();
        let mut push = |value: u32| fat.extend_from_slice(&value.to_be_bytes());
        push(0xcafebabe);
        push(slices.len() as u32);
        for ((cputype, slice), offset) in slices.iter().zip(&offsets) {
            push(*cputype);
            push(0);
            push(*offset as u32);
            push(slice.len() as u32);
            push(4);
        }
        for ((_, slice), offset) in slices.iter().zip(&offsets) {
            fat.resize(*offset, 0);
            fat.extend_from_slice(slice);
        }
        fat
    }

    #[test]
    fn universal_binaries_are_macos_only_and_must_fit_the_file() {
        let mach_o = object_with_section(
            BinaryFormat::MachO,
            Architecture::Aarch64,
            "__TEXT",
            Some(("__zedver", RECORD)),
        );
        let mac = RemotePlatform {
            os: RemoteOs::MacOs,
            arch: RemoteArch::Aarch64,
        };
        let valid = fat32(&[(0x0100000c, &mach_o)]);
        assert!(read(&valid, mac).is_ok());
        // The same envelope is not a valid Linux bundle.
        assert!(read(&valid, linux_arm()).is_err());

        // An ELF slice inside a fat wrapper is not a macOS artifact.
        let elf_slice = elf(Architecture::Aarch64, Some((".zedver", RECORD)));
        assert!(read(&fat32(&[(0x0100000c, &elf_slice)]), mac).is_err());
        assert!(read(&fat32(&[(0x0100000c, &elf_slice)]), linux_arm()).is_err());

        // A slice whose declared extent runs past the end of the file.
        let truncated = &valid[..valid.len() - 1];
        assert!(read(truncated, mac).is_err());
    }
}
