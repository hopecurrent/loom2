//! Check — every fault the host would refuse a weave for, each placed in
//! the weave's text (decision 0026, point 2).
//!
//! [`check`] is a function of the text: it reads the weave as the host
//! does, with [`Weave::from_json`], builds it as the host does, with
//! [`refused`], and says what building it returns. It
//! adds no rule of its own. A weave that does not parse is one fault, at
//! serde's own line and column; a weave that parses has every
//! [`ConstructionError`] building it returns, each placed at the key it is
//! about.
//!
//! A weave names no stol and no address (decision 0020): those are the
//! host's. [`refused`] builds the weave under a name and an address that
//! pass, so a fault it says is the weave's; the drawing asks it too.
//!
//! [`warnings`] says what the host starts a weave with but is likely a
//! slip: a way out to a state the weave does not write under `state`, and
//! a state only a post can reach. Each is placed and said as a fault is,
//! and `check` does not say it.
//!
//! [`namings`] reads the same weave with the same reader of positions,
//! and says each place a state is named: its key under `state`, `start`'s
//! value, and each way out's state. A language server goes to a state,
//! renames it and says what it does from them.
//!
//! No IO, so a language server calls it in its own process.

use std::fmt;

use serde::Serialize;
use serde_json::error::Category;

use stol_engine::construct::{ConstructionError, Stol};
use stol_engine::define::Weave;

/// The name a weave is built under: one [`Stol::new`] takes.
const NAME: &str = "weave";

/// The address a weave is built at: one [`Stol::new`] takes.
const ADDRESS: &str = "http://127.0.0.1";

/// One fault in a weave, and where in its text it is. As data (`stol
/// check --json`) it is `{"line", "column", "path", "code", "message"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fault {
    /// The line, counted from 1.
    pub line: usize,
    /// The column, counted from 1 in bytes, as serde counts it.
    pub column: usize,
    /// A JSON Pointer (RFC 6901) to what the fault is about: empty for the
    /// whole weave.
    pub path: String,
    /// The kind of fault, a short stable name in kebab case
    /// (`dead-way-out`, `unknown-start`, …): an editor keys on it, and it
    /// does not change when the message's words do.
    pub code: &'static str,
    /// What is wrong, in the words the host refuses the weave with.
    pub message: String,
}

impl fmt::Display for Fault {
    /// `<line>:<column>: <message>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

/// Where a weave names a state: which name, and the bytes of the name
/// inside its quotes, as written, escapes and all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Naming {
    /// The state's name, its escapes read.
    pub state: String,
    /// The byte offset of the name's first byte, after its opening quote.
    pub start: usize,
    /// The byte offset of its closing quote.
    pub end: usize,
    /// What names it there.
    pub place: Place,
}

/// What names a state at a [`Naming`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// A key under `state`: where the state is written.
    Key,
    /// The value of `start`.
    Start,
    /// The state a way out goes to: its `go`, `otherwise`, `completed` or
    /// `failed`.
    WayOut,
}

/// The keys of a way out that hold the state it goes to (decision 0021).
const GOES: [&str; 4] = ["go", "otherwise", "completed", "failed"];

/// Each place `weave` names a state, in the order written: `start`'s
/// value, each key under `state`, and each way out's state under `move`.
/// None when the weave is not JSON. Only names written as strings are
/// places: anything else is a fault [`check`] says.
#[must_use]
pub fn namings(weave: &str) -> Vec<Naming> {
    if serde_json::from_str::<serde_json::Value>(weave).is_err() {
        return Vec::new();
    }
    let Some(tree) = Reader::new(weave).value() else {
        // Not covered: the reader reads all JSON that serde has read.
        return Vec::new();
    };
    let mut found = Vec::new();
    for member in tree.members() {
        match member.key.as_str() {
            "start" => found.extend(named(&member.value, Place::Start)),
            "state" => {
                for state in member.value.members() {
                    found.push(Naming {
                        state: state.key.clone(),
                        start: state.at + 1,
                        end: state.key_end - 1,
                        place: Place::Key,
                    });
                    let ways = state
                        .value
                        .member("move")
                        .map_or(&[][..], |ways| ways.value.items());
                    for way in ways.iter().flat_map(Node::members) {
                        if GOES.contains(&way.key.as_str()) {
                            found.extend(named(&way.value, Place::WayOut));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// `node` as a [`Naming`] at `place`, when it is a string.
fn named(node: &Node, place: Place) -> Option<Naming> {
    match &node.kind {
        Kind::Text(state) => Some(Naming {
            state: state.clone(),
            start: node.at + 1,
            end: node.end - 1,
            place,
        }),
        Kind::Object(_) | Kind::List(_) | Kind::Leaf => None,
    }
}

/// Every fault the host would refuse the weave `text` for at its start, in the
/// order the host finds them; none when it would start it.
///
/// A weave that does not parse is one fault, placed where serde stopped.
/// Otherwise each fault that building it returns, all of them, placed at
/// the key it is about: a way out's at its entry under `move`, a state's
/// at its key under `state`, the start's at `start`. A fault that names no
/// place is at 1:1.
#[must_use]
pub fn check(text: &str) -> Vec<Fault> {
    let weave = match Weave::from_json(text) {
        Ok(weave) => weave,
        Err(error) => return vec![unread(&error)],
    };
    let errors = refused(&weave);
    let tree = Reader::new(text).value();
    errors
        .iter()
        .map(|error| {
            let (at, path) = tree
                .as_ref()
                .and_then(|tree| about(tree, error))
                .unwrap_or_default();
            let (line, column) = line_and_column(text, at);
            Fault {
                line,
                column,
                path: pointer(&path),
                code: code(error),
                message: error.to_string(),
            }
        })
        .collect()
}

/// Every fault building `weave` finds, in the order the host finds them:
/// what [`Weave::parts`] and [`Stol::new`] refuse it for. None when the
/// host would start it.
///
/// A weave names no stol and no address (decision 0020), so it is built
/// under a name and an address that pass, made up here and nowhere else,
/// and every fault said is the weave's (decision 0034, point 4). [`check`]
/// places each in the weave's text, and the drawing draws no weave that
/// has one.
#[must_use]
pub fn refused(weave: &Weave) -> Vec<ConstructionError> {
    match weave.clone().parts::<serde_json::Value, ()>(NAME) {
        Ok(mut parts) => {
            parts.manifest.endpoint = ADDRESS.to_string();
            Stol::new(parts).err().unwrap_or_default()
        }
        Err(errors) => errors,
    }
}

/// Every warning of the weave `text`: what the host does not refuse it for, but
/// that is likely not what was meant; none when the weave does not parse.
/// Each is a [`Fault`], so it is placed and said as one is.
///
/// One for each way out to a state the weave does not write under `state`,
/// code `unwritten-state`, placed at its entry under `move` as [`check`]
/// places a way out's fault: the stol makes such a state, with no way out,
/// so a record that takes the way out stays there.
///
/// Then one for each state written under `state` that is not the start and
/// that no way out of another state goes to, code `reached-only-by-a-post`,
/// placed at its key under `state` as a state's fault is: only a post that
/// names it places a record there (`STOL-side-channel`), which may be
/// meant, or may be a way out written to the wrong state.
///
/// [`check`] says neither, for the host starts such a weave.
#[must_use]
pub fn warnings(text: &str) -> Vec<Fault> {
    let Ok(weave) = Weave::from_json(text) else {
        return Vec::new();
    };
    let tree = Reader::new(text).value();
    let posted = weave.reached_only_by_a_post().into_iter().map(|state| {
        let (at, path) = tree
            .as_ref()
            .and_then(|tree| state_key(tree, state))
            .unwrap_or_default();
        let (line, column) = line_and_column(text, at);
        Fault {
            line,
            column,
            path: pointer(&path),
            code: "reached-only-by-a-post",
            message: format!(
                "state \"{state}\": it is not the start and no way out goes to it; only a post that names it, POST /records?state={state}, places a record here"
            ),
        }
    });
    weave
        .unwritten()
        .into_iter()
        .map(|(row, from, to)| {
            let (at, path) = tree
                .as_ref()
                .and_then(|tree| way_out(tree, row))
                .unwrap_or_default();
            let (line, column) = line_and_column(text, at);
            Fault {
                line,
                column,
                path: pointer(&path),
                code: "unwritten-state",
                message: format!(
                    "state \"{from}\": the way out to \"{to}\" goes to a state the weave does not write under \"state\"; the stol makes it a state with no way out"
                ),
            }
        })
        .chain(posted)
        .collect()
}

/// A fault of kind `code` saying `message` of the key at `path` in
/// `weave`, each step a key of an object or the index of a list's item:
/// placed at the last key's opening quote, or at the item, or at 1:1 when
/// the weave has no such key. What the host refuses a weave for that
/// it learns elsewhere, as a command it cannot find, is said here.
#[must_use]
pub fn at(weave: &str, path: &[&str], code: &'static str, message: String) -> Fault {
    let found = Reader::new(weave).value().and_then(|tree| {
        let mut node = &tree;
        let mut at = None;
        for key in path {
            if let Some(member) = node.member(key) {
                at = Some(member.at);
                node = &member.value;
            } else {
                // A list is stepped into by the index of an item, at the item.
                node = node.items().get(key.parse::<usize>().ok()?)?;
                at = Some(node.at);
            }
        }
        at
    });
    let (line, column) = line_and_column(weave, found.unwrap_or_default());
    Fault {
        line,
        column,
        path: pointer(&path.iter().map(ToString::to_string).collect::<Vec<_>>()),
        code,
        message,
    }
}

/// The fault of a text that does not parse: serde's message, at serde's
/// place, which its message no longer says.
#[must_use]
pub fn unread(error: &serde_json::Error) -> Fault {
    let (line, column) = (error.line(), error.column());
    let message = error.to_string();
    let place = format!(" at line {line} column {column}");
    // `Io` is not reached: the weave is read from a string.
    let code = match error.classify() {
        Category::Syntax | Category::Eof => "not-json",
        Category::Data | Category::Io => "not-a-weave",
    };
    Fault {
        line: line.max(1),
        column: column.max(1),
        path: String::new(),
        code,
        message: message.strip_suffix(&place).unwrap_or(&message).to_string(),
    }
}

/// The stable name of `error`'s kind, in kebab case.
fn code(error: &ConstructionError) -> &'static str {
    match error {
        ConstructionError::EmptyTable => "empty-table",
        ConstructionError::EmptyField { .. } => "empty-field",
        // Not covered: a dead row of a weave is said first as a dead way
        // out, before or after a command, and no weave tried reaches this.
        ConstructionError::DeadRow { .. } => "dead-row",
        // Not covered: a weave is built under a name and an address that
        // pass, so neither of these two is ever said of it.
        ConstructionError::InvalidName { .. } => "invalid-name",
        ConstructionError::InvalidEndpoint { .. } => "invalid-endpoint",
        ConstructionError::NoStart => "no-start",
        ConstructionError::DeadWayOut { .. } => "dead-way-out",
        ConstructionError::UnknownStart { .. } => "unknown-start",
        ConstructionError::TwoCommands { .. } => "two-commands",
        ConstructionError::NoCommand { .. } => "no-command",
        ConstructionError::DeadAfterCommand { .. } => "dead-after-command",
        ConstructionError::BesideCommand { .. } => "beside-command",
        ConstructionError::UnknownSay { .. } => "unknown-say",
    }
}

/// Where in the weave `error` is, as a byte offset and the keys and
/// indices that lead there; `None` when it names no place.
fn about(tree: &Node, error: &ConstructionError) -> Option<(usize, Vec<String>)> {
    match error {
        ConstructionError::NoStart | ConstructionError::UnknownStart { .. } => tree
            .member("start")
            .map(|start| (start.at, vec!["start".to_string()])),
        ConstructionError::TwoCommands { state } => state_key(tree, state),
        ConstructionError::EmptyField { row, .. }
        | ConstructionError::DeadRow { row, .. }
        | ConstructionError::DeadWayOut { row, .. }
        | ConstructionError::NoCommand { row, .. }
        | ConstructionError::DeadAfterCommand { row, .. }
        | ConstructionError::BesideCommand { row, .. } => way_out(tree, *row),
        ConstructionError::UnknownSay { row, .. } => say_of(tree, *row),
        ConstructionError::EmptyTable
        | ConstructionError::InvalidName { .. }
        | ConstructionError::InvalidEndpoint { .. } => None,
    }
}

/// The `say` of the way out that is the table's row `row`: the key, or the
/// way out when the key cannot be found in it.
fn say_of(tree: &Node, row: usize) -> Option<(usize, Vec<String>)> {
    let (at, path) = way_out(tree, row)?;
    let found = (|| {
        let index: usize = path.get(3)?.parse().ok()?;
        let ways = tree.member("state")?.value.member(path.get(1)?)?;
        let way = ways.value.member("move")?.value.items().get(index)?;
        way.member("say")
    })();
    Some(match found {
        Some(say) => (say.at, [path, vec!["say".to_string()]].concat()),
        None => (at, path),
    })
}

/// The key under `state` that writes `state`.
fn state_key(tree: &Node, state: &str) -> Option<(usize, Vec<String>)> {
    tree.member("state")?
        .value
        .member(state)
        .map(|named| (named.at, vec!["state".to_string(), state.to_string()]))
}

/// The entry under `move` that is the table's row `row`: the rows are the
/// ways out in the order written, state by state (`Weave::parts`).
fn way_out(tree: &Node, row: usize) -> Option<(usize, Vec<String>)> {
    let states = tree.member("state")?.value.members();
    states
        .iter()
        .flat_map(|state| {
            let ways = state
                .value
                .member("move")
                .map_or(&[][..], |ways| ways.value.items());
            ways.iter().enumerate().map(move |(index, way)| {
                let path = [state.key.as_str(), "move", &index.to_string()].map(str::to_string);
                (way.at, [vec!["state".to_string()], path.to_vec()].concat())
            })
        })
        .nth(row)
}

/// The line and column of the byte at `at`, each counted from 1.
fn line_and_column(text: &str, at: usize) -> (usize, usize) {
    let before = text.as_bytes().get(..at).unwrap_or_default();
    let line = before.iter().filter(|byte| **byte == b'\n').count() + 1;
    let start = before
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |newline| newline + 1);
    (line, at - start + 1)
}

/// `path` as a JSON Pointer: each step after a `/`, `~` written `~0` and
/// `/` written `~1` (RFC 6901).
fn pointer(path: &[String]) -> String {
    path.iter()
        .map(|step| format!("/{}", step.replace('~', "~0").replace('/', "~1")))
        .collect()
}

/// A JSON value, with where it is in the text.
struct Node {
    /// The offset of its first byte.
    at: usize,
    /// The offset just past its last byte.
    end: usize,
    kind: Kind,
}

/// What a [`Node`] is: objects and lists are looked into, and a string
/// is read.
enum Kind {
    Object(Vec<Member>),
    List(Vec<Node>),
    /// A string, its escapes read.
    Text(String),
    Leaf,
}

/// One key of an object and its value.
struct Member {
    /// The key, its escapes read.
    key: String,
    /// The offset of the key's opening quote.
    at: usize,
    /// The offset just past the key's closing quote.
    key_end: usize,
    value: Node,
}

impl Node {
    /// The members, when this is an object.
    fn members(&self) -> &[Member] {
        match &self.kind {
            Kind::Object(members) => members,
            // [`namings`] reads JSON that may be no weave.
            Kind::List(_) | Kind::Text(_) | Kind::Leaf => &[],
        }
    }

    /// The items, when this is a list.
    fn items(&self) -> &[Node] {
        match &self.kind {
            Kind::List(items) => items,
            // [`namings`] reads JSON that may be no weave.
            Kind::Object(_) | Kind::Text(_) | Kind::Leaf => &[],
        }
    }

    /// The first member under `key`, when this is an object that has one.
    fn member(&self, key: &str) -> Option<&Member> {
        self.members().iter().find(|member| member.key == key)
    }
}

/// Reads JSON that serde has already read, keeping where each value and
/// key is. It is handed only text that parsed, so it checks nothing; what
/// it cannot read is `None`, and the fault is then placed at 1:1.
struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, at: 0 }
    }

    fn byte(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn blank(&mut self) {
        while matches!(self.byte(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }

    fn value(&mut self) -> Option<Node> {
        self.blank();
        let at = self.at;
        let kind = match self.byte()? {
            b'{' => Kind::Object(self.members()?),
            b'[' => Kind::List(self.items()?),
            b'"' => Kind::Text(serde_json::from_str(self.string()?).ok()?),
            _ => {
                while !matches!(
                    self.byte(),
                    None | Some(b',' | b']' | b'}' | b' ' | b'\n' | b'\r' | b'\t')
                ) {
                    self.at += 1;
                }
                Kind::Leaf
            }
        };
        // A value is never empty: one that is would be read again forever.
        (self.at > at).then_some(Node {
            at,
            end: self.at,
            kind,
        })
    }

    fn members(&mut self) -> Option<Vec<Member>> {
        let mut members = Vec::new();
        self.at += 1;
        loop {
            self.blank();
            match self.byte()? {
                b'}' => break,
                b',' => self.at += 1,
                _ => {
                    let at = self.at;
                    let key = serde_json::from_str(self.string()?).ok()?;
                    let key_end = self.at;
                    self.blank();
                    // The colon.
                    self.at += 1;
                    let value = self.value()?;
                    members.push(Member {
                        key,
                        at,
                        key_end,
                        value,
                    });
                }
            }
        }
        self.at += 1;
        Some(members)
    }

    fn items(&mut self) -> Option<Vec<Node>> {
        let mut items = Vec::new();
        self.at += 1;
        loop {
            self.blank();
            match self.byte()? {
                b']' => break,
                b',' => self.at += 1,
                _ => items.push(self.value()?),
            }
        }
        self.at += 1;
        Some(items)
    }

    /// A string, its quotes and escapes as written.
    fn string(&mut self) -> Option<&'a str> {
        let start = self.at;
        self.at += 1;
        loop {
            match self.byte()? {
                b'\\' => self.at += 2,
                b'"' => break,
                _ => self.at += 1,
            }
        }
        self.at += 1;
        self.text.get(start..self.at)
    }
}
