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

## Limits of this evidence
- Debug build on channel `dev`: update polling and the crash handler are off on `dev` regardless (`release_channel/src/lib.rs:201`, `client/src/telemetry.rs:99-103`); stable-channel behavior needs a stable build (use `ZED_RELEASE_CHANNEL`/`RELEASE_CHANNEL` at compile time) and is covered by `auto_update=false` and `ZED_UPDATE_EXPLANATION` rather than by this run.
- Only startup was exercised. Not yet covered: agent panel with a local model, extensions page opened, SSH remote connect, sign-in click (hidden by D-07), language-server downloads when opening real projects (expected to go to GitHub/upstream hosts, not Zed-owned).
- CONNECT tunnels show host and port only, not paths.
- Epic acceptance criterion 1 asks for 30 minutes on the packaged build; this is the 6-minute precursor.
