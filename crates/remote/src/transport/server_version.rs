//! Deciding whether a remote server already installed at its cache path may be
//! reused, or has to be replaced by the installer.
//!
//! A server is reused only if it runs and reports a version that is at least the
//! one of the artifact the client would install. The structured report
//! (`version-info`) is compared by SemVer precedence within a release channel.
//! Servers that predate it can only be matched through the legacy `version`
//! output, and only when the client has no bundled artifact to compare against.

use std::{future::Future, time::Duration};

use gpui::BackgroundExecutor;
use release_channel::ReleaseChannel;
use semver::Version;

const RECORD_PREFIX: &str = "zed-remote-version-v1";
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Identity of a remote server artifact, as printed by `remote-server version-info`
/// and embedded in the `zedver` object-file section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServerVersion {
    /// A compatibility lane. Channels are not ordered.
    pub(crate) channel: ReleaseChannel,
    pub(crate) version: Version,
}

impl ServerVersion {
    /// Parses exactly `zed-remote-version-v1<TAB><channel><TAB><semver>`.
    ///
    /// `line` must not carry a line terminator; it is deliberately not trimmed.
    pub(crate) fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split('\t');
        if fields.next()? != RECORD_PREFIX {
            return None;
        }
        let channel_name = fields.next()?;
        let version = fields.next()?;
        if fields.next().is_some() {
            return None;
        }
        let channel = ReleaseChannel::ALL
            .into_iter()
            .find(|channel| channel.dev_name() == channel_name)?;
        let version = Version::parse(version).ok()?;
        Some(Self { channel, version })
    }

    /// Whether a server reporting `self` can stand in for `required`.
    fn satisfies(&self, required: &ServerVersion) -> bool {
        self.channel == required.channel && self.version.cmp_precedence(&required.version).is_ge()
    }
}

/// Whether the server at the cache path is runnable and not older than `expected`.
///
/// `run` executes the cached server with the given arguments and returns its
/// stdout. With `allow_legacy`, a server that does not know `version-info` is
/// accepted based on its `version` output; `expected.channel` is then taken to
/// be the channel of the cache slot. Any error, timeout (one deadline for all
/// probes, measured on `executor`) or unrecognised output means "not current".
pub(crate) async fn cached_server_is_current<F, Fut>(
    expected: &ServerVersion,
    allow_legacy: bool,
    executor: &BackgroundExecutor,
    mut run: F,
) -> bool
where
    F: FnMut(&'static [&'static str]) -> Fut,
    Fut: Future<Output = anyhow::Result<String>>,
{
    let probe = async {
        match run(&["version-info"]).await {
            // A successful run must print a valid record. Some SSH servers report
            // success for a missing program (tailscale/tailscale#18256), so
            // anything else never falls back to the legacy probe.
            Ok(output) => {
                let current = last_line(&output)
                    .and_then(ServerVersion::parse)
                    .is_some_and(|reported| reported.satisfies(expected));
                if !current {
                    log::info!("cached remote server is stale or did not report a version");
                }
                current
            }
            Err(error) if allow_legacy => {
                log::debug!(
                    "remote server has no usable `version-info` ({error:#}), trying `version`"
                );
                match run(&["version"]).await {
                    Ok(output) => legacy_output_is_current(expected, &output),
                    Err(error) => {
                        log::debug!("cached remote server did not run: {error:#}");
                        false
                    }
                }
            }
            Err(error) => {
                log::debug!("cached remote server did not run: {error:#}");
                false
            }
        }
    };
    let timeout = async {
        executor.timer(PROBE_TIMEOUT).await;
        log::warn!("timed out probing the cached remote server version");
        false
    };
    smol::future::or(probe, timeout).await
}

/// The last non-blank line, which skips shell banners printed before the output.
fn last_line(output: &str) -> Option<&str> {
    output.lines().rev().find(|line| !line.trim().is_empty())
}

/// Judges the unqualified `version` output of a server that predates `version-info`.
fn legacy_output_is_current(expected: &ServerVersion, output: &str) -> bool {
    let Some(line) = last_line(output).map(str::trim) else {
        return false;
    };
    match expected.channel {
        ReleaseChannel::Stable | ReleaseChannel::Preview => Version::parse(line)
            .is_ok_and(|reported| reported.cmp_precedence(&expected.version).is_ge()),
        // Commit and CI identifiers are not ordered: they only show that the
        // binary runs.
        ReleaseChannel::Dev | ReleaseChannel::Nightly => {
            let is_commit = |text: &str| {
                (7..=64).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
            };
            let is_ci_build = |text: &str| {
                text.split_once('+').is_some_and(|(run_id, commit)| {
                    !run_id.is_empty()
                        && run_id.bytes().all(|byte| byte.is_ascii_digit())
                        && (is_commit(commit) || commit == expected.channel.dev_name())
                })
            };
            line == expected.channel.dev_name() || is_commit(line) || is_ci_build(line)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use gpui::{BackgroundExecutor, TestDispatcher};
    use std::{cell::RefCell, sync::Arc};

    fn expected(channel: ReleaseChannel, version: &str) -> ServerVersion {
        ServerVersion {
            channel,
            version: Version::parse(version).unwrap(),
        }
    }

    fn record(channel: &str, version: &str) -> String {
        format!("{RECORD_PREFIX}\t{channel}\t{version}\n")
    }

    /// Runs the decision against canned results; returns it with the commands tried.
    fn test_executor() -> BackgroundExecutor {
        BackgroundExecutor::new(Arc::new(TestDispatcher::new(0)))
    }

    fn decide(
        expected: &ServerVersion,
        allow_legacy: bool,
        results: &[(&str, anyhow::Result<String>)],
    ) -> (bool, Vec<&'static str>) {
        let attempts = RefCell::new(Vec::new());
        let results = RefCell::new(
            results
                .iter()
                .map(|(command, result)| {
                    (
                        command.to_string(),
                        match result {
                            Ok(output) => Ok(output.clone()),
                            Err(error) => Err(anyhow!("{error}")),
                        },
                    )
                })
                .collect::<Vec<_>>(),
        );
        let executor = test_executor();
        let current = futures::executor::block_on(cached_server_is_current(
            expected,
            allow_legacy,
            &executor,
            |args| {
                attempts.borrow_mut().push(args[0]);
                let mut results = results.borrow_mut();
                let position = results.iter().position(|(command, _)| command == args[0]);
                std::future::ready(match position {
                    Some(position) => results.remove(position).1,
                    None => Err(anyhow!("exit status 127")),
                })
            },
        ));
        (current, attempts.into_inner())
    }

    fn structured(
        expected: &ServerVersion,
        allow_legacy: bool,
        output: anyhow::Result<String>,
    ) -> bool {
        decide(expected, allow_legacy, &[("version-info", output)]).0
    }

    #[test]
    fn parses_only_exact_records() {
        let parsed =
            ServerVersion::parse("zed-remote-version-v1\tpreview\t1.2.3-pre.1+abc").unwrap();
        assert_eq!(parsed.channel, ReleaseChannel::Preview);
        assert_eq!(parsed.version, Version::parse("1.2.3-pre.1+abc").unwrap());

        for bad in [
            "",
            "1.2.3",
            "zed-remote-version-v1\tstable",
            "zed-remote-version-v1\tstable\t1.2.3\textra",
            "zed-remote-version-v1\tstable\t1.2.3\t",
            "zed-remote-version-v1\tbeta\t1.2.3",
            "zed-remote-version-v1\tstable\tnot-semver",
            "zed-remote-version-v2\tstable\t1.2.3",
            " zed-remote-version-v1\tstable\t1.2.3",
        ] {
            assert_eq!(ServerVersion::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn compares_versions_within_a_channel() {
        let want = expected(ReleaseChannel::Stable, "1.10.0");
        assert!(!structured(&want, false, Ok(record("stable", "1.9.9"))));
        assert!(structured(&want, false, Ok(record("stable", "1.10.0"))));
        // Build metadata never affects precedence: `Ord` would reject `+a` below `+z`.
        let want_with_metadata = expected(ReleaseChannel::Stable, "1.10.0+z");
        for reported in ["1.10.0+a", "1.10.0"] {
            assert!(
                structured(&want_with_metadata, false, Ok(record("stable", reported))),
                "{reported}"
            );
        }
        assert!(structured(
            &want,
            false,
            Ok(record("stable", "1.10.0+other"))
        ));
        assert!(structured(&want, false, Ok(record("stable", "1.11.0"))));
        assert!(!structured(
            &want,
            false,
            Ok(record("stable", "1.10.0-pre.1"))
        ));
        assert!(!structured(&want, false, Ok(record("preview", "2.0.0"))));
        assert!(!structured(&want, false, Ok(record("dev", "2.0.0"))));
    }

    #[test]
    fn prerelease_requirement_accepts_equal_and_release() {
        let want = expected(ReleaseChannel::Preview, "1.10.0-pre.2");
        assert!(structured(
            &want,
            false,
            Ok(record("preview", "1.10.0-pre.2"))
        ));
        assert!(structured(&want, false, Ok(record("preview", "1.10.0"))));
        assert!(!structured(
            &want,
            false,
            Ok(record("preview", "1.10.0-pre.1"))
        ));
    }

    #[test]
    fn unrunnable_server_is_not_current_without_legacy_fallback() {
        let want = expected(ReleaseChannel::Stable, "1.10.0");
        let (current, attempts) = decide(
            &want,
            false,
            &[("version-info", Err(anyhow!("exit status 127")))],
        );
        assert!(!current);
        assert_eq!(attempts, ["version-info"]);
    }

    #[test]
    fn unusable_successful_output_is_not_current_and_never_falls_back() {
        let want = expected(ReleaseChannel::Stable, "1.10.0");
        for output in [
            "",
            "\n",
            "Welcome to host\n\n",
            "zed-remote-version-v1\tstable\n",
            "zed-remote-version-v1\tstable\t1.10.0\t\n",
            "zed-remote-version-v1\tstable\t1.10.0\textra\n",
            "1.10.0\n",
            "garbage\n",
        ] {
            for allow_legacy in [false, true] {
                let (current, attempts) = decide(
                    &want,
                    allow_legacy,
                    &[
                        ("version-info", Ok(output.to_string())),
                        ("version", Ok("1.10.0\n".into())),
                    ],
                );
                assert!(!current, "{output:?} legacy={allow_legacy}");
                assert_eq!(attempts, ["version-info"], "{output:?}");
            }
        }
    }

    #[test]
    fn last_non_blank_line_wins_over_shell_banners() {
        let want = expected(ReleaseChannel::Stable, "1.10.0");
        let output = format!(
            "Last login: today\r\nwelcome\r\n{}\n",
            record("stable", "1.10.0").trim()
        );
        assert!(structured(&want, false, Ok(output)));
        let stale = format!("banner 1.99.0\n{}\n\n", record("stable", "1.9.0").trim());
        assert!(!structured(&want, false, Ok(stale)));
        let crlf = record("stable", "1.10.0").replace('\n', "\r\n");
        assert!(structured(&want, false, Ok(crlf)));
    }

    #[test]
    fn bundled_mode_rejects_a_legacy_only_server() {
        let want = expected(ReleaseChannel::Stable, "1.32.0");
        let (current, attempts) = decide(
            &want,
            false,
            &[
                ("version-info", Err(anyhow!("unknown subcommand"))),
                ("version", Ok("1.32.0\n".into())),
            ],
        );
        assert!(!current);
        assert_eq!(attempts, ["version-info"]);
    }

    #[test]
    fn unbundled_legacy_stable_compares_semver() {
        let want = expected(ReleaseChannel::Stable, "1.10.0");
        for (reported, expect) in [("1.9.9", false), ("1.10.0", true), ("1.11.0", true)] {
            let (current, attempts) = decide(
                &want,
                true,
                &[
                    ("version-info", Err(anyhow!("unknown subcommand"))),
                    ("version", Ok(format!("{reported}\n"))),
                ],
            );
            assert_eq!(current, expect, "{reported}");
            assert_eq!(attempts, ["version-info", "version"]);
        }
    }

    #[test]
    fn unbundled_legacy_unordered_identifiers_prove_only_runnability() {
        let sha = "0123abcdef0123abcdef0123abcdef0123abcdef";
        let nightly = expected(ReleaseChannel::Nightly, "1.10.0");
        for output in [
            sha.to_string(),
            "0123abc".to_string(),
            "nightly".to_string(),
            format!("4567+{sha}"),
            "4567+nightly".to_string(),
        ] {
            let results = [
                ("version-info", Err(anyhow!("unknown subcommand"))),
                ("version", Ok(format!("{output}\n"))),
            ];
            assert!(decide(&nightly, true, &results).0, "{output}");
        }
        for output in [
            "",
            "garbage",
            "1.10.0",
            "abc",
            "12+zzzzzzz",
            "4567+dev",
            "+0123abc",
            "not a version",
        ] {
            let results = [
                ("version-info", Err(anyhow!("unknown subcommand"))),
                ("version", Ok(format!("{output}\n"))),
            ];
            assert!(!decide(&nightly, true, &results).0, "{output:?}");
        }
        // A bare SemVer is not a dev server's output and garbage never passes on stable.
        let stable = expected(ReleaseChannel::Stable, "1.10.0");
        let results = [
            ("version-info", Err(anyhow!("unknown subcommand"))),
            ("version", Ok(format!("{sha}\n"))),
        ];
        assert!(!decide(&stable, true, &results).0);
    }

    #[test]
    fn unbundled_legacy_failure_is_not_current() {
        let want = expected(ReleaseChannel::Preview, "1.10.0");
        let (current, attempts) = decide(&want, true, &[]);
        assert!(!current);
        assert_eq!(attempts, ["version-info", "version"]);
    }

    /// Runs the decision with a probe that fails `failures` times, then hangs, and
    /// returns its result if it finished `elapsed` after starting.
    fn hung_probe_result(allow_legacy: bool, failures: usize, elapsed: Duration) -> Option<bool> {
        let executor = test_executor();
        let want = expected(ReleaseChannel::Stable, "1.10.0");
        let task = executor.spawn({
            let executor = executor.clone();
            async move {
                let mut calls = 0;
                cached_server_is_current(&want, allow_legacy, &executor, |_| {
                    calls += 1;
                    let fail = calls <= failures;
                    async move {
                        if fail {
                            Err(anyhow!("exit status 127"))
                        } else {
                            std::future::pending().await
                        }
                    }
                })
                .await
            }
        });
        executor.run_until_parked();
        executor.advance_clock(elapsed);
        executor.run_until_parked();
        futures::FutureExt::now_or_never(task)
    }

    #[test]
    fn a_hung_probe_times_out_at_the_deadline() {
        let before = PROBE_TIMEOUT - Duration::from_millis(1);
        let after = PROBE_TIMEOUT + Duration::from_millis(1);
        // `version-info` hangs.
        assert_eq!(hung_probe_result(true, 0, before), None);
        assert_eq!(hung_probe_result(true, 0, after), Some(false));
        // `version-info` fails, then the legacy `version` probe hangs: the deadline
        // is shared, not restarted.
        assert_eq!(hung_probe_result(true, 1, before), None);
        assert_eq!(hung_probe_result(true, 1, after), Some(false));
    }
}
