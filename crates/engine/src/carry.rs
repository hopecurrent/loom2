//! What a weave says of its records (decisions 0039 and 0046).
//!
//! A weave defines, under `says` at its top, each name it may say and the
//! fields of the record said with it. `trace` among them names the fields
//! every one of the stol's six carries; a way out's `say` names another,
//! said when the way out is taken, with its own fields only. A field is
//! named as a condition names it, by its name at the record's top level;
//! its value is carried whole, whatever JSON it is, and a field the record
//! has not is left out. Nothing here says who hears it: that is the
//! host's.

use serde::Serialize;
use serde_json::{Map, Value};

/// The named fields of a record and their values, as an event carries them.
pub type Carried = Map<String, Value>;

/// What a way out says (decision 0046, point 5): a name its weave defines
/// under `says`, and the fields that name is said with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Say {
    /// The name: an event's `data.say`, never its `type`.
    pub name: String,
    /// The fields of the record it is said with, as `says` defines them.
    pub fields: Vec<String>,
}

/// What a stol says of its records, as its weave says. The default says
/// nothing and carries nothing: a weave with no `says` says each of the
/// six as it did before decision 0039.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Carry {
    /// The fields every one of the six carries: `says.trace`.
    pub fields: Vec<String>,
    /// For each row of the stol's table, in its order, what its way out
    /// says, when it says something.
    pub ways: Vec<Option<Say>>,
}

/// What carries nothing, for a stol built with no [`Carry`].
pub(crate) static NOTHING: Carry = Carry {
    fields: Vec::new(),
    ways: Vec::new(),
};

impl Carry {
    /// What the way out that is row `row` of the table says, when it says
    /// something.
    #[must_use]
    pub fn way(&self, row: usize) -> Option<&Say> {
        self.ways.get(row).and_then(Option::as_ref)
    }

    /// Each name a way out says, once, in the order of the table's rows.
    #[must_use]
    pub fn said(&self) -> Vec<&str> {
        let mut said: Vec<&str> = Vec::new();
        for say in self.ways.iter().flatten() {
            if !said.contains(&say.name.as_str()) {
                said.push(&say.name);
            }
        }
        said
    }

    /// The fields of `record` the weave names under `says.trace`, and
    /// `more`, with
    /// their values: those `record` has, by name. Empty when
    /// `record` is not a JSON object.
    #[must_use]
    pub fn carried(&self, record: &Value, more: &[String]) -> Carried {
        let Value::Object(record) = record else {
            return Carried::new();
        };
        self.fields
            .iter()
            .chain(more)
            .filter_map(|field| {
                record
                    .get(field)
                    .map(|value| (field.clone(), value.clone()))
            })
            .collect()
    }

    /// [`carried`](Self::carried) of a record held as `R`: it is written as
    /// JSON only when a field is named, so a weave that names none costs
    /// nothing. A record that cannot be written carries nothing.
    #[must_use]
    pub fn of<R: Serialize>(&self, record: &R, more: &[String]) -> Carried {
        if self.fields.is_empty() && more.is_empty() {
            return Carried::new();
        }
        serde_json::to_value(record)
            .map(|record| self.carried(&record, more))
            .unwrap_or_default()
    }
}
