#![allow(clippy::disallowed_methods, reason = "build scripts are exempt")]
use std::process::Command;

const ZED_MANIFEST: &str = include_str!("../zed/Cargo.toml");
const ZED_RELEASE_CHANNEL_FILE: &str = include_str!("../zed/RELEASE_CHANNEL");

fn main() {
    let zed_cargo_toml =
        toml_edit::ImDocument::parse(ZED_MANIFEST).expect("failed to parse zed Cargo.toml");
    let version = zed_cargo_toml
        .get("package")
        .and_then(|package| package.get("version"))
        .and_then(toml_edit::Item::as_str)
        .expect("zed Cargo.toml must declare a package version string");
    println!("cargo:rustc-env=ZED_PKG_VERSION={version}");

    // Same precedence as the `release_channel` crate's compiled channel.
    println!("cargo:rerun-if-env-changed=ZED_RELEASE_CHANNEL");
    println!("cargo:rerun-if-changed=../zed/RELEASE_CHANNEL");
    let channel = std::env::var("ZED_RELEASE_CHANNEL")
        .unwrap_or_else(|_| ZED_RELEASE_CHANNEL_FILE.to_string());
    let channel = channel.trim();
    assert!(
        matches!(channel, "dev" | "nightly" | "preview" | "stable"),
        "invalid release channel {channel:?}"
    );
    println!("cargo:rustc-env=ZED_COMPILED_SERVER_CHANNEL={channel}");
    println!(
        "cargo:rustc-env=TARGET={}",
        std::env::var("TARGET").unwrap()
    );

    // Populate git sha environment variable if git is available
    println!("cargo:rerun-if-changed=../../.git/logs/HEAD");
    if let Some(output) = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
    {
        let git_sha = String::from_utf8_lossy(&output.stdout);
        let git_sha = git_sha.trim();

        println!("cargo:rustc-env=ZED_COMMIT_SHA={git_sha}");
    }
    if let Some(build_identifier) = option_env!("GITHUB_RUN_NUMBER") {
        println!("cargo:rustc-env=ZED_BUILD_ID={build_identifier}");
    }
}
