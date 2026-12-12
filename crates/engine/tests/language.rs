//! This file holds the language to decision 0019, point 1: weavecode has
//! four parts, and nothing else is a word of it. The words are those of
//! decision 0020, point 10, written as decision 0021 says, and the
//! statement of decision 0046, `say`, with `says`, which defines what it
//! may say: a fifth part. `event`, `name` and `fields`, which decision 0039
//! added, are words no longer.
//!
//! **`STOL-words`** / **`STOL-guard`** / **`STOL-construct`.** Weavecode is
//! written as JSON, the only form a host reads; the Rust calls in
//! `stol_engine::define` mirror it, for tests. A weave that uses every
//! word, written with the Rust calls, is the same weave read from
//! JSON, is written back the same, and builds. The keys the JSON form reads
//! are exactly the words, and so are the Rust calls, listed here by hand:
//! a call added without a key, or a key without a call, fails it.

use std::collections::BTreeSet;
use std::error::Error;

use serde_json::Value;
use stol_core::{Expr, Op};
use stol_engine::construct::{Stol, StolParts};
use stol_engine::define::{Weave, minutes};

type TestResult = Result<(), Box<dyn Error>>;

/// The words of the language, part by part (decision 0020, point 10).
const WORDS: [(&str, &[&str]); 5] = [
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
    ("statement", &["says", "say"]),
];

/// Each word, and the Rust calls that write it. `move` is the list of ways
/// out a state holds: every call on an open state writes into it.
const CALLS: [(&str, &[&str]); 24] = [
    ("start", &["Weave::start", "State::start"]),
    ("state", &["Weave::state", "State::state", "Exit::state"]),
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
    ("says", &["Weave::says"]),
    ("say", &["State::say", "Exit::say"]),
];

/// Words that were the language's and are not (decisions 0019, 0020 and
/// 0046).
const NOT_WORDS: [&str; 12] = [
    "define",
    "gate",
    "unless",
    "named",
    "subset",
    "prefixed",
    "now",
    "since_entered",
    "value",
    "event",
    "name",
    "fields",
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

/// A weave that uses every word, written with the Rust calls.
#[rustfmt::skip]
fn every_word() -> Weave {
    let ruled = Expr::compare(Op::Eq, Expr::field("ruling"), Expr::literal("yes"))
        .and(Expr::negate(compare(Op::Eq, "kind", "draft")))
        .and(Expr::Any(vec![
            compare(Op::Ne, "size", 0),
            compare(Op::Lt, "size", 10),
            compare(Op::Le, "size", Value::Null),
            compare(Op::Gt, "size", 1),
        ]));
    Weave::new()
        .start("received")
        .says("trace", ["size", "kind"])
        .says("built", ["ruling"])
        .says("refused", Vec::<String>::new())
        .state("received")
            .run("./validate --strict")
            .completed("checking").when(compare(Op::Ge, "size", 3))
            .completed("building").say("built")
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
            .otherwise("refused").say("refused")
        .state("building")
            .take("./build")
        .state("refused")
        .state("stale")
        .into()
}

/// The same weave, as JSON, in the order it is written.
const EVERY_WORD: &str = r#"{
    "weavecode": 0.1,
    "start": "received",
    "says": { "built": ["ruling"], "refused": [], "trace": ["size", "kind"] },
    "state": {
        "received": {
            "run": "./validate --strict",
            "move": [
                { "completed": "checking", "when": { "ge": ["size", 3] } },
                { "completed": "building", "say": "built" },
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
                { "otherwise": "refused", "say": "refused" }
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

/// Every key of every object in `value`, but the names of the states and
/// the names under `says`, which are the weave's own.
fn keys(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (key, inner) in fields {
                found.insert(key.clone());
                if key == "says" {
                    continue;
                }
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
    let error = Weave::from_json(json)
        .err()
        .map(|error| error.to_string())
        .ok_or_else(|| format!("{json} was read"))?;
    let list = error
        .split_once("expected one of ")
        .or_else(|| error.split_once("exactly one of "))
        // A place with one key: "expected `name`".
        .or_else(|| error.split_once("expected "))
        .map(|(_, list)| list)
        .ok_or_else(|| format!("no list in {error:?}"))?;
    let list = list.split(" at line").next().unwrap_or(list);
    // Two keys are written "`name` or `fields`".
    Ok(list
        .split(", ")
        .flat_map(|keys| keys.split(" or "))
        .map(|key| key.trim_matches('`').to_string())
        .collect())
}

/// Whether a weave that writes `json` is read.
fn read(json: &str) -> bool {
    Weave::from_json(json).is_ok()
}

/// **`STOL-words`** / **`STOL-construct`.** A weave that uses every
/// word, written with the Rust calls, is equal to the same weave read
/// from JSON, is written back the same, and builds.
#[test]
fn stol_words_every_word_written_in_rust_is_the_json_form() -> TestResult {
    let built = every_word();
    let read = Weave::from_json(EVERY_WORD)?;
    assert_eq!(read, built);
    assert_eq!(
        serde_json::from_str::<Value>(&built.to_json())?,
        every_word_json()?
    );
    assert_eq!(Weave::from_json(&built.to_json())?, built);

    let mut parts: StolParts<Value> = built
        .parts("language")
        .map_err(|errors| format!("{errors:?}"))?;
    parts.manifest.endpoint = "http://language.test".to_string();
    let stol = Stol::new(parts).map_err(|errors| format!("{errors:?}"))?;
    assert_eq!(stol.start(), "received");
    Ok(())
}

/// **`STOL-words`** / **`STOL-guard`.** The weave that uses every word
/// writes exactly the words, and `weavecode` at the top: no key of its JSON
/// is anything else, and every word is one of its keys.
#[test]
fn stol_words_the_json_form_writes_exactly_the_words() -> TestResult {
    let mut found = BTreeSet::new();
    keys(&every_word_json()?, &mut found);
    // The version line at the top is written, and is not a word of the
    // language (decision 0025, point 12).
    assert!(found.remove("weavecode"), "weavecode is not written");

    let words: BTreeSet<String> = words().into_iter().map(str::to_string).collect();
    assert_eq!(found, words);
    Ok(())
}

/// **`STOL-words`** / **`STOL-guard`.** The keys the reader reads, at each
/// place a key is written, are exactly the words, and `weavecode` and
/// `$schema` at the top, which say the version and the schema and are no
/// words. A key it knows only to refuse, as written before decision 0018,
/// 0020 or 0023, is not read.
#[test]
fn stol_words_the_reader_reads_exactly_the_words() -> TestResult {
    let places = [
        r#"{ "weavecode": 0.1, "start": "a", "x": 1 }"#,
        r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "x": 1 } } }"#,
        r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b", "x": 1 }] } } }"#,
        r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "when": { "x": 1 }, "go": "b" }] } } }"#,
    ];
    // At each place, the keys known only to be refused, each with a
    // weave that writes it there.
    let refused: [&[(&str, &str)]; 4] = [
        &[
            ("loom", r#"{ "loom": "a" }"#),
            ("entries", r#"{ "entries": ["a"] }"#),
            ("states", r#"{ "states": [] }"#),
            (
                "event",
                r#"{ "weavecode": 0.1, "start": "a", "event": { "fields": [] } }"#,
            ),
        ],
        &[],
        &[
            (
                "run",
                r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b", "run": "x" }] } } }"#,
            ),
            (
                "passed",
                r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "run": "x", "move": [{ "passed": "b" }] } } }"#,
            ),
            (
                "event",
                r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b", "event": { "name": "n" } }] } } }"#,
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
        read(r#"{ "weavecode": 0.1, "start": "a" }"#),
        "weavecode is not read"
    );
    // `$schema` at the top is where an editor finds the weave's JSON
    // Schema (decision 0032): read and set aside, and no word either.
    assert!(reads.remove("$schema"), "$schema is not listed");
    assert!(
        read(r#"{ "$schema": "weavecode.schema.json", "weavecode": 0.1, "start": "a" }"#),
        "$schema is not read"
    );

    let words: BTreeSet<String> = words().into_iter().map(str::to_string).collect();
    assert_eq!(reads, words);
    Ok(())
}

/// **`STOL-words`.** The Rust calls are the same words: each word has a
/// call, and each call listed is for a word.
#[test]
fn stol_words_the_rust_calls_are_the_words() {
    let called: BTreeSet<&str> = CALLS.iter().map(|(word, _)| *word).collect();
    assert_eq!(called, words());
    assert!(CALLS.iter().all(|(_, calls)| !calls.is_empty()));
}

/// **`STOL-words`** / **`STOL-guard`.** A word the language no longer has
/// is not read, wherever it would be written.
#[test]
fn stol_words_a_word_set_aside_is_not_read() {
    for word in NOT_WORDS {
        let places = [
            format!(r#"{{ "weavecode": 0.1, "start": "a", "{word}": "x" }}"#),
            format!(
                r#"{{ "weavecode": 0.1, "start": "a", "state": {{ "a": {{ "{word}": "x" }} }} }}"#
            ),
            format!(
                r#"{{ "weavecode": 0.1, "start": "a", "state": {{ "a": {{ "move": [{{ "go": "b", "{word}": "x" }}] }} }} }}"#
            ),
            format!(
                r#"{{ "weavecode": 0.1, "start": "a", "state": {{ "a": {{ "move": [{{ "when": {{ "{word}": true }}, "go": "b" }}] }} }} }}"#
            ),
        ];
        for json in places {
            assert!(!read(&json), "{json} was read");
        }
    }
}
