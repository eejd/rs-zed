# PLAN: decoupled soft-fork of Zed

Companion to [EPIC.md](EPIC.md). Line numbers refer to upstream `f556ceff86`; re-verify with `rg` after each sync.
`[INFERENCE]` marks anything not confirmed in source.

## 1. Rules for every change (the "seam rules")

1. **Seam, not scatter.** Prefer in this order: settings default (`assets/settings/default.json`) > build-time env (`option_env!`/`ZED_*`) > cargo feature > single-site code hook > multi-site edit. A multi-site edit needs a written reason in the PR.
2. **New code goes in new files or new crates.** Edits to existing upstream files are hooks of a few lines that call into fork code. New crate names must not collide with upstream: check `git ls-tree -r --name-only upstream/main crates/ | rg '^crates/<name>/'`.
3. **Never edit generated/pinned compatibility surfaces**: existing `crates/extension_api/wit/since_v*`, `SchemaVersion::CURRENT`, `wasm_api_version_range` bounds, `proto` message numbers (see section 6).
4. **Classify every branch** `U` (upstream-submittable: generic, off-by-default or additive, no fork naming) or `L` (local-only). `U` branches are based on `main` and carry no fork identity.
5. **Defaults off, code retained.** Disabled features stay compiled (telemetry) or feature-gated (collab) so the diff to upstream stays small and the capability is recoverable.
6. **No project-settings escalation.** Anything that adds executable code sources (extension registries, remote server locations) is read from *user* settings only, never from `.zed/settings.json` in a repository.
7. **Every branch has a verification line** (test or capture) recorded in its issue before merge to a target.

## 2. Branch model

```mermaid
flowchart LR
  UP[upstream/main] -->|ff only| M[main: pure mirror]
  M --> META[fork/meta: docs, sync script, CI policy]
  M --> DEC[fork/decouple: defaults]
  M --> NC[fork/no-collab]
  M --> AI[fork/ai-local-first]
  M --> E1[feat/extension-on-request]
  E1 --> D8[fork/decouple-extensions]
  E1 --> E2[feat/extension-registries]
  M --> TS[feat/telemetry-sink]
  M --> RS[feat/remote-server-bundled]
  DEC --> TD[target/dev = main + all]
  NC --> TD
  AI --> TD
  D8 --> TD
  E2 --> TD
  TS --> TD
  RS --> TD
  TAG[upstream stable tag] --> TM[target/macports = tag + selected + identity]
  DEC --> TM
  NC --> TM
  AI --> TM
  E2 --> TM
  RS --> TM
  TM -->|tag v&lt;rel&gt;-local&lt;NN&gt;| PORT[MacPorts port]
```

| Branch | Base | Content | Rebase policy |
|---|---|---|---|
| `main` | `upstream/main` | nothing of ours; `git merge --ff-only upstream/main` only | never receives fork commits |
| `fork/meta` | `main` | `fork/` docs, `script/fork-sync`, CI policy files | rebased, never merged into targets |
| `fork/decouple` | `main` | WS1 defaults | rebased on each sync |
| `fork/no-collab`, `fork/ai-local-first`, `feat/*` | `main` (stack explicitly where dependent) | one proposable unit each | rebased on each sync |
| `target/dev` | `main` | `merge --no-ff` of every fork/feat branch in a fixed order | **rebuilt**, not rebased, with rerere |
| `target/macports` | latest stable tag | same set minus experiments, plus identity commit | **rebuilt** at each stable tag |

Merge order for targets (fixed so rerere replays): `fork/decouple`, `fork/no-collab`, `feat/telemetry-sink`,
`feat/extension-on-request`, `feat/extension-registries`, `feat/remote-server-bundled`, `fork/ai-local-first`, then `feat/*` science features, then identity.

Diff budgets (enforced in review, measured with `git diff main..<branch> --stat`):

| Branch | Budget |
|---|---|
| `fork/decouple` | `assets/settings/default.json` + `crates/settings_content` only if a default needs a new field; <= 6 files |
| `feat/extension-on-request` | 7 files as built (settings content + host + test + settings UI item + docs + default.json); upstream expects UI and docs entries with a new setting |
| `feat/telemetry-sink` | `client/src/telemetry.rs` hook + new crate |
| `fork/no-collab` | `zed`, `title_bar`, `file_finder`, `git_ui`, Cargo manifests; <= 15 files |
| `feat/remote-server-bundled` | `remote/src/transport*.rs` hooks + new module |

## 3. WS1 `fork/decouple`: patch stack (defaults only, no Rust)

All in `assets/settings/default.json`. Each is its own commit with the current line numbers.

| Patch | Key | From -> To | Effect | Line (f556ceff86) |
|---|---|---|---|---|
| D-01 | `telemetry.diagnostics`, `telemetry.metrics` | `true` -> `false` | events dropped at `Telemetry::report_event` (`client/src/telemetry.rs:578`); crash upload skipped | 1749-1751 |
| D-02 | `server_url` | `https://zed.dev` -> `http://127.0.0.1:1` | all derived URLs (`api.`/`cloud.zed.dev`) become loopback; connection refused instantly. `ZED_SERVER_URL` still overrides for dev | 2944 |
| D-03 | `auto_update` | `true` -> `false` | `AutoUpdater` polling stays off (`auto_update.rs:289`); package builds additionally set `ZED_UPDATE_EXPLANATION` | 1762 |
| D-05 | `auto_install_extensions` | `{ "html": true }` -> `{}` | nothing installed from the registry at startup | 2417 |
| D-05b | `suggest_extensions` | `true` -> `false` | no extension suggestions | 2421 |
| D-07 | `title_bar.show_sign_in`, `title_bar.show_onboarding_banner` | `true` -> `false` | no Sign In button or banner | 645, 639 |
| D-08 | `check_extensions_on_startup` (new, WS4) | `true` -> `false` | no registry traffic at startup; lives on `fork/decouple-extensions`, stacked on `feat/extension-on-request` | added by WS4 |

**Settings merge pitfall (found 2026-12-11):** a non-`Option` `bool` in a settings content struct always overwrites `default.json` once any user settings file exists (`MergeFrom for bool` overwrites; the user's content deserializes missing keys to the serde default). `suggest_extensions` was such a field, so D-05b had no effect at runtime until it became `Option<bool>` (done in `feat/extension-on-request`; the 15 suggestion tests that then started failing opt in explicitly in `fork/decouple-extensions`). New settings must be `Option<T>` with the default in `default.json`. When adding any fork default, check the field type first.

Not in WS1 (needs code or test work, tracked in WS8): `agent.default_model` (`agent_settings.rs:794` does `agent.default_model.unwrap()`, so the key cannot simply be removed) and `edit_predictions.provider: "zed"` (default.json:1987).

Tests that pinned old defaults (fixed inside the same commits, no re-pinning of upstream values): `settings_store.rs:1917` asserted `auto_update: true` (now `false`, rides D-03); three `client` telemetry tests assumed metrics on (`client/src/telemetry.rs` `init_test` now enables metrics explicitly, rides D-01). Verified 2026-12-11 with `nice -n 19 cargo test -j 4 --lib`: `settings` 51/51, `client` 23/23, `extension_host` 47/47, `title_bar` 8/8, `extensions_ui` 23/24.

Pre-existing, unrelated: `extensions_ui::extension_suggestions::tests::test_suggestion_returns_after_failed_install` fails identically with upstream's `default.json` on this host (confirmed 2026-12-11 with the swapped-defaults method in SYNC.md; an earlier check that did not control for the shared target dir was invalid). It is not hermetic: `install_or_upgrade_extension_at_endpoint` calls `tempfile::tempdir_in(staging_dir)` on the real filesystem, and this machine has a real `~/Library/Application Support/Zed/extensions/staging`, so the "failed install" path is not taken. Expected to pass on a host without a real Zed data dir. Left alone per the unrelated-failure rule; note for CI/port builds.

Expected result: no listed feature opens a socket to a zed-owned host with no credentials. Residual (documented, intentional): language-server and Node downloads from their upstream hosts (rust-analyzer, clangd, golang, astral, nodejs.org, GitHub) and the ACP agent registry (`cdn.agentclientprotocol.com`, `project/src/agent_registry_store.rs:20`); both are not Zed-owned and tracked under WS8/WS7 as "user-visible network inventory".

## 4. WS3 `fork/no-collab`

Rationale: collab is inert without sign-in, but removal cuts build time and, importantly for packaging, removes the
`livekit` -> `libwebrtc`/`webrtc-sys` chain whose build script **downloads a prebuilt libwebrtc zip from GitHub**
(`webrtc-sys-build` `download_url`, override `LK_CUSTOM_WEBRTC`; confirmed in its source) and, most likely, the `scap` screen-capture
fork (`livekit_client` enables `gpui/screen-capture`; other enablers not checked).

Approach: cargo feature `collab`, upstream-friendly, mirroring the existing `git_ui` precedent (`git_ui/Cargo.toml:18` `call = ["dep:call"]`, gated at `git_ui/src/git_panel.rs:5613-5660,10207-10221`).

| Crate | Change |
|---|---|
| `zed` | feature `collab` = `["dep:call","dep:channel","dep:collab_ui","git_ui/call", ...]`; `#[cfg(feature = "collab")]` on `main.rs:23,738,761,763`, `main.rs:1791,1811` (`zed://channel` handlers), `zed.rs:781,1329-1332,6594-6600`, `zed/app_menus.rs:1,collab_panel` |
| `title_bar` | feature `collab` gates `pub mod collab` and the `ActiveCall` uses at `title_bar.rs:28,481,1139-1160,1665` |
| `audio` | feature `echo-cancellation` = `["dep:libwebrtc"]`, enabled by `livekit_client`; without it the existing no-op `EchoCanceller` is used (`audio` is used by `zed`, `agent_ui`, `settings_ui`, so it would otherwise keep `libwebrtc` in collab-off builds) |
| `collab_ui` | depends on `title_bar` with `features = ["collab"]` |
| `file_finder` | no change (`channel` has no webrtc dependency; `ChannelStore::try_global` already optional) |
| `workspace` | no change: it already reaches calls through traits (`workspace.rs:9695-9705` `CallHandler`) |
| root `Cargo.toml` | no change to members; `crates/collab` (server) stays a member, never built by `-p zed` |

Targets build with the feature off. Default on in `fork/no-collab`; D-09 on `fork/decouple-collab` (L, stacked) turns it off. Collab-off builds also need the built-in keymaps loaded with `load_asset_allow_partial_failure` (the default keymaps bind `collab_panel::*` actions that no longer exist), and `title_bar::init` called from `main.rs` (`collab_ui::init` normally does it).

Verification: `cargo tree -p zed -i livekit` returns nothing in target builds; `cargo check -p zed` and `cargo test -p title_bar -p file_finder -p git_ui` pass; app starts and title bar renders without collab.

### WS3x exploration issue: alternative collab backends (future, no code)
Deliverable: design note. Known facts to start from (AUDIT.md section 8):
- client path: sign-in at `zed.dev` -> credentials -> `GET {server_url}/rpc` expecting 3xx `Location` -> websocket to collab (`client/src/client.rs:1271-1311`); `ZED_RPC_URL`, `ZED_IMPERSONATE`, `ZED_ADMIN_API_TOKEN` exist for dev.
- `crates/collab` (GPL, Postgres/S3/Kinesis/LiveKit) authenticates every request against Cloud `GET /client/users/me` (`collab/src/auth.rs:57`) and uses `/internal/users/*` lookups (`services/user_service.rs:103-161`); Cloud URL is hardcoded to `cloud.zed.dev` unless `zed_environment == "development"` (`collab/src/lib.rs:144-148`).
- Options to evaluate: (a) self-host `crates/collab` plus a minimal Cloud-compatible auth service (users/me, llm_tokens, internal lookups, `/rpc` redirect, sign-in page); (b) replace transport with SSH-tunnelled `remote_server` sessions (reuses WS6; shared projects as remote-hosted projects); (c) third-party CRDT/presence backends; (d) self-hosted LiveKit for audio only.
- Questions: identity provider (OIDC), data residency, whether science use cases need shared kernels/notebooks more than shared editing.

## 5. WS2 telemetry: keep the code, change the sink

Facts: 190 `telemetry::event!` sites enqueue through `telemetry::send_event` (no-op if queue uninitialised, `telemetry/src/telemetry.rs:58-62`);
`Telemetry::report_event` drops when `metrics` false (`client/src/telemetry.rs:578`); flush POSTs `/telemetry/events` to `build_zed_api_url` (`:659`) every 5 minutes (`:588-593`) and once at startup (`zed/src/main.rs:834`); crash handler installs only if `ZED_MINIDUMP_ENDPOINT` is set at build/run time and channel != dev (`:93-103`); remote server forwards its events to the client (`remote_server/src/server.rs:432-442`).

Plan:
1. **T-1 (`feat/telemetry-sink`, U):** introduce `trait TelemetrySink { fn send(&self, EventRequestBody) }` with the current HTTP behavior as `ZedHttpSink`, constructed **only if** `telemetry.endpoint` (new optional setting, default `null`) is set. With no endpoint, `flush_events_inner` clears the queue and returns (hook at `telemetry.rs:667-675`). Net: even if a user flips `metrics` to true, nothing is sent anywhere by default. Add a unit test: queue non-empty + no endpoint -> no HTTP request.
2. **T-2 (new crate `telemetry_otlp`, L):** `FlexibleEvent` -> OTLP/HTTP logs (`/v1/logs`, protobuf or JSON) with configurable endpoint, headers, and an `include_ids` switch (default false: strip `system_id`, `installation_id`, `metrics_id`, `is_staff`). Settings under `telemetry.otlp.*`. Target: a local OpenTelemetry Collector. Open question: also emit traces/metrics (frame times, hang buckets: `hang_telemetry`, `input_latency_ui`) rather than only log-shaped events.
3. **T-3 (decided, owner):** minidump capture and upload are hard-disabled in the fork instead of pointed at a self-hosted endpoint. `client::telemetry::MINIDUMP_REPORTING_ENABLED = false` gates `MINIDUMP_ENDPOINT`, `should_install_crash_handler`, the hidden `--crash-handler` modes of `zaphod` and `remote-server`, the desktop queue upload and `GetCrashFiles` request, and the server's `GetCrashFiles` handler (empty response). No feature, setting or environment variable re-enables it; the implementation stays in source.
**Implemented (2026-12-12):** three branches.
- `feat/telemetry-sink` (U, `16d6048887`): `telemetry.sink` (`zed` default, `none`) and `telemetry.endpoint`; `TelemetrySink` trait and `ZedHttpSink` in `client/src/telemetry/sink.rs`. Deviation from the text above: the default stays `zed` (events go to Zed's API as today) so the branch is upstream-neutral; "nowhere by default" is the fork default D-10 below. With `none`, or an unusable endpoint (not https/loopback), a flush still writes the local telemetry log, empties the queue and sends no request; it never falls back to Zed's API. Separate `TelemetrySinkSettings` (not added to the `Copy` `TelemetrySettings`).
- `feat/telemetry-otlp` (L, `33adaa83dd`, stacked): new crate `telemetry_otlp` (pure payload builder: OTLP/HTTP JSON logs, one record per event, properties as attributes, times reconstructed from the flush time because events only carry batch offsets), sink `otlp` with `telemetry.otlp.{endpoint,headers,include_ids}`; `/v1/logs` appended unless present. Ids (`system_id`, `installation_id`, `metrics_id`, `is_staff`, signed-in flag) omitted unless `include_ids`; the per-launch `session_id` is kept as `session.id`. Decision on the open question: logs only. Hang and input-latency signals already flow as telemetry events, so they are exported as log records; OTLP metrics/traces are not emitted.
- `fork/decouple-telemetry` (L, `6205de9d6e`, stacked on the sink branch): D-10 `telemetry.sink: "none"` in `default.json`.
- `fork/no-minidump` (L): T-3, hard-disabled minidump reporting (WS11, issue #14).

4. Package builds never set `ZED_MINIDUMP_ENDPOINT` or `ZED_CLIENT_CHECKSUM_SEED`.

## 6. WS4/WS5 extensions: on request, many registries, compatibility-first

### 6.1 Today (verified)
- `ExtensionStore` startup (`extension_host.rs:461-468`): after the first index load it runs `auto_install_extensions` and `check_for_updates`; both hit the registry.
- Registry access is four call sites, all through `http_client.build_zed_api_url(...)`: `fetch_extensions` -> `GET /extensions` (`:660-684`), `fetch_extensions_with_update_available` -> `GET /extensions/updates` (`:686-724`), `fetch_extension_versions` -> `GET /extensions/{id}` (`:733-739`), and downloads `GET /extensions/{id}/download` and `/{id}/{version}/download` (`:977-1030`). `fetch_extensions_from_api` (`:812-846`) filters `SUPPRESSED_EXTENSIONS` (extensions now built into Zed; `:108`).
- Compatibility is enforced by query params `min/max_schema_version`, `min/max_wasm_api_version` (`schema_version_range`, `wasm_api_version_range`, `wasm_host/wit.rs:59-69`) and a client-side `is_version_compatible` (`extension_host.rs:134`). Channel matters: `Dev`/`Nightly` allow `latest::MAX_VERSION` (since_v0_8_0), `Stable`/`Preview` cap at `since_v0_6_0::MAX_VERSION` (`wit.rs:63-66`).
- The extensions page fetches when opened (`extensions_ui.rs:477,904,954`): this is already "on request".
- `ExtensionIndexEntry { manifest, dev }` (`:283`) is the persisted install record.

### 6.2 WS4 `feat/extension-on-request` (U)
- **Implemented** (`feat/extension-on-request`, commit `047a527e11`, 8 files incl. the `Option<bool>` fix for `suggest_extensions`): top-level setting `check_extensions_on_startup` (settings are flat; it lives in `ExtensionSettingsContent`), default `true` in code and `default.json` so behavior is unchanged upstream. When false the startup task skips both `auto_install_extensions` and `check_for_updates` (`extension_host.rs` startup spawn). The fork default `false` is D-08 on the stacked branch `fork/decouple-extensions` (it needs the key to exist, so it cannot live on `fork/decouple`).
- **Implemented:** action `zed: check extension updates` (`CheckExtensionUpdates`) calling the existing `ExtensionStore::check_for_updates`; settings UI item and `all-settings.md` entry. Not yet: a button on the extensions page.
- Offline behavior: failed registry fetch shows an inline error on the page, no retries or toasts at startup.
- **Tests (added, passing):** `test_startup_contacts_registry_when_check_extensions_on_startup_enabled` and `test_startup_does_not_contact_registry_when_check_extensions_on_startup_disabled` record request URIs through `FakeHttpClient::create` after `ExtensionStore::new` + index load.
- **Offline baseline:** upstream auto-installs `html` because HTML language support is an extension. `extensions/html`, `glsl`, `proto`, `workflows` are in this repo. Build the ones we want from source (`extension_cli package`, target `wasm32-wasip2`, already in `rust-toolchain.toml`), ship them in the install, and install them from the bundle on first run with origin `bundled`. This removes the last reason to contact a registry for basic language support. Consequence of D-05 until this lands: HTML files have no highlighting.

### 6.3 WS5 `feat/extension-registries` (L, U-candidate pieces)
**Settings (user scope only):**
```jsonc
"extension": {
  "registries": [
    { "id": "upstream",  "kind": "zed_api",      "url": "https://api.zed.dev", "enabled": true,  "priority": 10 },
    { "id": "mirror",    "kind": "static_index", "url": "https://example.org/ext/index.json", "enabled": true, "priority": 20 },
    { "id": "ours",      "kind": "zed_api",      "url": "https://ext.example.org", "enabled": true, "priority": 30 }
  ]
}
```
Default list is empty (O2 decided 2026-12-13: none). URLs must be `https` (or loopback for development). A registry is executable-code supply chain: never from project settings.

**Core:** a registry abstraction replacing the four `build_zed_api_url` call sites:
```
trait ExtensionRegistry { id; list(query, ranges); updates(ids, ranges); versions(id); download_url(id, version|latest, ranges) }
ZedApiRegistry { base_url }      // exact current request/response shapes; base_url used verbatim for non-zed.dev hosts
StaticIndexRegistry { index_url } // one JSON index (ExtensionMetadata[] + per-version tarball URL + sha256); client-side filtering with is_version_compatible
```
- `ExtensionStore` holds `Vec<Arc<dyn ExtensionRegistry>>` built from settings; fan-out `list` merges by id, higher priority wins, UI shows the source registry on each card.
- Persist the origin: `ExtensionIndexEntry.registry: Option<Arc<str>>` (`#[serde(default)]`, backward compatible with existing `index.json`). Updates are queried **only from the registry the extension was installed from**; no silent cross-registry takeover.
- Download integrity: static index entries carry `sha256`; verified before extraction. `ZedApiRegistry` unchanged (no checksum in the protocol).
- Capability grants unchanged (`granted_extension_capabilities`); show the registry origin where capability grants are displayed [INFERENCE: UI location to find].
- `SUPPRESSED_EXTENSIONS` applies to all registries.

**Using existing upstream extensions "when compatible":**
1. Compatibility is a function of (schema version, wasm API range) only. Keep both identical to upstream (section 6.4) and the same filters apply to every registry, so any registry serving upstream-built artifacts works.
2. Live: enable a `zed_api` registry pointing at the upstream API (explicit, user-opt-in; this is the only configuration that contacts zed-owned hosts).
3. Mirror: `extension_cli` (`crates/extension_cli`, `package` command) already builds/packages one extension to a tarball; extend with `registry build` that reads upstream's `zed-industries/extensions` (`extensions.toml`, submodules) plus our own list, emits `index.json` + tarballs, filtered by our API range, hosted on any static host (GitHub Pages/Releases). Scheduled with the weekly sync. [INFERENCE: layout of `zed-industries/extensions` not fetched in this pass; verify before implementing.]
4. Our own extensions (science languages/tools) live in the same static or API registry, sharing the same trust and compatibility rules.

**Implemented** (`feat/extension-registries`, L): setting `extension_registries` (top-level, flat settings; `id`, `kind`, `url`, `enabled`, `priority`; lower priority number wins, ties by list order); `crates/extension_host/src/registry.rs` (`ExtensionRegistry`, `ZedApiRegistry`, `StaticIndexRegistry`); with no configured registries the `server_url`-derived Zed API is used unchanged (id `zed`, origin recorded as `None`). The origin is persisted in a `.registry` file inside the installed extension directory (the index is rebuilt from disk) and surfaced as `ExtensionIndexEntry.registry` and `ExtensionMetadata.registry`. Registries are only asked about extensions installed from them; an install with no named registry tries registries in priority order. The startup update check no longer sends a request for registries that have none of the installed extensions (so nothing at all when no extensions are installed). The static index format is `StaticExtensionIndex` in `cloud_api_types`; `zed-extension-registry build` (extension_cli) produces it from packaged extensions; `script/fork-registry-build` drives it from a checkout of `zed-industries/extensions` (verified layout: `extensions.toml` tables `[id]` with `submodule`, optional `path`, `version`; sources are git submodules). `script/fork-check-ext-compat [REF]` compares the compatibility surface with `upstream/main`.

**Tests:** merge/priority; origin persistence round trip with an old-format `index.json`; update only from origin; incompatible entries filtered; sha256 mismatch rejected; registry from project settings ignored.

### 6.4 Compatibility invariants (apply to every branch)
- Do not bump `SchemaVersion::CURRENT` and do not edit `crates/extension_api/wit/since_v*`. If a fork-only host API is ever needed (science features exposed to extensions), add it as a new WIT version only after confirming upstream has not claimed the number, and gate it per-extension (`wasm_api_version` in the manifest) so older extensions are unaffected.
- A check script `script/fork-check-ext-compat` (to be written in WS5) asserts the range endpoints equal upstream's after every sync (greps `schema_version_range`/`wasm_api_version_range` and the `since_v*` directory listing against `upstream/main`).
- Channel choice is part of compatibility: `target/macports` on `stable` tracks upstream's stable API cap (`since_v0_6_0`); `target/dev` tracks `latest` (`since_v0_8_0`). Pick the channel string deliberately in WS7 (it also controls `poll_for_updates` and docs URLs).

## 7. WS6 `feat/remote-server-bundled`

### 7.1 Today (verified)
- Source is in tree: `crates/remote_server`, built as `remote-server` (`script/bundle-mac:117,394`, `script/bundle-linux:137,254`).
- `SshRemoteConnection::ensure_server_binary` (`remote/src/transport/ssh.rs:1018-1146`; same shape in `wsl.rs`, `docker.rs`): file name `zed-remote-server-{channel}-{version}` (version `build` for `dev`); reuse if `... version` runs on the host (`server_binary_responded`); else (debug or `build-remote-server-binary` feature) build/copy via `build_remote_server_from_source` (`transport.rs:262`, `ZED_COPY_REMOTE_SERVER`, `ZED_BUILD_REMOTE_SERVER`); else download from `cloud.zed.dev` (`AutoUpdater::get_remote_server_release_url` / `download_remote_server_release`, `auto_update.rs:655-730`) either on the remote host or locally then upload.
- Upload/extract already handle an **uncompressed** local binary (`extract_server_binary_posix` takes the non-`.gz` branch, `ssh.rs:1331-1336`).

### 7.2 Change
1. New module `remote/src/bundled_server.rs`: `bundled_remote_server(platform: &RemotePlatform) -> Option<PathBuf>`; search order: `$ZED_REMOTE_SERVER_DIR` (override), `<exe>/../Resources/remote-server/<os>-<arch>/remote-server` (macOS bundle), `<exe_dir>/../libexec/<product>/remote-server/<os>-<arch>/remote-server` (Linux/prefix installs), build-time `option_env!("REMOTE_SERVER_DIR")` (what the MacPorts port sets).
2. Hook in `ensure_server_binary` of ssh/wsl/docker **before** the download branch, reusing `upload_local_server_binary` + `extract_server_binary`.
3. Remove the network path from fork builds: setting `remote.allow_server_download` (default `false`, user scope) guards `get_download_url` and `download_server_binary_locally`; failure message names the missing platform and the expected path. Result: no contact with `cloud.zed.dev` for remote dev.
4. **Skew protection:** name the remote file `zed-remote-server-{channel}-{version}-{git_sha_short}` (fork builds) and, after reuse-detection, compare the `version` output (add commit sha) to the client's `AppCommitSha`; mismatch re-uploads. Upstream's current check is file-name only.
5. Packaging: the port builds `-p remote_server` for the host arch (separate invocation as upstream does, "prevent feature unification", `bundle-mac:115`) and installs it into the bundle. O3 (decided 2026-12-13: macOS arm64 + Linux x86_64 + Linux aarch64, musl; no macOS x86_64) decides whether to add x86_64-apple-darwin and Linux (musl, `rust-toolchain.toml` already lists `x86_64-unknown-linux-musl`; upstream cross-builds with zig/xwin, `transport.rs` `RemoteServerBuildMode`). Linux targets from a macOS build host need either `cargo-zigbuild` in the port or CI-produced artifacts [INFERENCE: not tested].
6. The remote server keeps its own `reqwest` client for language servers on the remote host (not Zed-owned); document this in the network inventory.

Implemented as: setting key `allow_remote_server_download` (top-level, since `RemoteSettingsContent` is flattened; not `remote.*`), enforced in both `remote_connection` delegates; skew protection is the short commit sha in the remote file name (a differing build never matches the reuse check) rather than comparing `version` output. On `dev` builds the existing "ZED_BUILD_REMOTE_SERVER is not set" bail precedes the download branch, so the disabled-download error is reachable on non-dev channels only.

Verification: unit test for search order and for "download disabled" error; integration: connect to a localhost SSH target and a Linux container with the network blocked at the client except the SSH port.

## 8. WS8 `fork/ai-local-first`

Facts: `agent.default_model` = `zed.dev`/`claude-sonnet-4` (default.json:1225-1229) and is unwrapped (`agent_settings.rs:794`); `edit_predictions.provider: "zed"` (:1987); the web-search tool exists only for the cloud provider (`agent/src/tools/web_search_tool.rs:60-67`); plan gating and upsell in `ai_onboarding`, `agent_ui/src/agent_panel.rs:6434`; `disable_ai` exists and is honored in ~20 files. In-tree BYO/local providers include anthropic, openai-compatible, ollama, lmstudio, llama.cpp, bedrock, google, deepseek, codestral, copilot ([INFERENCE: confirm the full list under `crates/language_models/src/provider/`]).

Work:
1. Default model fallback when the cloud provider is unavailable (registry already falls back; confirm UI shows a configure prompt rather than a sign-in upsell). Pick default provider/model deliberately; tests that pin `zed.dev` (`agent_ui.rs` tests at ~`1000-1120`) need review.
2. Do not register the `zed.dev` provider unless a server is configured (`language_models` registration) or hide it in the provider list.
3. Remove plan/trial/upsell surfaces (`ai_onboarding`, plan chip) when signed out.
4. Replace cloud web search with a pluggable provider (SearXNG/Brave) behind the same tool; optional feature, classify `L`.
5. Edit predictions: default `provider: "none"`; document Ollama/OpenAI-compatible/Codestral paths; Copilot is a third-party service the user may enable.
6. Network inventory doc: every host the build can contact and why (language servers, ACP registry CDN, GitHub, user-configured providers).

**Implemented (2026-12-13)**, one L branch `fork/ai-local-first` (two commits):
1. Mechanisms, upstream defaults unchanged: `language_models."zed.dev".enabled` (registers/unregisters the cloud provider at runtime; agent-panel onboarding without it shows provider setup, no plans/sign-in); `agent.web_search.searxng_url` (SearXNG provider in `web_search_providers`, preferred over the cloud one, works with any model; `search_web` is only offered when a backend exists, `WebSearchTool::supports_provider` is now provider-independent); `agent.registry_fetch_on_startup`.
2. Fork defaults D-11 `zed.dev.enabled: false`, D-12 `edit_predictions.provider: "none"`, D-13 `agent.registry_fetch_on_startup: false`. `agent.default_model` stays `zed.dev/claude-sonnet-4` on purpose: with the cloud provider absent that selection resolves to nothing and the registry falls back to the first authenticated provider (test `test_configured_default_from_an_unregistered_provider_falls_back`), and the key cannot be removed (unwrapped).
Tests that depended on the old defaults now set them (edit_prediction changes the *defaults*, because `zed_edit_predictions_off_for_plan` distinguishes explicit user choice).
Network inventory: `fork/NETWORK.md` (run 3 and the host table). Not done: Copilot stays user-enabled; an `ollama` default model is not preselected (model names are user-specific); end-to-end agent run with a local model not performed here.

## 9. WS7 identity, targets, packaging

- **Identity patch (target branches only):** product name, bundle id (`crates/zed/Cargo.toml:286-315` `identifier = "dev.zed.Zed*"`), URL scheme `zed://`, CLI binary name, About/menu strings, `release_channel` display names, Info.plist, icons, notification ids (`dev.zed.Oops`, `zed/src/main.rs:1181`), docs URL (`release_channel/src/lib.rs:10`), status/merch URLs and "Jobs" menu (`zed/src/zed.rs:114-115`, `app_menus.rs:322,335`). Must co-install with real Zed. O1 decided 2026-12-13: product `zaphod`, CLI `zaphod`, scheme `zaphod://`, bundle id `org.sibeling.app.zaphod`, port `zaphod`. Open for WS7: the Linux remote servers must be cross-built (zig is installed at /opt/local/bin/zig, `cargo-zigbuild` is not; the musl targets need `rustup target add`, and there is no rustup here, so either install the std for those targets another way or build them in CI).
- **Channel:** decide stable vs dev (see 6.4).
- **MacPorts port** in `macports-ports-local` (template: `aqua/gram/Portfile`): `PortGroup cargo`+`cargo_vendor` with `cargo.git_sources` for the 29 git deps (rev-pinned, same as upstream `Cargo.toml`), tarball on the fork's release page built by a repin script; `build.env-append ZED_UPDATE_EXPLANATION=...`; `build.args` for `-p zed -p cli -p remote_server`; bundle assembled in `destroot` (no signing/notarization/DMG, no cargo-bundle); depends on MacPorts `git`. Policy: tracks `v<rel>-local<NN>` tags only (owner decision 2026-09-29), port disables update checks (build env), name must not be `zed`.
- **Build prerequisites to verify in a spike:** gpui on macOS compiles Metal shaders at build time and needs the Xcode Metal toolchain [INFERENCE: gram's Portfile notes its wgpu build has no such need; confirm in `gpui_macos` build script of the pinned gpui rev]; `bundle-mac` env (`ZED_BUNDLE`, `ZED_RELEASE_CHANNEL`, `RELEASE_CHANNEL` file at compile time, `ZED_COMMIT_SHA`) must be reproduced; `git_sha` embedding when building from a tarball without `.git` (`crates/zed/build.rs:48`).
- Branch/tag naming for the port: `v<upstream-rel>-local<NN>` on `target/macports`.

**Implemented (2026-12-13):**
- `fork/identity` (L, registered `dev,macports`): `APP_NAME = "Zaphod"` (config `~/.config/zaphod`, data `~/Library/Application Support/Zaphod`), release-channel names, bundle ids (`org.sibeling.app.zaphod[-dev|-nightly|-preview]`), URL scheme `zaphod://` (normalised to the internal `zed://` in `open_listener::canonical_url`), CLI and main binary renamed `zaphod` (`[[bin]]`, `default-run`; `paths::APP_NAME_LOWERCASE` must equal the binary name, a compile-time check), About/menu strings, feedback/status/merch URLs pointing at `eejd/rs-zed`, Jobs/Email/Twitter menu items removed. Internal `zed://` handling is untouched, so deep links from extensions keep working.
- `target/macports` is built by **replaying** each branch's commits onto the stable tag (`script/fork-sync rebuild macports <tag>`, `cherry-pick -x`); merging would have pulled the 146 commits `main` is ahead of `v1.32.0`. rerere replays the three recurring conflicts (`default.json`, `language_model/registry.rs`, `all-settings.md`). `script/fork-check-ext-compat target/macports v1.32.0`: all ok. Tag `v1.32.0-local01` (annotated, immutable from here on).
- **Channel (O5, my choice, open for the owner):** `stable` for `target/macports` (wasm cap `since_v0_6_0`, matches the stable API of the tag); `target/dev` stays on `dev`. Confirmed by the owner 2026-12-13. Ports PR #2057 merged 2026-12-13.
- Ports (`eejd/macports-ports-local` #2057, draft): `aqua/zaphod` (app bundle, ad hoc signed, `zaphod` in `${prefix}/bin`, completions, updater off) and `aqua/zaphod-remote-server` (macOS arm64 native; Linux x86_64 and aarch64 as static musl, cross-compiled with zig as C compiler/linker). The app is built with `REMOTE_SERVER_DIR=${prefix}/libexec/zaphod/remote-server-<version>`, so it uploads the bundled servers (`allow_remote_server_download` is off) and never contacts Zed. One vendor tarball and one repin script (`_dev/scripts/repin/update-zaphod-distfile.sh`) serve both ports.
- **Linux cross-build findings:** the MacPorts `rust` port's rustc prints `(built from a source tarball)`, which makes it reject the official `rust-std` for the musl targets (`E0514 ... compiled by an incompatible version of rustc`). The server port therefore unpacks the official rustc and std 1.100.1 (checksummed distfiles) in the work directory for the Linux builds. zig needs wrappers that drop cc-rs's `--target=<rust triple>` and rustc's `-Wl,--fix-cortex-a53-843419`, and `-C link-self-contained=no` (zig brings its own crt and libc).
- Verified: installed bundle `codesign --verify --deep --strict` ok; a 45 s run of the installed app opens no non-loopback socket; the macOS server is uploaded from the install and started over `ssh localhost`. **Not verified:** execution of the Linux servers (no Linux host or VM here; colima has no instance), a clean macOS host without MacPorts. `target/dev` was rebuilt with `fork/identity` (`18afffb7fc`); `cargo test -p zed --bin zaphod open_listener`: 40 passed, including the `zaphod://` cases. Pending for the next tag (`v1.32.0-local02`): `fork/identity` commits made after `local01` (CLI `--version` says Zaphod) are not in `local01`.

## 10. Phases and exit gates

| Phase | Scope | Exit gate |
|---|---|---|
| P0 | WS0: branches, docs, issues, sync script dry-run | `fork/sync check` runs clean; epic and child issues filed |
| P1 | WS1 defaults; baseline network capture of upstream build vs `fork/decouple` | capture shows no zed-owned host contacted; settings tests pass |
| P2 | WS3 no-collab; WS4 on-request; WS6 bundled server (parallel) | per-branch verification lines in issues |
| P3 | WS5 registries; WS2 telemetry sink; WS8 AI | registry tests; sink test; AI smoke with a local model |
| P4 | WS7 target branches + port spike (build from tag, bundle, run) | `target/macports` builds and launches; acceptance criteria 1, 5 |
| P5 | Sync dry-runs x2 with real upstream movement; science epic scoped | acceptance criteria 3, 8 |

## 11. Verification matrix (what proves what)

| Claim | Check |
|---|---|
| No traffic to zed-owned hosts | run build with `mitmproxy`/`pf` log or `lsof -i`/`nettop` over a scripted 30-min session; grep for `zed.dev`, `zed-industries` |
| Defaults decoupled | settings test loading `default.json`; targeted `cargo test -p extensions_ui -p client -p settings` |
| Collab compiled out | `cargo tree -p zed -i livekit` empty; `cargo check -p zed` |
| Registry behaviors | unit tests listed in 6.3 with a mock `HttpClient` |
| Remote server | search-order unit tests; SSH integration against localhost/container |
| Compatibility invariants | `script/fork-check-ext-compat` after sync |
| Rebase health | `script/fork-sync check` reports ahead/behind and conflicts per branch |
