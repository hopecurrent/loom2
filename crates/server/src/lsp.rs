//! `loom lsp`: a language server, the Language Server Protocol over stdio
//! (decision 0026, point 7).
//!
//! On open and on each change of a document it runs
//! [`stoe_engine::check::check`] on the document's text, in this process,
//! and publishes every fault as a diagnostic: its range from the fault's
//! line and column to the end of that line, the fault's `code`, its
//! message, severity error. Each of
//! [`stoe_engine::check::warnings`] follows, placed and said the same way,
//! severity warning. A document with no fault gets an empty list, so
//! the faults said before clear; so does a document that is closed.
//!
//! It also goes to a state, renames one, and says what one does (item
//! 24.9), each from the places [`stoe_engine::check::namings`] finds a
//! state named, with the reader of positions faults are placed with:
//!
//! - **Go to definition** on any place a state is named goes to its key
//!   under `state`; nothing when no key writes it.
//! - **Rename** on any place a state is named renames it at every place, as
//!   one edit; a new name that is already a state is refused.
//! - **Hover** on any place a state is named says whether it is the start,
//!   its command or that it has none, and where each way out goes, or that
//!   it is an end.
//!
//! The editor sends the whole text on each change (full sync), and the
//! server keeps the last text of each open document, which those three ask
//! about by place alone; a close forgets it.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::process::ExitCode;

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Notification as _,
    PublishDiagnostics,
};
use lsp_types::request::{GotoDefinition, HoverRequest, Rename, Request as _};
use lsp_types::{
    Diagnostic, DiagnosticSeverity, DidChangeTextDocumentParams, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, GotoDefinitionParams, GotoDefinitionResponse, Hover, HoverContents,
    HoverParams, HoverProviderCapability, Location, MarkupContent, MarkupKind, NumberOrString,
    OneOf, Position, PublishDiagnosticsParams, Range, RenameParams, ServerCapabilities,
    TextDocumentPositionParams, TextDocumentSyncCapability, TextDocumentSyncKind, TextEdit, Uri,
    WorkspaceEdit,
};
use serde_json::Value;
use stoe_engine::check::{Fault, Naming, Place, check, namings, warnings};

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

/// The last text of each open document, by its URI. Keyed by the URI's
/// text: a [`Uri`] is not a key clippy lets be.
type Documents = BTreeMap<String, String>;

/// Answer `initialize`, then say the faults of each document opened or
/// changed, and answer going to a state, renaming one and hover, until
/// `shutdown`. Any other request is answered "method not found". Any other
/// notification, and any response, is let be. Stdin closed before
/// `shutdown` is a failure, as `exit` before it is (the protocol's 1).
fn serve(connection: &Connection) -> Result<(), Failure> {
    let capabilities = ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        definition_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Left(true)),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        ..ServerCapabilities::default()
    };
    connection.initialize(serde_json::to_value(capabilities)?)?;
    let mut documents = Documents::new();
    for message in &connection.receiver {
        match message {
            Message::Request(request) => {
                if connection.handle_shutdown(&request)? {
                    return Ok(());
                }
                connection.sender.send(answer(&documents, request).into())?;
            }
            Message::Notification(notification) => {
                keep(&mut documents, &notification);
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

/// The answer to `request`, of the texts in `documents`.
fn answer(documents: &Documents, request: Request) -> Response {
    let id = request.id.clone();
    let invalid = |error: lsp_server::ExtractError<Request>| {
        Response::new_err(
            request.id.clone(),
            ErrorCode::InvalidParams as i32,
            error.to_string(),
        )
    };
    match request.method.as_str() {
        GotoDefinition::METHOD => {
            match request
                .clone()
                .extract::<GotoDefinitionParams>(GotoDefinition::METHOD)
            {
                Ok((_, params)) => Response::new_ok(
                    id,
                    definition(documents, &params.text_document_position_params),
                ),
                Err(error) => invalid(error),
            }
        }
        Rename::METHOD => match request.clone().extract::<RenameParams>(Rename::METHOD) {
            Ok((_, params)) => match rename(documents, &params) {
                Ok(edit) => Response::new_ok(id, edit),
                Err(refused) => Response::new_err(id, ErrorCode::RequestFailed as i32, refused),
            },
            Err(error) => invalid(error),
        },
        HoverRequest::METHOD => {
            match request.clone().extract::<HoverParams>(HoverRequest::METHOD) {
                Ok((_, params)) => {
                    Response::new_ok(id, hover(documents, &params.text_document_position_params))
                }
                Err(error) => invalid(error),
            }
        }
        method => {
            let unknown = format!("loom lsp does not answer {method}");
            Response::new_err(id, ErrorCode::MethodNotFound as i32, unknown)
        }
    }
}

/// Keep the text an open or a change carries; forget it on a close.
fn keep(documents: &mut Documents, notification: &Notification) {
    let params = notification.params.clone();
    match notification.method.as_str() {
        DidOpenTextDocument::METHOD => {
            if let Ok(params) = serde_json::from_value::<DidOpenTextDocumentParams>(params) {
                let document = params.text_document;
                documents.insert(document.uri.as_str().to_string(), document.text);
            }
        }
        DidChangeTextDocument::METHOD => {
            if let Ok(params) = serde_json::from_value::<DidChangeTextDocumentParams>(params)
                && let Some(change) = params.content_changes.into_iter().last()
            {
                documents.insert(params.text_document.uri.as_str().to_string(), change.text);
            }
        }
        DidCloseTextDocument::METHOD => {
            if let Ok(params) = serde_json::from_value::<DidCloseTextDocumentParams>(params) {
                documents.remove(params.text_document.uri.as_str());
            }
        }
        _ => {}
    }
}

/// The text of the document `at` asks about, and the naming of a state at
/// its place: the cursor in the name or just after it.
fn named<'a>(
    documents: &'a Documents,
    at: &TextDocumentPositionParams,
) -> Option<(&'a str, Naming, Vec<Naming>)> {
    let text = documents.get(at.text_document.uri.as_str())?;
    let offset = offset(text, at.position)?;
    let all = namings(text);
    let here = all
        .iter()
        .find(|naming| naming.start <= offset && offset <= naming.end)?
        .clone();
    Some((text, here, all))
}

/// Go to definition: the key under `state` of the state named at `at`.
fn definition(
    documents: &Documents,
    at: &TextDocumentPositionParams,
) -> Option<GotoDefinitionResponse> {
    named(documents, at).and_then(|(text, here, all)| {
        all.into_iter()
            .find(|naming| naming.place == Place::Key && naming.state == here.state)
            .map(|key| {
                let uri = at.text_document.uri.clone();
                GotoDefinitionResponse::Scalar(Location::new(uri, range(text, &key)))
            })
    })
}

/// Rename: every place the state named at `params`' place is named, as one
/// edit, or why not.
fn rename(documents: &Documents, params: &RenameParams) -> Result<Option<WorkspaceEdit>, String> {
    let at = &params.text_document_position;
    let Some((text, here, all)) = named(documents, at) else {
        return Ok(None);
    };
    let new = params.new_name.as_str();
    if all.iter().any(|naming| naming.state == new) {
        return Err(format!("\"{new}\" is already a state"));
    }
    let quoted = serde_json::to_string(new).unwrap_or_default();
    let written = quoted
        .strip_prefix('"')
        .and_then(|quoted| quoted.strip_suffix('"'))
        .unwrap_or(new);
    let edits = all
        .iter()
        .filter(|naming| naming.state == here.state)
        .map(|naming| TextEdit::new(range(text, naming), written.to_string()))
        .collect();
    #[expect(
        clippy::mutable_key_type,
        reason = "the protocol's own map of edits is keyed by Uri"
    )]
    let changes = [(at.text_document.uri.clone(), edits)]
        .into_iter()
        .collect();
    Ok(Some(WorkspaceEdit::new(changes)))
}

/// Hover: what the state named at `at` does, as Markdown.
fn hover(documents: &Documents, at: &TextDocumentPositionParams) -> Option<Hover> {
    named(documents, at).map(|(text, here, all)| Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: what(text, &here.state, &all),
        }),
        range: Some(range(text, &here)),
    })
}

/// What the state `name` of `text` does: whether it is the start, its
/// command or that it has none, and each way out, as the draft writes it,
/// or that it is an end.
fn what(text: &str, name: &str, all: &[Naming]) -> String {
    let draft: Value = serde_json::from_str(text).unwrap_or_default();
    let state = draft.get("state").and_then(|states| states.get(name));
    let mut said = format!("`{name}`");
    if all
        .iter()
        .any(|naming| naming.place == Place::Start && naming.state == name)
    {
        said.push_str(", the start");
    }
    let command = ["run", "take", "query"].into_iter().find_map(|verb| {
        let line = state?.get(verb)?;
        let line = line
            .as_str()
            .map_or_else(|| line.to_string(), str::to_string);
        Some(format!("`{verb} {line}`"))
    });
    match command {
        Some(command) => {
            let _ = write!(said, ": runs {command}.");
        }
        None => said.push_str(": no command; a record waits here until a way out opens."),
    }
    let ways = state
        .and_then(|state| state.get("move"))
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    if ways.is_empty() {
        said.push_str("\n\nAn end: no way out.");
    } else {
        said.push_str("\n\nWays out:\n");
        for way in ways {
            let _ = write!(said, "\n- {}", way_out(way));
        }
    }
    said
}

/// One way out, as the draft writes it: how it opens, then where it goes.
fn way_out(way: &Value) -> String {
    let mut opens = Vec::new();
    let mut to = None;
    for key in ["completed", "failed", "otherwise", "go"] {
        if let Some(state) = way.get(key).and_then(Value::as_str) {
            to = Some(state);
            if key != "go" {
                opens.push(key.to_string());
            }
        }
    }
    if let Some(condition) = way.get("when") {
        opens.push(format!("when `{condition}`"));
    }
    if let Some(after) = way.get("after") {
        let after = after
            .as_str()
            .map_or_else(|| after.to_string(), str::to_string);
        opens.push(format!("after {after}"));
    }
    if opens.is_empty() {
        opens.push("always".to_string());
    }
    let to = to.map_or_else(|| "nowhere".to_string(), |to| format!("`{to}`"));
    format!("{} → {to}", opens.join(" "))
}

/// The range of `naming` in `text`, in the protocol's positions.
fn range(text: &str, naming: &Naming) -> Range {
    Range::new(position(text, naming.start), position(text, naming.end))
}

/// The position of the byte at `at` in `text`.
fn position(text: &str, at: usize) -> Position {
    let before = text.get(..at).unwrap_or(text);
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |newline| newline + 1);
    let character = utf16(text.get(start..).unwrap_or_default(), at - start);
    Position::new(u32::try_from(line).unwrap_or(u32::MAX), character)
}

/// The byte `position` is at in `text`: a character past its line's end
/// is the line's end. `None` for a line the text does not have.
fn offset(text: &str, position: Position) -> Option<usize> {
    let mut start = 0;
    for _ in 0..position.line {
        start += text.get(start..)?.find('\n')? + 1;
    }
    let line = text.get(start..)?.split('\n').next().unwrap_or_default();
    let mut units = 0;
    for (at, character) in line.char_indices() {
        if units >= position.character as usize {
            return Some(start + at);
        }
        units += character.len_utf16();
    }
    Some(start + line.len())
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

/// Every fault of `text`, then every warning, as the diagnostics of the
/// document at `uri`.
fn said(uri: Uri, text: &str, version: Option<i32>) -> PublishDiagnosticsParams {
    let faults = check(text)
        .iter()
        .map(|fault| diagnostic(text, fault, DiagnosticSeverity::ERROR))
        .chain(
            warnings(text)
                .iter()
                .map(|warning| diagnostic(text, warning, DiagnosticSeverity::WARNING)),
        )
        .collect();
    PublishDiagnosticsParams::new(uri, faults, version)
}

/// `fault` as a diagnostic of `text`, of `severity`.
fn diagnostic(text: &str, fault: &Fault, severity: DiagnosticSeverity) -> Diagnostic {
    let row = fault.line.saturating_sub(1);
    let line = text.lines().nth(row).unwrap_or_default();
    let line_number = u32::try_from(row).unwrap_or(u32::MAX);
    let start = Position::new(line_number, utf16(line, fault.column.saturating_sub(1)));
    let end = Position::new(line_number, utf16(line, line.len()));
    Diagnostic {
        range: Range::new(start, end),
        severity: Some(severity),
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
