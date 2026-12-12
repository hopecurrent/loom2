//! **`STOL-say`.** What a weave says (decision 0046): a name defined once
//! under `says` at its top, said by a way out that names it with `say`.
//! `event`, which decision 0039 wrote in both places, is refused in words
//! that say what to write.

use std::error::Error;

use serde_json::Value;
use stol_engine::construct::{ConstructionError, StolParts};
use stol_engine::define::Weave;

type TestResult = Result<(), Box<dyn Error>>;

/// Why `json` is not read, as the reader says it.
fn unread(json: &str) -> Result<String, String> {
    match Weave::from_json(json) {
        Ok(_) => Err(format!("{json} was read")),
        Err(error) => Ok(error.to_string()),
    }
}

/// **`STOL-say`.** The weave decision 0046, point 5, writes is read and
/// built: each way out says the name it names, and what it says carries
/// the fields `says` defines for that name.
#[test]
fn stol_say_the_weave_of_decision_0046_is_read() -> TestResult {
    let weave = Weave::from_json(
        r#"{
  "weavecode": 0.1,
  "says": { "answered": ["model", "usage"], "refused": ["reason"] },
  "start": "asking",
  "state": {
    "asking": {
      "take": "ask",
      "move": [
        { "completed": "done",   "say": "answered" },
        { "failed":    "broken", "say": "refused" }
      ]
    },
    "done": {}, "broken": {}
  }
}"#,
    )?;
    let said: Vec<Option<&str>> = weave.ways_out("asking").map(|way| way.say()).collect();
    assert_eq!(said, [Some("answered"), Some("refused")]);
    let parts: StolParts<Value> = weave
        .parts("asking")
        .map_err(|errors| format!("{errors:?}"))?;
    let carry = &parts.carry;
    assert!(carry.fields.is_empty(), "no trace is named");
    let ways: Vec<(&str, Vec<&str>)> = carry
        .ways
        .iter()
        .flatten()
        .map(|say| {
            (
                say.name.as_str(),
                say.fields.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        ways,
        [
            ("answered", vec!["model", "usage"]),
            ("refused", vec!["reason"])
        ]
    );
    Ok(())
}

/// **`STOL-say`** / **`STOL-carry`.** `says.trace` names the fields every
/// event of the trace carries: it is the stol's to say, and no way out's.
#[test]
fn stol_say_trace_names_what_the_six_carry() -> TestResult {
    let weave = Weave::new()
        .says("trace", ["repo", "issue"])
        .start("a")
        .state("a")
        .go("b")
        .into();
    let parts: StolParts<Value> =
        Weave::parts(weave, "a").map_err(|errors| format!("{errors:?}"))?;
    assert_eq!(parts.carry.fields, ["repo", "issue"]);
    assert_eq!(parts.carry.ways, [None]);
    Ok(())
}

/// **`STOL-say`.** A way out that says a name `says` does not define, or
/// says `trace`, which the stol says itself, is a fault of the weave, each
/// at its row; a weave that defines a name no way out says is not.
#[test]
fn stol_say_a_name_not_defined_is_a_fault() {
    let weave: Weave = Weave::new()
        .says("answered", ["model"])
        .says("unsaid", Vec::<String>::new())
        .start("a")
        .state("a")
        .when(stol_core::Expr::field("x"))
        .go("b")
        .say("answerd")
        .otherwise("c")
        .say("trace")
        .into();
    let errors = match weave.parts::<Value, ()>("a") {
        Ok(_) => Vec::new(),
        Err(errors) => errors,
    };
    let unknown: Vec<(usize, &str)> = errors
        .iter()
        .filter_map(|error| match error {
            ConstructionError::UnknownSay { row, say, .. } => Some((*row, say.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(unknown, [(0, "answerd"), (1, "trace")]);
    assert_eq!(errors.len(), 2, "{errors:?}");
}

/// **`STOL-say`** / **`STOL-words`.** `event`, at the top or on a way out,
/// is refused in words that say to write `says` and `say`, so a weave
/// written for decision 0039 is told what to change where it is written.
#[test]
fn stol_say_event_is_refused_in_words_that_name_say() -> TestResult {
    for json in [
        r#"{ "weavecode": 0.1, "start": "a", "event": { "fields": ["repo"] } }"#,
        r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b", "event": { "name": "n" } }] } } }"#,
    ] {
        let why = unread(json)?;
        assert!(why.contains("`event` is not read"), "{why}");
        assert!(why.contains("\"says\"") && why.contains("\"say\""), "{why}");
    }
    Ok(())
}

/// **`STOL-say`.** A name under `says` is not empty and holds no `.`, so it
/// is never read as an event's type (decision 0046, point 13); its fields
/// are a list of strings.
#[test]
fn stol_say_a_name_is_not_empty_and_holds_no_dot() -> TestResult {
    for name in ["", "stol.record.moved"] {
        let json = format!(r#"{{ "weavecode": 0.1, "start": "a", "says": {{ "{name}": [] }} }}"#);
        let why = unread(&json)?;
        assert!(
            why.contains("a name is not empty and holds no `.`"),
            "{why}"
        );
    }
    unread(r#"{ "weavecode": 0.1, "start": "a", "says": { "n": [1] } }"#)?;
    unread(
        r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b", "say": ["n"] }] } } }"#,
    )?;
    Ok(())
}

/// **`STOL-say`** / **`STOL-words`.** A weave that says is written back as
/// it is read: `says` at the top, `say` on its way out.
#[test]
fn stol_say_is_written_back_as_it_is_read() -> TestResult {
    let json = r#"{ "weavecode": 0.1, "start": "a", "says": { "n": ["x"] }, "state": { "a": { "move": [{ "go": "b", "say": "n" }] } } }"#;
    let weave = Weave::from_json(json)?;
    let written: Value = serde_json::from_str(&weave.to_json())?;
    assert_eq!(written, serde_json::from_str::<Value>(json)?);
    assert_eq!(Weave::from_json(&weave.to_json())?, weave);
    Ok(())
}
