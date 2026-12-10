//! A definition as one JSON document (decision 0003).
//!
//! The document is written by state, in the builder's words, not as the
//! table the engine walks: see the [parent module](super) for what it looks
//! like. This module is the shape serde reads and writes, and the two
//! conversions between it and a [`Definition`].

use std::fmt;
use std::time::Duration;

use loom_core::{Exited, Expr};
use serde::de::{Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{Carries, Condition, Definition, WayOut};
use crate::construct::{Command, Line, Produced, Verb};

/// The units a length of time is written in, longest first, each with its
/// length in milliseconds.
const UNITS: [(&str, u64); 5] = [
    ("d", 86_400_000),
    ("h", 3_600_000),
    ("m", 60_000),
    ("s", 1_000),
    ("ms", 1),
];

/// Read a length of time as it is written in a document: a whole number and
/// a unit, `ms`, `s`, `m`, `h` or `d`, as in `"10m"`.
///
/// # Errors
///
/// What was expected, when `text` is anything else.
pub fn read_duration(text: &str) -> Result<Duration, String> {
    let expected = || {
        format!(
            "a length of time is a whole number and ms, s, m, h or d, as in \"10m\", not {text:?}"
        )
    };
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let (number, unit) = text.split_at(digits);
    let number: u64 = number.parse().map_err(|_| expected())?;
    let (_, length) = UNITS
        .iter()
        .find(|(name, _)| *name == unit)
        .ok_or_else(expected)?;
    Ok(Duration::from_millis(number.saturating_mul(*length)))
}

/// Write a length of time as a document does: in the longest unit that
/// gives a whole number, so one minute is `"1m"` and ninety seconds `"90s"`.
/// Only whole milliseconds are written.
#[must_use]
pub fn write_duration(duration: Duration) -> String {
    let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
    let (unit, length) = UNITS
        .iter()
        .find(|(_, length)| millis != 0 && millis % length == 0)
        // Nothing is no time in any unit.
        .unwrap_or(&("s", 1_000));
    format!("{}{unit}", millis / length)
}

/// A length of time, written as [`write_duration`] writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span(pub(super) Duration);

impl Serialize for Span {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&write_duration(self.0))
    }
}

impl<'de> Deserialize<'de> for Span {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        read_duration(&text).map(Self).map_err(D::Error::custom)
    }
}

/// The whole document.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Document {
    /// The key a definition's name was written under before decision 0020:
    /// known, so that it is refused in words.
    #[serde(default, skip_serializing)]
    loom: Option<IgnoredAny>,
    /// **`LOOM-start`.** The start, at the top of the document.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    start: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    gate: String,
    /// The key the entry states were written under before decision 0020:
    /// known, so that it is refused in words.
    #[serde(default, skip_serializing)]
    entries: Option<IgnoredAny>,
    #[serde(default)]
    state: States,
    /// The key the states were written under before decision 0020: known,
    /// so that it is refused in words.
    #[serde(default, skip_serializing)]
    states: Option<IgnoredAny>,
    #[serde(default)]
    consumes: Vec<String>,
    #[serde(default)]
    produces: Vec<Produces>,
}

/// Each state, its command and its ways out, in the order written.
///
/// A JSON object, read and written in the document's own order, which a map
/// would not keep.
#[derive(Debug, Default)]
struct States(Vec<(String, Body)>);

/// What one state holds: its command, if it has one, and its ways out.
#[derive(Debug, Default)]
struct Body {
    command: Option<(Verb, Line)>,
    ways: Vec<Way>,
}

/// **`LOOM-verb`.** The key `verb` is written under.
fn word(verb: Verb) -> &'static str {
    match verb {
        Verb::Run => "run",
        Verb::Take => "take",
        Verb::Query => "query",
    }
}

impl Serialize for States {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (state, body) in &self.0 {
            map.serialize_entry(state, body)?;
        }
        map.end()
    }
}

/// A state as it is written: one object, its command first, under its
/// verb, then its ways out, a list under `move`; `{}` when it has neither.
impl Serialize for Body {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if let Some((verb, line)) = &self.command {
            map.serialize_entry(word(*verb), line)?;
        }
        if !self.ways.is_empty() {
            map.serialize_entry("move", &self.ways)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Body {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OneState;

        impl<'de> Visitor<'de> for OneState {
            type Value = Body;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    f,
                    "a state: one object, its command under `run`, `take` or `query`, its ways out a list under `move`"
                )
            }

            fn visit_seq<A: SeqAccess<'de>>(self, _seq: A) -> Result<Body, A::Error> {
                Err(A::Error::custom(
                    "a state is one object, not a list: write its ways out under `move`, as in { \"move\": [{ \"go\": \"b\" }] }",
                ))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Body, A::Error> {
                const KEYS: [&str; 4] = ["run", "take", "query", "move"];
                let mut ways = None;
                let mut command: Option<(Verb, Line)> = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == "move" {
                        if ways.is_some() {
                            return Err(A::Error::duplicate_field("move"));
                        }
                        ways = Some(map.next_value()?);
                        continue;
                    }
                    let verb = match key.as_str() {
                        "run" => Verb::Run,
                        "take" => Verb::Take,
                        "query" => Verb::Query,
                        _ => return Err(A::Error::unknown_field(&key, &KEYS)),
                    };
                    if let Some((first, _)) = command {
                        return Err(A::Error::custom(format!(
                            "`{}` and `{key}`: a state has at most one command, under one of `run`, `take` and `query`",
                            word(first)
                        )));
                    }
                    let line = map
                        .next_value()
                        .map_err(|error| A::Error::custom(format!("`{key}`: {error}")))?;
                    command = Some((verb, line));
                }
                Ok(Body {
                    command,
                    ways: ways.unwrap_or_default(),
                })
            }
        }

        deserializer.deserialize_any(OneState)
    }
}

impl<'de> Deserialize<'de> for States {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct InOrder;

        impl<'de> Visitor<'de> for InOrder {
            type Value = States;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    f,
                    "each state with its command and the list of its ways out"
                )
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<States, A::Error> {
                let mut states = Vec::new();
                while let Some(state) = map.next_key::<String>()? {
                    let body = map
                        .next_value()
                        .map_err(|error| A::Error::custom(format!("state {state:?}: {error}")))?;
                    states.push((state, body));
                }
                Ok(States(states))
            }
        }

        deserializer.deserialize_map(InOrder)
    }
}

/// One way out of a state.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Way {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    passed: Option<GoesTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<GoesTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    when: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unless: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    otherwise: Option<GoesTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    go: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    named: Option<String>,
    /// The key a way out's runs were written under before decision 0018:
    /// known, so that it is refused in words.
    #[serde(default, skip_serializing)]
    run: Option<IgnoredAny>,
}

impl Way {
    /// The way out `way`, which is the first of its state when `first`. An
    /// unconditioned way out that follows another is written `otherwise`.
    fn of(way: &WayOut, first: bool) -> Self {
        let mut written = Self {
            passed: None,
            failed: None,
            when: None,
            unless: None,
            after: None,
            otherwise: None,
            go: Some(way.to.clone()),
            named: way.event.clone(),
            run: None,
        };
        match &way.condition {
            Condition::Always if first => {}
            Condition::Always => {
                written.otherwise = Some(GoesTo::State(way.to.clone()));
                written.go = None;
            }
            Condition::When(expr) => written.when = Some(expr.clone()),
            Condition::Unless(expr) => written.unless = Some(expr.clone()),
            Condition::After(duration) => written.after = Some(Span(*duration)),
            Condition::Exit(exited, guard) => {
                let to = Some(GoesTo::State(way.to.clone()));
                match exited {
                    Exited::Passed => written.passed = to,
                    Exited::Failed => written.failed = to,
                }
                written.when.clone_from(guard);
                written.go = None;
            }
        }
        written
    }

    /// The way out this writes, leaving `state`.
    fn way_out(self, state: &str) -> Result<WayOut, String> {
        if self.run.is_some() {
            return Err(format!(
                "state {state:?}: `run` on a way out is not read: a way out runs nothing, and a state has a command, as in {{ \"run\": \"./check\", \"move\": [...] }}"
            ));
        }
        let held: Vec<(&str, GoesTo)> = [
            ("otherwise", self.otherwise),
            ("passed", self.passed),
            ("failed", self.failed),
        ]
        .into_iter()
        .filter_map(|(key, goes)| goes.map(|goes| (key, goes)))
        .collect();
        let mut held = held.into_iter();
        let (key, to) = match (held.next(), self.go) {
            (Some((key, GoesTo::State(to))), None) => (Some(key), to),
            (Some((key, GoesTo::State(to))), Some(go)) => {
                return Err(format!(
                    "state {state:?}: `go` {go:?} beside `{key}` {to:?}; `{key}` holds the state it goes to: write {{ \"{key}\": {to:?} }}"
                ));
            }
            (Some((key, GoesTo::Flag(flag))), go) => {
                let to = go.unwrap_or_else(|| "<state>".to_string());
                return Err(format!(
                    "state {state:?}: `{key}` is {flag}; it holds the state it goes to: write {{ \"{key}\": {to:?} }} in place of `{key}` and `go`"
                ));
            }
            (None, Some(go)) => (None, go),
            (None, None) => {
                return Err(format!(
                    "state {state:?}: a way out has no `go`, the state it goes to"
                ));
            }
        };
        let two = || format!("state {state:?}: the way out to {to:?} has more than one condition");
        if held.next().is_some() {
            return Err(two());
        }
        let condition = match (key, self.when, self.unless, self.after) {
            (None | Some("otherwise"), None, None, None) => Condition::Always,
            (Some("passed"), when, None, None) => Condition::Exit(Exited::Passed, when),
            (Some("failed"), when, None, None) => Condition::Exit(Exited::Failed, when),
            (None, Some(expr), None, None) => Condition::When(expr),
            (None, None, Some(expr), None) => Condition::Unless(expr),
            (None, None, None, Some(span)) => Condition::After(span.0),
            _ => return Err(two()),
        };
        Ok(WayOut {
            from: state.to_string(),
            condition,
            to,
            event: self.named,
        })
    }
}

/// What `otherwise`, `passed` and `failed` hold: the state the way out
/// goes to (decision 0021). `true` or `false`, as it was written before, is
/// read only to be refused in words, and is never written.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum GoesTo {
    /// The state the way out goes to.
    State(String),
    /// `true` or `false`, as written before decision 0021.
    Flag(bool),
}

impl<'de> Deserialize<'de> for GoesTo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct StateOrFlag;

        impl Visitor<'_> for StateOrFlag {
            type Value = GoesTo;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "the state the way out goes to")
            }

            fn visit_str<E: serde::de::Error>(self, to: &str) -> Result<GoesTo, E> {
                Ok(GoesTo::State(to.to_string()))
            }

            fn visit_bool<E: serde::de::Error>(self, flag: bool) -> Result<GoesTo, E> {
                Ok(GoesTo::Flag(flag))
            }
        }

        deserializer.deserialize_any(StateOrFlag)
    }
}

/// A record type produced on entering a state, and what it carries.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Produces {
    record: String,
    on_entering: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    carries: Option<Carries>,
}

impl From<Definition> for Document {
    /// The document of `definition`: each state once, where it was first
    /// opened, with every way out of it in the order written. What a record
    /// type carries is written where the type is first produced.
    fn from(definition: Definition) -> Self {
        let mut states: Vec<(String, Body)> = Vec::new();
        for state in &definition.states {
            if !states.iter().any(|(name, _)| name == state) {
                states.push((state.clone(), Body::default()));
            }
        }
        for way in &definition.ways {
            // The builder writes a way out only from a state it has opened.
            if let Some((_, body)) = states.iter_mut().find(|(name, _)| *name == way.from) {
                body.ways.push(Way::of(way, body.ways.is_empty()));
            }
        }
        for command in definition.commands {
            // A command is read only into a state the document opens; the
            // first one given a state is written.
            if let Some((_, body)) = states.iter_mut().find(|(name, _)| *name == command.state) {
                body.command.get_or_insert((command.verb, command.line));
            }
        }

        let mut carries = definition.carries;
        let produces = definition
            .produces
            .into_iter()
            .map(|produced| {
                let said = carries
                    .iter()
                    .position(|(record_type, _)| *record_type == produced.record_type)
                    .map(|index| carries.remove(index).1);
                // What is left for the type was said again: the first stands.
                carries.retain(|(record_type, _)| *record_type != produced.record_type);
                Produces {
                    record: produced.record_type,
                    on_entering: produced.on_entering,
                    carries: said,
                }
            })
            .collect();

        Self {
            loom: None,
            start: definition.start,
            gate: definition.gate,
            entries: None,
            state: States(states),
            states: None,
            consumes: definition.consumes,
            produces,
        }
    }
}

impl TryFrom<Document> for Definition {
    type Error = String;

    /// The definition `document` writes.
    ///
    /// # Errors
    ///
    /// A way out with more than one condition, naming its state.
    fn try_from(document: Document) -> Result<Self, String> {
        if document.loom.is_some() {
            return Err(
                "`loom` is not read: a definition has no name; the host names the loom, with --name or else the definition's file name"
                    .to_string(),
            );
        }
        if document.entries.is_some() {
            return Err(
                "`entries` is not read: a definition names its one start, as in \"start\": \"received\", and a sender may name any other state"
                    .to_string(),
            );
        }
        let mut definition = Self {
            gate: document.gate,
            start: document.start,
            consumes: document.consumes,
            ..Self::default()
        };
        if document.states.is_some() {
            return Err(
                "`states` is not read: the states are written under `state`, each one object with its ways out under `move`"
                    .to_string(),
            );
        }
        for (state, body) in document.state.0 {
            for way in body.ways {
                definition.ways.push(way.way_out(&state)?);
            }
            if let Some((verb, line)) = body.command {
                definition.commands.push(Command {
                    state: state.clone(),
                    verb,
                    line,
                });
            }
            definition.states.push(state);
        }
        for produced in document.produces {
            if let Some(carries) = produced.carries {
                definition.carries.push((produced.record.clone(), carries));
            }
            definition.produces.push(Produced {
                record_type: produced.record,
                on_entering: produced.on_entering,
            });
        }
        Ok(definition)
    }
}

/// How wide a line of a written document may be before what it holds is
/// written one to a line instead.
const WIDTH: usize = 80;

/// JSON as it was written, keys in their order.
enum Node {
    /// A string, a number, `true`, `false` or `null`, as written.
    Leaf(String),
    /// A list.
    List(Vec<Node>),
    /// An object.
    Object(Vec<(String, Node)>),
}

/// Lay `compact` out to be read. It is JSON with no space between its
/// parts, as serde writes it. A list or an object that fits on its line
/// stays on it, and one that does not has each member on a line of its own.
pub(super) fn laid_out(compact: &str) -> String {
    let mut text = String::new();
    let node = read_node(&mut compact.chars().peekable());
    write_node(&node, 0, 0, &mut text);
    text
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// Read the members of a list or an object up to `close`, each with `member`.
fn read_members<T>(chars: &mut Chars<'_>, close: char, member: fn(&mut Chars<'_>) -> T) -> Vec<T> {
    let mut members = Vec::new();
    chars.next();
    while let Some(next) = chars.peek().copied() {
        chars.next_if(|next| *next == ',');
        if next == close {
            chars.next();
            break;
        }
        if next != ',' {
            members.push(member(chars));
        }
    }
    members
}

fn read_node(chars: &mut Chars<'_>) -> Node {
    match chars.peek() {
        Some('[') => Node::List(read_members(chars, ']', read_node)),
        Some('{') => Node::Object(read_members(chars, '}', |chars| {
            let key = read_leaf(chars);
            // The colon.
            chars.next();
            (key, read_node(chars))
        })),
        _ => Node::Leaf(read_leaf(chars)),
    }
}

/// Read a string, with its quotes and escapes, or a bare word or number.
fn read_leaf(chars: &mut Chars<'_>) -> String {
    let mut leaf = String::new();
    let quoted = chars.peek() == Some(&'"');
    while let Some(next) = chars.next_if(|next| quoted || !matches!(next, ',' | ':' | ']' | '}')) {
        leaf.push(next);
        if quoted && next == '\\' {
            leaf.extend(chars.next());
        } else if quoted && next == '"' && leaf.len() > 1 {
            break;
        }
    }
    leaf
}

/// `node` on one line.
fn on_one_line(node: &Node) -> String {
    match node {
        Node::Leaf(leaf) => leaf.clone(),
        Node::List(members) => {
            let members: Vec<String> = members.iter().map(on_one_line).collect();
            format!("[{}]", members.join(", "))
        }
        Node::Object(members) if members.is_empty() => "{}".to_string(),
        Node::Object(members) => {
            let members: Vec<String> = members
                .iter()
                .map(|(key, value)| format!("{key}: {}", on_one_line(value)))
                .collect();
            format!("{{ {} }}", members.join(", "))
        }
    }
}

/// Write `node` to `text`, which is `indent` deep and has `used` columns of
/// its line taken already.
fn write_node(node: &Node, indent: usize, used: usize, text: &mut String) {
    let line = on_one_line(node);
    let members: Vec<(Option<&String>, &Node)> = match node {
        Node::Object(members) => members
            .iter()
            .map(|(key, value)| (Some(key), value))
            .collect(),
        Node::List(members) => members.iter().map(|member| (None, member)).collect(),
        Node::Leaf(_) => Vec::new(),
    };
    // One column is kept for the comma that may follow.
    if members.is_empty() || used + line.len() < WIDTH {
        text.push_str(&line);
        return;
    }
    let (open, close) = match node {
        Node::Object(_) => ('{', '}'),
        _ => ('[', ']'),
    };
    let inner = indent + 2;
    text.push(open);
    for (index, (key, member)) in members.iter().enumerate() {
        text.push_str(if index == 0 { "\n" } else { ",\n" });
        text.push_str(&" ".repeat(inner));
        let mut used = inner;
        if let Some(key) = key {
            text.push_str(key);
            text.push_str(": ");
            used += key.len() + 2;
        }
        write_node(member, inner, used, text);
    }
    text.push('\n');
    text.push_str(&" ".repeat(indent));
    text.push(close);
}
