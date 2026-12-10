//! Expressions — the blocks a guard or a condition is built from.
//!
//! Decision 0003: a guard is a tree of blocks the engine ships, so a loom's
//! definition is data. An expression reads the record as JSON, so it needs no
//! Rust type for the record, and it reads no clock: the time now and the time
//! the record entered its state are handed to it, as [`Times`].
//!
//! Decision 0014: an expression may also ask about the input, the record
//! that arrived for this one step, when there is one. It reads the input and
//! never writes it.
//!
//! Decision 0016: an expression may ask whether the input is the host's
//! record that an effect's command broke, [`Expr::Failed`]. Which record
//! type that is, is said in one place, [`failure_type`]; that the host made
//! it is said by where it came from, the leaf of the effect ([`Input`]).
//!
//! Decisions 0018 and 0020: an expression may read what a `query` brought
//! back, [`Expr::Query`], when it is handed it. It is handed it for the one
//! try after the command ended, and reads it and never keeps it.

use std::cmp::Ordering;

use serde::de::Error as _;
use serde::ser::{Error as _, SerializeMap};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Number, Value};

use crate::types::{Guard, Input, Times};

/// How a [`Expr::Compare`] compares its two sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// The two sides are the same value.
    Eq,
    /// The two sides are different values.
    Ne,
    /// The left side is less than the right.
    Lt,
    /// The left side is less than or equal to the right.
    Le,
    /// The left side is greater than the right.
    Gt,
    /// The left side is greater than or equal to the right.
    Ge,
}

impl Op {
    fn symbol(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
        }
    }

    /// The key a comparison is written under in JSON.
    fn word(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Ne => "ne",
            Self::Lt => "lt",
            Self::Le => "le",
            Self::Gt => "gt",
            Self::Ge => "ge",
        }
    }

    /// The comparison written as `word` in JSON, when it is one.
    fn of_word(word: &str) -> Option<Self> {
        [Self::Eq, Self::Ne, Self::Lt, Self::Le, Self::Gt, Self::Ge]
            .into_iter()
            .find(|op| op.word() == word)
    }
}

/// **`LOOM-guard`.** An expression over a record, the input if there is one,
/// what a `query` brought back if it did, the time now and the time the
/// record entered its state.
///
/// Six blocks give a value: [`Expr::Field`], [`Expr::Input`],
/// [`Expr::Query`], [`Expr::Literal`], [`Expr::Now`] and
/// [`Expr::SinceEntered`]. The rest
/// result pass or an error message, as a guard does.
/// Evaluation is pure and never panics: a missing field or a value of the
/// wrong type is an error message.
///
/// An expression is data (decision 0003), and in JSON it is written to be
/// read by a person:
///
/// | block | JSON |
/// |---|---|
/// | [`Expr::Field`] | `{"field": "red_tests"}` |
/// | [`Expr::Input`] | `{"input": "green_tests"}` |
/// | [`Expr::Query`] | `{"query": "open"}` |
/// | [`Expr::Arrived`] | `{"arrived": "work-result"}` |
/// | [`Expr::Failed`] | `{"failed": "check"}` |
/// | [`Expr::Now`] | `{"now": true}` |
/// | [`Expr::SinceEntered`] | `{"since_entered": true}` |
/// | [`Expr::Compare`] | `{"ge": ["size", 3]}`; also `eq`, `ne`, `lt`, `le`, `gt` |
/// | [`Expr::Subset`] | `{"subset": members, "of": list, "message": "…"}` |
/// | [`Expr::Prefixed`] | `{"prefixed": members, "prefixes": list, "message": "…"}` |
/// | [`Expr::All`] | `{"all": [..]}` |
/// | [`Expr::Any`] | `{"any": [..]}` |
/// | [`Expr::Not`] | `{"not": inner}` |
///
/// A comparison takes a field's name, then a value (decision 0020). On the
/// left a string is the record's field of that name, and any other block
/// that gives a value is written as above. On the right anything is a
/// value, written as itself ([`Expr::Literal`]); an object whose one key is
/// `field`, `input`, `query`, `now` or `since_entered` is that block, so
/// `{"ge": ["size", {"field": "limit"}]}` compares two fields. A bare name
/// is always the record's field, so `{"eq": [{"query": "open"}, 0]}` and
/// `{"eq": ["open", {"query": "open"}]}` read what came back on either
/// side, and the record beside it. A value is
/// written only on the right of a comparison: `{"value": …}` is not read,
/// and a value anywhere else cannot be written.
///
/// Anything else is not read, a key that is not one of these included.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// The record's field of this name.
    Field(String),
    /// **`LOOM-input`.** The input's field of this name: a field of the
    /// record that arrived, read and never written. With no input there is
    /// nothing to read, which is an error message.
    Input(String),
    /// **`LOOM-query`.** The field of this name of what a `query` brought
    /// back: the JSON object it printed, handed in for the one try after it
    /// ended. With nothing come back there is nothing to read, which is an
    /// error message, so a condition that reads it does not hold.
    Query(String),
    /// **`LOOM-input`.** Passes when a record of this type arrived: the
    /// input is one. With no input it does not pass.
    Arrived(String),
    /// **`LOOM-failed`.** Passes when the input is the host's record that
    /// the command of the effect of this name broke: it crashed, printed
    /// something unreadable or ran out of time (decision 0016). The leaf of
    /// the effect gave it ([`Input::broke`]): a record of the same type
    /// that was posted or polled is an ordinary record, and does not pass.
    /// With no input it does not pass.
    Failed(String),
    /// A fixed value.
    Literal(Value),
    /// The time now, in Unix milliseconds.
    Now,
    /// How long the record has been in the state it is in, in milliseconds:
    /// the time now less the time it entered. The time of entry is not a
    /// field of the record; whoever holds the record hands it in.
    SinceEntered,
    /// Passes when `left` compares to `right` as `op` says. `Eq` and `Ne`
    /// take any two values; the ordering operators take two numbers or two
    /// strings.
    Compare {
        /// The comparison.
        op: Op,
        /// The left side: a value.
        left: Box<Expr>,
        /// The right side: a value.
        right: Box<Expr>,
    },
    /// Passes when every member of the list `members` is in the list `of`.
    /// The error is `message`, then the members that are not.
    Subset {
        /// The list whose members are looked for.
        members: Box<Expr>,
        /// The list they must be in.
        of: Box<Expr>,
        /// What the error says before it names the missing members.
        message: String,
    },
    /// Passes when every member of the list `members` starts with some
    /// member of the list `prefixes`. Both are lists of strings. The error
    /// is `message`, then the members that start with none.
    Prefixed {
        /// The list of strings that must each start with a prefix.
        members: Box<Expr>,
        /// The list of prefixes.
        prefixes: Box<Expr>,
        /// What the error says before it names the offending members.
        message: String,
    },
    /// **`LOOM-guard-all`.** Passes only when every expression passes; the
    /// error is the first one's.
    All(Vec<Expr>),
    /// **`LOOM-guard-any`.** Passes when at least one expression passes.
    Any(Vec<Expr>),
    /// **`LOOM-guard-not`.** Pass becomes an error, an error becomes pass.
    /// An expression that cannot be evaluated stays an error.
    Not(Box<Expr>),
}

/// What evaluating a condition gives: `Ok(None)` is pass, `Ok(Some(_))` is
/// the error message of a condition that does not hold, and `Err(_)` is the
/// error message of an expression that cannot be evaluated at all. Only
/// [`Expr::Not`] tells the last two apart.
type Verdict = Result<Option<String>, String>;

impl Expr {
    /// The record's field named `name`.
    pub fn field(name: impl Into<String>) -> Self {
        Self::Field(name.into())
    }

    /// The input's field named `name`.
    pub fn input(name: impl Into<String>) -> Self {
        Self::Input(name.into())
    }

    /// The field named `name` of what a `query` brought back.
    pub fn query(name: impl Into<String>) -> Self {
        Self::Query(name.into())
    }

    /// A record of type `record_type` arrived.
    pub fn arrived(record_type: impl Into<String>) -> Self {
        Self::Arrived(record_type.into())
    }

    /// The command of the effect `effect` broke.
    pub fn failed(effect: impl Into<String>) -> Self {
        Self::Failed(effect.into())
    }

    /// This expression and `other`: passes only when both do. A chain of
    /// `and` is one [`Expr::All`], in the order written.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        match self {
            Self::All(mut parts) => {
                parts.push(other);
                Self::All(parts)
            }
            first => Self::All(vec![first, other]),
        }
    }

    /// The fixed value `value`.
    pub fn literal(value: impl Into<Value>) -> Self {
        Self::Literal(value.into())
    }

    /// `left` compared to `right` by `op`.
    pub fn compare(op: Op, left: Self, right: Self) -> Self {
        Self::Compare {
            op,
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    /// Every member of `members` is in `of`; `message` opens the error.
    pub fn subset(members: Self, of: Self, message: impl Into<String>) -> Self {
        Self::Subset {
            members: Box::new(members),
            of: Box::new(of),
            message: message.into(),
        }
    }

    /// Every member of `members` starts with some member of `prefixes`;
    /// `message` opens the error.
    pub fn prefixed(members: Self, prefixes: Self, message: impl Into<String>) -> Self {
        Self::Prefixed {
            members: Box::new(members),
            prefixes: Box::new(prefixes),
            message: message.into(),
        }
    }

    /// The opposite of `inner`.
    pub fn negate(inner: Self) -> Self {
        Self::Not(Box::new(inner))
    }

    /// **`LOOM-guard`.** Evaluate against a record read as JSON and the times
    /// `at`: the time now and the time the record entered its state. A bare
    /// time in Unix milliseconds is a record that has only just entered.
    /// `None` is pass; `Some(message)` is the error.
    ///
    /// There is no input: nothing arrived, and nothing came back.
    /// [`Expr::check_with`] is handed both.
    pub fn check(&self, record: &Value, at: impl Into<Times>) -> Option<String> {
        self.check_with(record, None, None, at)
    }

    /// **`LOOM-input`** / **`LOOM-query`.** Evaluate as [`Expr::check`]
    /// does, with `input` the record that arrived for this one step, when
    /// one did, and `came_back` what a `query` brought back, when it did.
    pub fn check_with(
        &self,
        record: &Value,
        input: Option<Input<'_>>,
        came_back: Option<&Value>,
        at: impl Into<Times>,
    ) -> Option<String> {
        let seen = Seen {
            record,
            input,
            came_back,
            at: at.into(),
        };
        verdict_to_reason(self.verdict(seen))
    }

    /// Whether the expression passes for `record` at the times `at`: the
    /// result a condition gives. An expression that cannot be evaluated does
    /// not hold.
    pub fn holds<R: Serialize>(&self, record: &R, at: impl Into<Times>) -> bool {
        match serde_json::to_value(record) {
            Ok(json) => self.check(&json, at).is_none(),
            Err(_) => false,
        }
    }

    /// **`LOOM-guard`.** This expression as the guard of a transition whose
    /// record is `R`. The guard is handed the input, what came back and the
    /// times, so [`Expr::Arrived`] inside one asks about that input,
    /// [`Expr::Query`] reads what came back, [`Expr::Now`] is that time now
    /// and [`Expr::SinceEntered`] is counted from that time of entry.
    pub fn into_guard<R: Serialize + 'static, P: 'static>(self) -> Guard<R, P> {
        Box::new(
            move |record: &R,
                  input: Option<Input<'_>>,
                  came_back: Option<&Value>,
                  _params: &P,
                  at: Times| {
                match serde_json::to_value(record) {
                    Ok(json) => self.check_with(&json, input, came_back, at),
                    Err(error) => Some(format!("the record cannot be read as JSON: {error}")),
                }
            },
        )
    }

    fn verdict(&self, seen: Seen<'_>) -> Verdict {
        match self {
            Self::Arrived(record_type) => Ok(match seen.input {
                Some(input) if input.envelope_type == *record_type => None,
                Some(input) => Some(format!(
                    "a `{}` arrived, not a `{record_type}`",
                    input.envelope_type
                )),
                None => Some(format!("no `{record_type}` arrived")),
            }),
            Self::Failed(effect) => Ok(match seen.input {
                Some(input) if input.broke(effect) => None,
                Some(input) if input.envelope_type == failure_type(effect) => Some(format!(
                    "a `{}` arrived, and it is not the failure of `{effect}`: only the host makes that, and no leaf gave this one",
                    input.envelope_type
                )),
                Some(input) => Some(format!(
                    "a `{}` arrived, not the failure of `{effect}`",
                    input.envelope_type
                )),
                None => Some(format!("nothing arrived, so `{effect}` has not failed")),
            }),
            Self::Field(_)
            | Self::Input(_)
            | Self::Query(_)
            | Self::Literal(_)
            | Self::Now
            | Self::SinceEntered => match self.value(seen)? {
                Value::Bool(true) => Ok(None),
                Value::Bool(false) => Ok(Some(format!("{} is false", self.describe()))),
                other => Err(format!("{} is {other}, not true or false", self.describe())),
            },
            Self::Compare { op, left, right } => {
                let left_value = left.value(seen)?;
                let right_value = right.value(seen)?;
                if compare(*op, &left_value, &right_value)? {
                    return Ok(None);
                }
                Ok(Some(format!(
                    "expected {} {} {}, got {left_value} and {right_value}",
                    left.describe(),
                    op.symbol(),
                    right.describe()
                )))
            }
            Self::Subset {
                members,
                of,
                message,
            } => {
                let of_value = of.value(seen)?;
                let allowed = as_list(of, &of_value)?;
                let members_value = members.value(seen)?;
                let missing: Vec<String> = as_list(members, &members_value)?
                    .iter()
                    .filter(|member| !allowed.contains(member))
                    .map(display_value)
                    .collect();
                Ok(reason_if_any(message, &missing))
            }
            Self::Prefixed {
                members,
                prefixes,
                message,
            } => {
                let prefixes_value = prefixes.value(seen)?;
                let allowed = as_strings(prefixes, &prefixes_value)?;
                let members_value = members.value(seen)?;
                let outside: Vec<String> = as_strings(members, &members_value)?
                    .into_iter()
                    .filter(|member| !allowed.iter().any(|prefix| member.starts_with(prefix)))
                    .map(str::to_string)
                    .collect();
                Ok(reason_if_any(message, &outside))
            }
            Self::All(parts) => {
                for part in parts {
                    if let Some(message) = part.verdict(seen)? {
                        return Ok(Some(message));
                    }
                }
                Ok(None)
            }
            Self::Any(parts) => {
                let mut last = "no expression passed".to_string();
                for part in parts {
                    match part.verdict(seen)? {
                        None => return Ok(None),
                        Some(message) => last = message,
                    }
                }
                Ok(Some(last))
            }
            Self::Not(inner) => match inner.verdict(seen)? {
                None => Ok(Some("a condition holds that must not".to_string())),
                Some(_) => Ok(None),
            },
        }
    }

    fn value(&self, seen: Seen<'_>) -> Result<Value, String> {
        match self {
            Self::Field(name) => seen
                .record
                .get(name)
                .cloned()
                .ok_or_else(|| format!("the record has no field `{name}`")),
            Self::Input(name) => seen
                .input
                .ok_or_else(|| format!("nothing arrived, so there is no input `{name}`"))?
                .record
                .get(name)
                .cloned()
                .ok_or_else(|| format!("the input has no field `{name}`")),
            Self::Query(name) => seen
                .came_back
                .ok_or_else(|| format!("nothing came back, so there is no `{name}` to read"))?
                .get(name)
                .cloned()
                .ok_or_else(|| format!("what came back has no field `{name}`")),
            Self::Literal(value) => Ok(value.clone()),
            Self::Now => Ok(Value::from(seen.at.now)),
            Self::SinceEntered => Ok(Value::from(seen.at.in_state())),
            _ => Err("a condition was used where a value is needed".to_string()),
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::Field(name) => format!("`{name}`"),
            Self::Input(name) => format!("the input's `{name}`"),
            Self::Query(name) => format!("the `{name}` that came back"),
            Self::Literal(value) => value.to_string(),
            Self::SinceEntered => "the time in this state".to_string(),
            // Only a block that gave a value is ever described, so the
            // remaining arm is the time now.
            _ => "now".to_string(),
        }
    }
}

/// What an expression is handed: the record, the input when a record
/// arrived for this step, what a `query` brought back when it did, and the
/// times.
#[derive(Clone, Copy)]
struct Seen<'a> {
    record: &'a Value,
    input: Option<Input<'a>>,
    came_back: Option<&'a Value>,
    at: Times,
}

/// The keys an expression written as a JSON object is known by.
const KEYS: [&str; 18] = [
    "field",
    "input",
    "arrived",
    "failed",
    "now",
    "since_entered",
    "query",
    "eq",
    "ne",
    "lt",
    "le",
    "gt",
    "ge",
    "subset",
    "prefixed",
    "all",
    "any",
    "not",
];

/// The keys of the blocks that give a value: on the right of a comparison
/// an object with one of these as its one key is that block, and any other
/// JSON is a value written as itself.
const VALUE_KEYS: [&str; 5] = ["field", "input", "query", "now", "since_entered"];

/// What the error says when a value is written where it is not read.
const VALUE_IS_ITSELF: &str =
    "a value is written as itself on the right of a comparison, as in {\"ge\": [\"size\", 3]}";

/// Write the JSON object `{key: value}`.
fn serialize_entry<S: Serializer, T: Serialize + ?Sized>(
    serializer: S,
    key: &str,
    value: &T,
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(1))?;
    map.serialize_entry(key, value)?;
    map.end()
}

/// Write the JSON object of a block that names two lists and a message, its
/// keys in the order they read.
fn with_message<S: Serializer>(
    serializer: S,
    first: (&str, &Expr),
    second: (&str, &Expr),
    message: &str,
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(3))?;
    map.serialize_entry(first.0, first.1)?;
    map.serialize_entry(second.0, second.1)?;
    map.serialize_entry("message", message)?;
    map.end()
}

impl Serialize for Expr {
    /// The expression as the JSON the type documents.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Field(name) => serialize_entry(serializer, "field", name),
            Self::Input(name) => serialize_entry(serializer, "input", name),
            Self::Query(name) => serialize_entry(serializer, "query", name),
            Self::Arrived(record_type) => serialize_entry(serializer, "arrived", record_type),
            Self::Failed(effect) => serialize_entry(serializer, "failed", effect),
            Self::Literal(value) => Err(S::Error::custom(format!(
                "the value {value} stands alone, and {VALUE_IS_ITSELF}"
            ))),
            Self::Now => serialize_entry(serializer, "now", &true),
            Self::SinceEntered => serialize_entry(serializer, "since_entered", &true),
            Self::Compare { op, left, right } => {
                serialize_entry(serializer, op.word(), &(Left(left), Right(right)))
            }
            Self::Subset {
                members,
                of,
                message,
            } => with_message(serializer, ("subset", members), ("of", of), message),
            Self::Prefixed {
                members,
                prefixes,
                message,
            } => with_message(
                serializer,
                ("prefixed", members),
                ("prefixes", prefixes),
                message,
            ),
            Self::All(parts) => serialize_entry(serializer, "all", parts),
            Self::Any(parts) => serialize_entry(serializer, "any", parts),
            Self::Not(inner) => serialize_entry(serializer, "not", inner),
        }
    }
}

/// The left of a comparison: a field of the record is written as its name.
struct Left<'a>(&'a Expr);

impl Serialize for Left<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Expr::Field(name) => serializer.serialize_str(name),
            other => other.serialize(serializer),
        }
    }
}

/// The right of a comparison: a value is written as itself.
struct Right<'a>(&'a Expr);

impl Serialize for Right<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Expr::Literal(value) if reads_as_block(value) => Err(S::Error::custom(format!(
                "the value {value} would be read as an expression on the right of a comparison"
            ))),
            Expr::Literal(value) => value.serialize(serializer),
            other => other.serialize(serializer),
        }
    }
}

/// Whether `value`, on the right of a comparison, is read as a block and not
/// as itself: an object whose one key is that of a block that gives a value,
/// or `value`, which is refused.
fn reads_as_block(value: &Value) -> bool {
    match value {
        Value::Object(fields) if fields.len() == 1 => fields
            .keys()
            .any(|key| key == "value" || VALUE_KEYS.contains(&key.as_str())),
        _ => false,
    }
}

impl<'de> Deserialize<'de> for Expr {
    /// Read the JSON the type documents; anything else is an error that says
    /// what was expected.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        parse_expr(&value).map_err(D::Error::custom)
    }
}

/// The expression `value` writes.
fn parse_expr(value: &Value) -> Result<Expr, String> {
    match value {
        Value::Object(fields) => read_object(fields),
        other => Err(format!(
            "an expression is an object, such as {{\"field\": \"ready\"}}, not {other}"
        )),
    }
}

/// The left of a comparison: a string is a field's name, and anything else
/// an expression.
fn parse_left(value: &Value) -> Result<Expr, String> {
    match value {
        Value::String(name) => Ok(Expr::field(name.clone())),
        other => parse_expr(other),
    }
}

/// The right of a comparison: a block that gives a value, or else a value
/// written as itself.
fn parse_right(value: &Value) -> Result<Expr, String> {
    if reads_as_block(value) {
        parse_expr(value)
    } else {
        Ok(Expr::Literal(value.clone()))
    }
}

/// The expression the object `fields` writes: the one of [`KEYS`] it has says
/// which block it is.
fn read_object(fields: &Map<String, Value>) -> Result<Expr, String> {
    if let Some(value) = fields.get("value") {
        return Err(format!(
            "`value` is not read: {VALUE_IS_ITSELF}, so write {value} in place of {{\"value\": {value}}}"
        ));
    }
    let mut known = KEYS
        .iter()
        .filter_map(|key| Some((*key, fields.get(*key)?)));
    let (Some((key, inner)), None) = (known.next(), known.next()) else {
        return Err(format!(
            "an expression has exactly one of {}",
            KEYS.join(", ")
        ));
    };
    let beside: &[&str] = match key {
        "subset" => &["of", "message"],
        "prefixed" => &["prefixes", "message"],
        _ => &[],
    };
    if let Some(unknown) = fields
        .keys()
        .find(|name| *name != key && !beside.contains(&name.as_str()))
    {
        return Err(format!("unknown key `{unknown}` beside `{key}`"));
    }
    let part = |name: &str| {
        fields
            .get(name)
            .ok_or_else(|| format!("`{key}` needs `{name}` beside it"))
    };
    let message = || match part("message")? {
        Value::String(message) => Ok(message.clone()),
        other => Err(format!("`message` is words, not {other}")),
    };
    let listed = || match inner {
        Value::Array(parts) => parts.iter().map(parse_expr).collect::<Result<Vec<_>, _>>(),
        other => Err(format!("`{key}` is a list of expressions, not {other}")),
    };

    if let Some(op) = Op::of_word(key) {
        return match inner {
            Value::Array(sides) => match sides.as_slice() {
                [left, right] => Ok(Expr::compare(op, parse_left(left)?, parse_right(right)?)),
                _ => Err(format!(
                    "`{key}` compares exactly two: a field's name, then a value"
                )),
            },
            other => Err(format!(
                "`{key}` is a list of a field's name, then a value, not {other}"
            )),
        };
    }
    let only_true = |block: Expr| match inner {
        Value::Bool(true) => Ok(block),
        other => Err(format!("`{key}` is written `true`, not {other}")),
    };
    match key {
        "field" => match inner {
            Value::String(name) => Ok(Expr::field(name.clone())),
            other => Err(format!("`field` is a field's name, not {other}")),
        },
        "input" => match inner {
            Value::String(name) => Ok(Expr::input(name.clone())),
            other => Err(format!("`input` is a field's name, not {other}")),
        },
        "query" => match inner {
            Value::String(name) => Ok(Expr::query(name.clone())),
            other => Err(format!("`query` is a field's name, not {other}")),
        },
        "arrived" => match inner {
            Value::String(record_type) => Ok(Expr::arrived(record_type.clone())),
            other => Err(format!("`arrived` is a record type, not {other}")),
        },
        "failed" => match inner {
            Value::String(effect) => Ok(Expr::failed(effect.clone())),
            other => Err(format!("`failed` is an effect's name, not {other}")),
        },
        "now" => only_true(Expr::Now),
        "since_entered" => only_true(Expr::SinceEntered),
        "subset" => Ok(Expr::subset(
            parse_expr(inner)?,
            parse_expr(part("of")?)?,
            message()?,
        )),
        "prefixed" => Ok(Expr::prefixed(
            parse_expr(inner)?,
            parse_expr(part("prefixes")?)?,
            message()?,
        )),
        "all" => Ok(Expr::All(listed()?)),
        "any" => Ok(Expr::Any(listed()?)),
        // The one key of `KEYS` left.
        _ => Ok(Expr::negate(parse_expr(inner)?)),
    }
}

/// **`LOOM-failed`.** The record type of the host's record that the
/// command of `effect` broke: `<effect>-failed`. This is the one place the
/// name is made; [`Expr::Failed`] asks about it, beside which leaf gave the
/// record ([`Input::broke`]).
#[must_use]
pub fn failure_type(effect: &str) -> String {
    format!("{effect}-failed")
}

fn verdict_to_reason(verdict: Verdict) -> Option<String> {
    match verdict {
        Ok(result) => result,
        Err(message) => Some(message),
    }
}

fn reason_if_any(message: &str, offenders: &[String]) -> Option<String> {
    if offenders.is_empty() {
        None
    } else {
        Some(format!("{message}: {}", offenders.join(", ")))
    }
}

fn display_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn as_list<'a>(source: &Expr, value: &'a Value) -> Result<&'a Vec<Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{} is {value}, not a list", source.describe()))
}

fn as_strings<'a>(source: &Expr, value: &'a Value) -> Result<Vec<&'a str>, String> {
    as_list(source, value)?
        .iter()
        .map(|member| {
            member
                .as_str()
                .ok_or_else(|| format!("{} holds {member}, not a string", source.describe()))
        })
        .collect()
}

fn compare(op: Op, left: &Value, right: &Value) -> Result<bool, String> {
    Ok(match op {
        Op::Eq => values_equal(left, right),
        Op::Ne => !values_equal(left, right),
        Op::Lt => compare_values(left, right)?.is_lt(),
        Op::Le => compare_values(left, right)?.is_le(),
        Op::Gt => compare_values(left, right)?.is_gt(),
        Op::Ge => compare_values(left, right)?.is_ge(),
    })
}

/// Two numbers are the same when neither is greater, so `100` is `100.0`;
/// any other two values are the same when their JSON is.
fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => compare_numbers(a, b).is_eq(),
        _ => left == right,
    }
}

fn compare_values(left: &Value, right: &Value) -> Result<Ordering, String> {
    match (left, right) {
        (Value::String(a), Value::String(b)) => Ok(a.cmp(b)),
        (Value::Number(a), Value::Number(b)) => Ok(compare_numbers(a, b)),
        _ => Err(format!("{left} and {right} cannot be ordered")),
    }
}

fn compare_numbers(left: &Number, right: &Number) -> Ordering {
    match (left.as_u64(), right.as_u64()) {
        (Some(a), Some(b)) => a.cmp(&b),
        // Without serde_json's `arbitrary_precision`, which this workspace
        // does not enable, every number reads as an f64 and the fallback to
        // NaN is never taken.
        _ => f64::total_cmp(
            &left.as_f64().unwrap_or(f64::NAN),
            &right.as_f64().unwrap_or(f64::NAN),
        ),
    }
}
