//! `loom lsp`: a language server, the Language Server Protocol over stdio
//! (decision 0026, point 7).
//!
//! On open and on each change of a document it runs
//! [`loom_engine::check::check`] on the document's text, in this process,
//! and publishes every fault as a diagnostic: its range from the fault's
//! line and column to the end of that line, the fault's `code`, its
//! message, severity error. A document with no fault gets an empty list, so
//! the faults said before clear; so does a document that is closed.
//!
//! The editor sends the whole text on each change (full sync), so the
//! server keeps nothing between messages.

use std::error::Error;
use std::process::ExitCode;

use loom_engine::check::{Fault, check};
use lsp_server::{Connection, ErrorCode, Message, Notification, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Notification as _,
    PublishDiagnostics,
};
use lsp_types::{
    Diagnostic, DiagnosticSeverity, DidChangeTextDocumentParams, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, NumberOrString, Position, PublishDiagnosticsParams, Range,
    ServerCapabilities, TextDocumentSyncCapability, TextDocumentSyncKind, Uri,
};

/// What [`serve`] fails with: the protocol broken, or the editor gone.
type Failure = Box<dyn Error + Send + Sync>;

/// `loom lsp`: serve on stdin and stdout until the editor says `exit`.
/// Exits 0 after `shutdown` and `exit`; 1, saying why on stderr, when the
/// protocol is broken or the editor goes away first.
pub(crate) fn run() -> ExitCode {
    let (connection, threads) = Connection::stdio();
    let served = serve(&connection);
    // The writer stops only when every sender is gone.
    drop(connection);
    match served.and_then(|()| threads.join().map_err(Failure::from)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("loom lsp: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Answer `initialize`, then say the faults of each document opened or
/// changed, until `shutdown`. A request other than `shutdown` is answered
/// "method not found": this server answers none yet. Any other
/// notification, and any response, is let be. Stdin closed before
/// `shutdown` is a failure, as `exit` before it is (the protocol's 1).
fn serve(connection: &Connection) -> Result<(), Failure> {
    let capabilities = ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        ..ServerCapabilities::default()
    };
    connection.initialize(serde_json::to_value(capabilities)?)?;
    for message in &connection.receiver {
        match message {
            Message::Request(request) => {
                if connection.handle_shutdown(&request)? {
                    return Ok(());
                }
                let unknown = format!("loom lsp does not answer {}", request.method);
                let answer =
                    Response::new_err(request.id, ErrorCode::MethodNotFound as i32, unknown);
                connection.sender.send(answer.into())?;
            }
            Message::Notification(notification) => {
                if let Some(said) = diagnostics(notification) {
                    let publish = Notification::new(PublishDiagnostics::METHOD.to_string(), said);
                    connection.sender.send(publish.into())?;
                }
            }
            Message::Response(_) => {}
        }
    }
    Err("the editor went away before shutdown".into())
}

/// What to publish for `notification`: the faults of the text an open or
/// a change carries, none for a close, nothing for any other.
fn diagnostics(notification: Notification) -> Option<PublishDiagnosticsParams> {
    match notification.method.as_str() {
        DidOpenTextDocument::METHOD => {
            let params: DidOpenTextDocumentParams =
                notification.extract(DidOpenTextDocument::METHOD).ok()?;
            let document = params.text_document;
            Some(said(document.uri, &document.text, Some(document.version)))
        }
        DidChangeTextDocument::METHOD => {
            let params: DidChangeTextDocumentParams =
                notification.extract(DidChangeTextDocument::METHOD).ok()?;
            // Full sync: the last change is the whole text.
            let text = params.content_changes.last()?.text.as_str();
            let document = params.text_document;
            Some(said(document.uri, text, Some(document.version)))
        }
        DidCloseTextDocument::METHOD => {
            let params: DidCloseTextDocumentParams =
                notification.extract(DidCloseTextDocument::METHOD).ok()?;
            Some(PublishDiagnosticsParams::new(
                params.text_document.uri,
                Vec::new(),
                None,
            ))
        }
        _ => None,
    }
}

/// Every fault of `text`, as the diagnostics of the document at `uri`.
fn said(uri: Uri, text: &str, version: Option<i32>) -> PublishDiagnosticsParams {
    let faults = check(text)
        .iter()
        .map(|fault| diagnostic(text, fault))
        .collect();
    PublishDiagnosticsParams::new(uri, faults, version)
}

/// `fault` as a diagnostic of `text`.
fn diagnostic(text: &str, fault: &Fault) -> Diagnostic {
    let row = fault.line.saturating_sub(1);
    let line = text.lines().nth(row).unwrap_or_default();
    let line_number = u32::try_from(row).unwrap_or(u32::MAX);
    let start = Position::new(line_number, utf16(line, fault.column.saturating_sub(1)));
    let end = Position::new(line_number, utf16(line, line.len()));
    Diagnostic {
        range: Range::new(start, end),
        severity: Some(DiagnosticSeverity::ERROR),
        code: Some(NumberOrString::String(fault.code.to_string())),
        source: Some("loom".to_string()),
        message: fault.message.clone(),
        ..Diagnostic::default()
    }
}

/// How many UTF-16 code units the first `bytes` bytes of `line` are: a
/// fault's column counts bytes, a position's character counts UTF-16 units.
/// A count past the line's end is the line's end.
fn utf16(line: &str, bytes: usize) -> u32 {
    let units: usize = line
        .char_indices()
        .take_while(|(at, _)| *at < bytes)
        .map(|(_, character)| character.len_utf16())
        .sum();
    u32::try_from(units).unwrap_or(u32::MAX)
}
