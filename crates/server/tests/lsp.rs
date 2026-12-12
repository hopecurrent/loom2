//! `stol lsp`, driven through its own stdio as an editor drives it
//! (decision 0026, point 7; plan item 24.8).
//!
//! On open and on each change of a document it publishes every fault
//! `stol check` finds as a diagnostic: the range from the fault's line and
//! column, the `code`, the message, severity error. A document with no
//! fault gets an empty list, so old faults clear.

use std::error::Error;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

/// The document every test opens.
const URI: &str = "file:///weaves/two.stol.json";

/// A state `a` whose second way out can never be taken: one fault, the
/// entry `{ "go": "c" }` at byte column 59 of the one line.
const DEAD: &str = r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b" }, { "go": "c" }] }, "b": {}, "c": {} } }"#;

/// A weave with no fault.
const CLEAN: &str =
    r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "b" }] }, "b": {} } }"#;

/// `stol lsp` as a child, spoken to over its stdin and stdout.
struct Server {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Server {
    /// Start `stol lsp` and initialize it.
    fn start() -> Result<Self, Box<dyn Error>> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_stol"))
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
        };
        server.send(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "capabilities": {} }
        }))?;
        let initialized = server.read()?;
        if initialized["id"] != 1 {
            return Err(format!("not an answer to initialize: {initialized}").into());
        }
        server.notify("initialized", &json!({}))?;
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

    /// Open `text` as the document at [`URI`], and read what is published.
    fn open(&mut self, text: &str) -> Result<Value, Box<dyn Error>> {
        self.notify(
            "textDocument/didOpen",
            &json!({ "textDocument": {
                "uri": URI, "languageId": "json", "version": 1, "text": text
            }}),
        )?;
        self.published()
    }

    /// Change the document to `text`, and read what is published.
    fn change(&mut self, version: i32, text: &str) -> Result<Value, Box<dyn Error>> {
        self.notify(
            "textDocument/didChange",
            &json!({
                "textDocument": { "uri": URI, "version": version },
                "contentChanges": [{ "text": text }]
            }),
        )?;
        self.published()
    }

    /// Read one message, which must be `publishDiagnostics`: its params.
    fn published(&mut self) -> Result<Value, Box<dyn Error>> {
        let message = self.read()?;
        if message["method"] != "textDocument/publishDiagnostics" {
            return Err(format!("not diagnostics: {message}").into());
        }
        Ok(message["params"].clone())
    }

    /// `shutdown`, then `exit`: the answer to `shutdown` and the status.
    fn stop(mut self) -> Result<(Value, Option<i32>), Box<dyn Error>> {
        self.send(&json!({ "jsonrpc": "2.0", "id": 99, "method": "shutdown" }))?;
        let answer = self.read()?;
        self.notify("exit", &Value::Null)?;
        drop(self.input);
        Ok((answer, self.child.wait()?.code()))
    }
}

/// Decision 0026, point 7; item 24.8: a weave opened with a fault gets
/// that fault as a diagnostic: its range from the fault's line and column
/// to the end of the line, its code, its message, severity error.
#[test]
fn lsp_0026_an_opened_weave_with_a_fault_gets_it_as_a_diagnostic() -> TestResult {
    let mut server = Server::start()?;
    let published = server.open(DEAD)?;
    let end = DEAD.len();
    assert_eq!(
        published,
        json!({
            "uri": URI,
            "version": 1,
            "diagnostics": [{
                "range": {
                    "start": { "line": 0, "character": 76 },
                    "end": { "line": 0, "character": end }
                },
                "severity": 1,
                "code": "dead-way-out",
                "source": "stol",
                "message": "state \"a\": the way out to \"c\" can never be taken, it is written after a way out with no condition"
            }]
        })
    );
    server.stop()?;
    Ok(())
}

/// Decision 0026, point 7; item 24.8: a weave changed to one with no
/// fault gets an empty list, so the fault said before clears; changed back,
/// it gets the fault again.
#[test]
fn lsp_0026_a_change_to_no_fault_clears_the_faults() -> TestResult {
    let mut server = Server::start()?;
    let opened = server.open(DEAD)?;
    assert_eq!(opened["diagnostics"].as_array().map(Vec::len), Some(1));
    let cleared = server.change(2, CLEAN)?;
    assert_eq!(
        cleared,
        json!({ "uri": URI, "version": 2, "diagnostics": [] })
    );
    let again = server.change(3, DEAD)?;
    assert_eq!(again["diagnostics"][0]["code"], "dead-way-out");
    server.stop()?;
    Ok(())
}

/// Decision 0026, point 7; item 24.8: a weave that does not parse is a
/// fault too, placed where `stol check` places it.
#[test]
fn lsp_0026_a_weave_that_does_not_parse_is_a_diagnostic() -> TestResult {
    let mut server = Server::start()?;
    let published = server.open("{\n  \"weavecode\": 0.1,\n  \"start\": \"a\",\n  oops\n}")?;
    let diagnostic = &published["diagnostics"][0];
    assert_eq!(diagnostic["code"], "not-json");
    assert_eq!(
        diagnostic["range"]["start"],
        json!({ "line": 3, "character": 2 })
    );
    assert_eq!(
        diagnostic["range"]["end"],
        json!({ "line": 3, "character": 6 })
    );
    server.stop()?;
    Ok(())
}

/// Decision 0026, point 7; item 24.8: a fault's column counts bytes, a
/// position counts UTF-16 units, so each character of two bytes before the
/// fault moves it one to the left: [`DEAD`] with `a` written `é` twice is
/// at byte column 79, and at character 76 as it is without.
#[test]
fn lsp_0026_a_position_counts_utf16_units_not_bytes() -> TestResult {
    let mut server = Server::start()?;
    let weave = r#"{ "weavecode": 0.1, "start": "é", "state": { "é": { "move": [{ "go": "b" }, { "go": "c" }] }, "b": {}, "c": {} } }"#;
    let published = server.open(weave)?;
    let range = &published["diagnostics"][0]["range"];
    assert_eq!(range["start"], json!({ "line": 0, "character": 76 }));
    assert_eq!(range["end"]["character"], weave.chars().count());
    server.stop()?;
    Ok(())
}

/// Decision 0026, point 7; item 24.8: a closed document's faults clear.
#[test]
fn lsp_0026_a_closed_document_gets_an_empty_list() -> TestResult {
    let mut server = Server::start()?;
    server.open(DEAD)?;
    server.notify(
        "textDocument/didClose",
        &json!({ "textDocument": { "uri": URI } }),
    )?;
    let closed = server.published()?;
    assert_eq!(closed, json!({ "uri": URI, "diagnostics": [] }));
    server.stop()?;
    Ok(())
}

/// Decision 0026, point 7; item 24.8: a request the server does not answer
/// yet is "method not found", and the server goes on.
#[test]
fn lsp_0026_an_unknown_request_is_method_not_found() -> TestResult {
    let mut server = Server::start()?;
    server.send(&json!({
        "jsonrpc": "2.0", "id": 7, "method": "textDocument/completion",
        "params": { "textDocument": { "uri": URI }, "position": { "line": 0, "character": 0 } }
    }))?;
    let answer = server.read()?;
    assert_eq!(answer["id"], 7);
    assert_eq!(answer["error"]["code"], -32601);
    assert_eq!(server.open(CLEAN)?["diagnostics"], json!([]));
    server.stop()?;
    Ok(())
}

/// Decision 0026, point 7; item 24.8: `shutdown` is answered, and after
/// `exit` the server exits 0.
#[test]
fn lsp_0026_shutdown_then_exit_exits_0() -> TestResult {
    let server = Server::start()?;
    let (answer, status) = server.stop()?;
    assert_eq!(
        answer,
        json!({ "jsonrpc": "2.0", "id": 99, "result": null })
    );
    assert_eq!(status, Some(0));
    Ok(())
}

/// Decision 0026, point 7; item 24.8: a notification of any other kind,
/// and a response, are let be: nothing is published for them, and what is
/// published next is the next document's.
#[test]
fn lsp_0026_other_notifications_and_responses_publish_nothing() -> TestResult {
    let mut server = Server::start()?;
    server.notify("$/setTrace", &json!({ "value": "off" }))?;
    server.send(&json!({ "jsonrpc": "2.0", "id": 5, "result": null }))?;
    let published = server.open(DEAD)?;
    assert_eq!(published["version"], 1);
    assert_eq!(published["diagnostics"][0]["code"], "dead-way-out");
    server.stop()?;
    Ok(())
}

/// Decision 0026, point 7; item 24.8: an editor that goes away after
/// `initialize` but before `shutdown` is said on stderr, and exits 1.
#[test]
fn lsp_0026_an_editor_gone_before_shutdown_exits_1() -> TestResult {
    let server = Server::start()?;
    drop(server.input);
    let output = server.child.wait_with_output()?;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "stol lsp: the editor went away before shutdown\n"
    );
    Ok(())
}

/// Decision 0026, point 7; item 24.8: an editor that goes away without
/// `initialize` is a broken protocol: the server says so and exits 1.
#[test]
fn lsp_0026_an_editor_gone_before_initialize_exits_1() -> TestResult {
    let output = Command::new(env!("CARGO_BIN_EXE_stol"))
        .arg("lsp")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("stol lsp: "));
    Ok(())
}

/// Decision 0026, point 7; item 25.1: a way out to a state the weave does
/// not write is a diagnostic of severity warning (2), after the faults'
/// errors (1), at its entry, code `unwritten-state`.
#[test]
fn lsp_0026_a_warning_is_a_diagnostic_of_severity_2() -> TestResult {
    let mut server = Server::start()?;
    let weave = r#"{ "weavecode": 0.1, "start": "a", "state": { "a": { "move": [{ "go": "a" }, { "go": "b" }] } } }"#;
    let published = server.open(weave)?;
    let said: Vec<(Value, Value, Value)> = published["diagnostics"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|said| {
            (
                said["severity"].clone(),
                said["code"].clone(),
                said["range"]["start"].clone(),
            )
        })
        .collect();
    let at = json!({ "line": 0, "character": 76 });
    assert_eq!(
        said,
        [
            (json!(1), json!("dead-way-out"), at.clone()),
            (json!(2), json!("unwritten-state"), at)
        ]
    );
    server.stop()?;
    Ok(())
}

/// Decision 0032, with decision 0026, point 7: a weave that says
/// `"$schema"` at the top, for the editor's JSON Schema, gets no
/// diagnostic for it; one whose `$schema` is not a string gets one, at
/// the value.
#[test]
fn lsp_0032_a_weave_that_says_its_schema_gets_no_diagnostic() -> TestResult {
    let mut server = Server::start()?;
    let with = CLEAN.replacen(
        '{',
        r#"{ "$schema": "https://example.com/weavecode.schema.json","#,
        1,
    );
    let published = server.open(&with)?;
    assert_eq!(
        published,
        json!({ "uri": URI, "version": 1, "diagnostics": [] })
    );
    let numbered = server.change(2, &CLEAN.replacen('{', r#"{ "$schema": 1,"#, 1))?;
    assert_eq!(
        numbered["diagnostics"][0]["message"],
        "invalid type: integer `1`, expected a string"
    );
    server.stop()?;
    Ok(())
}
