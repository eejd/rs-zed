# rs-zed soft-fork audit: upstream commercial coupling and branch model

> Evidence document. Decisions and plan: [EPIC.md](EPIC.md), [PLAN.md](PLAN.md). Resolved 2026-12-10: keep AI (BYO/local), drop collab, bundle remote_server, telemetry off with code retained, extension registry on request with multiple registries. Still open: product name/identity, default registries, remote host matrix.

Baseline: `rs-zed` main == `upstream/main` == `f556ceff86` (workspace version 1.34.0, channel `dev`).
Latest stable tag `v1.32.0` (2026-12-09); main is 129 commits ahead of it.
Method: code read by me; five read-only scouts did first-pass sweeps and every claim below was
re-checked against source (scout errors corrected are listed at the end). `path:line` refs are
against `f556ceff86`. `[INFERENCE]` = not verified in code.

## 1. The seam that matters most: `server_url`

Everything Zed-hosted is derived from one base URL. `http_client` is **not in this repo**: it is a
git dep (`zed-industries/gpui` rev `72729192…`, `Cargo.toml:357-366`). Its mapping (read from that rev,
`crates/http_client/src/http_client.rs:279-330`):

| base_url | `build_zed_api_url` (extensions, telemetry) | `build_zed_cloud_url` (auth, update, feedback, LLM token, ws) | `build_zed_llm_url` |
|---|---|---|---|
| `https://zed.dev` (default) | `https://api.zed.dev` | `https://cloud.zed.dev` | `https://cloud.zed.dev` |
| anything else | used verbatim | used verbatim | used verbatim |

Default: `assets/settings/default.json:2944` `"server_url": "https://zed.dev"`; env override `ZED_SERVER_URL`
(`crates/client/src/client.rs:62,115`). So **no gpui fork is needed**: pointing `server_url` at a dead/own
host redirects telemetry, update checks, extension registry, cloud API, feedback, LLM/web-search, and
the remote-server download in one line. Remaining hardcoded `cloud.zed.dev` in `cloud_api_client.rs`
is a fallback string (:105) and test fixtures (:338,:357); not a leak.

Caveat: an unreachable `server_url` still *attempts* connections (noise, retries). Pair with S2-S5 so
nothing is attempted.

## 2. Inventory (what, where, default for a from-source build, off-switch)

| # | Area | Evidence | On by default, no login? | Existing off-switch | Minimal seam |
|---|---|---|---|---|---|
| T1 | Usage telemetry `POST {api}/telemetry/events` | `client/src/telemetry.rs:659`; flushed at startup `zed/src/main.rs:834`, then every 5 min (`:588-593`); payload = system_id, installation_id, session_id, metrics_id, is_staff, version, OS/arch, channel, events (`:667-715`) | **Yes** (anonymous, no login needed) | setting `telemetry.metrics` (default `true`, `default.json:1751`); gate at `telemetry.rs:578` | flip default to `false`; or never `telemetry::init` the queue (`telemetry/src/telemetry.rs` `send_event` no-ops if queue unset) |
| T2 | `telemetry::event!` call sites | 190 sites across ~40 crates | n/a (macro only enqueues) | none at compile time | leave alone; neutralise at the sink (T1). Do **not** touch 190 sites |
| T3 | Crash/minidump upload | `client/src/telemetry.rs:93-103`, `zed/src/reliability.rs` | **No**: handler only installed if `ZED_MINIDUMP_ENDPOINT` set and channel != Dev (or `ZED_GENERATE_MINIDUMPS`) | `telemetry.diagnostics` (`default.json:1749`, default `true`) | do not set `ZED_MINIDUMP_ENDPOINT` at build; flip `diagnostics` default |
| T4 | Hang / input-latency reporting | `hang_telemetry`, `input_latency_ui` | rides T1 as events [INFERENCE: not traced end to end] | `telemetry.metrics` | T1 |
| T5 | Feedback uploads (agent thread, edit-prediction rating) | `cloud_api_client.rs:275,290,305` (`/client/feedback/*`) | user-triggered, needs login | n/a | `server_url` |
| A1 | Auto-update poll | `auto_update/src/auto_update.rs:266-300`; `release_channel/src/lib.rs:201` (`poll_for_updates` false only for `Dev`) | **Yes on stable/preview/nightly** (not on `dev`); `auto_update: true` (`default.json:1762`) | setting `auto_update`; **build/runtime env `ZED_UPDATE_EXPLANATION` disables polling and shows the text in "Check for updates"** (`auto_update.rs:284,310`); same seam Flatpak/snap/`install-linux` use | MacPorts build sets `ZED_UPDATE_EXPLANATION` via `build.env-append`: **zero source diff** (gram's port already does the `GRAM_` analogue) |
| A2 | Update download carries ids | `auto_update.rs:684-712` | only if `metrics_enabled()` | T1 | T1 |
| A3 | Remote-server binary download for SSH remote dev | `auto_update.rs:655-730` (`/releases/{channel}/{version}/asset`, asset `zed-remote-server`) | on first remote connect | `ZED_COPY_REMOTE_SERVER` / `ZED_BUILD_REMOTE_SERVER` dev paths | **Fork risk**: upstream's binary is protocol-incompatible with a diverged fork; a fork must build and host its own `remote_server` (or only support same-build local copy) |
| E1 | Extension registry `GET {api}/extensions[/updates,/{id}]` | `extension_host/src/extension_host.rs:660-738,812-830`; `auto_install_extensions` (`html`, `default.json:2417`) and `check_for_updates` run after every startup index load (`:465-467`) | **Yes**: startup fetch | setting `auto_install_extensions`; no dedicated env/setting for the registry host | `server_url`; **wasm extensions and their built-in language support depend on this registry** (see §5) |
| C1 | Cloud API / sign-in / plans / orgs / LLM token | `client/src/client.rs:868-1077`, `user.rs`, `cloud_api_client`, `Plan` enum `cloud_api_types/src/plan.rs` | **No**: nothing connects without credentials [verified: init only constructs clients, `client.rs:580-584`; ws opened in sign-in path only] | none needed; `ZED_IMPERSONATE`, `ZED_ADMIN_API_TOKEN` are dev-only | `server_url`; hide sign-in UI (title_bar) if wanted |
| C2 | Feature flags | `feature_flags`, `client/src/user.rs` (`update_flags` after auth) | local defaults only before login; staff-gated flags | `ZED_DISABLE_STAFF` | none needed |
| C3 | Collab / call / channel / livekit (voice, video, screen share, shared projects) | initialised unconditionally `zed/src/main.rs:738,761,763`; deps: `collab_ui`<-zed; `call`<-git_ui,title_bar,zed; `channel`<-file_finder,title_bar,zed; `livekit_client`<-call,collab,collab_ui,title_bar. **No cargo feature** | UI present; inert without login | none | see §4 (cargo feature = largest single refactor) |
| C4 | `collab` server crate | `crates/collab` (GPL, Postgres/Docker/k8s) | not linked into editor | n/a | drop from default workspace members build only if needed; no runtime effect |
| L1 | Zed cloud LLM provider (`zed.dev`) | `language_models_cloud`, `agent/src/tools/web_search_tool.rs:60-67`, `agent_ui.rs:1006,1049` | agent `default_model` is `zed.dev`/`claude-sonnet-4` (`default.json:1225-1229`) but unusable without login | `disable_ai` (`default.json:~1763`, many gating sites); user can pick any other provider | override `default_model`; BYO-key/local providers (anthropic, openai-compatible, ollama/lmstudio/llama.cpp, bedrock, google, deepseek, etc.) are in-tree and need no Zed account |
| L2 | Edit prediction (Zeta) | `edit_prediction/src/zeta.rs`, `default.json:1987` `provider: "zed"` | requires login/LLM token to function [INFERENCE: not traced to the token fetch] | `edit_predictions.provider`, `show_edit_predictions`, `disable_ai` | set `provider` to `"none"`/other; send buffer+context to Zed only once signed in |
| L3 | Web-search tool | `web_search_providers` (single registrant, `zed/src/main.rs`) | cloud-only | follows provider | drop or leave inert |
| L4 | ACP agent registry | `project/src/agent_registry_store.rs:20` `https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json` (+ icons from raw.githubusercontent) | fetched by agent panel (not Zed-owned; ACP org) | `disable_ai` | consider as optional |
| L5 | Hardcoded Zed-owned download/repo refs | `dap_adapters/src/go.rs:39` (`zed-industries/delve-shim-dap`), `agent_ui/conversation_view.rs:11318` (`zed-industries/codex-acp` release URL), `feedback.rs:19`, `auto_update.rs:358-360` (release-notes links) | on use | none | patch constants if desired; low priority |
| B1 | Branding/identity | bundle ids `dev.zed.Zed{,-Dev,-Nightly,-Preview}` (`crates/zed/Cargo.toml:286-315`); URL scheme `zed://`; docs `https://zed.dev/docs` (`release_channel/src/lib.rs:10`); status/merch URLs (`zed/src/zed.rs:114-115`); "Zed" strings; app menu "Jobs" (`app_menus.rs:335`) | n/a | none | identity patch (§3, `target/*` only) |
| D1 | Build deps | 29+ `zed-industries/*` git deps incl. gpui/http_client/reqwest/lsp-types/tree-sitter forks (`Cargo.toml:357-366,515-899`) | n/a | none | vendor tarball per `cargo_vendor` (as `aqua/gram` does); keep pins |
| D2 | CI | 47 workflows, 43 reference `zed-industries` (repo-guarded -> skip on forks); **unguarded**: `autofix_pr`, `cherry_pick`, `run_bundling`, `wezel` | n/a | repo guard | disable Actions on the fork or add guards on `fork/meta` |
| D3 | License | crate `license` fields: GPL-3.0-or-later 211, Apache-2.0 20, 8 without a field; `collab` is GPL-3.0-or-later | n/a | n/a | soft-fork stays GPL-3; unset-license crates need no action |
| D4 | Port naming collision | MacPorts `zed` is the unrelated `textproc` super-structured-data tool | n/a | n/a | port needs a different name |

### Not coupled (do not spend effort)
`feedback` crate (links to GitHub/email only), `system_specs` (bug-report data, not auto-sent),
`zlog`/`ztracing`, language-server downloads (rust-analyzer, clangd, golang, ruff/ty/pyrefly,
eslint, nodejs.org: upstream vendors, not Zed-owned), git hosting providers (zed-industries only in
test fixtures), `credentials_provider` (OS keychain).

## 3. Proposed patch stack for `fork/decouple` (ordered by value / lowest rebase cost)

Each patch = one commit; most touch one hunk of one file.

| Patch | Change | Files | Rebase risk |
|---|---|---|---|
| D-01 | `telemetry.metrics`/`diagnostics` defaults -> `false` | `assets/settings/default.json` (hunk at ~1747) | low (comment block rarely edited) |
| D-02 | `server_url` default -> inert host (decision needed: loopback or own) | `assets/settings/default.json:2944` | low |
| D-03 | `auto_update` default -> `false` (belt-and-braces; MacPorts uses `ZED_UPDATE_EXPLANATION`) | `default.json:1762` | low |
| D-04 | `agent.default_model` and `edit_predictions.provider` -> `none`/unset | `default.json:1225,1987` | low-medium (agent settings churn) |
| D-05 | `auto_install_extensions` -> `{}` or registry-free list (see §5) | `default.json:2417` | low |
| D-06 | Optional: hard sink-cut: skip `Telemetry::start`/`flush_events_inner` | `client/src/telemetry.rs` | medium |
| D-07 | Optional: hide sign-in/plan chip | `title_bar` | medium-high (UI churn) |
| D-08 | Optional: `no-collab` cargo feature (remove `call`, `channel`, `collab_ui`, `livekit_client`/webrtc) | `zed/Cargo.toml`, `main.rs`, `title_bar`, `git_ui`, `file_finder` | **high**; also a build-time win (webrtc-sys/livekit). Do only if wanted; keep as its own branch |

Packaging identity (bundle id, name, scheme) goes only on `target/*` branches, not `fork/decouple`.

## 4. Branch model (parallels what you did for `macports-base`)

```mermaid
flowchart LR
  U[upstream/main] -->|ff only| M[main mirror]
  U2[upstream tag v1.N.0] --> T
  M --> D[fork/decouple]
  M --> F1[feat/* one per proposable unit]
  M --> X[fork/meta: CI guards, sync script, this doc]
  D --> I[target/dev: main + decouple + feats]
  F1 --> I
  D --> T[target/macports: stable tag + decouple + selected feats + identity]
  F1 --> T
  T -->|tag v1.N.0-localNN| P[MacPorts port]
```

- `main`: ff-only mirror of `upstream/main`, never carries fork commits. Add a branch rule/skip: never push fork work here.
- `fork/meta`: only repo-local concerns (workflow guards/disable, `script/fork-sync`, docs). Never merged into targets.
- `fork/decouple`: D-01..D-0n, rebased on `main`. Not upstream-bound.
- `feat/<name>`: each based on `main` (not on decouple) so it can go upstream as a PR; if one depends on another, stack explicitly (`feat/a` -> `feat/a-ui`).
- `target/dev`: rebuilt = `main` + merge(decouple) + merge(feats…). Daily driver; tracks main (1.34.0-dev).
- `target/macports`: rebuilt on the **latest stable tag** (not main) + decouple + feats + identity commit. Port tracks `v<rel>-local<NN>` tags (matches your 2026-09-29 policy: overlay ports track release tags only). Verify the stable line also has branches `upstream/v1.32.x`-style for cherry-picks [INFERENCE: tags verified; per-release branches not individually checked beyond `v1.x` names present].
- Targets are **rebuilt, not rebased**, with `git rerere` enabled (same recipe as macports-base: `checkout -B target/x <base> && merge --no-ff each`). Tag before each rebuild (`archive/<target>-YYYY-MM-DD`).
- Weekly sync cadence: fetch upstream incl. tags -> ff `main` -> rebase `fork/decouple` and each `feat/*` -> rebuild targets -> `cargo check` smoke -> tag.
- Equivalence gate for `fork/decouple`: `git diff main..fork/decouple --stat` should stay a handful of single-hunk files; growth = seam creep.

## 5. Decisions (resolved 2026-12-10; see EPIC.md section 2 for the current list)

1. **Extension registry.** Extensions (wasm) and Zed's *language support* (`extensions/` HTML etc., `auto_install_extensions: html`) are served from `api.zed.dev`. If `server_url` goes dead, the extensions UI loses the registry. Options: (a) keep registry reachable (leaks nothing but IP/UA/queries; no ids sent per `extension_host.rs:812-830`), (b) vendor/bundle needed extensions and run offline, (c) host our own registry later (also fits science extension distribution). Gram chose partial/local-only support (CompareGram, unverified in depth).
2. **Keep AI?** Plan assumed: keep agent panel + BYO-key/local providers, remove Zed-cloud dependence. Confirm, since `disable_ai` and cloud-provider surgery differ from gram's removal.
3. **Collab removal (D-08)?** Largest refactor, helps build time and removes WebRTC; otherwise it stays inert.
4. **Product identity** for the port: name (not `zed`), bundle id, URL scheme, binary names, so it co-installs with real Zed.
5. **Remote dev** (A3, see §8): source is in-tree; the open question is distribution/versioning of the binary, not availability of source.
6. **Upstream-bound vs local-only** classification per planned feature (decides `feat/*` base).

## 6. gram reference (verification status)

Verified directly: gram is a hard fork (README), no AI/telemetry/collab/auto-update; crate set diverges
heavily (102+ crates deleted, 13+ added: `git_graph`, `app_actions`, `command`, `docs`, `recent_files`
…; `diff ls crates`); gram contains its own `crates/gpui` (we do not: Zed split gpui out); gram ships
a MacPorts port already (`macports-ports-local/aqua/gram`, port uses `GRAM_UPDATE_EXPLANATION` and a
`cargo_vendor` tarball for 29 git deps). Scout-only, unverified: fork point ~v0.217; "18k commits
behind"; per-subsystem treatment table. Use gram for (a) removal-surface mapping, (b) portable
fixes: `3c8340fddb` macOS 27 window blur, `4709cd01dc` monomorphization bloat, `git_graph`; do not
adopt its philosophy-specific removals. Revisit once a sync story is needed: gram syncs by
cherry-pick/backport, i.e. a hard fork pays continuously.

## 7. Corrections to scout output (so nothing wrong propagates)

- Scout said telemetry only reports after authentication: **false**. `report_event` only checks `metrics`; events flush anonymously (`telemetry.rs:573-594`, startup flush `main.rs:834`).
- Scout said "no client-side extension registry": **false** (`extension_host.rs:660-830`).
- Scout said a gpui fork is needed to redirect URLs: **unnecessary** (see §1).
- Scout claimed `agent.enable_feedback` setting and "Zed is startup-silent with no login": first not verified; second true only for cloud/collab, not telemetry/extensions.
- Scout claimed `collab` is AGPL: it is GPL-3.0-or-later (`crates/collab/Cargo.toml:7`).

## 8. Server-interacting features, second pass (collab, remote_server, sign-in)

### 8.1 Collab: client is in-tree and open; the services behind it are not

Three distinct Zed-run services, only one of which has source here:

| Service | Role | Source in repo? | Evidence |
|---|---|---|---|
| `zed.dev` web (Vercel) | browser sign-in (`/native_app_signin`, `/native_app_signin_succeeded`), `/rpc` redirect to the collab host, docs, account/upgrade pages | **No**: `crates/collab/README.md` says it is "a separate repo running on Vercel" | `client/src/client.rs:1289-1306,1476,1511` |
| `cloud.zed.dev` ("Cloud") | `/client/users/me` (user, plan, orgs, flags), LLM tokens, feedback, websocket `/client/users/connect` (messages only `UserUpdated`/`NotificationsUpdated`/`SettingsUpdated`), release assets, `/internal/*` | **No**: only the client crates `cloud_api_client`, `cloud_api_types`, `cloud_llm_client` (wire types) | `cloud_api_client.rs:116-305`; `cloud_api_types/src/websocket_protocol.rs:10-17` |
| `collab.zed.dev` | realtime RPC (rooms, channels, project sharing, notifications, livekit tokens) | **Yes: `crates/collab`** (GPL-3.0-or-later, axum + sea-orm/Postgres, S3 blob store, Kinesis, LiveKit) | `crates/collab/Cargo.toml:7`, `lib.rs:121-141` |

Self-hosting collab is therefore **partial**. `crates/collab` hard-depends on Cloud:
- every request is authenticated by calling `{cloud}/client/users/me` (`collab/src/auth.rs:57`);
- user lookup/search call `{cloud}/internal/users/look_up_by_legacy_id`, `/look_up_by_github_login`, `/fuzzy_search`, `/internal/channel_members/fuzzy_search` (`services/user_service.rs:103-161`), authorised by `zed_cloud_internal_api_key` (`lib.rs:138,250-251`);
- the Cloud URL is **not configurable**: `zed_cloud_url()` returns `http://localhost:8787` when `zed_environment == "development"`, else `https://cloud.zed.dev` (`lib.rs:144-148`). Pointing it elsewhere needs a one-hunk patch.

So running our own collab needs a Cloud-compatible stand-in (users/me, internal lookups, llm tokens, `/rpc` redirect, sign-in page) that we would have to write from the wire types. Not worth it unless collaboration is a goal.

Client-side behaviour (verified):
- No collab traffic at startup unless OS-keychain credentials exist: `authenticate()` calls `sign_in_with_optional_connect` only if `has_credentials` (or `ZED_IMPERSONATE` on a tty) (`zed/src/main.rs:1840-1850`). Otherwise only the user clicking Sign In (`title_bar.rs:1227`, `SignIn` action `client.rs:168`) starts it.
- After sign-in the client GETs `{server_url}/rpc` expecting a 3xx with `Location:` = collab websocket URL (`client.rs:1289-1311`) unless `ZED_RPC_URL` is set (`:1285`). With `ZED_RPC_URL` + `ZED_IMPERSONATE` + `ZED_ADMIN_API_TOKEN` the client can talk to a custom collab without zed.dev, but the collab server still needs Cloud for auth (above).
- Collab/call/channel/livekit are compiled in and initialised unconditionally (`main.rs:738,761,763`); inert without sign-in. Data exposure is therefore a function of *whether the user signs in*, not of the build. If the fork never signs in anywhere, none of it is reachable.

### 8.2 `remote_server`: source IS in the repo; what's Zed-bound is how the binary is delivered

Source: `crates/remote_server` (~12.3k lines, GPL), `crates/remote`, `crates/remote_connection`. Built as binary `remote-server` (`script/bundle-mac:117,394` packages it as `zed-remote-server-macos-<arch>.gz`; `script/bundle-linux:137,254`). The remote server does not phone home: its telemetry is forwarded back to the local client (`remote_server/src/server.rs:432-442`), crash upload needs the same `ZED_MINIDUMP_ENDPOINT` gate (`:698,974`), and it uses its own `reqwest_client` with proxy/UA only (`:804-821`). It still links `client`, `telemetry`, `crashes`, `extension_host` (`remote_server/Cargo.toml:31-71`) so it fetches nothing from Zed itself, but language servers/extensions on the remote host come from their usual upstream sources.

How the client obtains it (`remote/src/transport/ssh.rs:1018-1146`, same shape in `wsl.rs`, `docker.rs`):
1. Binary is named `zed-remote-server-<channel>-<version>` (version = `build` for channel `dev`). If that file already runs `version` on the remote host, it is reused. **Compatibility is enforced only by this file name**, not by a protocol-version handshake I could find.
2. Under `#[cfg(any(debug_assertions, feature = "build-remote-server-binary"))]` (`remote/Cargo.toml:18`) it can build the server from source with `cargo` and upload it: `ZED_COPY_REMOTE_SERVER=<path>` uploads a prebuilt binary; `ZED_BUILD_REMOTE_SERVER` = `nocompress` (default), `never`/`false`/`no`/`off`/`0` (`remote/src/transport.rs:262-300`). This compiles out of release builds by default.
3. Otherwise on non-`dev` channels it asks Cloud for `/releases/<channel>/<version>/asset?asset=zed-remote-server&os&arch` (`auto_update.rs:655-730`), then either has the **remote host** curl the URL (`download_binary_on_server`, unless `upload_binary_over_ssh`) or downloads locally and uploads. `dev` channel with no binary present errors with "ZED_BUILD_REMOTE_SERVER is not set…" (`ssh.rs:1083-1087`).

Consequences for the fork:
- A release/MacPorts build on channel `stable` and version `1.34.0` would fetch **upstream's** `1.34.0` remote server from `cloud.zed.dev`, which does not contain our changes and may mismatch our protocol the moment a fork patch touches `proto`/remote handlers. The remote host also contacts `cloud.zed.dev` directly (a data-flow users may not expect).
- Because the remote server shares workspace crates (`project`, `language`, `extension_host`, …), any fork feature that touches those (e.g. science data viewers needing project-side support) must ship in the remote server too.
- Recommended seam (small, upstream-friendly, ~1 hunk in `AutoUpdater::get_remote_server_release_url`/`download_remote_server_release` or in `ensure_server_binary`): make the remote-server asset URL a setting/env (`REMOTE_SERVER_BASE_URL`, empty = disabled with a clear error), and give fork builds a distinct version string/channel suffix so the file name cannot collide with upstream's. Ship our own `zed-remote-server-*.gz` as a release asset of the fork (the bundle scripts already produce it), or have the MacPorts port install `remote-server` for the host arch and use `ZED_COPY_REMOTE_SERVER` with `build-remote-server-binary` enabled for same-arch/macOS targets. Cross-OS (Linux hosts from a macOS client) needs CI-built Linux artifacts either way [INFERENCE: not tested].

### 8.3 Revised summary of Zed-server touchpoints

| Feature | Needs which service | Triggered by | Sends | Self-hostable from this repo? |
|---|---|---|---|---|
| Usage telemetry | `api.zed.dev` | startup, every 5 min | ids, version, OS, event stream | n/a (just stop sending) |
| Auto-update | `cloud.zed.dev` | poll on non-dev channels | metrics_id/system_id/is_staff only if metrics on | no server source; disable |
| Extension registry | `api.zed.dev` | every startup | query + (no ids at `extension_host.rs:812-830`) | partial: only the `/download` routes are in `crates/collab`; list/search/updates are not |
| Sign-in / plan / flags / orgs | `zed.dev` + `cloud.zed.dev` | user action or stored credential | credentials | no |
| Collab (rooms, channels, share) | `collab.zed.dev` via `/rpc` redirect + Cloud for auth | signed-in user | full project/RPC traffic | server source yes (`crates/collab`), but its auth depends on Cloud |
| LLM (`zed.dev` provider), web search, edit prediction (Zeta) | `cloud.zed.dev` (+ LLM token) | signed-in + selected | prompts, buffer context | no |
| Remote-server binary | `cloud.zed.dev` release assets | first SSH/WSL/Docker connect (non-dev) | os/arch/version | **yes: build from `crates/remote_server`**; just host it |
| Agent thread / prediction feedback | `cloud.zed.dev` | user clicks rating | rating + thread | no |

Verified in `crates/collab/src/api/`: `extensions.rs:20-30` routes only `/extensions/:id/download` and `/extensions/:id/:version/download` (plus a periodic S3 blob-store sync, `:131`); the **listing/search/updates endpoints the client calls (`/extensions`, `/extensions/updates`, `/extensions/{id}`, `extension_host.rs:683,701,738`) are not in this repo**. `events.rs:22-25` routes `/telemetry/events` (checksum-checked, forwarded to Kinesis/Snowflake via `for_snowflake`) and stubs `/telemetry/crashes|panics|hangs` as no-ops. So the telemetry ingest shape is in-tree (useful to stand up a sink and to see exactly what is consumed); the registry is only half there.
