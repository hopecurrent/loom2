//! What every host is told: a leaf, the leaves, the default limit, and
//! the threading.
//!
//! **`STOL-leaf`** / **`STOL-host`.** Both hosts read
//! these, so what one host makes of a leaf or a document the other makes
//! of it too.

use std::time::Duration;

use stol_engine::Line;
use stol_host::event::LOG_KEEP;
use stol_host::threading::{DEFAULT_LIMIT, Leaf, Leaves, Settled, Threading, WrittenLeaf};

/// **`STOL-leaf`.** The first leaf given for an effect is the one kept,
/// however it is given, and an effect no leaf was given for has none.
#[test]
fn stol_leaf_given_twice_keeps_the_first() {
    let quick = Leaf::command("true").limited(Duration::from_secs(5));
    let leaves = Leaves::none()
        .with("ask", "cat")
        .with("ask", "false")
        .bound("tell", quick.clone())
        .bound("tell", Leaf::command("false"));

    assert_eq!(leaves.of("ask"), Some(&Leaf::command("cat")));
    assert_eq!(leaves.of("tell"), Some(&quick));
    assert_eq!(leaves.of("shout"), None);
    assert_eq!(leaves.names().collect::<Vec<_>>(), ["ask", "tell"]);
    assert_eq!(Leaves::default(), Leaves::none());

    let collected = Leaves::from_iter([
        ("tell".to_string(), quick.clone()),
        ("tell".to_string(), Leaf::command("false")),
    ]);
    assert_eq!(collected.of("tell"), Some(&quick));
}

/// What `file` finds for a state's command: the files `check` and `lint`
/// in the leaves folder, as the host would run each.
fn filed(line: &str) -> Option<String> {
    ["check", "lint"]
        .contains(&line)
        .then(|| format!("leaves/{line}"))
}

/// **`STOL-command`.** A state's command is first looked up as a name in
/// the leaves the host was given: their command, with their limit.
#[test]
fn stol_command_line_named_by_the_host_runs_the_hosts_command() {
    let slow = Leaf::command("scripts/check --all").limited(Duration::from_secs(9));
    let leaves = Leaves::none().bound("check", slow.clone());

    assert_eq!(leaves.for_line("check", filed), slow);
}

/// **`STOL-command`.** A line the host names no command for is next the
/// file `leaves/<line>`, with the limit the host gives for the name, else
/// [`DEFAULT_LIMIT`].
#[test]
fn stol_command_line_named_by_a_file_runs_the_file() {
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

/// **`STOL-command`.** A line neither the host nor a file names is run as
/// a command line, and one that is no name is never looked for as a file:
/// `./check` and `check --all` are lines, whatever is in the folder.
#[test]
fn stol_command_line_named_by_nothing_is_run_as_written() {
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

/// **`STOL-leaf`.** A written leaf with no limit has [`DEFAULT_LIMIT`];
/// one that writes only a limit names no command. One with a key it does
/// not know does not parse, and the error names the keys a leaf has: a
/// leaf's `done` and its `results` are gone.
#[test]
fn stol_leaf_written_with_no_limit_has_the_default() -> Result<(), serde_json::Error> {
    let written: WrittenLeaf = serde_json::from_str(r#"{ "command": "scripts/work" }"#)?;
    assert_eq!(written.leaf(), Leaf::command("scripts/work"));
    assert_eq!(Leaf::command("x").limit, DEFAULT_LIMIT);

    let limited: WrittenLeaf = serde_json::from_str(r#"{ "limit": "10m" }"#)?;
    assert_eq!(
        limited.leaf(),
        Leaf::unnamed().limited(Duration::from_secs(600))
    );

    for old in [
        r#"{ "command": "x", "done": "worked" }"#,
        r#"{ "command": "x", "results": { "worked": "reported" } }"#,
    ] {
        let error = serde_json::from_str::<WrittenLeaf>(old).err();
        let error = error.map(|error| error.to_string()).unwrap_or_default();
        assert!(error.contains("expected `command` or `limit`"), "{error}");
    }
    assert!(serde_json::from_str::<WrittenLeaf>(r#"{ "limit": "soon" }"#).is_err());
    Ok(())
}

/// **`STOL-host`.** A key the document does not know is an error, with the
/// key named and the keys there are listed: at the top, and in a leaf. A
/// leaf of a kind there is not yet, `http`, is such a key, and so are
/// `notify`, which named downstreams to notify, and `upstreams` and
/// `poll`, which named upstreams to poll and how often: none is polled.
/// So is `posted`, which bound a record type to a state (**`STOL-entry`**):
/// a record is placed where it is sent, or at the start. So is a value of
/// the wrong kind, and a length of time that is not one.
#[test]
fn stol_threading_unknown_keys_are_errors_that_name_them() {
    let cases = [
        (
            r#"{ "weave": "dev", "prot": 3000 }"#,
            "unknown field `prot`, expected one of `weave`, `port`, `listen`, `data`, `leaves`",
        ),
        (
            r#"{ "weave": "dev", "upstream": {} }"#,
            "unknown field `upstream`",
        ),
        (
            r#"{ "weave": "dev", "upstreams": { "http://127.0.0.1:3001": { "lease": "queued" } } }"#,
            "unknown field `upstreams`, expected one of `weave`, `port`, `listen`, `data`, `leaves`",
        ),
        (
            r#"{ "posted": { "work-item": "queued" } }"#,
            "unknown field `posted`, expected one of `weave`, `port`, `listen`, `data`, `leaves`",
        ),
        (
            r#"{ "leaves": { "work": { "command": "cat", "timeout": "1m" } } }"#,
            "unknown field `timeout`, expected `command` or `limit`",
        ),
        // A leaf's `done`, `failed` and `results` are gone, and the error
        // says the keys a leaf has.
        (
            r#"{ "leaves": { "work": { "command": "cat", "done": "reported" } } }"#,
            "unknown field `done`, expected `command` or `limit`",
        ),
        (
            r#"{ "leaves": { "work": { "command": "cat", "failed": "failed" } } }"#,
            "unknown field `failed`, expected `command` or `limit`",
        ),
        (
            r#"{ "leaves": { "work": { "command": "cat", "results": { "worked": "reported" } } } }"#,
            "unknown field `results`, expected `command` or `limit`",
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
        (r#"{ "poll": "off" }"#, "unknown field `poll`"),
        (r#"{ "poll": "1s" }"#, "unknown field `poll`"),
        (
            r#"{ "notify": ["http://127.0.0.1:1"] }"#,
            "unknown field `notify`, expected one of `weave`, `port`, `listen`, `data`, `leaves`",
        ),
        (
            r#"{ "leaves": { "work": { "command": "cat", "limit": "10" } } }"#,
            "a length of time",
        ),
        (r#"{ "weave": "dev""#, "EOF"),
    ];

    for (document, says) in cases {
        let error = Threading::from_json(document)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{document}: {error:?}");
    }
}

/// Every key a threading is read with, in the order the error lists them.
/// A key added to the threading is added here.
const KEYS: &str = "`weave`, `port`, `listen`, `data`, `leaves`, `token`, `adapters`, `log_keep`, `image`, `variables`, `loom`, `draft`, `$schema`";

/// **`STOL-host`** (decision 0025, item 23.9). A word a threading does not
/// have is a read error that names the word and lists every key that is
/// read, and none more: the list ends where the error says where it is.
/// A word inside the token's `{ "env": … }` is refused the same way.
#[test]
fn stol_host_threading_unknown_word_names_it_and_every_key_read() {
    let error = Threading::from_json(r#"{ "port": 0, "adaptors": [] }"#)
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    let says = format!("unknown field `adaptors`, expected one of {KEYS} at line 1");
    assert!(error.starts_with(&says), "{error}");

    let error = Threading::from_json(r#"{ "token": { "env": "T", "value": "x" } }"#)
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(
        error.contains("unknown field `value`, expected `env`"),
        "{error}"
    );
}

/// Decision 0025, point 5. A threading's `log_keep` is a size: a whole
/// number and `b`, `kb` or `mb`, a kilobyte 1024 bytes. Left out, it is
/// 8 KB, [`LOG_KEEP`]; laid over another threading, the one that says it
/// stands. Anything else is a read error that says which forms are read.
#[test]
fn decision_0025_log_keep_is_a_size_and_8kb_unsaid() -> Result<(), serde_json::Error> {
    let keep = |json: &str| Threading::from_json(json).map(|document| document.log_keep());
    assert_eq!(keep(r#"{ "log_keep": "8kb" }"#)?, 8 * 1024);
    assert_eq!(keep(r#"{ "log_keep": "512b" }"#)?, 512);
    assert_eq!(keep(r#"{ "log_keep": "1mb" }"#)?, 1024 * 1024);
    assert_eq!(keep("{}")?, LOG_KEEP);
    assert_eq!(LOG_KEEP, 8 * 1024);

    let said = Threading::from_json(r#"{ "log_keep": "2kb" }"#)?;
    assert_eq!(said.clone().over(Threading::default()).log_keep(), 2048);
    assert_eq!(Threading::default().over(said).log_keep(), 2048);

    for wrong in [r#""8 KB""#, r#""8""#, r#""kb""#, r#""8gb""#] {
        let error = Threading::from_json(&format!(r#"{{ "log_keep": {wrong} }}"#))
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(
            error.contains(r#"a size is a whole number and b, kb or mb, as in "8kb""#),
            "{wrong}: {error}"
        );
    }
    assert!(Threading::from_json(r#"{ "log_keep": 8192 }"#).is_err());
    Ok(())
}

/// Decision 0031, point 4. A threading's `variables` is a list of
/// variables' names, a letter or `_` and then letters, digits and `_`;
/// anything else is a read error that says which. Left out, it is none;
/// laid over another threading, the one that lists some stands.
#[test]
fn decision_0031_point_4_variables_are_names_and_the_one_listing_stands()
-> Result<(), serde_json::Error> {
    let names = |json: &str| Threading::from_json(json).map(|document| document.variables);
    assert_eq!(names("{}")?, Vec::<String>::new());
    assert_eq!(
        names(r#"{ "variables": ["CLICKHOUSE_LOOM_URL", "_k", "a1"] }"#)?,
        ["CLICKHOUSE_LOOM_URL", "_k", "a1"]
    );
    for bad in ["9A", "A-B", "A B", "É", ""] {
        let json = format!(r#"{{ "variables": ["OK", {bad:?}] }}"#);
        let error = names(&json)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(
            error.contains(&format!("{bad:?} is not a variable's name")),
            "{bad}: {error}"
        );
    }

    let listed = Threading::from_json(r#"{ "variables": ["A"] }"#)?;
    let other = Threading::from_json(r#"{ "variables": ["B"] }"#)?;
    assert_eq!(Threading::default().over(listed.clone()).variables, ["A"]);
    assert_eq!(listed.clone().over(Threading::default()).variables, ["A"]);
    assert_eq!(listed.over(other).variables, ["A"]);
    Ok(())
}

/// **`STOL-host`**, decision 0032. A threading may say `"$schema"` at the
/// top, a string: it is read and set aside, and the threading is the one
/// without it. Any other value, `null` too, is a read error at its line
/// and column; in a leaf or the token it is a key not known there.
#[test]
fn decision_0032_a_threading_may_say_its_schema() -> Result<(), serde_json::Error> {
    let with = Threading::from_json(
        r#"{ "$schema": "https://example.com/threading.schema.json", "weave": "w.json", "port": 3000 }"#,
    )?;
    assert_eq!(
        with,
        Threading::from_json(r#"{ "weave": "w.json", "port": 3000 }"#)?
    );
    assert_eq!(with.schema, None);

    for (document, says) in [
        (
            "{ \"weave\": \"w.json\",\n  \"$schema\": 3 }",
            "invalid type: integer `3`, expected a string at line 2 column 14",
        ),
        (
            "{ \"$schema\": null }",
            "invalid type: null, expected a string at line 1 column 17",
        ),
        (
            r#"{ "leaves": { "work": { "$schema": "s" } } }"#,
            "unknown field `$schema`, expected `command` or `limit`",
        ),
        (
            r#"{ "token": { "env": "T", "$schema": "s" } }"#,
            "unknown field `$schema`, expected `env`",
        ),
    ] {
        let error = Threading::from_json(document)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(says), "{document}: {error:?}");
    }
    Ok(())
}

/// **`STOL-command`.** A state's command is found as it is run, by one
/// function every host calls (`Leaves::found`): a string as `for_line`
/// finds it, a file quoted as one word for `sh -c`; a list's first item
/// looked up as a string is, the rest its arguments, never handed to a
/// shell; the limit that of the leaf for the line or the first item.
#[test]
fn stol_command_a_line_and_a_list_are_found_as_they_are_run() {
    let slow = Duration::from_secs(9);
    let leaves = Leaves::none()
        .bound("check", Leaf::command("scripts/check").limited(slow))
        .bound("lint", Leaf::unnamed().limited(slow));
    let quoted = |name: &str| Some(format!("it's/{name}"));
    let list = |items: &[&str]| Line::List(items.iter().map(ToString::to_string).collect());

    assert_eq!(
        leaves.found(Line::String("check".to_string()), filed),
        (Line::String("scripts/check".to_string()), slow)
    );
    assert_eq!(
        leaves.found(Line::String("lint".to_string()), quoted),
        (Line::String("'it'\\''s/lint'".to_string()), slow)
    );
    assert_eq!(
        leaves.found(Line::String("./run".to_string()), filed),
        (Line::String("./run".to_string()), DEFAULT_LIMIT)
    );
    assert_eq!(
        leaves.found(list(&["check", "a b", "$c"]), filed),
        (
            list(&["sh", "-c", "scripts/check \"$@\"", "check", "a b", "$c"]),
            slow
        )
    );
    assert_eq!(
        leaves.found(list(&["lint", "a b"]), quoted),
        (list(&["it's/lint", "a b"]), slow)
    );
    assert_eq!(
        leaves.found(list(&["build", "x"]), filed),
        (list(&["build", "x"]), DEFAULT_LIMIT)
    );
    assert_eq!(leaves.found(list(&[]), filed), (list(&[]), DEFAULT_LIMIT));
}

/// **Decision 0025, point 2; decision 0031, point 2.** An adapter is
/// settled once, for every host (finding 122): its address and each
/// header's value read by `lookup`. A variable not set is an error naming
/// the adapter as `label` does; the settled adapter's `Debug` names each
/// header and no value, and an address read from a variable by its name.
#[test]
fn decision_0025_an_adapter_is_settled_once_and_its_debug_says_no_value()
-> Result<(), serde_json::Error> {
    let threading = Threading::from_json(
        r#"{ "adapters": [
            { "url": "https://example.test/in?key=q", "headers": { "X-Key": { "env": "KEY" }, "X-Open": "o" }, "hears": ["trace"] },
            { "url": { "env": "HOOK_URL" }, "hears": ["stol.record.moved"] },
            { "command": "adapters/append-to-file", "hears": ["trace"] }
        ] }"#,
    )?;
    let lookup = |name: &str| match name {
        "KEY" => Some("s3cret".to_string()),
        "HOOK_URL" => Some("https://hidden.test/?q=1".to_string()),
        _ => None,
    };
    let settled: Vec<Settled> = threading
        .adapters
        .iter()
        .cloned()
        .map(|adapter| adapter.settle(lookup))
        .collect::<Result<_, _>>()
        .unwrap_or_default();
    assert_eq!(settled.len(), 3);
    assert_eq!(settled[0].url(), Some("https://example.test/in?key=q"));
    assert_eq!(
        settled[0].headers(),
        [
            ("X-Key".to_string(), "s3cret".to_string()),
            ("X-Open".to_string(), "o".to_string())
        ]
    );
    assert_eq!(settled[0].read_from(), None);
    assert_eq!(settled[1].url(), Some("https://hidden.test/?q=1"));
    assert_eq!(settled[1].read_from(), Some("HOOK_URL"));
    assert_eq!(settled[2].url(), None);
    assert!(settled[2].headers().is_empty());
    assert_eq!(settled[2].written(), &threading.adapters[2]);

    let shown = format!("{settled:?}");
    assert!(
        shown.contains("X-Key") && shown.contains("$HOOK_URL"),
        "{shown}"
    );
    for value in ["s3cret", "hidden.test", "key=q"] {
        assert!(!shown.contains(value), "{shown}");
    }

    let unset: Vec<String> = threading
        .adapters
        .into_iter()
        .filter_map(|adapter| adapter.settle(|_| None).err())
        .collect();
    assert_eq!(
        unset,
        [
            "adapter https://example.test/in: the environment variable KEY is not set, and the header X-Key is read from it",
            "adapter $HOOK_URL: the environment variable HOOK_URL is not set, and the address is read from it"
        ]
    );
    Ok(())
}
