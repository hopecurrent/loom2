//! A command the host runs: within its limit, in a process group of its
//! own, and what the host says of it.

use std::time::Duration;

use loom_core::Exited;
use loom_server::command::{DEFAULT_LIMIT, Leaf, Leaves, Ran, parse, run_line};
use nix::sys::signal::Signal;
use nix::unistd::Pid;

/// Run `command` with `sh -c`, with nothing on its stdin, for no longer
/// than `limit`.
async fn ran(command: &str, limit: Duration) -> Ran {
    run_line(command, limit, Vec::new()).await
}

/// **`LOOM-host`.** `--run` reads `<name>=<command>`: the first `=`
/// divides them, so a command line may have its own, and neither side
/// may be empty.
#[test]
fn looms_host_run_flag_reads_a_name_and_its_command() {
    assert_eq!(
        parse("work=A=1 scripts/work --fast"),
        Ok(("work".to_string(), "A=1 scripts/work --fast".to_string()))
    );
    for wrong in ["work", "=cat", "work=", "work=  ", ""] {
        assert!(parse(wrong).is_err(), "{wrong:?}");
    }
}

/// **`LOOM-command`.** The first leaf given for a name is the one used,
/// and a name no leaf was given for has none. A leaf that writes no limit
/// has [`DEFAULT_LIMIT`].
#[test]
fn looms_command_leaves_are_found_by_name() {
    let quick = Leaf::command("true").limited(Duration::from_secs(5));
    let leaves = Leaves::none()
        .with("ask", "cat")
        .with("ask", "false")
        .bound("tell", quick.clone());

    assert_eq!(leaves.of("ask"), Some(&Leaf::command("cat")));
    assert_eq!(leaves.of("ask").map(|leaf| leaf.limit), Some(DEFAULT_LIMIT));
    assert_eq!(leaves.of("tell"), Some(&quick));
    assert_eq!(leaves.of("shout"), None);
    assert_eq!(leaves.names().collect::<Vec<_>>(), ["ask", "tell"]);
    assert_eq!(Leaves::default(), Leaves::none());
    assert_eq!(
        Leaves::from_iter([("tell".to_string(), quick.clone())]).of("tell"),
        Some(&quick)
    );
}

/// Whether the process `id` is still there. Signal 0 asks without
/// sending anything.
fn alive(id: &str) -> bool {
    id.trim()
        .parse()
        .is_ok_and(|id| nix::sys::signal::kill(Pid::from_raw(id), None).is_ok())
}

/// Wait, for a bounded time, until `file` holds something, and read it.
async fn written(file: &std::path::Path) -> String {
    for _ in 0..2_000 {
        match std::fs::read_to_string(file) {
            Ok(text) if text.ends_with('\n') => return text,
            _ => tokio::time::sleep(Duration::from_millis(5)).await,
        }
    }
    String::new()
}

/// Wait, for a bounded time, until the process `id` is gone.
async fn gone(id: &str) -> bool {
    for _ in 0..2_000 {
        if !alive(id) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    false
}

/// A file in the temporary directory for this test, removed when
/// dropped.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let file = format!("loom-leaf-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(file);
        let _ = std::fs::remove_file(&path);
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// **`LOOM-exit`.** A command still running when its limit passes is
/// killed, and has failed: what the host says of it is that it ran out of
/// time, and what its limit was, and it says so in `timed_out` (finding
/// 75). The host waited the limit, not the half minute the command would
/// have slept.
#[tokio::test]
async fn looms_exit_command_past_its_limit_is_killed_and_has_failed() {
    let started = std::time::Instant::now();

    let killed = ran("sleep 30", Duration::from_millis(200)).await;

    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(killed.exited(), Exited::Failed);
    assert!(killed.timed_out);
    let reason = killed.said();
    assert!(reason.contains("ran out of time"), "{reason}");
    assert!(reason.contains("200ms"), "{reason}");
}

/// **`LOOM-exit`** / **`LOOM-host`.** The limit kills the whole process
/// group, not only the shell: a process the command started, and one that
/// process started, are gone too. The command here ends at once and leaves
/// a grandchild holding its stdout, so it is the grandchild the host is
/// waiting for when the limit passes.
#[tokio::test]
async fn looms_exit_limit_kills_what_the_command_started() {
    let ids = Scratch::new("ids");
    // The shell starts a second shell in the background, which starts a
    // sleep and waits for it. Each writes its process ID.
    let command = format!(
        "sh -c 'echo $$ >>{ids}; sleep 30 & echo $! >>{ids}; wait' & echo $$ >>{ids}",
        ids = ids.0.display()
    );

    let running =
        tokio::spawn(async move { ran(&command, Duration::from_millis(400)).await.said() });
    let mut started = String::new();
    for _ in 0..2_000 {
        started = written(&ids.0).await;
        if started.lines().count() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let started: Vec<&str> = started.lines().collect();
    assert_eq!(started.len(), 3, "{started:?}");
    // The child and the grandchild are running before the limit passes.
    assert!(started.iter().filter(|id| alive(id)).count() >= 2);

    let reason = running.await.unwrap_or_default();

    assert!(reason.contains("ran out of time"), "{reason}");
    for id in started {
        assert!(gone(id).await, "process {id} outlived the limit");
    }
}

/// **`LOOM-host`.** A command dropped before it is done, as it is when
/// its host stops, is killed with everything it started.
#[tokio::test]
async fn looms_host_command_dropped_is_killed_with_what_it_started() {
    let ids = Scratch::new("dropped");
    let command = format!("sleep 30 & echo $! >>{ids}; wait", ids = ids.0.display());

    let running = tokio::spawn(async move { ran(&command, DEFAULT_LIMIT).await });
    let started = written(&ids.0).await;
    assert!(alive(&started), "{started:?}");
    running.abort();

    assert!(gone(&started).await, "process {started} outlived its host");
}

/// **`LOOM-exit`.** A command that ends within its limit is not killed,
/// and neither is what it left running in the background.
#[tokio::test]
async fn looms_exit_command_done_in_time_leaves_its_background_alone() {
    let ids = Scratch::new("background");
    let command = format!(
        "sleep 30 >/dev/null 2>&1 & echo $! >>{ids}; echo done",
        ids = ids.0.display()
    );

    let done = ran(&command, Duration::from_secs(20)).await;

    assert_eq!(done.exited(), Exited::Completed);
    assert_eq!(done.stdout, b"done\n");
    let started = written(&ids.0).await;
    assert!(alive(&started), "{started:?}");
    if let Ok(id) = started.trim().parse() {
        let _ = nix::sys::signal::kill(Pid::from_raw(id), Signal::SIGKILL);
    }
}

/// **`LOOM-host`.** Of a long stderr, only the end is what the host says
/// of a command.
#[tokio::test]
async fn looms_host_says_only_the_end_of_a_long_stderr() {
    use loom_engine::serve::STDERR_TAIL;

    let long = "x".repeat(STDERR_TAIL * 2);
    let command = format!("echo {long} >&2; echo the reason >&2; exit 1");

    let failed = ran(&command, DEFAULT_LIMIT).await;

    assert_eq!(failed.exited(), Exited::Failed);
    assert!(!failed.timed_out);
    let reason = failed.said();
    assert!(reason.ends_with("the reason"), "{reason}");
    assert!(reason.len() <= STDERR_TAIL, "{}", reason.len());
}
