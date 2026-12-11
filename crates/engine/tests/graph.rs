//! Decision 0026, item 24.4: a draft is drawn as Mermaid's
//! `stateDiagram-v2`, read from the draft and never written back.
//!
//! No spec id names the drawing yet; each test names the decision and the
//! item. The drawing is made in the engine, as a function of the draft, with
//! no IO, so every caller draws the same thing.

use std::error::Error;

use stoe_core::{Expr, Op};
use stoe_engine::construct::ConstructionError;
use stoe_engine::define::Definition;
use stoe_engine::graph::mermaid;

type TestResult = Result<(), Box<dyn Error>>;

/// The dev example, as it is checked in.
const DEV: &str = include_str!("../../../examples/definitions/dev.json");

/// The first line of every drawing.
const HEAD: &str = "stateDiagram-v2\n";

fn drawn(draft: &str) -> Result<String, Box<dyn Error>> {
    let definition = Definition::from_json(draft)?;
    mermaid(&definition).map_err(|faults| format!("{faults:?}").into())
}

/// Decision 0026, item 24.4: the dev example is drawn exactly so. The start
/// has an edge from `[*]`, each way out is an edge labelled as the draft
/// writes it, each state with no way out has an edge to `[*]`, and each
/// state with a command says its verb and its command (decision 0028).
#[test]
fn graph_0026_24_4_draws_the_dev_example_exactly() -> TestResult {
    let expected = format!(
        "{HEAD}    queued : take work
    checking : run check
    [*] --> queued
    queued --> checking: completed
    queued --> failed: failed
    queued --> abandoned: after 30m
    checking --> done: completed
    checking --> rejected: failed
    done --> [*]
    failed --> [*]
    abandoned --> [*]
    rejected --> [*]
"
    );
    assert_eq!(drawn(DEV)?, expected);
    Ok(())
}

/// Decision 0026, item 24.4: every kind of way out is labelled as the draft
/// writes it: `completed` and `failed`, each with its `when` if it has one,
/// `when` with its condition as written, `otherwise`, `after` with its time,
/// and a plain `go` with no label. Each state with a command says its verb,
/// `query`, `take` or `run`, and its command (decision 0028).
#[test]
fn graph_0026_24_4_labels_each_kind_of_way_out() -> TestResult {
    let draft = r#"{
      "weavecode": 1,
      "start": "proposed",
      "state": {
        "proposed": { "move": [
          { "when": { "ge": ["votes", 3] }, "go": "chosen" },
          { "after": "1h", "go": "dropped" }
        ] },
        "chosen": {
          "query": "count",
          "move": [
            { "completed": "reading", "when": { "ge": ["announced_to", 1] } },
            { "completed": "unread" },
            { "failed": "dropped", "when": { "field": "gone" } },
            { "failed": "unread" },
            { "after": "5m", "go": "dropped" }
          ]
        },
        "unread": { "move": [
          { "when": { "field": "again" }, "go": "proposed" },
          { "otherwise": "dropped" }
        ] },
        "reading": { "take": "read", "move": [{ "completed": "read" }, { "failed": "unread" }] },
        "read": { "move": [{ "go": "shelved" }] }
      }
    }"#;
    let expected = format!(
        "{HEAD}    chosen : query count
    reading : take read
    [*] --> proposed
    proposed --> chosen: when {{#34;ge#34;#58;[#34;votes#34;,3]}}
    proposed --> dropped: after 1h
    chosen --> reading: completed when {{#34;ge#34;#58;[#34;announced_to#34;,1]}}
    chosen --> unread: completed
    chosen --> dropped: failed when {{#34;field#34;#58;#34;gone#34;}}
    chosen --> unread: failed
    chosen --> dropped: after 5m
    unread --> proposed: when {{#34;field#34;#58;#34;again#34;}}
    unread --> dropped: otherwise
    reading --> read: completed
    reading --> unread: failed
    read --> shelved
    dropped --> [*]
    shelved --> [*]
"
    );
    assert_eq!(drawn(draft)?, expected);
    Ok(())
}

/// Decision 0026, item 24.4: the start is drawn first, then the states in
/// the order the draft writes them, then each state only a way out goes to,
/// in the order the ways out are written.
#[test]
fn graph_0026_24_4_draws_the_start_first_then_the_order_written() -> TestResult {
    let draft = r#"{
      "weavecode": 1,
      "start": "c",
      "state": {
        "a": { "move": [{ "go": "b" }] },
        "c": { "move": [{ "go": "a" }, { "otherwise": "z" }] }
      }
    }"#;
    // `c`'s second way out is never taken, so the draft has a fault: the
    // order is shown with a draft that has none.
    assert!(drawn(draft).is_err());
    let draft = r#"{
      "weavecode": 1,
      "start": "c",
      "state": {
        "a": { "move": [{ "go": "b" }] },
        "c": { "move": [{ "when": { "field": "x" }, "go": "z" }, { "go": "a" }] }
      }
    }"#;
    let expected = format!(
        "{HEAD}    [*] --> c
    c --> z: when {{#34;field#34;#58;#34;x#34;}}
    c --> a: otherwise
    a --> b
    b --> [*]
    z --> [*]
"
    );
    assert_eq!(drawn(draft)?, expected);
    Ok(())
}

/// Decision 0026, item 24.4: the drawing is the same every time for the same
/// draft, and the same for the draft as the definition writes it back.
#[test]
fn graph_0026_24_4_is_the_same_every_time() -> TestResult {
    let definition = Definition::from_json(DEV)?;
    let first = mermaid(&definition).map_err(|faults| format!("{faults:?}"))?;
    let again = mermaid(&definition).map_err(|faults| format!("{faults:?}"))?;
    let written_back = drawn(&definition.to_json())?;
    assert_eq!(first, again);
    assert_eq!(first, written_back);
    Ok(())
}

/// Decision 0026, item 24.4: a state whose name Mermaid would misread (a
/// dash, a space, a quote, one of its own words, or a word that makes
/// Mermaid rewrite the line) is drawn under an id of its own, `_` and its
/// place in the drawing, with its name as its label. What Mermaid reads in
/// a label (`:`, `;`, `#`, quotes, `%`, `<`, `>`, `&`, a backtick, a new
/// line) is written as Mermaid's entity code, `#58;`, which it draws as
/// the character.
#[test]
fn graph_0026_24_4_escapes_what_mermaid_would_misread() -> TestResult {
    let draft = r#"{
      "weavecode": 1,
      "start": "in-review",
      "state": {
        "in-review": { "run": "review; echo #1", "move": [
          { "completed": "end" },
          { "failed": "say \"no\"; again" }
        ] },
        "end": {},
        "say \"no\"; again": { "move": [
          { "when": { "eq": ["note", "50% <b>#1</b> & `x`:\nok"] }, "go": "end" },
          { "otherwise": "lifestyle" }
        ] },
        "lifestyle": { "move": [{ "go": "Plain_1" }] }
      }
    }"#;
    let expected = format!(
        "{HEAD}    state \"in-review\" as _0
    state \"end\" as _1
    state \"say #34;no#34;#59; again\" as _2
    state \"lifestyle\" as _3
    _0 : run review#59; echo #35;1
    [*] --> _0
    _0 --> _1: completed
    _0 --> _2: failed
    _1 --> [*]
    _2 --> _1: when {{#34;eq#34;#58;[#34;note#34;,#34;50#37; #60;b#62;#35;1#60;/b#62; #38; #96;x#96;#58;\\nok#34;]}}
    _2 --> _3: otherwise
    _3 --> Plain_1
    Plain_1 --> [*]
"
    );
    assert_eq!(drawn(draft)?, expected);
    Ok(())
}

/// Decision 0028: a command written as a list, the program and each
/// argument, is drawn as the draft writes it, as JSON.
#[test]
fn graph_0028_draws_a_command_written_as_a_list_as_json() -> TestResult {
    let draft = r#"{
      "weavecode": 1,
      "start": "checking",
      "state": { "checking": { "run": ["./check", "--strict"], "move": [{ "completed": "done" }] } }
    }"#;
    let expected = format!(
        "{HEAD}    checking : run [#34;./check#34;,#34;--strict#34;]
    [*] --> checking
    checking --> done: completed
    done --> [*]
"
    );
    assert_eq!(drawn(draft)?, expected);
    Ok(())
}

/// Decision 0026, item 24.4: a new line in a state's name, which a draft can
/// hold as `\n`, is written as its entity code, so the label stays on its
/// line.
#[test]
fn graph_0026_24_4_keeps_a_name_on_its_line() -> TestResult {
    let draft = r#"{ "weavecode": 1, "start": "two\nlines", "state": { "two\nlines": { "move": [{ "go": "b" }] } } }"#;
    let drawing = drawn(draft)?;
    assert!(
        drawing.contains("    state \"two#10;lines\" as _0\n"),
        "{drawing}"
    );
    Ok(())
}

/// Decision 0026, item 24.4: a draft with faults is not drawn: every fault
/// building it finds is said instead, the same the host refuses it for.
#[test]
fn graph_0026_24_4_does_not_draw_a_draft_with_faults() -> TestResult {
    let draft = r#"{
      "weavecode": 1,
      "start": "nowhere",
      "state": {
        "a": { "move": [{ "go": "b" }, { "otherwise": "c" }] },
        "b": { "move": [{ "completed": "a" }] }
      }
    }"#;
    let definition = Definition::from_json(draft)?;
    let faults = mermaid(&definition).err().ok_or("drawn")?;
    assert_eq!(
        faults,
        vec![
            ConstructionError::DeadWayOut {
                row: 1,
                state: "a".to_string(),
                to: "c".to_string(),
            },
            ConstructionError::UnknownStart {
                state: "nowhere".to_string(),
            },
            ConstructionError::NoCommand {
                row: 2,
                state: "b".to_string(),
                to: "a".to_string(),
            },
        ]
    );
    let draft =
        r#"{ "weavecode": 1, "start": "b", "state": { "b": { "move": [{ "completed": "a" }] } } }"#;
    let definition = Definition::from_json(draft)?;
    let faults = mermaid(&definition).err().ok_or("drawn")?;
    assert_eq!(
        faults,
        vec![ConstructionError::NoCommand {
            row: 0,
            state: "b".to_string(),
            to: "a".to_string(),
        }]
    );
    Ok(())
}

/// Decision 0026, item 24.4: a definition built in Rust whose condition
/// cannot be written as a draft, a value on the left of a comparison, is
/// still drawn, its edge labelled `when` alone.
#[test]
fn graph_0026_24_4_labels_a_condition_that_cannot_be_written_when() -> TestResult {
    let definition: Definition = Definition::new()
        .start("a")
        .state("a")
        .when(Expr::compare(Op::Eq, Expr::literal(1), Expr::field("x")))
        .go("b")
        .into();
    let drawing = mermaid(&definition).map_err(|faults| format!("{faults:?}"))?;
    assert!(drawing.contains("    a --> b: when\n"), "{drawing}");
    Ok(())
}
