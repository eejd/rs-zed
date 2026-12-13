# SYNC: keeping the fork current with upstream

Remotes: `origin` = `eejd/rs-zed`, `upstream` = `zed-industries/zed`. Registry of fork branches: [branches.txt](branches.txt).
Tool: `script/fork-sync` (lives on `fork/meta`; run it from that worktree). `git config rerere.enabled true` and `rerere.autoUpdate true` are set in this clone.

## Invariants
- `main` is a **pure mirror**: only `git merge --ff-only upstream/main`. If `check` reports `ahead>0`, fix before anything else (move the commits to a branch).
- Fork work lives only on `fork/*`, `feat/*`, `target/*`. Targets are **rebuilt**, never rebased.
- Never `git stash`/`reset --hard` in a shared checkout; use worktrees (`../rs-zed.wt/<name>`).
- Tag before destroying: `script/fork-sync rebuild` tags the previous target tip `archive/target-<name>-<date>`.

## Weekly cadence (~15 min when quiet)
1. `script/fork-sync check`: shows mirror drift, newest stable tag, and per branch ahead/behind plus a `CONFLICT`/`clean` probe against the *new* upstream (uses `git merge-tree --write-tree`, no worktree changes).
2. `script/fork-sync ff-main` then `git push origin main` (fast-forward only; never force).
3. `script/fork-sync rebase`: rebases each registered branch onto `main` in the `sync` worktree. On conflict, resolve in `../rs-zed.wt/sync`, `git rebase --continue`, rerun. Keep conflict fixes inside the branch's own commits; record notable ones below.
4. Push rebased branches with `git push --force-with-lease=<branch>:<old-sha> origin <branch>` (pin the lease to the old sha).
5. `script/fork-sync rebuild dev`, then `cargo check -p zed` (and the branch-specific tests from PLAN.md section 11). Push `target/dev` with a pinned lease.
6. Extension compatibility gate: after WS5 lands, run `script/fork-check-ext-compat`; a changed upstream wasm API range or new `since_v*` WIT is an event to handle, not a rebase detail (PLAN.md 6.4).
7. System-dependency check: the canonical plain-Cargo build must still link without MacPorts, and the Linux musl servers must still build with official tools; see [SYSTEM-BUILD.md](SYSTEM-BUILD.md) (`script/fork-build-musl-servers`).

## Stable-tag cycle (MacPorts target)
When upstream tags a new stable `vX.Y.Z` (see `check`): `script/fork-sync rebuild macports vX.Y.Z`, resolve conflicts (the branches were authored against `main`, so older stable code can need small adjustments; those fixups belong in a `target/macports` fixup commit, not in the feature branches), build, smoke, then tag `vX.Y.Z-localNN` and update the port (version, checksums, vendor tarball). Before the repin, re-verify the port's dependency choices and the three-artifact linkage per [SYSTEM-BUILD.md](SYSTEM-BUILD.md).

## Things to watch each sync (highest conflict probability)
| Area | Why |
|---|---|
| `assets/settings/default.json` | every WS1 patch is a hunk here; comment blocks are edited upstream |
| `crates/agent_settings`, `agent_ui`, `ai_onboarding` | fast-moving, WS8 |
| `crates/title_bar`, `crates/zed/src/main.rs`, `zed.rs` | WS3 cfg hunks, init order |
| `crates/extension_host`, `extensions_ui`, `extension_api/wit` | WS4/WS5 and compatibility invariants |
| `crates/remote/src/transport*` | WS6 hooks |
| root `Cargo.toml`, `Cargo.lock` | gpui rev bumps, git deps (vendor tarball must be rebuilt when `Cargo.lock` git sources change) |

## Testing gotcha: do not share `CARGO_TARGET_DIR` between worktrees for settings-sensitive tests
`assets/settings/default.json` is read **at runtime from a path baked in when the embedding crate was built**. With one shared target dir, a test run in worktree B can silently read worktree A's `default.json` (seen 2026-12-11: `settings` test on a main-based branch saw fork defaults). Either give each worktree its own target dir for these runs, or run the tests in the worktree that owns the target dir; to prove which defaults a run used, swap the file on disk in the owning worktree and rerun. Use `nice -n 19 cargo ... -j 4`.

## Conflict log
(Append: date, branch, file, cause, resolution. Empty at creation.)
- 2026-12-12, target/dev rebuild, merging `feat/extension-registries`, `assets/settings/default.json`: both it and `fork/decouple-extensions` (D-08) edit the `check_extensions_on_startup` hunk (the latter flips it to `false`, the former inserts `extension_registries` below it). Resolution: keep `false`, keep the `extension_registries` block. Recorded by rerere.
- 2026-12-12, target/dev rebuild, merging `feat/telemetry-sink`, `crates/client/src/telemetry.rs`: `fork/decouple` changed the test import to `use gpui::{BorrowAppContext, TestAppContext}` and the sink branch to `BorrowAppContext as _` on the same line. Resolution: keep the `fork/decouple` line. Recorded by rerere. The later merge of `feat/extension-registries` re-hit the earlier `default.json` conflict and rerere replayed it. On the next rebuild (adding `fork/ai-local-first`) rerere replayed both conflicts; `script/fork-sync rebuild` then stops at the first merge it reports as CONFLICT even though rerere staged the resolution, so check `git diff --name-only --diff-filter=U` (empty means resolved), commit, and merge the remaining branches by hand.

## Upstream contact policy (owner rule, 2026-12-11)
**All work is fork-only.** Nothing is pushed, PR'd, commented, or filed against `zed-industries/zed` (the `upstream` remote) unless it is a proposed fix or feature PR that has been tested locally **and** explicitly approved by the human owner for that specific PR. No issues, comments, reactions, or review activity upstream by agents or scripts.
- The `upstream` remote's push URL is set to `DISABLED_no_push_to_upstream`, so an accidental `git push upstream` fails. Fetch only.
- `gh` commands must always carry `-R eejd/rs-zed`; never rely on the default repo (this clone is a fork, so `gh` may default to the parent).
- A `U` branch is *eligible* for submission; eligibility is not approval. To submit: owner asks for it, rebase on current `main`, remove fork naming, add tests, follow upstream `CONTRIBUTING.md` (including any contributor agreement), owner reviews the diff and the PR text, then the owner (or the agent on explicit instruction) opens the PR. Keep the local branch until the change lands in `main`, then drop it from `branches.txt` after a sync shows it fully absorbed.
