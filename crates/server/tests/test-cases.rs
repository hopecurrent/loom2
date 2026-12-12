//! `stol test`, run as a process over case files (decision 0042; plan
//! item 32.1).
//!
//! **`STOL-test`.** It runs each case on the host, in process, with every
//! command ended as the case says and time passing by itself, and prints
//! each record's trace; then the ways out no case took. It exits 0 when
//! every case passed, 1 when one did not, and 2 when a case or a weave
//! cannot be read.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The weaves and the cases of `hopecurrent/refine`, as they were on
/// 2026-12-12, and what `stol test test/cases` prints of them there.
const REFINE: &str = "tests/fixtures/refine";

/// A weave whose record waits: it is nudged after an hour, and a nudge
/// that is never answered goes round for ever.
const WAITS: &str = r#"{
  "weavecode": 0.1,
  "start": "waiting",
  "state": {
    "waiting": {
      "move": [
        { "when": { "eq": ["paid", true] }, "go": "paid" },
        { "after": "1h", "go": "nudging" }
      ]
    },
    "nudging": {
      "take": ["nudge", "--kindly"],
      "move": [
        { "completed": "waiting", "when": { "eq": ["again", true] } },
        { "completed": "sorting" }
      ]
    },
    "sorting": { "move": [{ "when": { "eq": ["late", true] }, "go": "late" }, { "go": "nudged" }] },
    "paid": {},
    "late": {},
    "nudged": {}
  }
}
"#;

/// A folder in the temporary directory, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn named(name: &str) -> std::io::Result<Self> {
        let folder = format!("stol-test-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    /// Write `text` in the file `at`, from this folder.
    fn write(&self, at: &str, text: &str) -> std::io::Result<()> {
        let path = self.0.join(at);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, text)
    }

    /// A folder holding the weave `WAITS` as `waits/waits.stol.json` and
    /// each of `cases` as `cases/waits/<name>.json`.
    fn waits(name: &str, cases: &[(&str, Value)]) -> std::io::Result<Self> {
        let folder = Self::named(name)?;
        folder.write("waits/waits.stol.json", WAITS)?;
        for (case, written) in cases {
            folder.write(&format!("cases/waits/{case}.json"), &written.to_string())?;
        }
        Ok(folder)
    }

    /// `stol test <args>`, run in this folder.
    fn test(&self, args: &[&str]) -> std::io::Result<Output> {
        test_in(&self.0, args)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `stol test <args>`, run in `folder`.
fn test_in(folder: &Path, args: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_stol"))
        .arg("test")
        .args(args)
        .current_dir(folder)
        .output()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A case of `WAITS` whose one record, `r1`, is nudged once.
fn nudged_once() -> Value {
    json!({
        "why": "A record not paid within the hour is nudged.",
        "post": [{ "id": "r1" }],
        "answers": { "nudge --kindly": { "r1": [{ "set": { "nudges": 1 } }] } },
        "expect": { "r1": { "trace": ["waiting", "nudging", "sorting", "nudged"],
                            "record": { "nudges": 1 } } }
    })
}

/// **`STOL-test`.** The twenty cases of `hopecurrent/refine` all pass, each
/// record with the trace that repository's own runner printed for it over
/// a real stol, and an answer that posts records has each of them go
/// through the weave (`refine/04`, `refine/08`). The ways out no case took
/// are said for each weave.
#[test]
fn stol_test_the_refine_cases_pass_with_the_traces_its_runner_printed() -> TestResult {
    let output = test_in(Path::new(REFINE), &["test/cases"])?;

    assert_eq!(text(&output.stderr), "");
    let expected = std::fs::read_to_string(Path::new(REFINE).join("printed.txt"))?;
    assert_eq!(text(&output.stdout), expected);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(expected.matches("\nok ").count() + 1, 20);
    assert!(expected.contains(
        "        b1: sorting > splitting > split\n        b1.1: sorting > rewriting > checking > ready\n"
    ));
    Ok(())
}

/// **`STOL-test`.** A way out `after` is taken with no wait: the clock is
/// set to the time the host asked to be woken at, and the trace shows
/// where that time passed. A command written as a list is named by its
/// items with a space between.
#[test]
fn stol_test_time_passes_by_itself_and_the_trace_shows_where() -> TestResult {
    let folder = Folder::waits("after", &[("nudged", nudged_once())])?;

    let output = folder.test(&["cases"])?;

    assert_eq!(
        text(&output.stdout),
        "ok      waits/nudged: A record not paid within the hour is nudged.\n        \
         r1: waiting > +1h > nudging > sorting > nudged\n\n\
         ways out no case took, waits/waits.stol.json:\n        \
         waiting → paid (when)\n        \
         nudging → waiting (completed)\n        \
         sorting → late (when)\n\
         1 passed, 0 failed\n"
    );
    assert_eq!(output.status.code(), Some(0));
    Ok(())
}

/// **`STOL-test`.** A record that did not go where its case says is `not
/// ok`: the trace wanted is printed beside the one it made, with the
/// fields it must hold, and `stol test` exits 1. A field wanted that is an
/// object is held when each field of it is.
#[test]
fn stol_test_a_record_that_went_elsewhere_fails_its_case() -> TestResult {
    let mut wrong = nudged_once();
    wrong["expect"]["r1"]["trace"] = json!(["waiting", "paid"]);
    let mut holds = nudged_once();
    holds["answers"]["nudge --kindly"]["r1"][0]["set"] = json!({ "by": { "who": "a", "n": 1 } });
    holds["expect"]["r1"]["record"] = json!({ "by": { "who": "a" } });
    let mut lacks = holds.clone();
    lacks["expect"]["r1"]["record"] = json!({ "by": { "who": "b" } });
    let folder = Folder::waits("fails", &[("a", wrong), ("b", holds), ("c", lacks)])?;

    let output = folder.test(&["cases/waits"])?;

    let printed = text(&output.stdout);
    assert!(
        printed.contains(
            "not ok  waits/a: A record not paid within the hour is nudged.\n        \
             r1: waiting > +1h > nudging > sorting > nudged\n        \
             wanted r1: waiting > paid  holding {\"nudges\":1}\n"
        ),
        "{printed}"
    );
    assert!(printed.contains("ok      waits/b: "), "{printed}");
    assert!(printed.contains("not ok  waits/c: "), "{printed}");
    assert!(printed.ends_with("1 passed, 2 failed\n"), "{printed}");
    assert_eq!(output.status.code(), Some(1));
    Ok(())
}

/// **`STOL-test`.** A call the case has no answer left for is that case's
/// failure, said by the command's name, the call and the record; the
/// command ends as failed, and with no way out for that the record is
/// gone, which its trace says. A record a case expects that was never
/// posted is said so, and so is a command called for a record with no `id`.
#[test]
fn stol_test_a_call_with_no_answer_is_said_by_name() -> TestResult {
    let mut case = nudged_once();
    case["answers"] = json!({});
    case["expect"]["r1"] = json!({ "trace": ["waiting", "nudging"] });
    case["expect"]["r2"] = json!({ "trace": ["waiting"] });
    let mut nameless = nudged_once();
    nameless["answers"]["nudge --kindly"]["r1"][0]["set"] = json!({ "id": null, "again": true });
    nameless["expect"] = json!({});
    let folder = Folder::waits("unanswered", &[("a", case), ("b", nameless)])?;

    let output = folder.test(&["cases/waits/a.json", "cases/waits/b.json"])?;

    let printed = text(&output.stdout);
    assert!(
        printed.contains(
            "        r1: waiting > +1h > nudging (gone)\n        \
             r2: (never held)\n        \
             wanted r2: waiting\n        \
             the case has no answer 1 of `nudge --kindly` for the record r1\n"
        ),
        "{printed}"
    );
    assert!(
        printed.contains("        `nudge --kindly` was called for a record with no `id`\n"),
        "{printed}"
    );
    assert_eq!(output.status.code(), Some(1));
    Ok(())
}

/// **`STOL-test`.** A weave that goes round by `after` for ever does not
/// settle: the case fails after a fixed number of steps and says so.
#[test]
fn stol_test_a_weave_that_never_settles_fails_and_says_so() -> TestResult {
    let again: Vec<Value> = (0..600)
        .map(|_| json!({ "set": { "again": true } }))
        .collect();
    let mut case = nudged_once();
    case["answers"]["nudge --kindly"]["r1"] = json!(again);
    let folder = Folder::waits("round", &[("a", case)])?;

    let output = folder.test(&["cases"])?;

    let printed = text(&output.stdout);
    assert!(
        printed.contains("the weave did not settle within 1000 steps: a record still moves\n"),
        "{printed}"
    );
    assert_eq!(output.status.code(), Some(1));
    Ok(())
}

/// **`STOL-test`.** The ways out no case took are those of the cases run
/// together: a second case takes what the first did not. A way out is told
/// by its state, how it opens and its target. A record posted a second
/// time, by an answer, is held once; one with a number for its `id` is
/// named by it, and an `id` may hold any letter.
#[test]
fn stol_test_the_ways_out_no_case_took_are_of_every_case_run() -> TestResult {
    let paid = json!({
        "why": "A record paid is not nudged; one that is late ends late.",
        "post": [{ "id": 1, "paid": true }, { "id": "r2" }, { "id": "né" }],
        "answers": { "nudge --kindly": {
            "r2": [{ "set": { "again": true }, "post": [{ "id": 1, "paid": true }] },
                   { "set": { "again": false, "late": true } }],
            "né": [{}]
        } },
        "expect": {
            "1": { "trace": ["waiting", "paid"] },
            "r2": { "trace": ["waiting", "nudging", "waiting", "nudging", "sorting", "late"] }
        }
    });
    let folder = Folder::waits("ways", &[("a", nudged_once()), ("b", paid)])?;

    let output = folder.test(&["cases"])?;

    let printed = text(&output.stdout);
    assert!(
        printed.contains(
            "        1: waiting > paid\n        \
             r2: waiting > +1h > nudging > waiting > +1h > nudging > sorting > late\n"
        ),
        "{printed}"
    );
    assert!(
        printed
            .ends_with("\nevery way out of waits/waits.stol.json was taken\n2 passed, 0 failed\n"),
        "{printed}"
    );
    assert_eq!(output.status.code(), Some(0));
    Ok(())
}

/// **`STOL-test`.** `--json` prints the same as one object: each case with
/// its records' traces and where time passed, what was wanted of a record
/// that went elsewhere, and each weave's ways out not taken.
#[test]
fn stol_test_json_says_the_same_as_data() -> TestResult {
    let mut wrong = nudged_once();
    wrong["expect"]["r1"]["trace"] = json!(["waiting"]);
    let folder = Folder::waits("json", &[("a", nudged_once()), ("b", wrong)])?;

    let output = folder.test(&["--json", "cases"])?;

    let said: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        said["cases"][0],
        json!({
            "case": "cases/waits/a.json",
            "name": "waits/a",
            "weave": "waits/waits.stol.json",
            "why": "A record not paid within the hour is nudged.",
            "ok": true,
            "records": { "r1": {
                "trace": ["waiting", "nudging", "sorting", "nudged"],
                "waited": [null, "1h", null, null],
                "record": { "id": "r1", "nudges": 1 }
            } },
            "failures": []
        })
    );
    assert_eq!(said["cases"][1]["ok"], json!(false));
    assert_eq!(
        said["cases"][1]["records"]["r1"]["wanted"],
        json!({ "trace": ["waiting"], "record": { "nudges": 1 } })
    );
    assert_eq!(
        said["weaves"],
        json!([{ "weave": "waits/waits.stol.json", "untaken": [
            { "from": "waiting", "to": "paid", "on": "when" },
            { "from": "nudging", "to": "waiting", "on": "completed" },
            { "from": "sorting", "to": "late", "on": "when" }
        ] }])
    );
    assert_eq!(said["unread"], json!([]));
    assert_eq!((&said["passed"], &said["failed"]), (&json!(1), &json!(1)));
    assert_eq!(output.status.code(), Some(1));
    Ok(())
}

/// **`STOL-test`.** A case names its weave from its own folder; one that
/// names none has the nearest `<folder>.stol.json` in its folder or above
/// it, also when the case is named alone, from its own folder.
#[test]
fn stol_test_a_case_names_its_weave_or_it_is_found_by_the_folder() -> TestResult {
    let mut named = nudged_once();
    named["weave"] = json!("../any.json");
    let folder = Folder::named("weave")?;
    folder.write("any.json", WAITS)?;
    folder.write("somewhere/case.json", &named.to_string())?;
    folder.write("waits/waits.stol.json", WAITS)?;
    folder.write("waits/case.json", &nudged_once().to_string())?;

    let output = folder.test(&["somewhere"])?;
    let printed = text(&output.stdout);
    assert!(
        printed.contains("\nways out no case took, somewhere/../any.json:\n"),
        "{printed}"
    );
    assert_eq!(output.status.code(), Some(0));

    let alone = test_in(&folder.0.join("waits"), &["case.json"])?;
    let printed = text(&alone.stdout);
    assert!(printed.starts_with("ok      waits/case: "), "{printed}");
    assert!(
        printed.contains("\nways out no case took, ./waits.stol.json:\n"),
        "{printed}"
    );
    assert_eq!(alone.status.code(), Some(0));
    Ok(())
}

/// **`STOL-test`.** A case or a weave that cannot be read is said on
/// stderr with its file, the cases that can be read are run, and `stol
/// test` exits 2: a file that is not there, one that is not a case, a key
/// a case does not have, a record posted with no `id`, a case with no
/// weave to find, and a weave that is not there. `--json` says each under
/// `unread`.
#[test]
fn stol_test_what_cannot_be_read_is_said_and_exits_2() -> TestResult {
    let mut key = nudged_once();
    key["answer"] = json!({});
    let mut no_id = nudged_once();
    no_id["post"] = json!([{ "title": "no id" }]);
    let mut gone = nudged_once();
    gone["weave"] = json!("not-there.json");
    let cases = [
        ("good", nudged_once()),
        ("key", key),
        ("no-id", no_id),
        ("gone", gone),
    ];
    let folder = Folder::waits("unread", &cases)?;
    folder.write("cases/waits/text.json", "not JSON")?;
    folder.write("cases/lost/case.json", &nudged_once().to_string())?;

    let output = folder.test(&["cases", "cases/waits/absent.json"])?;

    let said = text(&output.stderr);
    for expected in [
        "stol: cases/lost/case.json: the case names no weave, and no lost.stol.json or \
         lost/lost.stol.json is in its folder or above it: say which with \"weave\"\n",
        "stol: cases/waits/not-there.json: No such file or directory",
        "stol: cases/waits/key.json: unknown field `answer`",
        "stol: cases/waits/no-id.json: a record posted has no `id`: {\"title\":\"no id\"}\n",
        "stol: cases/waits/text.json: expected ident at line 1 column 2\n",
        "stol: cases/waits/absent.json: No such file or directory",
    ] {
        assert!(said.contains(expected), "{expected}\n{said}");
    }
    assert!(text(&output.stdout).ends_with("1 passed, 0 failed\n"));
    assert_eq!(output.status.code(), Some(2));

    let output = folder.test(&["--json", "cases/waits/text.json"])?;
    let said: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        said["unread"],
        json!([{ "file": "cases/waits/text.json", "error": "expected ident at line 1 column 2" }])
    );
    assert_eq!(output.status.code(), Some(2));
    Ok(())
}

/// **`STOL-test`.** A weave with faults is not run: its faults are printed
/// as `stol check` prints them, its warnings after, its cases are counted
/// as not run, and `stol test` exits 1. A weave that is not JSON is a
/// fault too.
#[test]
fn stol_test_a_weave_with_faults_is_not_run() -> TestResult {
    let folder = Folder::waits("faults", &[("a", nudged_once()), ("b", nudged_once())])?;
    let faulty = WAITS
        .replace("\"go\": \"nudged\"", "\"go\": \"nowhere\"")
        .replace("\"start\": \"waiting\"", "\"start\": \"absent\"");
    folder.write("waits/waits.stol.json", &faulty)?;

    let output = folder.test(&["cases"])?;
    let checked = Command::new(env!("CARGO_BIN_EXE_stol"))
        .args(["check", "waits/waits.stol.json"])
        .current_dir(&folder.0)
        .output()?;

    assert_eq!(checked.status.code(), Some(1));
    let faults = text(&checked.stdout);
    assert!(faults.contains("warning: "), "{faults}");
    assert_eq!(
        text(&output.stdout),
        format!("{faults}\n0 passed, 0 failed, 2 not run\n")
    );
    assert_eq!(output.status.code(), Some(1));

    folder.write("waits/waits.stol.json", "{")?;
    let output = folder.test(&["cases"])?;
    assert!(text(&output.stdout).starts_with("waits/waits.stol.json:1:"));
    assert_eq!(output.status.code(), Some(1));
    Ok(())
}

/// **`STOL-test`.** A post the stol refuses fails its case, with the
/// stol's reply: here a record past two mebibytes.
#[test]
fn stol_test_a_post_refused_fails_its_case() -> TestResult {
    let mut case = nudged_once();
    case["post"] = json!([{ "id": "r1", "body": "x".repeat(2 * 1024 * 1024) }]);
    case["expect"] = json!({});
    let folder = Folder::waits("refused", &[("a", case)])?;

    let output = folder.test(&["cases"])?;

    let printed = text(&output.stdout);
    assert!(
        printed.contains("\n        a post was refused, 413: "),
        "{printed}"
    );
    assert_eq!(output.status.code(), Some(1));
    Ok(())
}

/// The weave decision 0046, point 5, writes: a question asked by `take`,
/// said `answered` or `refused`.
const ASKS: &str = r#"{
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
}
"#;

/// **`STOL-test`** / **`STOL-say`.** A case may say what was said for a
/// record, as `said` beside its trace (decision 0046, point 15): the names,
/// in order. What was said is printed after the trace; a case that wants
/// other names is `not ok`, and prints what it wanted; a case that writes
/// no `said` does not check it.
#[test]
fn stol_test_a_case_checks_what_was_said() -> TestResult {
    let case = |said: Option<Value>| {
        let mut case = json!({
            "why": "A question answered is said answered.",
            "post": [{ "id": "q1", "text": "why?" }],
            "answers": { "ask": { "q1": [{ "set": { "model": "m", "usage": { "in": 3 } } }] } },
            "expect": { "q1": { "trace": ["asking", "done"] } }
        });
        if let Some(said) = said {
            case["expect"]["q1"]["said"] = said;
        }
        case
    };
    let folder = Folder::named("said")?;
    folder.write("asks/asks.stol.json", ASKS)?;
    for (name, said) in [
        ("a", Some(json!(["answered"]))),
        ("b", Some(json!([]))),
        ("c", None),
    ] {
        folder.write(&format!("cases/asks/{name}.json"), &case(said).to_string())?;
    }

    let output = folder.test(&["cases/asks"])?;

    let printed = text(&output.stdout);
    assert!(
        printed.contains(
            "ok      asks/a: A question answered is said answered.\n        \
             q1: asking > done  said answered\n"
        ),
        "{printed}"
    );
    assert!(
        printed.contains(
            "not ok  asks/b: A question answered is said answered.\n        \
             q1: asking > done  said answered\n        \
             wanted q1: asking > done  said nothing\n"
        ),
        "{printed}"
    );
    assert!(printed.contains("ok      asks/c: "), "{printed}");
    assert!(printed.ends_with("2 passed, 1 failed\n"), "{printed}");
    assert_eq!(output.status.code(), Some(1));
    Ok(())
}
