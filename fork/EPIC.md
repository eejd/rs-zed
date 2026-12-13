# EPIC: soft-fork of Zed for science and data-analysis work, decoupled from the commercial service

Status: planning (2026-12-10). Baseline: upstream `zed-industries/zed` `f556ceff86` (workspace 1.34.0-dev; latest stable tag `v1.32.0`).
Detailed design and patch inventory: [PLAN.md](PLAN.md). Evidence behind the decoupling scope: [AUDIT.md](AUDIT.md). Sync runbook: [SYNC.md](SYNC.md). Measured traffic: [NETWORK.md](NETWORK.md).

## 0. Standing rule
All work is fork-only. Nothing is pushed, PR'd, or filed against `zed-industries/zed` unless it is a proposed fix/feature PR, tested locally, with explicit human validation for that PR. See SYNC.md "Upstream contact policy".

## 1. Goal

Maintain a **soft fork** that tracks upstream continuously, carries a small, well-separated set of fork-only changes,
and can later either (a) contribute features back upstream or (b) become a hard fork if upstream's direction diverges.
The fork must:

1. Run with **no dependency on, and no traffic to, zed-industries services** unless the user explicitly configures one.
2. Keep **AI features** (agent panel, ACP agents, edit predictions) working with **bring-your-own-key and local models**.
3. Add features for **scientific and data-analysis work** (tracked as a separate epic once scoped; see §6).
4. Ship as **alternative builds** from branches, one of which is packaged by a local MacPorts port.

## 2. Decisions (owner, 2026-12-10)

| # | Decision | Consequence |
|---|---|---|
| D1 | Keep AI with BYO-key and local models | Zed-cloud provider, Zeta cloud, web-search-via-cloud and plan/upsell UI are decoupled, not the agent stack. |
| D2 | Drop collab (calls, channels, shared projects, voice/video) **for now** | Compile it out behind a cargo feature; keep the code in tree. File an exploration issue for alternative collab backends later. |
| D3 | `remote_server` is **deployed directly, packaged as part of the install** | No download from `cloud.zed.dev`. Client uploads a bundled binary over SSH. |
| D4 | Disable telemetry, **keep the code** for possible local/private OpenTelemetry | Off by default; nothing sent to `api.zed.dev`; sink becomes explicit-endpoint only. |
| D5 | Extension loader (registry access) **only on request**; support **multiple upstream extension repos** | No startup network fetch for extensions. Registry list is configurable; existing compatible extensions keep working. |
| D6 | Soft-fork model, parallel to upstream, possible later upstream submission or hard fork | Branch model and seam rules in PLAN.md; every change classified upstream-bound or local-only. |

Interpretation note for D5: "extension loader" is read as *the installer/updater that talks to an extension registry*
(`ExtensionStore::fetch_extensions`, `install_latest_extension`, `check_for_updates`, `auto_install_extensions`), not
lazy loading of already-installed wasm extensions. If lazy wasm instantiation was meant, that is a separate, later item.

## 3. Open decisions (block named work only)

| # | Question | Blocks |
|---|---|---|
| O1 | **Decided 2026-12-13:** product `zaphod`, CLI `zaphod`, URL scheme `zaphod://`, bundle id `org.sibeling.app.zaphod`, MacPorts port `zaphod` (not found in MacPorts). Product name, CLI and scheme were originally open (the MacPorts name `zed` is taken by an unrelated textproc port). | WS7 identity patch, port. Everything else uses `<product>`. |
| O2 | **Decided 2026-12-13: none.** Which extension registries ship enabled by default (none / upstream live API / our mirror)? | WS5 defaults only. |
| O3 | **Decided 2026-12-13: macOS arm64, Linux x86_64 and Linux aarch64** (musl; no macOS x86_64). Remote hosts in use: Linux containers (docker/podman), academic clusters and workstations, personal macOS nodes. Remote host OS/arch matrix to bundle: macOS arm64+x86_64 only, or also Linux x86_64/aarch64 (cross-built)? | WS6 packaging scope. |
| O4 | **Decided 2026-12-13:** all features stay local for now. Deliberate departures from Zed's model are not shaped for upstream acceptance. Work that is likely upstreamable (bug fixes, generally applicable improvements) gets its own issue labelled `upstream-candidate` (e.g. #15). | per-feature base branch. |
| O5 | **Decided 2026-12-13:** release channel `stable` for `target/macports`. | WS7. |
| O6 | **Open, tracked in #17:** repo name/visibility and CI policy. Actions stays off meanwhile. Free CI on public repos (pro-academic account: no cost, but limits); a rename may be wanted out of politeness if divergence grows. | WS0. |
| T-3 | **Decided 2026-12-13:** the minidump endpoint is not started and cannot be started; code stays in place (#14, WS11). | WS11. |

Also decided 2026-12-13: batch all work into the next tag/repin (#18); MacPorts port uses MacPorts dependencies but a canonical system-dependency build must keep working, Debian packaging later (#16); remote-server start verifies the server is current or newer and upgrades if older (#15); remote service tests wait for Linux/macOS VMs.

## 4. Workstreams

Each workstream is one GitHub issue (`eejd/rs-zed`; epic #1, decisions #13) and one branch. `U` = upstream-submittable, `L` = local-only.

| ID | Workstream | Branch | Class | Depends on | Risk |
|---|---|---|---|---|---|
| WS0 (#2) | Fork infrastructure: mirror rule, sync script, rerere, Actions policy, issue/label set | `fork/meta` | L | none | low |
| WS1 (#3) | Decouple defaults (telemetry off, auto-update off, server URL inert, no startup extension fetch, no sign-in UI) | `fork/decouple` | L | WS0 | low |
| WS2 (#4) | Telemetry: explicit-endpoint sink, optional OTLP sink | `feat/telemetry-sink` | U (sink), L (OTLP defaults) | WS1 | medium |
| WS3 (#5) | Compile out collab (`collab` cargo feature) | `fork/no-collab` | U-candidate | WS1 | medium-high (touches `zed`, `title_bar`, `file_finder`) |
| WS3x (#6) | **Exploration (future):** alternative collab backends | issue only | n/a | WS3 | n/a |
| WS4 (#7) | Extension registry access on request only | `feat/extension-on-request` | U | WS1 | low |
| WS5 (#8) | Multiple extension registries, compatibility filtering, source tracking | `feat/extension-registries` | L (U-candidate pieces) | WS4 | medium |
| WS6 (#9) | Bundled `remote_server`, no network download, version handshake | `feat/remote-server-bundled` | L | WS1 | medium |
| WS7 (#10) | Identity and packaging: target branches, MacPorts port, vendor tarball, update-explanation | `target/dev`, `target/macports` | L | O1, WS1-6 | medium |
| WS8 (#11) | AI local-first: default model fallback, cloud-provider hiding, upsell removal, BYO/local provider verification | `fork/ai-local-first` | L | WS1 | medium |
| WS11 (#14) | Crash-report upload unstartable | `fork/no-minidump` | L | WS1 | low |
| WS12 (#15) | Remote server freshness check/upgrade | `feat/remote-server-freshness` | U-candidate | WS6 | low |
| WS13 (#16) | System-deps canonical build; deb/apt later | `fork/meta`, ports | L | WS7 | medium |
| WS9 (#12) | Science/data-analysis feature epic (scoping only here) | `feat/*` | per feature | WS7 | n/a |

Critical path: WS0 -> WS1 -> (WS3, WS4->WS5, WS6, WS8 in parallel) -> WS7. WS2 and WS9 are off the critical path.

## 5. Acceptance criteria (epic done when all hold)

1. `target/macports` built on a stable tag installs and runs, and a packet capture of a 30-minute session (open project, open agent panel with a local model, open extensions page) shows **zero connections to `*.zed.dev` or `zed-industries` hosts** unless a registry or provider was configured by the user.
2. `git diff main..fork/decouple --stat` touches only settings defaults and a few single-hunk files (budget in PLAN.md section 2).
3. Each `feat/*` branch rebases onto a new `main` without manual conflict resolution in a normal weekly sync, or the conflict is recorded in rerere and listed in SYNC.md.
4. An extension from the upstream registry that is schema/wasm-API compatible installs from an enabled registry, runs, and updates only from the registry it came from.
5. SSH remote development works against a macOS host and the target Linux hosts in O3 using only the bundled server (network disabled on the client for everything except the SSH connection).
6. Disabling telemetry is verified at the sink (no queue flush without a configured endpoint) and by test; OTLP path, when enabled, sends only to the configured endpoint.
7. Collab-free build compiles without `livekit`/`webrtc-sys`/`scap` (no prebuilt `libwebrtc` download at build time) and `cargo test` for touched crates passes.
8. The sync runbook has been executed end to end at least twice against real upstream movement.

## 6. Science and data-analysis track (scoping only)

Existing upstream building blocks to evaluate before writing new code: `crates/repl` (Jupyter kernels), `tabular_data_preview`,
`markdown_preview`, `mermaid_render`, `svg_preview`, `image_viewer`, `sqlez`. Candidate fork features (to be turned into
their own epic with per-feature upstream/local classification): notebook-style cell editing, dataframe/table and plot
viewers, remote kernel and data-source handling over the bundled remote server, language support for R/Julia/Python data
stack through extensions from the registries in WS5, a local web-search provider (e.g. SearXNG) as the BYO replacement for the cloud one.

## 7. Risks

| Risk | Mitigation |
|---|---|
| Upstream churn in `agent*`, `title_bar`, `extension_host` makes patches conflict | Seam rules; one-hunk patches; targets rebuilt not rebased; rerere; weekly sync cadence. |
| Extension wasm API / schema drift breaks compatibility with upstream extensions | Fork never edits existing `since_v*` WIT or `SchemaVersion::CURRENT`; compatibility ranges are asserted by a test; see PLAN.md section 6. |
| Remote server/client skew (binary named only by version) | Fork-unique remote server name + commit-hash handshake (WS6). |
| 29 git dependencies (19 distinct `zed-industries/*` repos) must stay fetchable; gpui `http_client` is outside this repo | Vendor tarball in the port; pin `rev`s as upstream does; the gpui URL mapping needs no patch (see AUDIT.md section 1). |
| `crates/*` are GPL-3.0-or-later (211) or Apache-2.0 (20) | Fork stays GPL-3.0-or-later; new crates declare their license; upstream submissions follow upstream's CLA/contributing rules. |
| Collab removal is the largest diff | Feature-gate rather than delete; precedent exists (`git_ui` `call` feature); isolated on its own branch so targets can opt in/out. |
