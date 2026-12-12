//! Locating a remote server binary that ships with the client installation, so
//! that remote development does not have to download one.

use std::path::{Path, PathBuf};

use crate::RemotePlatform;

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
}
