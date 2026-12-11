//! A request read, and a response to send: `stoe-host`'s
//! [`request`](stoe_host::request), named here as the Worker's tests have
//! named it. The Worker's host reads them from `stoe-host` itself.

pub use stoe_host::request::{Request, Response, Route, route};
