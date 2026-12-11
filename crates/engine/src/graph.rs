//! Graph — a weave drawn as Mermaid's `stateDiagram-v2`, or as Graphviz
//! DOT (decision 0026, point 3), to be read by a person (item 24.17).
//!
//! The drawing is read from the weave and never written back. It is a
//! function of the [`Weave`] with no IO, so the binary, a language
//! server and a dashboard all draw the same thing.
//!
//! - The start has an edge from `[*]`, and each state with no way out an
//!   edge to `[*]`.
//! - Each way out is an edge with a short label, never JSON. An
//!   unconditioned `completed`, `go` or `otherwise` has none; `failed` says
//!   `failed`; `after` says its time; a condition says what it tests in
//!   words (`said`). A label longer than 30
//!   characters is cut with `…`.
//! - A state says its name, and under it what it runs: its command, after
//!   `take` or `query` when it has one of those verbs (`send refusal`,
//!   `take mechanical`, `query ci`), a list written as its words.
//! - The main path is drawn first, so the drawing lays it down the page:
//!   from the start, each state's way out with no condition, taken when
//!   its command completed or with no command, until a state is met again.
//!   Then the other states in the order the weave writes them, then each
//!   state only a way out goes to; each state's other ways out in the
//!   order written.
//! - A dead end reached only by `failed` ways out is folded: it gets no
//!   arrow, and one box lists every such state, `failed → broken, unsent`.
//!   [`Drawing::unfolded`] draws them as any other state.
//!
//! A name Mermaid would misread is drawn under an id of its own, its runs
//! of letters and digits joined by `_` (`reading_issue`) or, when
//! that is taken too, `_` and its place in the drawing, with the name as
//! its label. In a label, each character Mermaid reads is written as its
//! entity code, `#58;` for `:`, which Mermaid draws as the character.
//!
//! In DOT each state is a node `s` and its place, labelled with its name;
//! the start is drawn from a point and each end to a double circle, and a
//! command is the second line of its state's label. Both drawings are
//! written from one [`Drawing`].

use std::fmt::Write as _;
use std::time::Duration;

use serde_json::Value;
use stoe_core::{Exited, Expr, Op};

use crate::construct::{ConstructionError, Line, Loom, Verb};
use crate::define::{Weave, write_duration};

/// The name and endpoint a loom is built with to be drawn. They are the
/// host's, not the weave's, so these are any that pass, and only the
/// weave's own faults are found.
const NAME: &str = "drawn";
const ENDPOINT: &str = "http://drawn";

/// The most characters a label or a command's line is drawn with; one
/// longer is cut to this many, the last of them `…`.
const LONGEST: usize = 30;

/// The Mermaid id of the box the folded states are listed in. No other id
/// starts with `_` and a letter.
const FOLDED: &str = "_folded";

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

/// A weave as it is drawn, whatever the drawing is written in: its states
/// in the drawing's order and its edges, one for each way out. Mermaid
/// and DOT are both written from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawing {
    /// Each state, in the order it is drawn: the main path first.
    pub states: Vec<State>,
    /// The start's place in `states`.
    pub start: usize,
    /// Each way out: the main path's first, in its order, then each
    /// state's others, in the order written, the states in the order they
    /// are drawn. A state no edge leaves is an end.
    pub edges: Vec<Edge>,
    /// The places of the states folded into one box, in the order drawn:
    /// each end reached only by `failed` ways out. No edge is drawn to
    /// them. Empty when nothing is folded.
    pub folded: Vec<usize>,
}

/// One state of a [`Drawing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The state's name, as the weave writes it.
    pub name: String,
    /// What it runs, `take work` or `send refusal`, or `None` for a state
    /// with no command (decision 0028, item 24.17).
    pub command: Option<String>,
}

/// One way out of a [`Drawing`], between two of its states' places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// The place of the state it leaves.
    pub from: usize,
    /// The place of the state it goes to.
    pub to: usize,
    /// Its short label, or `None` for a way out with no condition taken
    /// when the command completed or with no command.
    pub label: Option<String>,
}

/// One way out as it is read, before the drawing's order is known.
struct Read {
    from: usize,
    to: usize,
    label: Option<String>,
    /// Whether it has no condition and is taken when the command completed
    /// or with no command: the way the main path goes.
    plain: bool,
    /// Whether it is taken when the command failed.
    failed: bool,
}

impl Drawing {
    /// The weave `weave` as it is drawn, its dead ends reached only by
    /// `failed` folded.
    ///
    /// # Errors
    ///
    /// Every fault building the loom finds, as the host refuses the weave
    /// for at its start: a weave with faults is not drawn.
    pub fn of(weave: &Weave) -> Result<Self, Vec<ConstructionError>> {
        let mut parts = weave.clone().parts::<Value, ()>(NAME)?;
        parts.manifest.endpoint = ENDPOINT.to_string();
        let loom = Loom::new(parts)?;
        let names = loom.states();
        let place = |name: &str| names.iter().position(|state| state == name).unwrap_or(0);

        let mut read = Vec::new();
        for (from, name) in names.iter().enumerate() {
            let conditions = weave.conditions(name);
            let mut timeouts = loom
                .timeouts()
                .iter()
                .filter(|timeout| timeout.state == *name);
            let rows = loom.table().iter().filter(|row| row.from == *name);
            for (index, row) in rows.enumerate() {
                let condition = conditions.get(index).copied().flatten();
                let label = match row.exited {
                    Some(Exited::Failed) => Some(condition.map_or_else(
                        || "failed".to_string(),
                        |condition| format!("failed, {}", said(condition)),
                    )),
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
                    Some(Exited::Completed) | None => condition.map(said),
                };
                read.push(Read {
                    from,
                    to: place(&row.to),
                    plain: label.is_none(),
                    failed: row.exited == Some(Exited::Failed),
                    label: label.map(|label| cut(&label)),
                });
            }
        }

        // The main path: from the start, each state's last plain way out,
        // until a state is met again.
        let start = place(loom.start());
        let mut path = vec![start];
        let mut steps = Vec::new();
        while let Some((index, way)) = path.last().and_then(|at| {
            read.iter()
                .enumerate()
                .rfind(|(_, way)| way.from == *at && way.plain)
        }) {
            if path.contains(&way.to) {
                break;
            }
            path.push(way.to);
            steps.push(index);
        }
        let rest: Vec<usize> = (0..names.len()).filter(|at| !path.contains(at)).collect();
        let mut order = path;
        order.extend(rest);
        let drawn = |old: usize| order.iter().position(|at| *at == old).unwrap_or(0);

        let states = order
            .iter()
            .filter_map(|old| names.get(*old))
            .map(|name| State {
                name: name.clone(),
                command: loom.command(name).map(|command| {
                    let line = match &command.line {
                        Line::String(line) => line.clone(),
                        Line::List(words) => words.join(" "),
                    };
                    cut(&match command.verb {
                        Verb::Run => line,
                        Verb::Take => format!("take {line}"),
                        Verb::Query => format!("query {line}"),
                    })
                }),
            })
            .collect();
        let edge = |way: &Read| Edge {
            from: drawn(way.from),
            to: drawn(way.to),
            label: way.label.clone(),
        };
        let mut edges: Vec<Edge> = steps
            .iter()
            .filter_map(|index| read.get(*index))
            .map(edge)
            .collect();
        for old in &order {
            edges.extend(
                read.iter()
                    .enumerate()
                    .filter(|(index, way)| way.from == *old && !steps.contains(index))
                    .map(|(_, way)| edge(way)),
            );
        }
        let folded = order
            .iter()
            .filter(|old| {
                **old != start
                    && !read.iter().any(|way| way.from == **old)
                    && read
                        .iter()
                        .filter(|way| way.to == **old)
                        .all(|way| way.failed)
                    && read.iter().any(|way| way.to == **old)
            })
            .map(|old| drawn(*old))
            .collect();
        Ok(Self {
            states,
            start: 0,
            edges,
            folded,
        })
    }

    /// The drawing with nothing folded: every state drawn with its arrows
    /// (`sto graph --all`).
    #[must_use]
    pub fn unfolded(mut self) -> Self {
        self.folded.clear();
        self
    }

    /// The drawing written as Mermaid's `stateDiagram-v2`, top to bottom,
    /// one line for each statement, each ending in a new line.
    #[must_use]
    pub fn mermaid(&self) -> String {
        let ids = self.ids();
        let id = |place: usize| ids.get(place).map_or("", String::as_str);

        let mut text = String::from("stateDiagram-v2\n    direction TB\n");
        for (place, (state, id)) in self.states.iter().zip(&ids).enumerate() {
            if *id != state.name && !self.folded.contains(&place) {
                let _ = writeln!(text, "    state \"{}\" as {id}", escaped(&state.name));
            }
        }
        if let Some(label) = self.fold_label(", ") {
            let _ = writeln!(text, "    state \"{}\" as {FOLDED}", escaped(&label));
        }
        for (place, (state, id)) in self.states.iter().zip(&ids).enumerate() {
            if let Some(command) = &state.command
                && !self.folded.contains(&place)
            {
                let _ = writeln!(text, "    {id} : {}", escaped(command));
            }
        }
        let _ = writeln!(text, "    [*] --> {}", id(self.start));
        for edge in self.drawn_edges() {
            let (from, to) = (id(edge.from), id(edge.to));
            match &edge.label {
                Some(label) => {
                    let _ = writeln!(text, "    {from} --> {to}: {}", escaped(label));
                }
                None => {
                    let _ = writeln!(text, "    {from} --> {to}");
                }
            }
        }
        for place in self.drawn_ends() {
            let _ = writeln!(text, "    {} --> [*]", id(place));
        }
        text
    }

    /// The drawing written as Graphviz DOT, top to bottom, one statement a
    /// line, each ending in a new line: a dashboard draws a drawing it has
    /// added to (item 24.12).
    #[must_use]
    pub fn dot(&self) -> String {
        let mut text = String::from(concat!(
            "digraph {\n",
            "    rankdir=TB;\n",
            "    node [shape=box, style=\"rounded,filled\", fillcolor=\"white\"];\n",
            "    start [shape=point, label=\"\", fillcolor=\"black\"];\n",
            "    end [shape=doublecircle, label=\"\"];\n",
        ));
        for (place, state) in self.states.iter().enumerate() {
            if self.folded.contains(&place) {
                continue;
            }
            let mut label = quoted(&state.name);
            if let Some(command) = &state.command {
                label.push_str("\\n");
                label.push_str(&quoted(command));
            }
            let _ = writeln!(text, "    s{place} [label=\"{label}\"];");
        }
        if let Some(label) = self.fold_label("\n") {
            let _ = writeln!(text, "    folded [label=\"{}\"];", quoted(&label));
        }
        let _ = writeln!(text, "    start -> s{};", self.start);
        for edge in self.drawn_edges() {
            let (from, to) = (edge.from, edge.to);
            match &edge.label {
                Some(label) => {
                    let label = quoted(label);
                    let _ = writeln!(text, "    s{from} -> s{to} [label=\"{label}\"];");
                }
                None => {
                    let _ = writeln!(text, "    s{from} -> s{to};");
                }
            }
        }
        for place in self.drawn_ends() {
            let _ = writeln!(text, "    s{place} -> end;");
        }
        text.push_str("}\n");
        text
    }

    /// The edges drawn: each but those to a folded state.
    fn drawn_edges(&self) -> impl Iterator<Item = &Edge> {
        self.edges
            .iter()
            .filter(|edge| !self.folded.contains(&edge.to))
    }

    /// The places of the ends drawn with an edge to the end: each state no
    /// edge leaves, but the folded.
    fn drawn_ends(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.states.len())
            .filter(|place| !self.folded.contains(place))
            .filter(|place| !self.edges.iter().any(|edge| edge.from == *place))
    }

    /// The label of the box the folded states are listed in, `failed →`
    /// then each state's name, `between` them, each with its command, if
    /// it has one, in brackets; `None` when nothing is folded.
    fn fold_label(&self, between: &str) -> Option<String> {
        let names: Vec<String> = self
            .folded
            .iter()
            .filter_map(|place| self.states.get(*place))
            .map(|state| match &state.command {
                Some(command) => format!("{} ({})", state.name, command.replace('\n', ", ")),
                None => state.name.clone(),
            })
            .collect();
        let first = if between == "\n" { "\n" } else { " " };
        (!names.is_empty()).then(|| format!("failed →{first}{}", names.join(between)))
    }

    /// Each state's Mermaid id: its name when Mermaid reads it as written;
    /// else its runs of ASCII letters and digits joined by `_`, when that is
    /// read as written and no other state has it; else `_` and its place.
    fn ids(&self) -> Vec<String> {
        let names: Vec<&str> = self
            .states
            .iter()
            .map(|state| state.name.as_str())
            .filter(|name| plain(name))
            .collect();
        let mut ids: Vec<String> = Vec::with_capacity(self.states.len());
        for (place, state) in self.states.iter().enumerate() {
            let near = state
                .name
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join("_");
            let id = if plain(&state.name) {
                state.name.clone()
            } else if plain(&near) && !names.contains(&near.as_str()) && !ids.contains(&near) {
                near
            } else {
                format!("_{place}")
            };
            ids.push(id);
        }
        ids
    }
}

/// Decision 0026, items 24.4 and 24.17. The weave `weave` drawn as
/// Mermaid's `stateDiagram-v2`, its dead ends reached only by `failed`
/// folded, as [`Drawing::mermaid`] writes it. DOT is [`Drawing::dot`].
///
/// # Errors
///
/// Every fault building the loom finds, as the host refuses the weave for
/// at its start: a weave with faults is not drawn.
pub fn mermaid(weave: &Weave) -> Result<String, Vec<ConstructionError>> {
    Ok(Drawing::of(weave)?.mermaid())
}

/// Item 24.17. The condition `expr` said in a few words, never as JSON:
///
/// - a field or what a `query` brought back: its name;
/// - a field equal to a string: the string (`refused`); to `true`: the
///   field's name; to `false`: `not` and the name; to `null`: `no` and the
///   name; to `""`: the name and `is empty`;
/// - `ne` says the same after `not`; `ne` `null` is `has` and the name, `ne`
///   `""` the name and `is not empty`;
/// - any other comparison: its two sides with `is`, `is not`, `under`, `at
///   most`, `over` or `at least` between;
/// - `all`: its parts with `and` between, `any` with `or`; a part that is
///   itself an `all` or an `any` in brackets; with no part, `always` and
///   `never`;
/// - `not`: `not` and what it holds, in brackets when it is an `all` or an
///   `any`.
///
/// A value on a comparison's right is written as itself, a list or an
/// object as `…`.
fn said(expr: &Expr) -> String {
    match expr {
        Expr::Field(name) | Expr::Query(name) => name.clone(),
        Expr::Literal(value) => written(value),
        Expr::Compare { op, left, right } => compared(*op, &said(left), right),
        Expr::All(parts) => joined(parts, " and ", "always"),
        Expr::Any(parts) => joined(parts, " or ", "never"),
        Expr::Not(inner) => format!("not {}", grouped(inner)),
    }
}

/// A comparison of the side said as `left` to `right`, said.
fn compared(op: Op, left: &str, right: &Expr) -> String {
    let Expr::Literal(value) = right else {
        return between(op, left, &said(right));
    };
    match (op, value) {
        (Op::Eq, Value::String(text)) if text.is_empty() => format!("{left} is empty"),
        (Op::Ne, Value::String(text)) if text.is_empty() => format!("{left} is not empty"),
        (Op::Eq, Value::String(text)) => text.clone(),
        (Op::Ne, Value::String(text)) => format!("not {text}"),
        (Op::Eq, Value::Bool(true)) | (Op::Ne, Value::Bool(false)) => left.to_string(),
        (Op::Eq, Value::Bool(false)) | (Op::Ne, Value::Bool(true)) => format!("not {left}"),
        (Op::Eq, Value::Null) => format!("no {left}"),
        (Op::Ne, Value::Null) => format!("has {left}"),
        (op, value) => between(op, left, &written(value)),
    }
}

/// `left` and `right` with the words of `op` between.
fn between(op: Op, left: &str, right: &str) -> String {
    let word = match op {
        Op::Eq => "is",
        Op::Ne => "is not",
        Op::Lt => "under",
        Op::Le => "at most",
        Op::Gt => "over",
        Op::Ge => "at least",
    };
    format!("{left} {word} {right}")
}

/// `parts` said with `and` or `or` between; `none` when there is none.
fn joined(parts: &[Expr], and: &str, none: &str) -> String {
    if parts.is_empty() {
        return none.to_string();
    }
    parts.iter().map(grouped).collect::<Vec<_>>().join(and)
}

/// `expr` said, in brackets when it is an `all` or an `any` of more than
/// one part.
fn grouped(expr: &Expr) -> String {
    match expr {
        Expr::All(parts) | Expr::Any(parts) if parts.len() > 1 => format!("({})", said(expr)),
        expr => said(expr),
    }
}

/// A value as it is said: a string as itself, a number, `true`, `false`
/// and `null` as JSON writes them, a list or an object as `…`.
fn written(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(_) | Value::Object(_) => "…".to_string(),
        value => value.to_string(),
    }
}

/// `text` cut to [`LONGEST`] characters, the last of them `…`, when it is
/// longer.
fn cut(text: &str) -> String {
    if text.chars().count() <= LONGEST {
        return text.to_string();
    }
    let mut short: String = text.chars().take(LONGEST - 1).collect();
    short.push('…');
    short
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
