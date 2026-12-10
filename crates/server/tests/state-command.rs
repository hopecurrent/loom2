//! A state's command, as the native host runs it.
//!
//! **`LOOM-verb`** / **`LOOM-exit`** / **`LOOM-command`** / **`LOOM-host`.**
//! A line is run with `sh -c`, handed what it is given on its standard
//! input, for no longer than its limit, and how it ended is read as a way
//! out reads it: status 0 passed, any other end failed.

use std::time::Duration;

use loom_core::Exited;
use loom_server::command::run_line;

/// Long enough for any line here that is not meant to run out of time.
const AMPLE: Duration = Duration::from_secs(60);

/// **`LOOM-exit`.** A line's exit status is how it ended: `exit 0` passed,
/// `exit 3` failed with status 3, and what it printed on each stream is
/// kept apart.
#[tokio::test]
async fn looms_exit_a_line_ends_with_its_status() {
    let passed = run_line("echo out; echo err >&2; exit 0", AMPLE, Vec::new()).await;
    assert_eq!(passed.exit.as_ref().ok().and_then(|s| s.code()), Some(0));
    assert_eq!(passed.stdout, b"out\n");
    assert_eq!(passed.stderr, b"err\n");
    assert_eq!(passed.exited(), Exited::Passed);

    let failed = run_line("exit 3", AMPLE, Vec::new()).await;
    assert_eq!(failed.exit.as_ref().ok().and_then(|s| s.code()), Some(3));
    assert_eq!(failed.exited(), Exited::Failed);
}

/// **`LOOM-exit`.** A line killed by a signal has a status and no code: it
/// failed.
#[tokio::test]
async fn looms_exit_a_line_killed_by_a_signal_failed() {
    let ran = run_line("kill -9 $$", AMPLE, Vec::new()).await;
    assert!(
        ran.exit
            .as_ref()
            .is_ok_and(|status| status.code().is_none())
    );
    assert_eq!(ran.exited(), Exited::Failed);
}

/// **`LOOM-exit`** / **`LOOM-host`.** A line still running when its limit
/// passes is killed, and has no exit: it failed, and why says it ran out of
/// time. It does not wait on its own sleep.
#[tokio::test]
async fn looms_exit_a_line_past_its_limit_has_no_exit() {
    let ran = run_line("sleep 600", Duration::from_millis(50), Vec::new()).await;
    let why = ran.exit.as_ref().err().cloned().unwrap_or_default();
    assert!(why.contains("ran out of time"), "{why}");
    assert!(ran.stdout.is_empty());
    assert_eq!(ran.exited(), Exited::Failed);
}

/// **`LOOM-host`.** A line is handed its standard input whole.
#[tokio::test]
async fn looms_host_a_line_is_handed_its_standard_input() {
    let ran = run_line("cat", AMPLE, b"{\"size\": 3}".to_vec()).await;
    assert_eq!(ran.stdout, b"{\"size\": 3}");
    assert_eq!(ran.exited(), Exited::Passed);
}
