//! What every host is told: a leaf, the leaves, the default limit, and
//! the host document.
//!
//! **`LOOM-leaf`** / **`LOOM-entry`** / **`LOOM-host`.** Both hosts read
//! these, so what one host makes of a leaf or a document the other makes
//! of it too.

use std::time::Duration;

use loom_engine::construct::{Binding, Run};
use loom_engine::host::{DEFAULT_LIMIT, HostDocument, Leaf, Leaves, WrittenLeaf};

/// A run of `effect` declaring `worked`, carrying `sh` when it has one.
fn run(effect: &str, sh: Option<&str>) -> Run {
    Run {
        effect: effect.to_string(),
        results: vec!["worked".to_string()],
        sh: sh.map(str::to_string),
    }
}

/// **`LOOM-leaf`.** The first leaf given for an effect is the one kept,
/// however it is given, and an effect no leaf was given for has none.
#[test]
fn looms_leaf_given_twice_keeps_the_first() {
    let quick = Leaf::command("true").limited(Duration::from_secs(5));
    let leaves = Leaves::none()
        .with("ask", "cat")
        .with("ask", "false")
        .bound("tell", quick.clone())
        .bound("tell", Leaf::command("false"));

    assert_eq!(leaves.of("ask"), Some(&Leaf::command("cat")));
    assert_eq!(leaves.of("tell"), Some(&quick));
    assert_eq!(leaves.of("shout"), None);
    assert_eq!(leaves.effects().collect::<Vec<_>>(), ["ask", "tell"]);
    assert_eq!(Leaves::default(), Leaves::none());

    let collected = Leaves::from_iter([
        ("tell".to_string(), quick.clone()),
        ("tell".to_string(), Leaf::command("false")),
    ]);
    assert_eq!(collected.of("tell"), Some(&quick));
}

/// **`LOOM-entry`.** A leaf's results are bound to their entry states with
/// the leaf's effect as the source.
#[test]
fn looms_entry_leaf_results_are_bindings_from_the_leaf() {
    let leaves = Leaves::none().bound(
        "work",
        Leaf::command("scripts/work")
            .result("worked", "reported")
            .result("work-failed", "failed"),
    );

    assert_eq!(
        leaves.bindings(),
        [
            Binding::leaf("work", "work-failed", "failed"),
            Binding::leaf("work", "worked", "reported"),
        ]
    );
}

/// **`LOOM-leaf`.** The command for an effect is the leaf's, else the `sh`
/// a run of it carries, else what `file` gives; a leaf found so keeps the
/// limit and results the leaf named.
#[test]
fn looms_leaf_completed_prefers_the_leaf_then_the_run_then_the_file() -> Result<(), String> {
    let slow = Leaf::unnamed()
        .limited(Duration::from_secs(9))
        .result("worked", "reported");
    let leaves = Leaves::none()
        .with("named", "from-the-leaf")
        .bound("carried", slow.clone())
        .completed(
            &[
                run("named", Some("from-the-run")),
                run("carried", Some("from-the-run")),
                run("filed", None),
            ],
            |effect| Ok(format!("leaves/{effect}")),
        )?;

    assert_eq!(leaves.of("named"), Some(&Leaf::command("from-the-leaf")));
    assert_eq!(
        leaves.of("carried"),
        Some(&Leaf {
            command: Some("from-the-run".to_string()),
            ..slow
        })
    );
    assert_eq!(leaves.of("filed"), Some(&Leaf::command("leaves/filed")));
    assert_eq!(
        leaves.effects().collect::<Vec<_>>(),
        ["carried", "filed", "named"]
    );
    Ok(())
}

/// **`LOOM-leaf`.** An effect with no command from the leaf or the run is
/// `file`'s to find, and `file`'s error is the error.
#[test]
fn looms_leaf_completed_says_what_file_says() {
    let completed = Leaves::none()
        .bound("bare", Leaf::unnamed())
        .completed(&[run("ran", Some("true"))], |effect| {
            Err(format!("{effect} has no command"))
        });

    assert_eq!(completed, Err("bare has no command".to_string()));
}

/// What `file` finds for a state's command: the files `check` and `lint`
/// in the leaves folder, as the host would run each.
fn filed(line: &str) -> Option<String> {
    ["check", "lint"]
        .contains(&line)
        .then(|| format!("leaves/{line}"))
}

/// **`LOOM-command`.** A state's command is first looked up as a name in
/// the leaves the host was given: their command, with their limit.
#[test]
fn looms_command_line_named_by_the_host_runs_the_hosts_command() {
    let slow = Leaf::command("scripts/check --all").limited(Duration::from_secs(9));
    let leaves = Leaves::none().bound("check", slow.clone());

    assert_eq!(leaves.for_line("check", filed), slow);
}

/// **`LOOM-command`.** A line the host names no command for is next the
/// file `leaves/<line>`, with the limit the host gives for the name, else
/// [`DEFAULT_LIMIT`].
#[test]
fn looms_command_line_named_by_a_file_runs_the_file() {
    let slow = Leaf::unnamed().limited(Duration::from_secs(9));
    let leaves = Leaves::none().bound("lint", slow);

    assert_eq!(
        leaves.for_line("lint", filed),
        Leaf::command("leaves/lint").limited(Duration::from_secs(9))
    );
    assert_eq!(
        leaves.for_line("check", filed),
        Leaf::command("leaves/check")
    );
    assert_eq!(leaves.for_line("check", filed).limit, DEFAULT_LIMIT);
}

/// **`LOOM-command`.** A line neither the host nor a file names is run as
/// a command line, and one that is no name is never looked for as a file:
/// `./check` and `check --all` are lines, whatever is in the folder.
#[test]
fn looms_command_line_named_by_nothing_is_run_as_written() {
    let limited = Leaf::unnamed().limited(Duration::from_secs(2));
    let leaves = Leaves::none().bound("exit 3", limited);
    let everything = |line: &str| Some(format!("leaves/{line}"));

    assert_eq!(
        Leaves::none().for_line("build", filed),
        Leaf::command("build")
    );
    for line in ["./check", "check --all", "..", ".", "", "a\tb"] {
        assert_eq!(
            Leaves::none().for_line(line, everything),
            Leaf::command(line)
        );
    }
    assert_eq!(
        leaves.for_line("exit 3", everything),
        Leaf::command("exit 3").limited(Duration::from_secs(2))
    );
}

/// **`LOOM-leaf`.** A written leaf with no limit has [`DEFAULT_LIMIT`] and
/// binds no result; one with a key it does not know does not parse, and
/// the error names `results`.
#[test]
fn looms_leaf_written_with_no_limit_has_the_default() -> Result<(), serde_json::Error> {
    let written: WrittenLeaf = serde_json::from_str(r#"{ "command": "scripts/work" }"#)?;
    assert_eq!(written.leaf(), Leaf::command("scripts/work"));
    assert_eq!(Leaf::command("x").limit, DEFAULT_LIMIT);

    let limited: WrittenLeaf =
        serde_json::from_str(r#"{ "limit": "10m", "results": { "worked": "reported" } }"#)?;
    assert_eq!(
        limited.leaf(),
        Leaf::unnamed()
            .limited(Duration::from_secs(600))
            .result("worked", "reported")
    );

    let old = serde_json::from_str::<WrittenLeaf>(r#"{ "command": "x", "done": "worked" }"#);
    let error = old.err().map(|error| error.to_string()).unwrap_or_default();
    assert!(error.contains("results"), "{error}");
    assert!(serde_json::from_str::<WrittenLeaf>(r#"{ "limit": "soon" }"#).is_err());
    Ok(())
}

/// **`LOOM-host`.** A key the document does not know is an error, with the
/// key named and the keys there are listed: at the top, and in a leaf. A
/// leaf of a kind there is not yet, `http`, is such a key. So is a value of
/// the wrong kind, and a length of time that is not one.
#[test]
fn looms_host_document_unknown_keys_are_errors_that_name_them() {
    let cases = [
        (
            r#"{ "loom": "dev", "prot": 3000 }"#,
            "unknown field `prot`, expected one of `loom`, `port`, `listen`, `posted`, `upstreams`, `notify`, `data`, `poll`, `leaves`",
        ),
        (
            r#"{ "loom": "dev", "upstream": {} }"#,
            "unknown field `upstream`",
        ),
        // **`LOOM-entry`.** An upstream is an address with what it is asked
        // for: a list of addresses binds nothing, and is not read.
        (
            r#"{ "loom": "dev", "upstreams": ["http://127.0.0.1:3001"] }"#,
            "invalid type",
        ),
        (
            r#"{ "upstreams": { "http://127.0.0.1:3001": "returned" } }"#,
            "invalid type",
        ),
        (r#"{ "posted": ["work-item"] }"#, "invalid type"),
        (
            r#"{ "leaves": { "work": { "command": "cat", "timeout": "1m" } } }"#,
            "unknown field `timeout`, expected one of `command`, `limit`, `results`",
        ),
        // A leaf's `done` and `failed` are gone, and the error says what
        // stands in their place.
        (
            r#"{ "leaves": { "work": { "command": "cat", "done": "reported" } } }"#,
            "unknown field `done`, expected one of `command`, `limit`, `results`",
        ),
        (
            r#"{ "leaves": { "work": { "command": "cat", "failed": "failed" } } }"#,
            "unknown field `failed`, expected one of `command`, `limit`, `results`",
        ),
        (
            r#"{ "leaves": { "work": { "command": "cat", "results": ["worked"] } } }"#,
            "invalid type",
        ),
        (
            r#"{ "leaves": { "work": { "http": "http://127.0.0.1:9" } } }"#,
            "unknown field `http`",
        ),
        (
            r#"{ "leaves": { "work": "scripts/work" } }"#,
            "invalid type",
        ),
        (r#"{ "port": "3000" }"#, "invalid type"),
        (r#"{ "port": 70000 }"#, "invalid value"),
        (r#"{ "poll": 1000 }"#, "invalid type"),
        (r#"{ "poll": "often" }"#, "a length of time"),
        (r#"{ "poll": "often" }"#, "or \"off\""),
        (r#"{ "notify": "http://127.0.0.1:1" }"#, "invalid type"),
        (
            r#"{ "leaves": { "work": { "command": "cat", "limit": "10" } } }"#,
            "a length of time",
        ),
        (r#"{ "loom": "dev""#, "EOF"),
    ];

    for (document, says) in cases {
        let error = HostDocument::from_json(document)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{document}: {error:?}");
    }
}
