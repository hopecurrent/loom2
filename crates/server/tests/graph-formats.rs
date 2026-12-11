//! Decision 0026, items 24.5 and 24.17: `sto graph --format dot` prints the
//! weave as Graphviz DOT and `--format svg` as SVG, each drawing what
//! Mermaid draws (decision 0028: each state's command under its name, no
//! colours; item 24.17: short labels, the dead ends reached only by
//! `failed` folded into one box, top to bottom); `--format mermaid` is the
//! default. Run as a user runs it, as a process.
//!
//! No spec id names the drawing yet; each test names the decision and the
//! item.

use std::collections::BTreeSet;
use std::error::Error;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

type TestResult = Result<(), Box<dyn Error>>;

/// The dev example, from the crate's folder.
const DEV: &str = "../../examples/weaves/dev.sto.json";

/// What every DOT drawing starts with: how a state, the start and the end
/// are drawn.
const HEAD: &str = "\
digraph {
    rankdir=TB;
    node [shape=box, style=\"rounded,filled\", fillcolor=\"white\"];
    start [shape=point, label=\"\", fillcolor=\"black\"];
    end [shape=doublecircle, label=\"\"];
";

/// A weave with each kind of way out, and a state for each verb.
const KINDS: &str = r#"{
  "weavecode": 1,
  "start": "proposed",
  "state": {
    "proposed": { "move": [
      { "when": { "ge": ["votes", 3] }, "go": "chosen" },
      { "after": "60m", "go": "dropped" }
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

/// A weave whose names and labels hold what DOT, SVG or XML would
/// misread: quotes, a backslash, `<`, `&`, a new line, a tab, a NUL; and a
/// state with a way out to itself; a command written as a list.
const ODD: &str = r#"{
  "weavecode": 1,
  "start": "in-review",
  "state": {
    "in-review": { "run": ["review", "--fast"], "move": [
      { "completed": "end" },
      { "failed": "say \"no\"; a\\b <&>" }
    ] },
    "end": {},
    "say \"no\"; a\\b <&>": { "move": [
      { "when": { "eq": ["note", "50% <b>#1</b> & `x`:\nok"] }, "go": "end" },
      { "otherwise": "two\nlines\tand\u0000nul" }
    ] },
    "two\nlines\tand\u0000nul": { "move": [
      { "when": { "field": "x" }, "go": "two\nlines\tand\u0000nul" },
      { "otherwise": "end" }
    ] }
  }
}"#;

/// A file in the temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn holding(name: &str, text: &str) -> std::io::Result<Self> {
        let file = format!("stoe-graph-formats-{}-{name}", std::process::id());
        let scratch = Self(std::env::temp_dir().join(file));
        std::fs::write(&scratch.0, text)?;
        Ok(scratch)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `sto graph <args>`, its stdin `input`, with the environment emptied
/// when `alone`, so no program outside the binary can be found. Only
/// `LLVM_PROFILE_FILE` is kept, when set: the coverage runtime reads it, not
/// `sto`, and without it an instrumented binary writes its profile into the
/// crate's folder instead of under `target/` (finding 89).
fn graph(args: &[&str], input: &str, alone: bool) -> std::io::Result<Output> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sto"));
    command.arg("graph").args(args);
    if alone {
        command.env_clear();
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
            command.env("LLVM_PROFILE_FILE", profile);
        }
    }
    let mut process = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = process.stdin.take() {
        stdin.write_all(input.as_bytes())?;
    }
    process.wait_with_output()
}

/// What `sto graph <args>` prints, when it exits 0 with nothing on
/// stderr.
fn drawn(args: &[&str], input: &str) -> Result<String, Box<dyn Error>> {
    let output = graph(args, input, false)?;
    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    Ok(String::from_utf8(output.stdout)?)
}

/// Decision 0026, item 24.5: Mermaid is the default, and `--format
/// mermaid` asks for it by name.
#[test]
fn graph_0026_24_5_draws_mermaid_unless_asked_otherwise() -> TestResult {
    let plain = drawn(&[DEV], "")?;
    assert!(plain.starts_with("stateDiagram-v2\n"), "{plain}");
    assert_eq!(drawn(&["--format", "mermaid", DEV], "")?, plain);
    Ok(())
}

/// Decision 0026, items 24.5 and 24.17: `--format dot` prints the dev
/// example as DOT, exactly: top to bottom, the same states, edges and
/// labels as Mermaid, the start from a point and each end to a double
/// circle, what each state runs on the line under its name (decision 0028),
/// and the dead ends reached only by `failed` listed in one box, one a
/// line, with no edge to them.
#[test]
fn graph_0026_24_5_prints_the_dev_example_as_dot() -> TestResult {
    let expected = format!(
        "{HEAD}    \
    s0 [label=\"queued\\ntake work\"];
    s1 [label=\"checking\\ncheck\"];
    s2 [label=\"done\"];
    s4 [label=\"abandoned\"];
    folded [label=\"failed →\\nfailed\\nrejected\"];
    start -> s0;
    s0 -> s1;
    s1 -> s2;
    s0 -> s4 [label=\"after 30m\"];
    s2 -> end;
    s4 -> end;
}}
"
    );
    assert_eq!(drawn(&["--format", "dot", DEV], "")?, expected);
    Ok(())
}

/// Decision 0026, items 24.5 and 24.17: in DOT each kind of way out is
/// labelled as Mermaid labels it (none for a `completed`, `otherwise` or
/// `go` with no condition; `failed`, with its condition after a comma; the
/// condition said; `after` and its time), the states in Mermaid's order,
/// each command under its state's name, `query count` as `take read` is.
/// Read from stdin with `-`.
#[test]
fn graph_0026_24_5_labels_each_kind_of_way_out_in_dot() -> TestResult {
    let expected = format!(
        "{HEAD}    \
    s0 [label=\"proposed\"];
    s1 [label=\"chosen\\nquery count\"];
    s2 [label=\"unread\"];
    s3 [label=\"reading\\ntake read\"];
    s4 [label=\"read\"];
    s5 [label=\"dropped\"];
    s6 [label=\"shelved\"];
    start -> s0;
    s0 -> s1 [label=\"votes at least 3\"];
    s0 -> s5 [label=\"after 1h\"];
    s1 -> s3 [label=\"announced_to at least 1\"];
    s1 -> s2;
    s1 -> s5 [label=\"failed, gone\"];
    s1 -> s2 [label=\"failed\"];
    s1 -> s5 [label=\"after 5m\"];
    s2 -> s0 [label=\"again\"];
    s2 -> s5;
    s3 -> s4;
    s3 -> s2 [label=\"failed\"];
    s4 -> s6;
    s5 -> end;
    s6 -> end;
}}
"
    );
    assert_eq!(drawn(&["--format", "dot", "-"], KINDS)?, expected);
    Ok(())
}

/// Decision 0026, item 24.5: in DOT a name or a label is written inside
/// quotes, `"` and `\` after a `\`, a new line as `\n`, and any other
/// control character as a space; every state has an id of its own, so no
/// name can be read as DOT. A command written as a list is drawn as its
/// words.
#[test]
fn graph_0026_24_5_quotes_what_dot_would_misread() -> TestResult {
    let expected = format!(
        "{HEAD}    \
    s0 [label=\"in-review\\nreview --fast\"];
    s1 [label=\"end\"];
    s2 [label=\"say \\\"no\\\"; a\\\\b <&>\"];
    s3 [label=\"two\\nlines and nul\"];
    start -> s0;
    s0 -> s1;
    s0 -> s2 [label=\"failed\"];
    s2 -> s1 [label=\"50% <b>#1</b> & `x`:\\nok\"];
    s2 -> s3;
    s3 -> s3 [label=\"x\"];
    s3 -> s1;
    s1 -> end;
}}
"
    );
    assert_eq!(drawn(&["--format", "dot", "-"], ODD)?, expected);
    Ok(())
}

/// Decision 0026, items 24.5 and 24.17: `--format svg` prints well-formed
/// XML, an `svg` element, that names every state of the dev example, the
/// folded among them, and labels every edge that has a label.
#[test]
fn graph_0026_24_5_prints_the_dev_example_as_svg() -> TestResult {
    let svg = drawn(&["--format", "svg", DEV], "")?;
    let texts = well_formed(&svg)?;
    for name in [
        "queued",
        "take work",
        "checking",
        "check",
        "done",
        "failed →",
        "failed",
        "abandoned",
        "rejected",
        "after 30m",
    ] {
        assert!(texts.contains(name), "{name} is not drawn: {texts:?}");
    }
    Ok(())
}

/// Decision 0026, item 24.5: SVG made from a weave whose names XML would
/// misread is still well-formed, and names every state, each line of a
/// name its own line of text; a state with a way out to itself is drawn.
#[test]
fn graph_0026_24_5_prints_well_formed_svg_for_any_name() -> TestResult {
    let svg = drawn(&["--format", "svg", "-"], ODD)?;
    let texts = well_formed(&svg)?;
    for name in [
        "in-review",
        "review --fast",
        "end",
        "say \"no\"; a\\b <&>",
        "two",
        "lines and nul",
        "x",
    ] {
        assert!(texts.contains(name), "{name} is not drawn: {texts:?}");
    }
    let kinds = drawn(&["--format", "svg", "-"], KINDS)?;
    let texts = well_formed(&kinds)?;
    for name in [
        "proposed", "chosen", "unread", "reading", "read", "dropped", "shelved",
    ] {
        assert!(texts.contains(name), "{name} is not drawn: {texts:?}");
    }
    Ok(())
}

/// Decision 0026, item 24.5: the SVG is the same every time a weave is
/// drawn.
#[test]
fn graph_0026_24_5_draws_the_same_svg_every_time() -> TestResult {
    let first = drawn(&["--format", "svg", DEV], "")?;
    for _ in 0..8 {
        assert_eq!(drawn(&["--format", "svg", DEV], "")?, first);
    }
    Ok(())
}

/// Decision 0026, item 24.5: the SVG is made inside the binary, with no
/// program outside it: with nothing on `PATH` it is drawn the same.
#[test]
fn graph_0026_24_5_makes_svg_with_no_program_outside_it() -> TestResult {
    let svg = drawn(&["--format", "svg", DEV], "")?;
    let output = graph(&["--format", "svg", DEV], "", true)?;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8(output.stdout)?, svg);
    Ok(())
}

/// Decision 0026, items 24.5 and 25.4: a weave with faults is drawn in no
/// format: each fault is printed on stderr at its line and column, as
/// `sto check` prints it, and it exits 1, as for Mermaid.
#[test]
fn graph_0026_24_5_draws_no_weave_with_faults_in_any_format() -> TestResult {
    let weave = Scratch::holding(
        "faults.json",
        r#"{ "weavecode": 1, "start": "nowhere", "state": { "a": {} } }"#,
    )?;
    let path = weave.0.to_str().ok_or("a path that is not UTF-8")?;
    for format in ["dot", "svg"] {
        let output = graph(&["--format", format, path], "", false)?;
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr)?,
            format!(
                "{path}:1:19: the start \"nowhere\" is not a state the loom has\n\
                 {path}:1:1: the table has no rows\n"
            )
        );
    }
    Ok(())
}

/// The design loop's weave (see `crates/engine/tests/graph.rs`).
const DESIGN_LOOP: &str = "../engine/tests/fixtures/design-loop.sto.json";

/// The width and height an SVG says it is.
fn size_of(svg: &str) -> Result<(f64, f64), Box<dyn Error>> {
    let number = |key: &str| -> Result<f64, Box<dyn Error>> {
        let after = svg
            .split_once(&format!(" {key}=\""))
            .ok_or(format!("no {key}"))?
            .1;
        let value = after.split_once('"').ok_or(format!("{key} not closed"))?.0;
        Ok(value.parse()?)
    };
    Ok((number("width")?, number("height")?))
}

/// Item 24.17: folded, the design loop's weave is drawn as SVG under 2,000
/// pixels wide (5,767 before, every way out an arrow) and no taller than
/// 1,400; drawn with nothing folded it is wider. The 1,400 pixels wide the
/// owner was promised is not reached: the brief says why.
#[test]
fn graph_0026_24_17_draws_the_design_loop_as_svg_within_bounds() -> TestResult {
    let (width, height) = size_of(&drawn(&["--format", "svg", DESIGN_LOOP], "")?)?;
    assert!(width < 2000.0, "{width} wide");
    assert!(height <= 1400.0, "{height} high");
    let (all, _) = size_of(&drawn(&["--format", "svg", "--all", DESIGN_LOOP], "")?)?;
    assert!(
        all > width,
        "{all} wide with nothing folded, {width} folded"
    );
    Ok(())
}

/// Item 24.17: `--all` draws every state with its arrows, in DOT as in
/// Mermaid: no box of folded states.
#[test]
fn graph_0026_24_17_draws_everything_with_all() -> TestResult {
    let dot = drawn(&["--format", "dot", "--all", DEV], "")?;
    assert!(!dot.contains("folded"), "{dot}");
    assert!(dot.contains("    s0 -> s3 [label=\"failed\"];\n"), "{dot}");
    assert!(dot.contains("    s3 [label=\"failed\"];\n"), "{dot}");
    Ok(())
}

/// Decision 0026, item 24.5: a format `sto graph` does not draw is
/// refused before any weave is read, with the formats it does draw.
#[test]
fn graph_0026_24_5_refuses_a_format_it_does_not_draw() -> TestResult {
    let output = graph(&["--format", "png", DEV], "", false)?;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.contains("mermaid, dot, svg"), "{stderr}");
    Ok(())
}

/// Whether `svg` is well-formed XML whose one root is an `svg` element:
/// one prolog at most, every tag closed in order, every attribute quoted
/// and named once, every `&` a reference XML knows, and no character XML
/// cannot hold. Returns the text of each element, its references read.
fn well_formed(svg: &str) -> Result<BTreeSet<String>, Box<dyn Error>> {
    let mut rest = svg;
    if let Some(after) = rest.strip_prefix("<?xml") {
        let end = after.find("?>").ok_or("a prolog that is not closed")?;
        rest = &after[end + 2..];
    }
    let mut open: Vec<&str> = Vec::new();
    let mut texts = BTreeSet::new();
    let mut roots = 0;
    while let Some(start) = rest.find('<') {
        let text = text(&rest[..start])?;
        if open.is_empty() && !text.trim().is_empty() {
            return Err(format!("text outside the root: {text:?}").into());
        }
        if !text.trim().is_empty() {
            texts.insert(text);
        }
        rest = &rest[start + 1..];
        if let Some(after) = rest.strip_prefix("!--") {
            let end = after.find("-->").ok_or("a comment that is not closed")?;
            rest = &after[end + 3..];
            continue;
        }
        let end = rest.find('>').ok_or("a tag that is not closed")?;
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim_end();
            if open.pop() != Some(name) {
                return Err(format!("</{name}> closes what it did not open").into());
            }
            continue;
        }
        let (tag, empty) = match tag.strip_suffix('/') {
            Some(tag) => (tag, true),
            None => (tag, false),
        };
        let name_end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
        let name = &tag[..name_end];
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || ":-_.".contains(c))
        {
            return Err(format!("a tag named {name:?}").into());
        }
        attributes(&tag[name_end..])?;
        if open.is_empty() {
            roots += 1;
            if name != "svg" {
                return Err(format!("the root is <{name}>").into());
            }
        }
        if !empty {
            open.push(name);
        }
    }
    if !open.is_empty() || roots != 1 || !rest.trim().is_empty() {
        return Err(format!("{roots} roots, {open:?} left open, {rest:?} after").into());
    }
    Ok(texts)
}

/// Each attribute in `list` is `name="value"` or `name='value'`, named
/// once, its value well-formed text.
fn attributes(list: &str) -> Result<(), Box<dyn Error>> {
    let mut names = BTreeSet::new();
    let mut rest = list.trim_start();
    while !rest.is_empty() {
        let equals = rest
            .find('=')
            .ok_or(format!("an attribute with no value: {rest:?}"))?;
        let name = rest[..equals].trim();
        if name.is_empty() || name.contains(char::is_whitespace) || !names.insert(name) {
            return Err(format!("an attribute named {name:?}").into());
        }
        let after = rest[equals + 1..].trim_start();
        let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'');
        let quote = quote.ok_or(format!("{name}'s value is not quoted"))?;
        let value = &after[1..];
        let end = value
            .find(quote)
            .ok_or(format!("{name}'s value is not closed"))?;
        if value[..end].contains('<') {
            return Err(format!("{name}'s value holds <").into());
        }
        text(&value[..end])?;
        rest = value[end + 1..].trim_start();
    }
    Ok(())
}

/// `raw` with each reference read, when each `&` starts one XML knows and
/// no character is one XML cannot hold.
fn text(raw: &str) -> Result<String, Box<dyn Error>> {
    if let Some(c) = raw
        .chars()
        .find(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    {
        return Err(format!("a character XML cannot hold: {c:?}").into());
    }
    let mut text = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find('&') {
        text.push_str(&rest[..start]);
        let end = rest[start..]
            .find(';')
            .ok_or("a reference that is not closed")?;
        let name = &rest[start + 1..start + end];
        let c = match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => name
                .strip_prefix("#x")
                .map(|hex| u32::from_str_radix(hex, 16))
                .or_else(|| name.strip_prefix('#').map(str::parse))
                .and_then(Result::ok)
                .and_then(char::from_u32)
                .ok_or(format!("a reference XML does not know: &{name};"))?,
        };
        text.push(c);
        rest = &rest[start + end + 1..];
    }
    text.push_str(rest);
    Ok(text)
}

/// The well-formedness check itself refuses what is not well-formed, so a
/// test that passes through it means what it says.
#[test]
fn graph_0026_24_5_the_xml_check_refuses_what_is_not_xml() {
    for bad in [
        "<svg><g></svg></g>",
        "<svg a=1></svg>",
        "<svg a=\"1\" a=\"2\"></svg>",
        "<svg>&nbsp;</svg>",
        "<svg>\u{1}</svg>",
        "<svg></svg><svg></svg>",
        "<g></g>",
        "text<svg></svg>",
        "<svg>",
        "<svg a=\"<\"></svg>",
    ] {
        assert!(well_formed(bad).is_err(), "{bad} passed");
    }
    assert!(
        well_formed("<?xml version=\"1.0\"?><svg a='&#60;'><!-- c --><t>&#x3c;</t></svg>").is_ok()
    );
}
