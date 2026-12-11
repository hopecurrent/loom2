//! This file holds the language to decision 0019, point 1: loomcode has
//! four parts, and nothing else is a word of it. The words are those of
//! decision 0020, point 10, written as decision 0021 says.
//!
//! **`LOOM-words`** / **`LOOM-guard`** / **`LOOM-construct`.** Loomcode is
//! written as JSON, the only form a host reads; the Rust calls in
//! `stoe_engine::define` mirror it, for tests. A definition that uses every
//! word, written with the Rust calls, is the same definition read from
//! JSON, is written back the same, and builds. The keys the JSON form reads
//! are exactly the words, and so are the Rust calls, listed here by hand:
//! a call added without a key, or a key without a call, fails it.

use std::collections::BTreeSet;
use std::error::Error;

use serde_json::Value;
use stoe_core::{Expr, Op};
use stoe_engine::construct::{Loom, LoomParts};
use stoe_engine::define::{Definition, minutes};

type TestResult = Result<(), Box<dyn Error>>;

/// The words of the language, part by part (decision 0020, point 10).
const WORDS: [(&str, &[&str]); 4] = [
    ("contact", &["start"]),
    (
        "movement",
        &["state", "move", "go", "when", "otherwise", "after"],
    ),
    ("commands", &["run", "take", "query", "completed", "failed"]),
    (
        "fields",
        &[
            "field", "eq", "ne", "lt", "le", "gt", "ge", "all", "any", "not",
        ],
    ),
];

/// Each word, and the Rust calls that write it. `move` is the list of ways
/// out a state holds: every call on an open state writes into it.
const CALLS: [(&str, &[&str]); 22] = [
    ("start", &["Definition::start", "State::start"]),
    (
        "state",
        &["Definition::state", "State::state", "Exit::state"],
    ),
    ("move", &["State"]),
    ("go", &["Conditioned::go", "State::go"]),
    ("when", &["State::when", "Exit::when"]),
    ("otherwise", &["State::otherwise"]),
    ("after", &["State::after", "Exit::after"]),
    ("run", &["State::run"]),
    ("take", &["State::take"]),
    ("query", &["State::query", "Expr::query"]),
    ("completed", &["State::completed", "Exit::completed"]),
    ("failed", &["State::failed", "Exit::failed"]),
    ("field", &["Expr::field"]),
    ("eq", &["Op::Eq"]),
    ("ne", &["Op::Ne"]),
    ("lt", &["Op::Lt"]),
    ("le", &["Op::Le"]),
    ("gt", &["Op::Gt"]),
    ("ge", &["Op::Ge"]),
    ("all", &["Expr::All", "Expr::and"]),
    ("any", &["Expr::Any"]),
    ("not", &["Expr::negate"]),
];

/// Words that were the language's and are not (decisions 0019 and 0020).
const NOT_WORDS: [&str; 9] = [
    "define",
    "gate",
    "unless",
    "named",
    "subset",
    "prefixed",
    "now",
    "since_entered",
    "value",
];

/// Every word of the language.
fn words() -> BTreeSet<&'static str> {
    WORDS
        .iter()
        .flat_map(|(_, words)| words.iter().copied())
        .collect()
}

/// `left` compared to the value `right` by `op`.
fn compare(op: Op, left: &str, right: impl Into<Value>) -> Expr {
    Expr::compare(op, Expr::field(left), Expr::literal(right))
}

/// A definition that uses every word, written with the Rust calls.
#[rustfmt::skip]
fn every_word() -> Definition {
    let ruled = Expr::compare(Op::Eq, Expr::field("ruling"), Expr::literal("yes"))
        .and(Expr::negate(compare(Op::Eq, "kind", "draft")))
        .and(Expr::Any(vec![
            compare(Op::Ne, "size", 0),
            compare(Op::Lt, "size", 10),
            compare(Op::Le, "size", Value::Null),
            compare(Op::Gt, "size", 1),
        ]));
    Definition::new()
        .start("received")
        .state("received")
            .run("./validate --strict")
            .completed("checking").when(compare(Op::Ge, "size", 3))
            .completed("building")
            .failed("refused")
            .after(minutes(30)).go("stale")
        .state("checking")
            .query(["./count-open", "--mine"])
            .completed("building")
                .when(Expr::compare(Op::Eq, Expr::query("open"), Expr::literal(0)))
            .completed("ruling")
        .state("ruling")
            .when(Expr::All(vec![
                ruled,
                Expr::compare(Op::Le, Expr::field("size"), Expr::field("limit")),
            ])).go("building")
            .otherwise("refused")
        .state("building")
            .take("./build")
        .state("refused")
        .state("stale")
        .into()
}

/// The same definition, as JSON, in the order it is written.
const EVERY_WORD: &str = r#"{
    "weavecode": 1,
    "start": "received",
    "state": {
        "received": {
            "run": "./validate --strict",
            "move": [
                { "completed": "checking", "when": { "ge": ["size", 3] } },
                { "completed": "building" },
                { "failed": "refused" },
                { "after": "30m", "go": "stale" }
            ]
        },
        "checking": {
            "query": ["./count-open", "--mine"],
            "move": [
                { "completed": "building", "when": { "eq": [{ "query": "open" }, 0] } },
                { "completed": "ruling" }
            ]
        },
        "ruling": {
            "move": [
                {
                    "when": { "all": [
                        { "all": [
                            { "eq": ["ruling", "yes"] },
                            { "not": { "eq": ["kind", "draft"] } },
                            { "any": [
                                { "ne": ["size", 0] },
                                { "lt": ["size", 10] },
                                { "le": ["size", null] },
                                { "gt": ["size", 1] }
                            ] }
                        ] },
                        { "le": ["size", { "field": "limit" }] }
                    ] },
                    "go": "building"
                },
                { "otherwise": "refused" }
            ]
        },
        "building": { "take": "./build" },
        "refused": {},
        "stale": {}
    }
}"#;

/// [`EVERY_WORD`], read as JSON.
fn every_word_json() -> Result<Value, serde_json::Error> {
    serde_json::from_str(EVERY_WORD)
}

/// Every key of every object in `value`, but the names of the states,
/// which are the definition's own.
fn keys(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (key, inner) in fields {
                found.insert(key.clone());
                if key == "state" {
                    for body in inner
                        .as_object()
                        .into_iter()
                        .flat_map(|states| states.values())
                    {
                        keys(body, found);
                    }
                } else {
                    keys(inner, found);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| keys(item, found)),
        _ => {}
    }
}

/// The keys the reader says it reads, when `json` has one it does not:
/// the list its error gives.
fn listed(json: &str) -> Result<Vec<String>, String> {
    let error = Definition::from_json(json)
        .err()
        .map(|error| error.to_string())
        .ok_or_else(|| format!("{json} was read"))?;
    let list = error
        .split_once("expected one of ")
        .or_else(|| error.split_once("exactly one of "))
        .map(|(_, list)| list)
        .ok_or_else(|| format!("no list in {error:?}"))?;
    let list = list.split(" at line").next().unwrap_or(list);
    Ok(list
        .split(", ")
        .map(|key| key.trim_matches('`').to_string())
        .collect())
}

/// Whether a definition that writes `json` is read.
fn read(json: &str) -> bool {
    Definition::from_json(json).is_ok()
}

/// **`LOOM-words`** / **`LOOM-construct`.** A definition that uses every
/// word, written with the Rust calls, is equal to the same definition read
/// from JSON, is written back the same, and builds.
#[test]
fn looms_words_every_word_written_in_rust_is_the_json_form() -> TestResult {
    let built = every_word();
    let read = Definition::from_json(EVERY_WORD)?;
    assert_eq!(read, built);
    assert_eq!(
        serde_json::from_str::<Value>(&built.to_json())?,
        every_word_json()?
    );
    assert_eq!(Definition::from_json(&built.to_json())?, built);

    let mut parts: LoomParts<Value> = built
        .parts("language")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://language.test".to_string();
    let loom = Loom::new(parts).map_err(|errors| format!("{errors:?}"))?;
    assert_eq!(loom.start(), "received");
    Ok(())
}

/// **`LOOM-words`** / **`LOOM-guard`.** The definition that uses every word
/// writes exactly the words, and `weavecode` at the top: no key of its JSON
/// is anything else, and every word is one of its keys.
#[test]
fn looms_words_the_json_form_writes_exactly_the_words() -> TestResult {
    let mut found = BTreeSet::new();
    keys(&every_word_json()?, &mut found);
    // The version line at the top is written, and is not a word of the
    // language (decision 0025, point 12).
    assert!(found.remove("weavecode"), "weavecode is not written");

    let words: BTreeSet<String> = words().into_iter().map(str::to_string).collect();
    assert_eq!(found, words);
    Ok(())
}

/// **`LOOM-words`** / **`LOOM-guard`.** The keys the reader reads, at each
/// place a key is written, are exactly the words, and `weavecode` at the
/// top, which says the version and is no word. A key it knows only to
/// refuse, as written before decision 0018, 0020 or 0023, is not read.
#[test]
fn looms_words_the_reader_reads_exactly_the_words() -> TestResult {
    let places = [
        r#"{ "weavecode": 1, "start": "a", "x": 1 }"#,
        r#"{ "weavecode": 1, "start": "a", "state": { "a": { "x": 1 } } }"#,
        r#"{ "weavecode": 1, "start": "a", "state": { "a": { "move": [{ "go": "b", "x": 1 }] } } }"#,
        r#"{ "weavecode": 1, "start": "a", "state": { "a": { "move": [{ "when": { "x": 1 }, "go": "b" }] } } }"#,
    ];
    // At each place, the keys known only to be refused, each with a
    // definition that writes it there.
    let refused: [&[(&str, &str)]; 4] = [
        &[
            ("loom", r#"{ "loom": "a" }"#),
            ("entries", r#"{ "entries": ["a"] }"#),
            ("states", r#"{ "states": [] }"#),
        ],
        &[],
        &[
            (
                "run",
                r#"{ "weavecode": 1, "start": "a", "state": { "a": { "move": [{ "go": "b", "run": "x" }] } } }"#,
            ),
            (
                "passed",
                r#"{ "weavecode": 1, "start": "a", "state": { "a": { "run": "x", "move": [{ "passed": "b" }] } } }"#,
            ),
        ],
        &[],
    ];

    let mut reads = BTreeSet::new();
    for (json, refused) in places.iter().zip(refused) {
        let mut here: BTreeSet<String> = listed(json)?.into_iter().collect();
        for (key, refusing) in refused {
            assert!(here.remove(*key), "{key} is not listed for {json}");
            assert!(!read(refusing), "{key} is read");
        }
        reads.extend(here);
    }
    // The version line at the top is read, and is not a word of the
    // language (decision 0025, point 12).
    assert!(reads.remove("weavecode"), "weavecode is not listed");
    assert!(
        read(r#"{ "weavecode": 1, "start": "a" }"#),
        "weavecode is not read"
    );

    let words: BTreeSet<String> = words().into_iter().map(str::to_string).collect();
    assert_eq!(reads, words);
    Ok(())
}

/// **`LOOM-words`.** The Rust calls are the same words: each word has a
/// call, and each call listed is for a word.
#[test]
fn looms_words_the_rust_calls_are_the_words() {
    let called: BTreeSet<&str> = CALLS.iter().map(|(word, _)| *word).collect();
    assert_eq!(called, words());
    assert!(CALLS.iter().all(|(_, calls)| !calls.is_empty()));
}

/// **`LOOM-words`** / **`LOOM-guard`.** A word the language no longer has
/// is not read, wherever it would be written.
#[test]
fn looms_words_a_word_set_aside_is_not_read() {
    for word in NOT_WORDS {
        let places = [
            format!(r#"{{ "weavecode": 1, "start": "a", "{word}": "x" }}"#),
            format!(
                r#"{{ "weavecode": 1, "start": "a", "state": {{ "a": {{ "{word}": "x" }} }} }}"#
            ),
            format!(
                r#"{{ "weavecode": 1, "start": "a", "state": {{ "a": {{ "move": [{{ "go": "b", "{word}": "x" }}] }} }} }}"#
            ),
            format!(
                r#"{{ "weavecode": 1, "start": "a", "state": {{ "a": {{ "move": [{{ "when": {{ "{word}": true }}, "go": "b" }}] }} }} }}"#
            ),
        ];
        for json in places {
            assert!(!read(&json), "{json} was read");
        }
    }
}
