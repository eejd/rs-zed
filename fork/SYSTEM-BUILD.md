# SYSTEM-BUILD: system-dependency builds of the fork (WS13)

Two facts this runbook keeps true: a plain Cargo build of the fork works on macOS without MacPorts and on Linux, and the Linux remote servers can be built with official tools only. MacPorts is a packaging channel, not a build requirement. Tracking: [eejd/rs-zed#16](https://github.com/eejd/rs-zed/issues/16). Out of scope here: Debian packaging (deferred by #16), CI (#17), release tags and repins (#18).

## What the MacPorts port chooses (and why it is not "system libraries")

| Item | Port behaviour | Plain Cargo build |
|---|---|---|
| libiconv | `aqua/zaphod` declares `port:libiconv`; the app and CLI link `${prefix}/lib/libiconv.2.dylib`. The remote server's `destroot` rewrites that to `/usr/lib/libiconv.2.dylib`. | Links the system `/usr/lib/libiconv.2.dylib`. |
| Git | `path:bin/git:git`; no `ZED_BUNDLE`, so upstream's bundled-Git download is off. Git is found on the launch `PATH` (MacPorts Git when first, Apple's otherwise). | Same without `ZED_BUNDLE`. |
| SQLite, zstd, AWS-LC, tree-sitter and grammars | Built from the pinned crates by their build scripts. | Same. |
| Crate sources | `cargo_vendor` and `cargo.crates` are the lockfile's source mirror, not a switch to system native libraries. MacPorts Cargo and its source overrides are packaging-only. | `cargo` fetches the locked sources. |
| Linux servers | `aqua/zaphod-remote-server`: `port:zig` for musl, the official checksummed rustc and host/target std unpacked into the work directory, Metal PortGroup for the native macOS server. | `script/fork-build-musl-servers` (below). |

The port keeps bundled C crates as upstream does; it does not replace them with system libraries.

## Canonical build (no MacPorts)

Prerequisites on a host that is clean, not merely sanitized: `/opt/local/bin/port` and the `org.macports.MacPorts` receipt absent.

- macOS arm64: full Xcode 26 or newer, working `xcrun -sdk macosx -f metal` and `xcrun -sdk macosx -f metallib` (install Apple's Metal component if absent), official standalone CMake (`/Applications/CMake.app`), official [rustup](https://rustup.rs/) (`sh -s -- -y --no-modify-path`).
- Ubuntu 24.04 (x86_64 or aarch64): `bash script/linux` in a disposable checkout (as a user with `sudo`), plus `binutils` for `readelf`.

From a fresh checkout of one `origin/target/dev` SHA, as a non-root user, with no global Cargo config or source replacement:

```sh
build_root=...   # dedicated workspace
clean_path="$HOME/.cargo/bin:/Applications/CMake.app/Contents/bin:/usr/bin:/bin:/usr/sbin:/sbin"   # Linux: drop the CMake entry
env -i HOME="$HOME" PATH="$clean_path" CARGO_HOME="$build_root/cargo-home" \
  CARGO_TARGET_DIR="$build_root/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
  nice -n 19 cargo build --locked -j 4
```

Add `RUSTUP_HOME` if it is not `$HOME/.rustup`. Do not set `ZED_BUNDLE`, `REMOTE_SERVER_DIR`, `ZED_UPDATE_EXPLANATION`, or SDK/CC/library-search overrides. The default member is `crates/zed`. Needs 60 GiB free; stop below 20 GiB.

Proof:

- `$build_root/target/debug/zaphod` is linked and executable, `Cargo.lock` unchanged.
- macOS: `otool -arch arm64 -L` shows no `/opt/local` or `/opt/homebrew`.
- Linux: `readelf -h` is a native ELF and `ldd` has no `not found`.
- macOS remote server, in a separate invocation: `cargo build --locked -j 4 -p remote_server --bin remote-server` with the same environment, then `otool -arch arm64 -L` lists only `/usr/lib/*` and `/System/Library/*` including `/usr/lib/libiconv.2.dylib`, and `remote-server version-info` prints one `zed-remote-version-v1<TAB><channel><TAB><version>` line (read channel and version from the built SHA).

No app bundle, no GUI launch, no SSH execution.

## Linux musl servers with official tools (no MacPorts)

Pins: Zig 0.17.1 from `https://ziglang.org/download/0.17.1/zig-<arch>-<os>-0.17.1.tar.xz`.

| Host | SHA256 |
|---|---|
| `aarch64-macos` | `75f1bc7a1e9852f17ec9a0c1895f767c4ec56d46bc8a834920eece1d0359dd8d` |
| `aarch64-linux` | `a1546d5646eb184437918d6635ca6b762a0e889eac09cef720ee7a1ed3fe7795` |
| `x86_64-linux` | `3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a` |

```sh
tools=$HOME/tools; mkdir -p "$tools" && cd "$tools"
curl -fsSLO https://ziglang.org/download/0.17.1/zig-aarch64-macos-0.17.1.tar.xz
shasum -a 256 zig-aarch64-macos-0.17.1.tar.xz     # Linux: sha256sum; compare with the table
tar xf zig-aarch64-macos-0.17.1.tar.xz
export PATH="$tools/zig-aarch64-macos-0.17.1:$PATH"   # first, ahead of any MacPorts zig

curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal --default-toolchain none
channel=$(sed -nE 's/^channel = "([0-9.]+)"/\1/p' rust-toolchain.toml)   # in the source checkout; 1.100.0 today
rustup toolchain install "$channel" --profile minimal
rustup target add --toolchain "$channel" x86_64-unknown-linux-musl aarch64-unknown-linux-musl
```

Use the source's pin on later runs; rustc and both std components must come from the same official release. Then, with at least 40 GiB free:

```sh
script/fork-build-musl-servers "$src" "$build_root/musl"
```

The script refuses a missing rustup, toolchain, std component or Zig other than 0.17.1, and a Zig that resolves under `/opt/local`. It never installs, never modifies the checkout, and builds serially in `env -i`. Its flags replace the Cargo configuration's rustflags on purpose (Zig brings libc and CRT; do not mix with Rust's self-contained linking) and never reach the canonical editor build. It prints the two `<target-dir>/<triple>/release/remote-server` paths on success.

Proof for each output (inspect, do not run):

- Apple `objdump -f -p` or GNU `readelf -h -l -d`: correct ELF64 machine (`elf64-x86-64`, `elf64-littleaarch64`), nonzero entry, a `LOAD` header, no `INTERP`, `NEEDED`, `RPATH` or `RUNPATH`.
- `objdump -s -j .zedver` or `readelf -x .zedver`: the record matches the checkout's channel and package version.

Toolchain smoke (no remote-server claim): `zig cc -target <x86_64-linux-musl|aarch64-linux-musl> -static` on `int main(void) { return 0; }`, inspected the same way.

## Port guard

`aqua/zaphod-remote-server` `destroot` runs `zaphod_remote_check_macos_linkage` on the signed macOS server and `zaphod_remote_check_linux_linkage` on both staged Linux servers, failing the build on any dependency outside `/usr/lib` and `/System/Library` (macOS, system iconv required) or any dynamic linkage (Linux). The checks read the files; they do not execute foreign binaries.

## Verification categories (for #16)

1. Port guard: lint plus the checker procs against the installed three artifacts, the app (must fail), a wrong-arch ELF, a dynamic ELF, an object file and a missing file.
2. Canonical editor: clean macOS arm64 and native Ubuntu 24.04 link, load-command or `ldd` proof, macOS remote-server system-library proof.
3. Official cross toolchain: script guard failures, then either full cross-builds or the Zig smoke, labelled as which.
