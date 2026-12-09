//! What every host is told: a leaf, the leaves, and the default limit.
//!
//! **`LOOM-leaf`** / **`LOOM-entry`.** Both hosts read these, so what one
//! host makes of a leaf the other makes of it too.

use std::time::Duration;

use loom_engine::construct::{Binding, Run};
use loom_engine::host::{DEFAULT_LIMIT, Leaf, Leaves, WrittenLeaf};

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
