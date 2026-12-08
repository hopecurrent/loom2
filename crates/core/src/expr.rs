//! Expressions — the blocks a guard or a condition is built from.
//!
//! Decision 0003: a guard is a tree of blocks the engine ships, so a loom's
//! definition is data. An expression reads the record as JSON, so it needs no
//! Rust type for the record, and it reads no clock: the time now and the time
//! the record entered its state are handed to it, as [`Times`].

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

use serde_json::{Number, Value};

use crate::types::{Guard, Times};

/// How a [`Expr::Compare`] compares its two sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
}

/// **`LOOM-guard`.** An expression over a record, the time now and the time
/// the record entered its state.
///
/// Four blocks give a value: [`Expr::Field`], [`Expr::Literal`],
/// [`Expr::Now`] and [`Expr::SinceEntered`]. The rest answer pass or an error
/// message, as a guard does.
/// Evaluation is pure and never panics: a missing field or a value of the
/// wrong type is an error message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Expr {
    /// The record's field of this name.
    Field(String),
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
    pub fn check(&self, record: &Value, at: impl Into<Times>) -> Option<String> {
        flatten(self.verdict(record, at.into()))
    }

    /// Whether the expression passes for `record` at the times `at`: the
    /// answer a condition gives. An expression that cannot be evaluated does
    /// not hold.
    pub fn holds<R: Serialize>(&self, record: &R, at: impl Into<Times>) -> bool {
        match serde_json::to_value(record) {
            Ok(json) => matches!(self.verdict(&json, at.into()), Ok(None)),
            Err(_) => false,
        }
    }

    /// **`LOOM-guard`.** This expression as the guard of a transition whose
    /// record is `R`. The guard is handed the times, so [`Expr::Now`] inside
    /// one is that time now and [`Expr::SinceEntered`] is counted from that
    /// time of entry.
    pub fn into_guard<R: Serialize + 'static, P: 'static>(self) -> Guard<R, P> {
        Box::new(
            move |record: &R, _params: &P, at: Times| match serde_json::to_value(record) {
                Ok(json) => self.check(&json, at),
                Err(error) => Some(format!("the record cannot be read as JSON: {error}")),
            },
        )
    }

    fn verdict(&self, record: &Value, at: Times) -> Verdict {
        match self {
            Self::Field(_) | Self::Literal(_) | Self::Now | Self::SinceEntered => {
                match self.value(record, at)? {
                    Value::Bool(true) => Ok(None),
                    Value::Bool(false) => Ok(Some(format!("{} is false", self.describe()))),
                    other => Err(format!("{} is {other}, not true or false", self.describe())),
                }
            }
            Self::Compare { op, left, right } => {
                let left_value = left.value(record, at)?;
                let right_value = right.value(record, at)?;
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
                let of_value = of.value(record, at)?;
                let allowed = list(of, &of_value)?;
                let members_value = members.value(record, at)?;
                let missing: Vec<String> = list(members, &members_value)?
                    .iter()
                    .filter(|member| !allowed.contains(member))
                    .map(show)
                    .collect();
                Ok(named(message, &missing))
            }
            Self::Prefixed {
                members,
                prefixes,
                message,
            } => {
                let prefixes_value = prefixes.value(record, at)?;
                let allowed = strings(prefixes, &prefixes_value)?;
                let members_value = members.value(record, at)?;
                let outside: Vec<String> = strings(members, &members_value)?
                    .into_iter()
                    .filter(|member| !allowed.iter().any(|prefix| member.starts_with(prefix)))
                    .map(str::to_string)
                    .collect();
                Ok(named(message, &outside))
            }
            Self::All(parts) => {
                for part in parts {
                    if let Some(message) = part.verdict(record, at)? {
                        return Ok(Some(message));
                    }
                }
                Ok(None)
            }
            Self::Any(parts) => {
                let mut last = "no expression passed".to_string();
                for part in parts {
                    match part.verdict(record, at)? {
                        None => return Ok(None),
                        Some(message) => last = message,
                    }
                }
                Ok(Some(last))
            }
            Self::Not(inner) => match inner.verdict(record, at)? {
                None => Ok(Some("a condition holds that must not".to_string())),
                Some(_) => Ok(None),
            },
        }
    }

    fn value(&self, record: &Value, at: Times) -> Result<Value, String> {
        match self {
            Self::Field(name) => record
                .get(name)
                .cloned()
                .ok_or_else(|| format!("the record has no field `{name}`")),
            Self::Literal(value) => Ok(value.clone()),
            Self::Now => Ok(Value::from(at.now)),
            Self::SinceEntered => Ok(Value::from(at.in_state())),
            _ => Err("a condition was used where a value is needed".to_string()),
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::Field(name) => format!("`{name}`"),
            Self::Literal(value) => value.to_string(),
            Self::SinceEntered => "the time in this state".to_string(),
            // Only a block that gave a value is ever described, so the
            // remaining arm is the time now.
            _ => "now".to_string(),
        }
    }
}

fn flatten(verdict: Verdict) -> Option<String> {
    match verdict {
        Ok(answer) => answer,
        Err(message) => Some(message),
    }
}

fn named(message: &str, offenders: &[String]) -> Option<String> {
    if offenders.is_empty() {
        None
    } else {
        Some(format!("{message}: {}", offenders.join(", ")))
    }
}

fn show(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn list<'a>(source: &Expr, value: &'a Value) -> Result<&'a Vec<Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{} is {value}, not a list", source.describe()))
}

fn strings<'a>(source: &Expr, value: &'a Value) -> Result<Vec<&'a str>, String> {
    list(source, value)?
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
        Op::Eq => same(left, right),
        Op::Ne => !same(left, right),
        Op::Lt => order(left, right)?.is_lt(),
        Op::Le => order(left, right)?.is_le(),
        Op::Gt => order(left, right)?.is_gt(),
        Op::Ge => order(left, right)?.is_ge(),
    })
}

/// Two numbers are the same when neither is greater, so `100` is `100.0`;
/// any other two values are the same when their JSON is.
fn same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => numbers(a, b).is_eq(),
        _ => left == right,
    }
}

fn order(left: &Value, right: &Value) -> Result<Ordering, String> {
    match (left, right) {
        (Value::String(a), Value::String(b)) => Ok(a.cmp(b)),
        (Value::Number(a), Value::Number(b)) => Ok(numbers(a, b)),
        _ => Err(format!("{left} and {right} cannot be ordered")),
    }
}

fn numbers(left: &Number, right: &Number) -> Ordering {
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
