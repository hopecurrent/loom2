//! A request read, and a response to send: `stol-host`'s
//! [`request`](stol_host::request), named here as the Worker's tests have
//! named it. The Worker's host reads them from `stol-host` itself.

pub use stol_host::request::{Request, Response, Route, route};
