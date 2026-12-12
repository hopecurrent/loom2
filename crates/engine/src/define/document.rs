//! A weave as one JSON document (decision 0003).
//!
//! The document is written by state, in the builder's words, not as the
//! table the engine walks: see the [parent module](super) for what it looks
//! like. This module is the shape serde reads and writes, and the two
//! conversions between it and a [`Weave`].

use std::fmt;
use std::time::Duration;

use serde::de::value::{MapAccessDeserializer, SeqAccessDeserializer};
use serde::de::{DeserializeSeed, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use stol_core::{Exited, Expr};

use std::collections::BTreeMap;

use super::{Condition, WEAVECODE_VERSION, WayOut, Weave};
use crate::construct::{Command, Line, Verb};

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
struct Span(Duration);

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
///
/// Each fault of the document is raised while serde reads the value it is
/// about, so serde_json places it at that value's line and column (finding
/// 82): `weavecode`, `loom`, `entries` and `states` by the function that
/// reads the key, a way out by [`WaySeed`] as it is read.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Document {
    /// The weavecode version the weave is written in, at the top (decision
    /// 0025, point 12; decision 0039, point 17). Required: a weave without
    /// it is refused, and only [`WEAVECODE_VERSION`] is read. A weave is
    /// written with it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written"
    )]
    weavecode: Option<f64>,
    /// The key a weave's name was written under before decision 0020:
    /// known, so that it is refused in words.
    #[serde(
        default,
        skip_serializing,
        rename = "loom",
        deserialize_with = "no_loom"
    )]
    _loom: Option<IgnoredAny>,
    /// **`STOL-start`.** The start, at the top of the document.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    start: String,
    /// Each name the weave may say, and the fields it is said with
    /// (decision 0046). Each name is read by [`named`].
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "named"
    )]
    says: BTreeMap<String, Vec<String>>,
    /// The key decision 0039 named the fields of the six under: known, so
    /// that it is refused in words.
    #[serde(
        default,
        skip_serializing,
        rename = "event",
        deserialize_with = "no_event"
    )]
    _event: Option<IgnoredAny>,
    /// The key the entry states were written under before decision 0020:
    /// known, so that it is refused in words.
    #[serde(
        default,
        skip_serializing,
        rename = "entries",
        deserialize_with = "no_entries"
    )]
    _entries: Option<IgnoredAny>,
    #[serde(default)]
    state: States,
    /// The key the states were written under before decision 0020: known,
    /// so that it is refused in words.
    #[serde(
        default,
        skip_serializing,
        rename = "states",
        deserialize_with = "no_states"
    )]
    _states: Option<IgnoredAny>,
    /// Where an editor finds the weave's JSON Schema, by the key JSON
    /// Schema names for it (decision 0032): a string, read and set aside,
    /// so a document that is read never holds it and it is not written
    /// back. Any other value, `null` too, is refused at its place.
    #[serde(
        default,
        skip_serializing,
        rename = "$schema",
        deserialize_with = "schema_url"
    )]
    _schema: Option<IgnoredAny>,
}

/// The names under `says`, each with its fields, when every name is one: not
/// empty, and with no `.`, so that it is never read as an event's type
/// (decision 0046, point 13).
fn named<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    let says = BTreeMap::<String, Vec<String>>::deserialize(deserializer)?;
    if let Some(name) = says
        .keys()
        .find(|name| name.is_empty() || name.contains('.'))
    {
        return Err(D::Error::custom(format!(
            "`says` {name:?}: a name is not empty and holds no `.`, as in \"answered\""
        )));
    }
    Ok(says)
}

/// What `event` is refused with, at the top of a weave and on a way out.
const NO_EVENT: &str = "`event` is not read: a weave defines what it says under `says` at the top, as in \"says\": { \"trace\": [\"repo\"], \"answered\": [\"model\"] }, and a way out says one of them, as in { \"completed\": \"done\", \"say\": \"answered\" }";

/// The value under `event`, refused.
fn no_event<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<IgnoredAny>, D::Error> {
    refused(deserializer, NO_EVENT)
}

/// The value under `weavecode`, read even when it is `null`, which an
/// `Option` alone would read as no key at all. A version this stol does not
/// read is refused there.
fn written<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    deserializer
        .deserialize_any(Judged(weavecode))
        .map(|version| version.as_f64())
}

/// The value under `$schema`, set aside once it is read as a string.
fn schema_url<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<IgnoredAny>, D::Error> {
    String::deserialize(deserializer).map(|_| None)
}

/// What a weave without `weavecode` is refused with.
const NO_WEAVECODE: &str =
    "a weave says the weavecode version it is written in, at the top: write \"weavecode\": 0.1";

/// `version`, when this stol reads it: [`WEAVECODE_VERSION`] written as a
/// number with a fraction, so that `1`, `0`, `"0.1"` and `null` are each
/// refused (decision 0039, point 17).
fn weavecode(version: &serde_json::Value) -> Result<(), String> {
    if version.is_f64()
        && version
            .as_f64()
            .is_some_and(|version| version.to_bits() == WEAVECODE_VERSION.to_bits())
    {
        return Ok(());
    }
    Err(format!(
        "`weavecode` {version} is not read: this stol reads weavecode version {WEAVECODE_VERSION}, written as \"weavecode\": {WEAVECODE_VERSION}"
    ))
}

/// The value under `loom`, refused.
fn no_loom<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<IgnoredAny>, D::Error> {
    refused(
        deserializer,
        "`loom` is not read: a weave has no name; the host names the stol, with --name or else the weave's file name",
    )
}

/// The value under `entries`, refused.
fn no_entries<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<IgnoredAny>, D::Error> {
    refused(
        deserializer,
        "`entries` is not read: a weave names its one start, as in \"start\": \"received\", and a sender may name any other state",
    )
}

/// The value under `states`, refused.
fn no_states<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<IgnoredAny>, D::Error> {
    refused(
        deserializer,
        "`states` is not read: the states are written under `state`, each one object with its ways out under `move`",
    )
}

/// Read the value `deserializer` holds and refuse it, saying `why`.
fn refused<'de, D: Deserializer<'de>>(
    deserializer: D,
    why: &'static str,
) -> Result<Option<IgnoredAny>, D::Error> {
    deserializer
        .deserialize_any(Judged(|_: &serde_json::Value| Err(why.to_string())))
        .map(|_| None)
}

/// Reads any JSON value and judges it, inside the reading of the value
/// itself: serde_json places what the judge refuses at the value's end, on
/// its line, not at the end of the object that holds it.
struct Judged<F>(F);

impl<F: Fn(&serde_json::Value) -> Result<(), String>> Judged<F> {
    fn judge<E: serde::de::Error>(&self, value: serde_json::Value) -> Result<serde_json::Value, E> {
        (self.0)(&value).map_err(E::custom)?;
        Ok(value)
    }
}

impl<'de, F: Fn(&serde_json::Value) -> Result<(), String>> Visitor<'de> for Judged<F> {
    type Value = serde_json::Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "any JSON value")
    }

    fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Self::Value, E> {
        self.judge(value.into())
    }

    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
        self.judge(value.into())
    }

    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
        self.judge(value.into())
    }

    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Self::Value, E> {
        self.judge(value.into())
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
        self.judge(value.into())
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        self.judge(serde_json::Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        let value = serde_json::Value::deserialize(SeqAccessDeserializer::new(seq))?;
        self.judge(value)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        let value = serde_json::Value::deserialize(MapAccessDeserializer::new(map))?;
        self.judge(value)
    }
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
    ways: Vec<WayOut>,
}

/// **`STOL-verb`.** The key `verb` is written under.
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
            let ways: Vec<Way> = self
                .ways
                .iter()
                .enumerate()
                .map(|(index, way)| Way::of(way, index == 0))
                .collect();
            map.serialize_entry("move", &ways)?;
        }
        map.end()
    }
}

/// Reads the body of the state it names.
struct BodySeed<'a>(&'a str);

impl<'de> DeserializeSeed<'de> for BodySeed<'_> {
    type Value = Body;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Body, D::Error> {
        struct OneState<'a>(&'a str);

        impl<'de> Visitor<'de> for OneState<'_> {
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
                        ways = Some(map.next_value_seed(WaysSeed(self.0))?);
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

        deserializer.deserialize_any(OneState(self.0))
    }
}

/// Reads the list of ways out of the state it names.
struct WaysSeed<'a>(&'a str);

impl<'de> DeserializeSeed<'de> for WaysSeed<'_> {
    type Value = Vec<WayOut>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Vec<WayOut>, D::Error> {
        struct InOrder<'a>(&'a str);

        impl<'de> Visitor<'de> for InOrder<'_> {
            type Value = Vec<WayOut>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a sequence")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<WayOut>, A::Error> {
                let mut ways = Vec::new();
                while let Some(way) = seq.next_element_seed(WaySeed(self.0))? {
                    ways.push(way);
                }
                Ok(ways)
            }
        }

        deserializer.deserialize_seq(InOrder(self.0))
    }
}

/// Reads one way out of the state it names and turns it into a [`WayOut`]
/// inside the reading of the way out, so serde_json places a fault of it at
/// the way out's end.
struct WaySeed<'a>(&'a str);

impl<'de> DeserializeSeed<'de> for WaySeed<'_> {
    type Value = WayOut;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<WayOut, D::Error> {
        struct OneWay<'a>(&'a str);

        impl<'de> Visitor<'de> for OneWay<'_> {
            type Value = WayOut;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "struct Way")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<WayOut, A::Error> {
                let way = Way::deserialize(SeqAccessDeserializer::new(seq))?;
                way.way_out(self.0).map_err(A::Error::custom)
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<WayOut, A::Error> {
                let way = Way::deserialize(MapAccessDeserializer::new(map))?;
                way.way_out(self.0).map_err(A::Error::custom)
            }
        }

        deserializer.deserialize_struct("Way", WAY_KEYS, OneWay(self.0))
    }
}

/// The keys of a way out.
const WAY_KEYS: &[&str] = &[
    "completed",
    "failed",
    "when",
    "after",
    "otherwise",
    "go",
    "say",
    "event",
    "run",
    "passed",
];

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
                        .next_value_seed(BodySeed(&state))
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
    completed: Option<GoesTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<GoesTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    when: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    otherwise: Option<GoesTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    go: Option<String>,
    /// The name it says when it is taken (decision 0046).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    say: Option<String>,
    /// The key decision 0039 wrote what a way out said under: known, so
    /// that it is refused in words.
    #[serde(default, skip_serializing)]
    event: Option<IgnoredAny>,
    /// The key a way out's runs were written under before decision 0018:
    /// known, so that it is refused in words.
    #[serde(default, skip_serializing)]
    run: Option<IgnoredAny>,
    /// The key a way out after a command that completed was written under
    /// before decision 0023: known, so that it is refused in words.
    #[serde(default, skip_serializing)]
    passed: Option<GoesTo>,
}

impl Way {
    /// The way out `way`, which is the first of its state when `first`. An
    /// unconditioned way out that follows another is written `otherwise`.
    fn of(way: &WayOut, first: bool) -> Self {
        let mut written = Self {
            completed: None,
            failed: None,
            when: None,
            after: None,
            otherwise: None,
            go: Some(way.to.clone()),
            say: way.say.clone(),
            event: None,
            run: None,
            passed: None,
        };
        match &way.condition {
            Condition::Always if first => {}
            Condition::Always => {
                written.otherwise = Some(GoesTo::State(way.to.clone()));
                written.go = None;
            }
            Condition::When(expr) => written.when = Some(expr.clone()),
            Condition::After(duration) => written.after = Some(Span(*duration)),
            Condition::Exit(exited, guard) => {
                let to = Some(GoesTo::State(way.to.clone()));
                match exited {
                    Exited::Completed => written.completed = to,
                    Exited::Failed => written.failed = to,
                }
                written.when.clone_from(guard);
                written.go = None;
            }
        }
        written
    }

    /// The way out this writes, leaving `state`.
    ///
    /// # Errors
    ///
    /// What is wrong with it, in words that do not name `state`: the reader
    /// of the states puts the state's name before them.
    fn way_out(self, state: &str) -> Result<WayOut, String> {
        if self.event.is_some() {
            return Err(NO_EVENT.to_string());
        }
        if self.run.is_some() {
            return Err(
                "`run` on a way out is not read: a way out runs nothing, and a state has a command, as in { \"run\": \"./check\", \"move\": [...] }"
                    .to_string(),
            );
        }
        if let Some(passed) = self.passed {
            let to = match passed {
                GoesTo::State(to) => to,
                GoesTo::Flag(_) => self.go.unwrap_or_else(|| "<state>".to_string()),
            };
            return Err(format!(
                "`passed` is not read: a way out after a command that ended with status 0 is written `completed`, as in {{ \"completed\": {to:?} }}"
            ));
        }
        let held: Vec<(&str, GoesTo)> = [
            ("otherwise", self.otherwise),
            ("completed", self.completed),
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
                    "`go` {go:?} beside `{key}` {to:?}; `{key}` holds the state it goes to: write {{ \"{key}\": {to:?} }}"
                ));
            }
            (Some((key, GoesTo::Flag(flag))), go) => {
                let to = go.unwrap_or_else(|| "<state>".to_string());
                return Err(format!(
                    "`{key}` is {flag}; it holds the state it goes to: write {{ \"{key}\": {to:?} }} in place of `{key}` and `go`"
                ));
            }
            (None, Some(go)) => (None, go),
            (None, None) => {
                return Err("a way out has no `go`, the state it goes to".to_string());
            }
        };
        let two = || format!("the way out to {to:?} has more than one condition");
        if held.next().is_some() {
            return Err(two());
        }
        let condition = match (key, self.when, self.after) {
            (None | Some("otherwise"), None, None) => Condition::Always,
            (Some("completed"), when, None) => Condition::Exit(Exited::Completed, when),
            (Some("failed"), when, None) => Condition::Exit(Exited::Failed, when),
            (None, Some(expr), None) => Condition::When(expr),
            (None, None, Some(span)) => Condition::After(span.0),
            _ => return Err(two()),
        };
        Ok(WayOut {
            from: state.to_string(),
            condition,
            to,
            say: self.say,
        })
    }
}

/// What `otherwise`, `completed` and `failed` hold: the state the way out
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

impl From<Weave> for Document {
    /// The document of `weave`: each state once, where it was first
    /// opened, with every way out of it in the order written.
    fn from(weave: Weave) -> Self {
        let mut states: Vec<(String, Body)> = Vec::new();
        for state in &weave.states {
            if !states.iter().any(|(name, _)| name == state) {
                states.push((state.clone(), Body::default()));
            }
        }
        for way in &weave.ways {
            // The builder writes a way out only from a state it has opened.
            if let Some((_, body)) = states.iter_mut().find(|(name, _)| *name == way.from) {
                body.ways.push(way.clone());
            }
        }
        for command in weave.commands {
            // A command is read only into a state the document opens; the
            // first one given a state is written.
            if let Some((_, body)) = states.iter_mut().find(|(name, _)| *name == command.state) {
                body.command.get_or_insert((command.verb, command.line));
            }
        }

        Self {
            weavecode: Some(WEAVECODE_VERSION),
            _loom: None,
            start: weave.start,
            says: weave.says,
            _event: None,
            _entries: None,
            state: States(states),
            _states: None,
            _schema: None,
        }
    }
}

/// Serde reads a [`Weave`] through this.
impl TryFrom<Document> for Weave {
    type Error = &'static str;

    /// The weave `document` writes. Every fault of the document but
    /// one was refused while it was read, where serde could place it: a
    /// weave without `weavecode` is refused here, as there is no value to
    /// place it at. It comes with no place, and `check` says it at 1:1, as
    /// it says a weave that names no start.
    fn try_from(document: Document) -> Result<Self, Self::Error> {
        if document.weavecode.is_none() {
            return Err(NO_WEAVECODE);
        }
        let mut weave = Self {
            start: document.start,
            says: document.says,
            ..Self::default()
        };
        for (state, body) in document.state.0 {
            weave.ways.extend(body.ways);
            if let Some((verb, line)) = body.command {
                weave.commands.push(Command {
                    state: state.clone(),
                    verb,
                    line,
                });
            }
            weave.states.push(state);
        }
        Ok(weave)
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
