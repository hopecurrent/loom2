//! Graph — a draft drawn as Mermaid's `stateDiagram-v2`, or as Graphviz
//! DOT (decision 0026, point 3).
//!
//! The drawing is read from the draft and never written back. It is a
//! function of the [`Definition`] with no IO, so the binary, a language
//! server and a dashboard all draw the same thing.
//!
//! - The start has an edge from `[*]`, and each state with no way out an
//!   edge to `[*]`.
//! - Each way out is an edge, labelled as the draft writes it: `completed` or
//!   `failed`, with `when` and its condition if it has one; `when` and its
//!   condition, as JSON; `otherwise`; `after` and its time. A way out with
//!   no condition that is its state's first has no label; one after
//!   another is `otherwise`, as the definition writes it back.
//! - A state with a command says its verb and its command under its name,
//!   `take work`, so a `completed` or `failed` out of it reads as how that
//!   command ended. A string is written as it is, a list as JSON. No state
//!   is drawn as waiting: a `take` is a command the loom runs (decision
//!   0028).
//! - The order is the same every time: the start, then the states in the
//!   order the draft writes them, then each state only a way out goes to;
//!   within a state, its ways out in the order written.
//!
//! A name Mermaid would misread is drawn under an id of its own, `_` and
//! its place in the drawing, with the name as its label. In a label, each
//! character Mermaid reads is written as its entity code, `#58;` for `:`,
//! which Mermaid draws as the character.
//!
//! In DOT each state is a node `s` and its place, labelled with its name;
//! the start is drawn from a point and each end to a double circle, and a
//! command is the second line of its state's label. Both
//! drawings are written from one [`Drawing`].

use std::fmt::Write as _;
use std::time::Duration;

use serde_json::Value;
use stoe_core::Exited;

use crate::construct::{ConstructionError, Line, Loom, Verb};
use crate::define::{Definition, write_duration};

/// The name and endpoint a loom is built with to be drawn. They are the
/// host's, not the draft's, so these are any that pass, and only the
/// draft's own faults are found.
const NAME: &str = "drawn";
const ENDPOINT: &str = "http://drawn";

/// What Mermaid reads as one of its own words when it stands as a state's
/// id, in lower case: its reader ignores case.
const WORDS: [&str; 16] = [
    "state",
    "note",
    "direction",
    "classdef",
    "class",
    "style",
    "linkstyle",
    "end",
    "as",
    "click",
    "hide",
    "scale",
    "acctitle",
    "accdescr",
    "default",
    "statediagram",
];

/// A draft as it is drawn, whatever the drawing is written in: its states
/// in the drawing's order and its edges, one for each way out. Mermaid
/// and DOT are both written from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawing {
    /// Each state, in the order it is drawn.
    pub states: Vec<State>,
    /// The start's place in `states`.
    pub start: usize,
    /// Each way out, its state's in the order written, the states in the
    /// order they are drawn. A state no edge leaves is an end.
    pub edges: Vec<Edge>,
}

/// One state of a [`Drawing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The state's name, as the draft writes it.
    pub name: String,
    /// Its verb and its command, `take work`, or `None` for a state with
    /// no command (decision 0028).
    pub command: Option<String>,
}

/// One way out of a [`Drawing`], between two of its states' places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// The place of the state it leaves.
    pub from: usize,
    /// The place of the state it goes to.
    pub to: usize,
    /// What it is labelled, as the draft writes it, or `None` for the
    /// first way out of a state with no condition.
    pub label: Option<String>,
}

impl Drawing {
    /// The draft `definition` as it is drawn.
    ///
    /// # Errors
    ///
    /// Every fault building the loom finds, as the host refuses the draft
    /// for at its start: a draft with faults is not drawn.
    pub fn of(definition: &Definition) -> Result<Self, Vec<ConstructionError>> {
        let mut parts = definition.clone().parts::<Value, ()>(NAME)?;
        parts.manifest.endpoint = ENDPOINT.to_string();
        let loom = Loom::new(parts)?;
        // The draft as written, for the conditions a guard no longer shows. A
        // definition read from a draft is always written back; one built in
        // Rust with a value where none is written is not, and its `when`
        // edges are then labelled `when` alone.
        let written = serde_json::to_value(definition).unwrap_or_default();

        let names = loom.states();
        let place = |name: &str| names.iter().position(|state| state == name).unwrap_or(0);
        let states = names
            .iter()
            .map(|name| State {
                name: name.clone(),
                command: loom.command(name).map(|command| {
                    let verb = match command.verb {
                        Verb::Run => "run",
                        Verb::Take => "take",
                        Verb::Query => "query",
                    };
                    let line = match &command.line {
                        Line::String(line) => line.clone(),
                        Line::List(_) => serde_json::to_string(&command.line).unwrap_or_default(),
                    };
                    format!("{verb} {line}")
                }),
            })
            .collect();
        let mut edges = Vec::new();
        for (from, name) in names.iter().enumerate() {
            let ways = written
                .get("state")
                .and_then(|states| states.get(name))
                .and_then(|state| state.get("move"))
                .and_then(Value::as_array);
            let mut timeouts = loom
                .timeouts()
                .iter()
                .filter(|timeout| timeout.state == *name);
            let rows = loom.table().iter().filter(|row| row.from == *name);
            for (index, row) in rows.enumerate() {
                let when = ways
                    .and_then(|ways| ways.get(index))
                    .and_then(|way| way.get("when"))
                    .map(|condition| format!("when {condition}"));
                let label = match row.exited {
                    Some(Exited::Completed) => Some(beside("completed", when)),
                    Some(Exited::Failed) => Some(beside("failed", when)),
                    None if row.timeout => {
                        let after = timeouts
                            .next()
                            .map(|timeout| timeout.after)
                            .unwrap_or_default();
                        Some(format!(
                            "after {}",
                            write_duration(Duration::from_millis(after))
                        ))
                    }
                    None if row.guard.is_some() => Some(when.unwrap_or_else(|| "when".to_string())),
                    None if index == 0 => None,
                    None => Some("otherwise".to_string()),
                };
                edges.push(Edge {
                    from,
                    to: place(&row.to),
                    label,
                });
            }
        }
        Ok(Self {
            states,
            start: place(loom.start()),
            edges,
        })
    }

    /// The drawing written as Graphviz DOT, as [`dot`] writes a draft: a
    /// dashboard draws a drawing it has added to (item 24.12).
    #[must_use]
    pub fn dot(&self) -> String {
        let mut text = String::from(concat!(
            "digraph {\n",
            "    node [shape=box, style=\"rounded,filled\", fillcolor=\"white\"];\n",
            "    start [shape=point, label=\"\", fillcolor=\"black\"];\n",
            "    end [shape=doublecircle, label=\"\"];\n",
        ));
        for (place, state) in self.states.iter().enumerate() {
            let mut label = quoted(&state.name);
            if let Some(command) = &state.command {
                label.push_str("\\n");
                label.push_str(&quoted(command));
            }
            let _ = writeln!(text, "    s{place} [label=\"{label}\"];");
        }
        let _ = writeln!(text, "    start -> s{};", self.start);
        for place in 0..self.states.len() {
            for edge in self.edges.iter().filter(|edge| edge.from == place) {
                let to = edge.to;
                match &edge.label {
                    Some(label) => {
                        let label = quoted(label);
                        let _ = writeln!(text, "    s{place} -> s{to} [label=\"{label}\"];");
                    }
                    None => {
                        let _ = writeln!(text, "    s{place} -> s{to};");
                    }
                }
            }
            if self.ends(place) {
                let _ = writeln!(text, "    s{place} -> end;");
            }
        }
        text.push_str("}\n");
        text
    }

    /// Whether no edge leaves the state at `place`.
    fn ends(&self, place: usize) -> bool {
        !self.edges.iter().any(|edge| edge.from == place)
    }
}

/// Decision 0026, item 24.4. The draft `definition` drawn as Mermaid's
/// `stateDiagram-v2`, one line for each statement, each ending in a new
/// line.
///
/// # Errors
///
/// Every fault building the loom finds, as the host refuses the draft for
/// at its start: a draft with faults is not drawn.
pub fn mermaid(definition: &Definition) -> Result<String, Vec<ConstructionError>> {
    let drawing = Drawing::of(definition)?;
    let ids: Vec<String> = drawing
        .states
        .iter()
        .enumerate()
        .map(|(place, state)| {
            if plain(&state.name) {
                state.name.clone()
            } else {
                format!("_{place}")
            }
        })
        .collect();
    let id = |place: usize| ids.get(place).map_or("", String::as_str);

    let mut text = String::from("stateDiagram-v2\n");
    for (state, id) in drawing.states.iter().zip(&ids) {
        if *id != state.name {
            let _ = writeln!(text, "    state \"{}\" as {id}", escaped(&state.name));
        }
    }
    for (state, id) in drawing.states.iter().zip(&ids) {
        if let Some(command) = &state.command {
            let _ = writeln!(text, "    {id} : {}", escaped(command));
        }
    }
    let _ = writeln!(text, "    [*] --> {}", id(drawing.start));
    for (place, from) in ids.iter().enumerate() {
        for edge in drawing.edges.iter().filter(|edge| edge.from == place) {
            let to = id(edge.to);
            match &edge.label {
                Some(label) => {
                    let _ = writeln!(text, "    {from} --> {to}: {}", escaped(label));
                }
                None => {
                    let _ = writeln!(text, "    {from} --> {to}");
                }
            }
        }
        if drawing.ends(place) {
            let _ = writeln!(text, "    {from} --> [*]");
        }
    }
    Ok(text)
}

/// Decision 0026, item 24.5. The draft `definition` drawn as Graphviz DOT:
/// the same states, commands, edges and labels as [`mermaid`], one statement
/// a line, each ending in a new line.
///
/// # Errors
///
/// Every fault building the loom finds, as for [`mermaid`]: a draft with
/// faults is not drawn.
pub fn dot(definition: &Definition) -> Result<String, Vec<ConstructionError>> {
    Ok(Drawing::of(definition)?.dot())
}

/// `label` as it is written inside DOT's quotes: `"` and `\` after a
/// `\`, a new line as `\n`, which Graphviz draws as one, and any other
/// control character as a space, for SVG cannot hold one.
fn quoted(label: &str) -> String {
    let mut text = String::with_capacity(label.len());
    for c in label.chars() {
        match c {
            '"' | '\\' => {
                text.push('\\');
                text.push(c);
            }
            '\n' => text.push_str("\\n"),
            c if c.is_control() => text.push(' '),
            c => text.push(c),
        }
    }
    text
}

/// `ending`, with `when` and its condition beside it when it has one.
fn beside(ending: &str, when: Option<String>) -> String {
    when.map_or_else(|| ending.to_string(), |when| format!("{ending} {when}"))
}

/// Whether Mermaid reads `name` as written when it stands as a state's id:
/// an ASCII letter, then ASCII letters, digits and `_`, and not one of its
/// words. A name holding `style` or `classdef` is not: Mermaid rewrites a
/// line that holds either before a `:` and ends in `;`, which a label
/// written with entity codes can.
fn plain(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.starts_with(|first: char| first.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !WORDS.contains(&lower.as_str())
        && !lower.contains("style")
        && !lower.contains("classdef")
}

/// `label` with each character Mermaid reads written as its entity code:
/// `:` ends an id and starts a label, `;` ends a statement, `#` starts an
/// entity code, `"` ends a name, `%%` starts a comment or a directive,
/// `<`, `>` and `&` are HTML, a backtick starts Markdown, and a control
/// character, a new line among them, ends a line.
fn escaped(label: &str) -> String {
    let mut text = String::with_capacity(label.len());
    for c in label.chars() {
        if matches!(c, ':' | ';' | '#' | '"' | '%' | '<' | '>' | '&' | '`') || c.is_control() {
            let _ = write!(text, "#{};", u32::from(c));
        } else {
            text.push(c);
        }
    }
    text
}
