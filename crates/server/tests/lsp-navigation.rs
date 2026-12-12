//! `stoe lsp` goes to a state, renames one, and says on hover what one
//! does, driven through its own stdio as an editor drives it (decision
//! 0026, point 7; plan item 24.9).

use std::error::Error;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The document every test opens.
const URI: &str = "file:///weaves/dev.stoe.json";

/// A weave written over lines: `queued` is the start and takes work,
/// `checking` runs a command written as a list, `done` is an end, and
/// `lost` is a state only a way out names.
const WEAVE: &str = r#"{
  "weavecode": 0.1,
  "start": "queued",
  "state": {
    "queued": {
      "take": "work",
      "move": [
        { "completed": "checking", "when": { "field": "green" } },
        { "failed": "queued" },
        { "after": "30m", "go": "lost" }
      ]
    },
    "checking": {
      "run": ["./check", "--strict"],
      "move": [{ "completed": "done" }, { "failed": "queued" }]
    },
    "done": {}
  }
}"#;

/// `stoe lsp` as a child, spoken to over its stdin and stdout.
struct Server {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: i64,
    /// What the server said it answers, in its answer to `initialize`.
    capabilities: Value,
}

impl Server {
    /// Start `stoe lsp`, initialize it, and open `text` at [`URI`].
    fn open(text: &str) -> Result<Self, Box<dyn Error>> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_stoe"))
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take().ok_or("no stdin")?;
        let output = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let mut server = Self {
            child,
            input,
            output,
            id: 1,
            capabilities: Value::Null,
        };
        let initialized = server.request("initialize", &json!({ "capabilities": {} }))?;
        server.capabilities = initialized["result"]["capabilities"].clone();
        server.notify("initialized", &json!({}))?;
        server.notify(
            "textDocument/didOpen",
            &json!({ "textDocument": {
                "uri": URI, "languageId": "json", "version": 1, "text": text
            }}),
        )?;
        server.diagnostics()?;
        Ok(server)
    }

    /// Write one message, framed as the protocol frames it.
    fn send(&mut self, message: &Value) -> std::io::Result<()> {
        let body = message.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len())?;
        self.input.flush()
    }

    /// Send a notification.
    fn notify(&mut self, method: &str, params: &Value) -> std::io::Result<()> {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    /// Send a request and read its answer, the whole message.
    fn request(&mut self, method: &str, params: &Value) -> Result<Value, Box<dyn Error>> {
        self.id += 1;
        let id = self.id;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let answer = self.read()?;
        if answer["id"] != id {
            return Err(format!("not the answer to {method}: {answer}").into());
        }
        Ok(answer)
    }

    /// Ask `method` about the place `at` in the document at [`URI`].
    fn ask(&mut self, method: &str, at: (u32, u32)) -> Result<Value, Box<dyn Error>> {
        self.request(
            method,
            &json!({
                "textDocument": { "uri": URI },
                "position": { "line": at.0, "character": at.1 }
            }),
        )
    }

    /// Ask to rename what is at `at` to `name`.
    fn rename(&mut self, at: (u32, u32), name: &str) -> Result<Value, Box<dyn Error>> {
        self.request(
            "textDocument/rename",
            &json!({
                "textDocument": { "uri": URI },
                "position": { "line": at.0, "character": at.1 },
                "newName": name
            }),
        )
    }

    /// Read one message, which must be `publishDiagnostics`.
    fn diagnostics(&mut self) -> Result<Value, Box<dyn Error>> {
        let message = self.read()?;
        if message["method"] != "textDocument/publishDiagnostics" {
            return Err(format!("not diagnostics: {message}").into());
        }
        Ok(message["params"].clone())
    }

    /// Read one message.
    fn read(&mut self) -> Result<Value, Box<dyn Error>> {
        let mut length = None;
        loop {
            let mut header = String::new();
            if self.output.read_line(&mut header)? == 0 {
                return Err("the server closed its stdout".into());
            }
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            if let Some(value) = header.strip_prefix("Content-Length: ") {
                length = Some(value.parse::<usize>()?);
            }
        }
        let mut body = vec![0; length.ok_or("no Content-Length")?];
        self.output.read_exact(&mut body)?;
        Ok(serde_json::from_slice(&body)?)
    }

    /// `shutdown`, then `exit`: the status.
    fn stop(mut self) -> Result<Option<i32>, Box<dyn Error>> {
        self.request("shutdown", &Value::Null)?;
        self.notify("exit", &Value::Null)?;
        drop(self.input);
        Ok(self.child.wait()?.code())
    }
}

/// The line and character of the `nth` (from 0) `"needle"` in `text`, one
/// past its opening quote: where the name in it starts. ASCII only.
fn at(text: &str, needle: &str, nth: usize) -> Result<(u32, u32), Box<dyn Error>> {
    let quoted = format!("\"{needle}\"");
    let found = text
        .match_indices(&quoted)
        .nth(nth)
        .ok_or_else(|| format!("no {quoted} number {nth}"))?
        .0
        + 1;
    let before = &text[..found];
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |newline| newline + 1);
    Ok((u32::try_from(line)?, u32::try_from(found - start)?))
}

/// The range of the name `needle` whose `"…"` is the `nth` in `text`.
fn range(text: &str, needle: &str, nth: usize) -> Result<Value, Box<dyn Error>> {
    let (line, character) = at(text, needle, nth)?;
    let end = character + u32::try_from(needle.len())?;
    Ok(json!({
        "start": { "line": line, "character": character },
        "end": { "line": line, "character": end }
    }))
}

/// Decision 0026, point 7; item 24.9: going to the definition of the state
/// a way out names goes to that state's key under `state`.
#[test]
fn lsp_0026_a_way_out_goes_to_its_states_key() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    let answer = server.ask("textDocument/definition", at(WEAVE, "checking", 0)?)?;
    assert_eq!(
        answer["result"],
        json!({ "uri": URI, "range": range(WEAVE, "checking", 1)? })
    );
    // The cursor just past the name is still on it.
    let (line, character) = at(WEAVE, "done", 0)?;
    let answer = server.ask("textDocument/definition", (line, character + 4))?;
    assert_eq!(answer["result"]["range"], range(WEAVE, "done", 1)?);
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: going to the definition of
/// `start`'s value goes to the start's key under `state`, as does going
/// to the definition of a key itself.
#[test]
fn lsp_0026_the_start_goes_to_its_states_key() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    let answer = server.ask("textDocument/definition", at(WEAVE, "queued", 0)?)?;
    assert_eq!(answer["result"]["range"], range(WEAVE, "queued", 1)?);
    let answer = server.ask("textDocument/definition", at(WEAVE, "queued", 1)?)?;
    assert_eq!(answer["result"]["range"], range(WEAVE, "queued", 1)?);
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: nothing is gone to from a state no
/// key writes, from a place that names no state, from a line the weave
/// does not have, or in a document not open.
#[test]
fn lsp_0026_nothing_to_go_to() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    let lost = server.ask("textDocument/definition", at(WEAVE, "lost", 0)?)?;
    assert_eq!(lost["result"], Value::Null);
    let moves = server.ask("textDocument/definition", at(WEAVE, "move", 0)?)?;
    assert_eq!(moves["result"], Value::Null);
    let past = server.ask("textDocument/definition", (99, 0))?;
    assert_eq!(past["result"], Value::Null);
    let elsewhere = server.request(
        "textDocument/definition",
        &json!({
            "textDocument": { "uri": "file:///other.stoe.json" },
            "position": { "line": 0, "character": 0 }
        }),
    )?;
    assert_eq!(elsewhere["result"], Value::Null);
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: the server says what it answers.
#[test]
fn lsp_0026_it_says_it_goes_renames_and_hovers() -> TestResult {
    let server = Server::open(WEAVE)?;
    let capabilities = &server.capabilities;
    assert_eq!(capabilities["definitionProvider"], true);
    assert_eq!(capabilities["renameProvider"], true);
    assert_eq!(capabilities["hoverProvider"], true);
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: renaming a state renames its key and
/// every place a way out or `start` names it, as one edit; the weave that
/// edit makes names the new state everywhere the old one was.
#[test]
fn lsp_0026_a_rename_renames_every_place() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    let answer = server.rename(at(WEAVE, "queued", 2)?, "waiting")?;
    let edits = answer["result"]["changes"][URI]
        .as_array()
        .ok_or("no edits")?
        .clone();
    let expected: Vec<Value> = (0..4)
        .map(|nth| Ok(json!({ "range": range(WEAVE, "queued", nth)?, "newText": "waiting" })))
        .collect::<Result<_, Box<dyn Error>>>()?;
    assert_eq!(edits, expected);
    let renamed = WEAVE.replace("\"queued\"", "\"waiting\"");
    let mut after = Server::open(&renamed)?;
    let answer = after.ask("textDocument/definition", at(&renamed, "waiting", 0)?)?;
    assert_eq!(answer["result"]["range"], range(&renamed, "waiting", 1)?);
    assert_eq!(server.stop()?, Some(0));
    assert_eq!(after.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: a new name is written as JSON writes
/// it, its quotes escaped; a state only a way out names is renamed too.
#[test]
fn lsp_0026_a_new_name_is_escaped() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    let answer = server.rename(at(WEAVE, "lost", 0)?, "say \"lost\"")?;
    assert_eq!(
        answer["result"]["changes"][URI],
        json!([{ "range": range(WEAVE, "lost", 0)?, "newText": "say \\\"lost\\\"" }])
    );
    let nothing = server.rename(at(WEAVE, "move", 0)?, "other")?;
    assert_eq!(nothing["result"], Value::Null);
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: a new name that is already a state is
/// refused, saying so, and nothing is renamed.
#[test]
fn lsp_0026_a_rename_to_a_state_is_refused() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    for taken in ["done", "lost", "queued"] {
        let answer = server.rename(at(WEAVE, "queued", 1)?, taken)?;
        assert_eq!(answer["result"], Value::Null, "{answer}");
        assert_eq!(answer["error"]["code"], -32803);
        assert_eq!(
            answer["error"]["message"],
            format!("\"{taken}\" is already a state")
        );
    }
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: hover on a state's key says it is the
/// start, its command, and where each of its ways out goes and how it
/// opens, over the name hovered.
#[test]
fn lsp_0026_hover_says_the_start_its_command_and_ways_out() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    let answer = server.ask("textDocument/hover", at(WEAVE, "queued", 1)?)?;
    let hover = &answer["result"];
    assert_eq!(hover["contents"]["kind"], "markdown");
    assert_eq!(
        hover["contents"]["value"],
        "`queued`, the start: runs `take work`.\n\nWays out:\n\
         \n- completed when `{\"field\":\"green\"}` → `checking`\
         \n- failed → `queued`\
         \n- after 30m → `lost`"
    );
    assert_eq!(hover["range"], range(WEAVE, "queued", 1)?);
    let checking = server.ask("textDocument/hover", at(WEAVE, "checking", 1)?)?;
    assert_eq!(
        checking["result"]["contents"]["value"],
        "`checking`: runs `run [\"./check\",\"--strict\"]`.\n\nWays out:\n\
         \n- completed → `done`\
         \n- failed → `queued`"
    );
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: hover says a state with no command
/// waits, and that a state with no way out is an end, whether a key
/// writes it or only a way out names it.
#[test]
fn lsp_0026_hover_says_an_end() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    let end = "no command; a record waits here until a way out opens.\n\nAn end: no way out.";
    let done = server.ask("textDocument/hover", at(WEAVE, "done", 1)?)?;
    assert_eq!(
        done["result"]["contents"]["value"],
        format!("`done`: {end}")
    );
    let lost = server.ask("textDocument/hover", at(WEAVE, "lost", 0)?)?;
    assert_eq!(
        lost["result"]["contents"]["value"],
        format!("`lost`: {end}")
    );
    let nothing = server.ask("textDocument/hover", at(WEAVE, "take", 0)?)?;
    assert_eq!(nothing["result"], Value::Null);
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: hover says ways out as written:
/// `otherwise`, one with no condition, a time and a command not written
/// as strings, a way out that names no state, and a state that is not an
/// object.
#[test]
fn lsp_0026_hover_says_ways_out_as_written() -> TestResult {
    let text = r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "query": 3, "move": [{ "go": "b" }, { "after": 5, "go": "b" }, { "when": true }, { "otherwise": "b" }] }, "b": 1 } }"#;
    let mut server = Server::open(text)?;
    let a = server.ask("textDocument/hover", at(text, "a", 1)?)?;
    assert_eq!(
        a["result"]["contents"]["value"],
        "`a`, the start: runs `query 3`.\n\nWays out:\n\
         \n- always → `b`\
         \n- after 5 → `b`\
         \n- when `true` → nowhere\
         \n- otherwise → `b`"
    );
    let b = server.ask("textDocument/hover", at(text, "b", 3)?)?;
    assert!(
        b["result"]["contents"]["value"]
            .as_str()
            .is_some_and(|said| said.ends_with("An end: no way out.")),
        "{b}"
    );
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: positions count UTF-16 units, as the
/// protocol does, in what is asked and what is answered.
#[test]
fn positions_count_utf16_units() -> TestResult {
    // `é😀` is 6 bytes and 3 UTF-16 units; the key's name starts at unit 51.
    let text = r#"{ "weavecode": 0.1, "start": "é😀", "state": { "é😀": {} } }"#;
    let mut server = Server::open(text)?;
    let answer = server.ask("textDocument/definition", (0, 31))?;
    assert_eq!(
        answer["result"]["range"],
        json!({ "start": { "line": 0, "character": 48 }, "end": { "line": 0, "character": 51 } })
    );
    // Past the line's end is the line's end: no name there.
    let past = server.ask("textDocument/definition", (0, 200))?;
    assert_eq!(past["result"], Value::Null);
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: the server asks about the text the
/// last change carried, and forgets a document that is closed.
#[test]
fn lsp_0026_it_reads_the_last_change_and_forgets_a_close() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    let changed = WEAVE.replace("\"checking\"", "\"testing\"");
    server.notify(
        "textDocument/didChange",
        &json!({
            "textDocument": { "uri": URI, "version": 2 },
            "contentChanges": [{ "text": changed }]
        }),
    )?;
    server.diagnostics()?;
    let answer = server.ask("textDocument/definition", at(&changed, "testing", 0)?)?;
    assert_eq!(answer["result"]["range"], range(&changed, "testing", 1)?);
    server.notify(
        "textDocument/didClose",
        &json!({ "textDocument": { "uri": URI } }),
    )?;
    server.diagnostics()?;
    let closed = server.ask("textDocument/definition", at(&changed, "testing", 0)?)?;
    assert_eq!(closed["result"], Value::Null);
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: a text that is not JSON, or JSON that
/// is not a weave, names no state.
#[test]
fn lsp_0026_no_weave_names_no_state() -> TestResult {
    for text in [r#"{ "weavecode": 0.1, "start": "a", "#, r#"["a"]"#] {
        let mut server = Server::open(text)?;
        let answer = server.ask("textDocument/hover", at(text, "a", 0)?)?;
        assert_eq!(answer["result"], Value::Null, "{text}: {answer}");
        assert_eq!(server.stop()?, Some(0));
    }
    // Only what is written as a weave writes it names a state.
    let text = r#"{ "start": 1, "state": { "a": 2, "b": { "move": 3 }, "c": { "move": [4, { "go": 5 }] } } }"#;
    let mut server = Server::open(text)?;
    let a = server.ask("textDocument/hover", at(text, "a", 0)?)?;
    let end = "no command; a record waits here until a way out opens.\n\nAn end: no way out.";
    assert_eq!(a["result"]["contents"]["value"], format!("`a`: {end}"));
    let go = server.ask("textDocument/definition", at(text, "go", 0)?)?;
    assert_eq!(go["result"], Value::Null);
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.9: a request whose params are not the
/// protocol's is answered "invalid params" (-32602).
#[test]
fn lsp_0026_bad_params_are_refused() -> TestResult {
    let mut server = Server::open(WEAVE)?;
    for method in [
        "textDocument/definition",
        "textDocument/rename",
        "textDocument/hover",
    ] {
        let answer = server.request(method, &json!({ "nothing": true }))?;
        assert_eq!(answer["error"]["code"], -32602, "{method}: {answer}");
    }
    assert_eq!(server.stop()?, Some(0));
    Ok(())
}
