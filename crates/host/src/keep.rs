//! What a host asks of its store beyond what `step` asks: one trait,
//! [`Keep`] (decision 0035, point 2, "keep").
//!
//! The engine's [`Store`](stoe_engine::Store) is what `step` asks. A host
//! also serves what is held ([`Served`]), and asks two things more:
//!
//! - **The ID a post's key was held under** ([`Keep::sent`]): a post
//!   whose `Idempotency-Key` was handed to `step` before is not handed
//!   again, and is replied to with that ID (**`STOE-arrival`**, R16).
//! - **A step as one write** ([`Keep::one_write`]): the store runs the
//!   step itself, inside a write of its own, and keeps the post's key with
//!   the ID the step held its record under in that same write: all of it
//!   or none. A host hands the key in and never keeps it itself, so no
//!   host can keep a key apart from the record it names.
//!
//! The step is a closure the store is handed with the engine, as only the
//! store knows how its write is made one: the journal holds its lines and
//! writes them as one, SQLite runs a transaction, the store in memory puts
//! back what it held. A step with no key, a timer's or a command's ending,
//! is one write too.

use stoe_engine::step::{Engine, Outcome, Stepped};
use stoe_engine::store::MemoryStore;

use crate::serve::Served;

/// What a host asks of its store beyond `step`: the ID a post's key was
/// held under, and a step with its key as one write.
pub trait Keep<R>: Served<R> + Sized {
    /// **`STOE-arrival`.** The ID the record of the post whose
    /// `Idempotency-Key` is `key` was held under, when that post was handed
    /// to `step` before: also when that record is gone.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn sent(&self, key: &str) -> Result<Option<String>, Self::Error>;

    /// Run `work`, a step of `engine`, and keep what it wrote, with, when
    /// `key` is some and the step held its first arrival's record
    /// ([`kept`]), that the post whose key it is was handed to `step` and
    /// held under that ID, as one write: a store stopped in it keeps all of
    /// it or none.
    ///
    /// When `work` fails, nothing it wrote is kept, and its error is the
    /// inner one.
    ///
    /// # Errors
    ///
    /// When the store could not keep what `work` wrote, or the key:
    /// nothing of it is kept.
    fn one_write<E>(
        engine: &mut Engine<R, Self>,
        key: Option<&str>,
        work: impl Work<R, Self, E>,
    ) -> Result<Result<Stepped, E>, Self::Error>;
}

/// A step a store runs as one write ([`Keep::one_write`]): handed the
/// engine, it says what the step did, or why it failed.
pub trait Work<R, S, E>: FnOnce(&mut Engine<R, S>) -> Result<Stepped, E> {}

impl<R, S, E, F> Work<R, S, E> for F where F: FnOnce(&mut Engine<R, S>) -> Result<Stepped, E> {}

/// The post's `key` a step keeps, with the ID the step held its first
/// arrival's record under: both, or none, as when the post was refused.
#[must_use]
pub fn kept<'a>(key: Option<&'a str>, stepped: &'a Stepped) -> Option<(&'a str, &'a str)> {
    match stepped.outcomes.first() {
        Some(Outcome::Accepted(held)) => key.map(|key| (key, held.as_str())),
        _ => None,
    }
}

impl<R> Keep<R> for MemoryStore<R>
where
    R: Clone + serde::Serialize + serde::de::DeserializeOwned,
{
    fn sent(&self, key: &str) -> Result<Option<String>, Self::Error> {
        Ok(MemoryStore::sent(self, key).map(str::to_string))
    }

    /// What the store holds before `work` is put back when it fails.
    fn one_write<E>(
        engine: &mut Engine<R, Self>,
        key: Option<&str>,
        work: impl Work<R, Self, E>,
    ) -> Result<Result<Stepped, E>, Self::Error> {
        let before = engine.store().clone();
        let stepped = work(engine);
        match &stepped {
            Ok(stepped) => {
                if let Some((key, held)) = kept(key, stepped) {
                    engine.store_mut().keep_sent(key, held);
                }
            }
            Err(_) => *engine.store_mut() = before,
        }
        Ok(stepped)
    }
}
