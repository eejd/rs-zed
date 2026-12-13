# NETWORK: measured outbound traffic

Tool: `script/fork-net-capture/run.sh <label> <zed-binary> <seconds> [settings.json]`. It runs the binary with an isolated `HOME`
and `HTTP(S)_PROXY`/`ALL_PROXY` pointing at a logging stub that **refuses every request** (replies 502, forwards nothing), records every
destination (`CONNECT host:port` or full `GET` URL), and samples `lsof -i` for the process every 2 s to catch anything that bypasses the proxy.
Re-run after every sync that touches `client`, `extension_host`, `agent*`, `project`, or `auto_update`.

## Run 1: 2026-12-11, `target/dev` @ `01d00fc95e` (main f15d484002 + fork/decouple), debug build, channel `dev`

Session: 340 s, startup only, folder with two files open, no UI interaction (no agent panel, extensions page, or sign-in), one 5-minute telemetry flush interval covered.

| Destination | Count | Zed-owned? | Cause | Action |
|---|---|---|---|---|
| `GET http://127.0.0.1:1/extensions/updates?...&ids=` | 1 | no (inert loopback from D-02) | startup extension update check (`extension_host.rs:462-468`) | removed by WS4 |
| `CONNECT cdn.agentclientprotocol.com:443` | 1 | no (ACP registry) | `project/src/agent_registry_store.rs:20`, fetched without user action | gate behind request / `disable_ai` in WS8 |
| `GET localhost:11434/api/tags`, `localhost:1234/api/v0/models`, `localhost:8080/v1/models` | 1, 2, 2 | no (loopback) | local model discovery (Ollama, LM Studio, llama.cpp) | none; local only |
| anything to `*.zed.dev`, `zed-industries` hosts | **0** | | | |
| non-loopback sockets seen directly (bypassing the proxy) | **0** | | | |

## Run 2: 2026-12-11, `target/dev` @ `0a9edde8de` (adds WS4 `feat/extension-on-request` + D-08), same method

| Destination | Count | Notes |
|---|---|---|
| `CONNECT cdn.agentclientprotocol.com:443` | 1 | ACP registry (WS8) |
| `localhost:11434`, `:1234`, `:8080` model probes | 1, 2, 2 | local only |
| `GET .../extensions/updates` | **0** | was 1 in run 1; removed by WS4 + D-08 |
| `*.zed.dev` / zed-owned hosts | **0** | |
| direct non-loopback sockets | **0** | |

## Run 3: 2026-12-13, `target/dev` after WS2/WS3/WS5/WS6/WS8 (adds D-10 telemetry sink none, D-11 `zed.dev` provider off, D-12 edit predictions none, D-13 no ACP registry fetch at startup), same method, 75 s

| Destination | Count | Notes |
|---|---|---|
| `localhost:11434/api/tags`, `:1234/api/v0/models`, `:8080/v1/models` | 1, 2, 2 | local model discovery only |
| `CONNECT cdn.agentclientprotocol.com:443` | **0** | was 1 in runs 1-2; gated by `agent.registry_fetch_on_startup` (D-13) |
| `*.zed.dev` / zed-owned hosts | **0** | |
| direct non-loopback sockets | **0** | |
| `panicked` in `zed.log` | **0** | |

Pitfall found while measuring: a debug binary reads `assets/settings/default.json` from the checkout that contains the **executable** (`util::dev_repo_root`, walks up from `current_exe`), not from the tree it was compiled from. Running a `target/dev` build out of another worktree's target dir therefore measures that worktree's defaults (the first attempt showed `api.zed.dev` x3 for exactly this reason). Swap the merged `default.json` into the worktree that owns the target dir for the run, then restore it.

## Inventory: hosts a build can contact, and why

Everything below is off or inert with the fork defaults unless noted; "setting" is what turns it on.

| Host | Purpose | Trigger | Fork default |
|---|---|---|---|
| `zed.dev`, `api.zed.dev`, `cloud.zed.dev` (all derived from `server_url`) | sign-in, cloud LLM provider, extension API, telemetry, auto-update, collab, edit predictions (Zed), web search | user action or startup | `server_url` -> `http://127.0.0.1:1` (D-02): inert |
| `cdn.agentclientprotocol.com`, `raw.githubusercontent.com/agentclientprotocol/registry` (icons) | external agent registry | Agent Registry page; startup only if `agent.registry_fetch_on_startup` | no startup fetch (D-13) |
| `api.github.com`, `github.com` (releases) | language server and tool downloads, Copilot sign-in | opening files that need a server; user enabling Copilot | on demand; not Zed-owned |
| `registry.npmjs.org`, `nodejs.org` | Node runtime and npm-installed language servers | on demand | on demand; not Zed-owned |
| `api.anthropic.com`, `api.openai.com`, `generativelanguage.googleapis.com`, `api.x.ai`, `api.deepseek.com`, `api.mistral.ai`, `codestral.mistral.ai`, `openrouter.ai`, `ai-gateway.vercel.sh`, `opencode.ai`, Bedrock endpoints | language model providers | only after the user configures a key | no key, no traffic |
| `localhost:11434` (Ollama), `:1234` (LM Studio), `:8080` (llama.cpp) | local model discovery | startup, while the provider is registered | loopback only |
| user-configured `openai_compatible` / `anthropic_compatible` `api_url` | custom providers | configuration | none configured |
| `agent.web_search.searxng_url` | agent web search | configuration (https or loopback) | not set |
| `telemetry.endpoint`, `telemetry.otlp.endpoint` | telemetry sinks | `metrics` true and a sink configured | sink `none` (D-10) |
| `extension_registries` URLs | extension search/install/update | configuration; extensions page | none configured; check on startup off (D-08) |
| remote server download (`cloud.zed.dev`) | remote development | only if `allow_remote_server_download` | off; bundled server used |
| docs/community links | opened in the browser on click | user action | not requests from Zed |

Not measured: the agent panel with a local model, the extensions page, SSH remote connect, language-server downloads on real projects.

## Positive control: same binary, settings re-enabling upstream defaults (`script/fork-net-capture/upstream-defaults.json`)

`telemetry.metrics/diagnostics` true, `server_url` `https://zed.dev`, `auto_update` true, `auto_install_extensions {html}`, `suggest_extensions` true.

| Destination | Count |
|---|---|
| `CONNECT api.zed.dev:443` | 4 |
| `CONNECT cdn.agentclientprotocol.com:443` | 1 |
| localhost model probes | 5 |

So the harness does observe Zed-owned traffic when upstream defaults are on (telemetry event flushes and extension registry calls), and that traffic is absent with the fork defaults.

## Remote development (WS6, `feat/remote-server-bundled`)
- Server upload uses the bundled binary (`$ZED_REMOTE_SERVER_DIR`, `<exe>/../Resources/remote-server`, `<exe>/../libexec/<name>/remote-server`, build-time `REMOTE_SERVER_DIR`); downloading from the release server (`cloud.zed.dev`) happens only with `allow_remote_server_download: true` (default false in the fork).
- The remote server keeps its own `reqwest` client for language-server and tool downloads on the remote host; that traffic originates on the remote machine, not from Zed-owned services.

## Minidump reporting disabled (WS11, `fork/no-minidump`)
Debug `zaphod` built with `ZED_MINIDUMP_ENDPOINT=http://ws11-build.invalid/minidump`, run on a local macOS GUI session for 40 s with isolated HOME, `ZED_RELEASE_CHANNEL=stable`, `ZED_GENERATE_MINIDUMPS=1`, `ZED_MINIDUMP_ENDPOINT=http://ws11-runtime.invalid/minidump`, `ZED_STATELESS=1`, diagnostics enabled in settings, and a valid queued `ws11.dmp`/`ws11.json` fixture, behind the refusing proxy:
- Startup reached reliability initialization (`memory usage: resident` logged); no `spawning crash handler process`, `connected to crash handler process` or `panic handler registered`.
- Fixture files unchanged (sha verified); zero proxy requests to either minidump host; positive-control GET `ws11-control.invalid/proxy-ready` was recorded.
- Proxy saw only loopback model probes (`localhost:8080`, `:1234`, `:11434`); no non-loopback sockets sampled.
- Direct `--crash-handler` on `zaphod` and `remote-server` exits 1 with `Minidump crash reporting is disabled in this build` and creates no socket.

Limits: single 40 s startup sample; the remote-server `GetCrashFiles` handler and SSH/WSL/container paths were not exercised live (older installed server binaries are WS12).

## Limits of this evidence
- Debug build on channel `dev`: update polling is off on `dev` regardless (`release_channel/src/lib.rs:201`). The crash handler is off in every channel since `fork/no-minidump` (`MINIDUMP_REPORTING_ENABLED = false`, `client/src/telemetry.rs`), even with `ZED_MINIDUMP_ENDPOINT` or `ZED_GENERATE_MINIDUMPS` set; stable-channel behavior needs a stable build (use `ZED_RELEASE_CHANNEL`/`RELEASE_CHANNEL` at compile time) and is covered by `auto_update=false` and `ZED_UPDATE_EXPLANATION` rather than by this run.
- Only startup was exercised. Not yet covered: agent panel with a local model, extensions page opened, SSH remote connect, sign-in click (hidden by D-07), language-server downloads when opening real projects (expected to go to GitHub/upstream hosts, not Zed-owned).
- CONNECT tunnels show host and port only, not paths.
- Epic acceptance criterion 1 asks for 30 minutes on the packaged build; this is the 6-minute precursor.
