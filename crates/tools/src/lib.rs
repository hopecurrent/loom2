//! stol-tools — the tools over a weave (decision 0034, point 2).
//!
//! It has no IO, as the engine has none, so the binary, the language
//! server and the dashboard call it in their own process. It depends on
//! the engine; the engine does not know it.
//!
//! - [`check`]: every fault the host would refuse a weave for, placed in
//!   its text.
//! - [`graph`]: a weave drawn, as Mermaid (decision 0026).

pub mod check;
pub mod graph;
