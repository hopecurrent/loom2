//! Decision 0026, items 24.4, 24.17 and 24.18: a weave is drawn as
//! Mermaid's `stateDiagram-v2`, read from the weave and never written
//! back, to be read by a person, every state and every way out.
//!
//! No spec id names the drawing yet; each test names the decision and the
//! item. The drawing is made in `stol-tools`, as a function of the weave,
//! with no IO, so every caller draws the same thing. The drawings of whole
//! weaves are kept as fixtures: the design loop's weave, as the owner was
//! shown it on 2026-12-11 and rewritten for weavecode version 0.1, and the dev
//! example's drawing, in `crates/engine/tests/fixtures/`, where the
//! server's tests read them too; the other examples' drawings beside this
//! file, in `fixtures/`.

use std::error::Error;

use stol_core::{Expr, Op};
use stol_engine::construct::ConstructionError;
use stol_engine::define::Weave;
use stol_tools::graph::{Drawing, mermaid};

type TestResult = Result<(), Box<dyn Error>>;

/// The dev example, as it is checked in.
const DEV: &str = include_str!("../../../examples/weaves/dev.stol.json");

/// The design loop's weave: 22 states, a ladder of reading states each with
/// a state to wait in, and 13 ways out on failure to three dead ends.
const DESIGN_LOOP: &str = include_str!("../../engine/tests/fixtures/design-loop.stol.json");

/// The first lines of every drawing.
const HEAD: &str = "stateDiagram-v2\n    direction TB\n";

fn drawn(weave: &str) -> Result<String, Box<dyn Error>> {
    let weave = Weave::from_json(weave)?;
    mermaid(&weave).map_err(|faults| format!("{faults:?}").into())
}

/// The label of the one way out of a weave whose start `a` goes to `b`
/// when `condition` holds, and to `c` otherwise.
fn label_of(condition: &str) -> Result<String, Box<dyn Error>> {
    let weave = format!(
        r#"{{ "weavecode": 0.1, "start": "a", "state": {{ "a": {{ "move": [
          {{ "when": {condition}, "go": "b" }}, {{ "go": "c" }}
        ] }} }} }}"#
    );
    let drawing = drawn(&weave)?;
    let line = drawing
        .lines()
        .find_map(|line| line.strip_prefix("    a --> b: "))
        .ok_or_else(|| format!("no label in {drawing}"))?;
    Ok(line.to_string())
}

/// Each label of `drawing`: what follows `: ` on an edge's line.
fn labels(drawing: &str) -> Vec<&str> {
    drawing
        .lines()
        .filter(|line| line.contains(" --> "))
        .filter_map(|line| line.split_once(": ").map(|(_, label)| label))
        .collect()
}

/// Decision 0026, items 24.17 and 24.18: the design loop's weave is drawn
/// exactly so: every state and every way out, the three dead ends and the
/// 13 ways out on failure to them among them, the main path first, every
/// label short.
#[test]
fn graph_0026_24_18_draws_the_design_loop_whole() -> TestResult {
    assert_eq!(
        drawn(DESIGN_LOOP)?,
        include_str!("../../engine/tests/fixtures/design-loop.mmd")
    );
    Ok(())
}

/// Decision 0026, item 24.17: no label of the drawing of the design loop
/// is JSON or holds an escape, and none is longer than 30 characters.
#[test]
fn graph_0026_24_17_no_label_is_json() -> TestResult {
    let drawing = drawn(DESIGN_LOOP)?;
    for label in labels(&drawing) {
        assert!(!label.contains("#34;"), "{label}");
        assert!(!label.contains('{'), "{label}");
        assert!(label.chars().count() <= 30, "{label}");
    }
    for line in drawing.lines().filter(|line| line.contains(" : ")) {
        assert!(!line.contains("#34;") && !line.contains('['), "{line}");
    }
    Ok(())
}

/// Decision 0026, item 24.17: each example weave is drawn exactly so.
#[test]
fn graph_0026_24_17_draws_each_example() -> TestResult {
    assert_eq!(
        drawn(DEV)?,
        include_str!("../../engine/tests/fixtures/dev.mmd")
    );
    assert_eq!(
        drawn(include_str!("../../../examples/intake/intake.stol.json"))?,
        include_str!("fixtures/intake.mmd")
    );
    assert_eq!(
        drawn(include_str!("../../../examples/issues/issues.stol.json"))?,
        include_str!("fixtures/issues.mmd")
    );
    Ok(())
}

/// Decision 0026, items 24.4 and 24.17: every kind of way out has a short
/// label: none for a `completed` or `go` with no condition, `otherwise`
/// included; `failed`, with its condition after a comma when it has one;
/// the condition said for a `completed` or a `when`; `after` and its time.
/// A state with a command says it under its name, after `take` or `query`
/// for those verbs (decision 0028).
#[test]
fn graph_0026_24_17_labels_each_kind_of_way_out() -> TestResult {
    let weave = r#"{
      "weavecode": 0.1,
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
            { "failed": "dropped", "when": { "eq": ["gone", true] } },
            { "failed": "unread" },
            { "after": "5m", "go": "dropped" }
          ]
        },
        "unread": { "move": [
          { "when": { "eq": ["again", true] }, "go": "proposed" },
          { "otherwise": "dropped" }
        ] },
        "reading": { "take": "read", "move": [{ "completed": "read" }, { "failed": "unread" }] },
        "read": { "run": "shelve", "move": [{ "completed": "shelved" }] }
      }
    }"#;
    let expected = format!(
        "{HEAD}    chosen : query count
    reading : take read
    read : shelve
    [*] --> proposed
    proposed --> chosen: votes at least 3
    proposed --> dropped: after 1h
    chosen --> reading: announced_to at least 1
    chosen --> unread
    chosen --> dropped: failed, gone
    chosen --> unread: failed
    chosen --> dropped: after 5m
    unread --> proposed: again
    unread --> dropped
    reading --> read
    reading --> unread: failed
    read --> shelved
    dropped --> [*]
    shelved --> [*]
"
    );
    assert_eq!(drawn(weave)?, expected);
    Ok(())
}

/// Item 24.17: a field equal to a string is drawn as the string.
#[test]
fn graph_0026_24_17_says_eq_a_string_as_the_string() -> TestResult {
    assert_eq!(label_of(r#"{ "eq": ["result", "refused"] }"#)?, "refused");
    Ok(())
}

/// Item 24.17: `ne` a string is `not` and the string.
#[test]
fn graph_0026_24_17_says_ne_a_string_after_not() -> TestResult {
    assert_eq!(
        label_of(r#"{ "ne": ["result", "refused"] }"#)?,
        "not refused"
    );
    Ok(())
}

/// Item 24.17: equal to `true` is the field's name, to `false` `not` and its
/// name; `ne` says the opposite.
#[test]
fn graph_0026_24_17_says_a_flag_by_its_name() -> TestResult {
    assert_eq!(label_of(r#"{ "eq": ["passed", true] }"#)?, "passed");
    assert_eq!(label_of(r#"{ "eq": ["passed", false] }"#)?, "not passed");
    assert_eq!(label_of(r#"{ "ne": ["passed", true] }"#)?, "not passed");
    assert_eq!(label_of(r#"{ "ne": ["passed", false] }"#)?, "passed");
    Ok(())
}

/// Item 24.17: equal to `null` is `no` and the name; `ne` `null` is `has`.
#[test]
fn graph_0026_24_17_says_null_as_no_or_has() -> TestResult {
    assert_eq!(label_of(r#"{ "eq": ["owner", null] }"#)?, "no owner");
    assert_eq!(label_of(r#"{ "ne": ["owner", null] }"#)?, "has owner");
    Ok(())
}

/// Item 24.17: equal to the empty string is `is empty`; `ne` it `is not
/// empty`.
#[test]
fn graph_0026_24_17_says_the_empty_string_as_empty() -> TestResult {
    assert_eq!(label_of(r#"{ "eq": ["note", ""] }"#)?, "note is empty");
    assert_eq!(label_of(r#"{ "ne": ["note", ""] }"#)?, "note is not empty");
    Ok(())
}

/// Item 24.17: equal to a number is the field, `is` and the number; `ne`
/// `is not`.
#[test]
fn graph_0026_24_17_says_eq_a_number_with_is() -> TestResult {
    assert_eq!(label_of(r#"{ "eq": ["round", 3] }"#)?, "round is 3");
    assert_eq!(label_of(r#"{ "ne": ["round", 2.5] }"#)?, "round is not 2.5");
    Ok(())
}

/// Item 24.17: each ordering comparison says its two sides with words
/// between, never a symbol.
#[test]
fn graph_0026_24_17_says_each_ordering_in_words() -> TestResult {
    assert_eq!(label_of(r#"{ "lt": ["size", 3] }"#)?, "size under 3");
    assert_eq!(label_of(r#"{ "le": ["size", 3] }"#)?, "size at most 3");
    assert_eq!(label_of(r#"{ "gt": ["size", 3] }"#)?, "size over 3");
    assert_eq!(label_of(r#"{ "ge": ["size", 3] }"#)?, "size at least 3");
    assert_eq!(label_of(r#"{ "lt": ["name", "m"] }"#)?, "name under m");
    Ok(())
}

/// Item 24.17: a field compared to another field, or to what a `query`
/// brought back, says both names.
#[test]
fn graph_0026_24_17_says_two_fields_by_name() -> TestResult {
    assert_eq!(
        label_of(r#"{ "ge": ["size", { "field": "limit" }] }"#)?,
        "size at least limit"
    );
    assert_eq!(
        label_of(r#"{ "eq": ["size", { "field": "limit" }] }"#)?,
        "size is limit"
    );
    assert_eq!(
        label_of(r#"{ "ne": ["open", { "query": "open" }] }"#)?,
        "open is not open"
    );
    Ok(())
}

/// Item 24.17: what a `query` brought back is said by its name, as a field
/// is.
#[test]
fn graph_0026_24_17_says_a_query_by_its_name() -> TestResult {
    assert_eq!(
        label_of(r#"{ "eq": [{ "query": "passed" }, true] }"#)?,
        "passed"
    );
    assert_eq!(
        label_of(r#"{ "gt": [{ "query": "open" }, 0] }"#)?,
        "open over 0"
    );
    Ok(())
}

/// Item 24.17: a value that is a list or an object is said as `…`.
#[test]
fn graph_0026_24_17_says_a_list_or_an_object_as_an_ellipsis() -> TestResult {
    assert_eq!(label_of(r#"{ "eq": ["tags", ["a", "b"]] }"#)?, "tags is …");
    assert_eq!(label_of(r#"{ "ne": ["at", { "x": 1 }] }"#)?, "at is not …");
    Ok(())
}

/// Item 24.17: `all` says its parts with `and` between, `any` with `or`.
#[test]
fn graph_0026_24_17_says_all_and_any_with_and_and_or() -> TestResult {
    assert_eq!(
        label_of(r#"{ "all": [{ "eq": ["verdict", "comments"] }, { "ge": ["round", 3] }] }"#)?,
        "comments and round at least 3"
    );
    assert_eq!(
        label_of(r#"{ "any": [{ "eq": ["result", "a"] }, { "eq": ["result", "b"] }] }"#)?,
        "a or b"
    );
    assert_eq!(label_of(r#"{ "all": [{ "eq": ["result", "a"] }] }"#)?, "a");
    Ok(())
}

/// Item 24.17: an `all` or an `any` with no part is `always` or `never`.
#[test]
fn graph_0026_24_17_says_an_empty_all_and_any() -> TestResult {
    assert_eq!(label_of(r#"{ "all": [] }"#)?, "always");
    assert_eq!(label_of(r#"{ "any": [] }"#)?, "never");
    Ok(())
}

/// Item 24.17: an `all` inside an `any`, or an `any` inside an `all`, is in
/// brackets.
#[test]
fn graph_0026_24_17_brackets_an_all_inside_an_any() -> TestResult {
    assert_eq!(
        label_of(
            r#"{ "any": [{ "eq": ["x", "a"] }, { "all": [{ "eq": ["y", true] }, { "eq": ["z", true] }] }] }"#
        )?,
        "a or (y and z)"
    );
    Ok(())
}

/// Item 24.17: `not` says `not` and what it holds, in brackets when that is
/// an `all` or an `any`.
#[test]
fn graph_0026_24_17_says_not_before_what_it_holds() -> TestResult {
    assert_eq!(
        label_of(r#"{ "not": { "eq": ["result", "refused"] } }"#)?,
        "not refused"
    );
    assert_eq!(
        label_of(r#"{ "not": { "any": [{ "eq": ["x", "a"] }, { "eq": ["x", "b"] }] } }"#)?,
        "not (a or b)"
    );
    Ok(())
}

/// Item 24.17: a label longer than 30 characters is cut to 30, the last of
/// them `…`; a command's line too.
#[test]
fn graph_0026_24_17_cuts_a_long_label() -> TestResult {
    let label = label_of(r#"{ "eq": ["result", "a reason far too long to be drawn whole"] }"#)?;
    assert_eq!(label, "a reason far too long to be d…");
    assert_eq!(label.chars().count(), 30);
    let weave = r#"{ "weavecode": 0.1, "start": "a", "state": { "a": {
      "take": ["cargo", "nextest", "run", "--workspace", "--all-features"],
      "move": [{ "completed": "b" }]
    } } }"#;
    assert!(
        drawn(weave)?.contains("    a : take cargo nextest run --work…\n"),
        "{}",
        drawn(weave)?
    );
    Ok(())
}

/// Item 24.17: the main path is drawn first: from the start, each state's
/// way out with no condition, until a state is met again; then the other
/// states in the order the weave writes them, and each state's other ways
/// out in the order written.
#[test]
fn graph_0026_24_17_draws_the_main_path_first() -> TestResult {
    let weave = r#"{
      "weavecode": 0.1,
      "start": "c",
      "state": {
        "side": { "move": [{ "go": "c" }] },
        "a": { "move": [{ "when": { "eq": ["back", true] }, "go": "c" }, { "go": "b" }] },
        "c": { "move": [{ "when": { "eq": ["x", "y"] }, "go": "side" }, { "go": "a" }] },
        "b": { "move": [{ "go": "c" }] }
      }
    }"#;
    let expected = format!(
        "{HEAD}    [*] --> c
    c --> a
    a --> b
    c --> side: y
    a --> c: back
    b --> c
    side --> c
"
    );
    assert_eq!(drawn(weave)?, expected);
    Ok(())
}

/// Item 24.18: every state is drawn and every way out is an arrow: a dead
/// end reached only by `failed`, `broken`, a state nothing reaches whose
/// only way out is `failed`, `c`, and a start that is itself a dead end.
/// Nothing is listed in a box of its own.
#[test]
fn graph_0026_24_18_draws_every_state_and_every_way_out() -> TestResult {
    let weave = r#"{
      "weavecode": 0.1,
      "start": "a",
      "state": {
        "a": { "run": "x", "move": [{ "completed": "b" }, { "failed": "broken" }] },
        "b": { "run": "y", "move": [{ "completed": "done" }, { "failed": "lost" }] },
        "c": { "run": "z", "move": [{ "failed": "broken" }] },
        "d": { "run": "w", "move": [{ "completed": "lost" }, { "failed": "broken" }] }
      }
    }"#;
    let expected = format!(
        "{HEAD}    a : x
    b : y
    c : z
    d : w
    [*] --> a
    a --> b
    b --> done
    a --> broken: failed
    b --> lost: failed
    c --> broken: failed
    d --> lost
    d --> broken: failed
    done --> [*]
    broken --> [*]
    lost --> [*]
"
    );
    assert_eq!(drawn(weave)?, expected);

    let weave = r#"{
      "weavecode": 0.1,
      "start": "a",
      "state": { "a": {}, "b": { "run": "x", "move": [{ "failed": "a" }] } }
    }"#;
    let expected = format!(
        "{HEAD}    b : x
    [*] --> a
    b --> a: failed
    a --> [*]
"
    );
    assert_eq!(drawn(weave)?, expected);
    Ok(())
}

/// Item 24.18: the drawing says which of its edges are the main path's:
/// the first of them, one fewer than the states the path goes through.
#[test]
fn graph_0026_24_18_says_which_edges_are_the_main_path() -> TestResult {
    let weave = Weave::from_json(DESIGN_LOOP)?;
    let drawing = Drawing::of(&weave).map_err(|faults| format!("{faults:?}"))?;
    assert_eq!(drawing.main, 8);
    let path: Vec<&str> = drawing
        .edges
        .iter()
        .take(drawing.main)
        .filter_map(|edge| drawing.states.get(edge.to))
        .map(|state| state.name.as_str())
        .collect();
    assert_eq!(
        path,
        [
            "reading-issue",
            "reading-guidelines",
            "reading-code",
            "clean",
            "awaiting-ci",
            "escaped",
            "keeping-escape",
            "reported"
        ]
    );
    assert_eq!(drawing.states.len(), 22);
    Ok(())
}

/// Decision 0026, item 24.4: the drawing is the same every time for the same
/// weave, and the same for the weave as it is written back.
#[test]
fn graph_0026_24_4_is_the_same_every_time() -> TestResult {
    let weave = Weave::from_json(DESIGN_LOOP)?;
    let first = mermaid(&weave).map_err(|faults| format!("{faults:?}"))?;
    let again = mermaid(&weave).map_err(|faults| format!("{faults:?}"))?;
    let written_back = drawn(&weave.to_json())?;
    assert_eq!(first, again);
    assert_eq!(first, written_back);
    Ok(())
}

/// Decision 0026, items 24.4 and 24.17: a state whose name Mermaid would
/// misread is drawn under an id of its own, with its name as its label: its
/// runs of letters and digits joined by `_`, or `_` and its place in
/// the drawing when that is taken or misread too (one of Mermaid's words, or
/// a word that makes Mermaid rewrite the line). What Mermaid reads in a
/// label (`:`, `;`, `#`, quotes, `%`, `<`, `>`, `&`, a backtick, a new
/// line) is written as Mermaid's entity code, `#58;`, which it draws as the
/// character.
#[test]
fn graph_0026_24_4_escapes_what_mermaid_would_misread() -> TestResult {
    let weave = r#"{
      "weavecode": 0.1,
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
        "lifestyle": { "move": [{ "go": "in_review" }] },
        "in_review": { "move": [{ "go": "end" }] }
      }
    }"#;
    let expected = format!(
        "{HEAD}    state \"in-review\" as _0
    state \"end\" as _1
    state \"say #34;no#34;#59; again\" as say_no_again
    state \"lifestyle\" as _3
    _0 : review#59; echo #35;1
    [*] --> _0
    _0 --> _1
    _0 --> say_no_again: failed
    say_no_again --> _1: 50#37; #60;b#62;#35;1#60;/b#62; #38; #96;x#96;#58;#10;ok
    say_no_again --> _3
    _3 --> in_review
    in_review --> _1
    _1 --> [*]
"
    );
    assert_eq!(drawn(weave)?, expected);
    Ok(())
}

/// Item 24.17: a command written as a list, the program and each argument,
/// is drawn as its words, never as JSON.
#[test]
fn graph_0026_24_17_draws_a_command_written_as_a_list_as_its_words() -> TestResult {
    let weave = r#"{
      "weavecode": 0.1,
      "start": "checking",
      "state": { "checking": { "run": ["./check", "--strict"], "move": [{ "completed": "done" }] } }
    }"#;
    let expected = format!(
        "{HEAD}    checking : ./check --strict
    [*] --> checking
    checking --> done
    done --> [*]
"
    );
    assert_eq!(drawn(weave)?, expected);
    Ok(())
}

/// Decision 0026, item 24.4: a new line in a state's name, which a weave can
/// hold as `\n`, is written as its entity code, so the label stays on its
/// line.
#[test]
fn graph_0026_24_4_keeps_a_name_on_its_line() -> TestResult {
    let weave = r#"{ "weavecode": 0.1, "start": "two\nlines", "state": { "two\nlines": { "move": [{ "go": "b" }] } } }"#;
    let drawing = drawn(weave)?;
    assert!(
        drawing.contains("    state \"two#10;lines\" as two_lines\n"),
        "{drawing}"
    );
    Ok(())
}

/// Decision 0026, item 24.4: a weave with faults is not drawn: every fault
/// building it finds is said instead, the same the host refuses it for.
#[test]
fn graph_0026_24_4_does_not_draw_a_weave_with_faults() -> TestResult {
    let weave = r#"{
      "weavecode": 0.1,
      "start": "nowhere",
      "state": {
        "a": { "move": [{ "go": "b" }, { "otherwise": "c" }] },
        "b": { "move": [{ "completed": "a" }] }
      }
    }"#;
    let weave = Weave::from_json(weave)?;
    let faults = mermaid(&weave).err().ok_or("drawn")?;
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
    let weave = r#"{ "weavecode": 0.1, "start": "b", "state": { "b": { "move": [{ "completed": "a" }] } } }"#;
    let weave = Weave::from_json(weave)?;
    let faults = mermaid(&weave).err().ok_or("drawn")?;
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

/// Item 24.17: a weave built in Rust whose condition cannot be written as a
/// weave, a value on the left of a comparison, is still drawn, the value
/// said as itself.
#[test]
fn graph_0026_24_17_says_a_value_on_the_left_as_itself() -> TestResult {
    let weave: Weave = Weave::new()
        .start("a")
        .state("a")
        .when(Expr::compare(Op::Eq, Expr::literal(1), Expr::field("x")))
        .go("b")
        .into();
    let drawing = mermaid(&weave).map_err(|faults| format!("{faults:?}"))?;
    assert!(drawing.contains("    a --> b: 1 is x\n"), "{drawing}");
    Ok(())
}
