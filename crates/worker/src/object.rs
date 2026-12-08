//! The Durable Object: the Worker's types, handed to the host.
//!
//! Nothing is decided here. A request is read into a
//! [`Request`](crate::http::Request) and the host's answer written back;
//! the object's SQLite storage is the host's [`Sql`]; the alarm is set to
//! the time the host says; an upstream is fetched with the Worker's
//! `fetch`. This module is built for WebAssembly only, so no native test
//! reaches it.
//!
//! One Worker serves one loom. Its variables say which:
//!
//! | variable | what it says | when it is left out |
//! |---|---|---|
//! | `LOOM` | the definition, by name: `dev`, `ci` or `runner` | no request is answered |
//! | `ENDPOINT` | the address the Worker is reached at | no request is answered |
//! | `SOURCES` | as JSON, the entry state of each record type that is posted (`posted`) and of each type each upstream is asked for (`upstreams`, by address) | every record is refused and none is polled |
//! | `POLL` | how long between two polls of each upstream, as `10s` or `1m` | one second |
//!
//! Every request goes to the one object named as `LOOM` is, so the loom has
//! one writer (decision 0009).
//!
//! The host is borrowed only between two awaits, never across one: while a
//! fetch to an upstream is awaited the object may be handed another
//! request, and that request finds the host free.

use std::cell::RefCell;

use worker::{
    Context, Date, DurableObject, Env, Fetch, Method, Request, Response, ResponseBuilder, Result,
    SqlStorage, SqlStorageValue, State, durable_object, event,
};

use crate::host::{Alarm, Config, Host};
use crate::http;
use crate::sql::{Sql, SqlValue};
use crate::upstream;

/// The binding the Worker reaches its Durable Object by.
const BINDING: &str = "LOOM_OBJECT";

/// A Durable Object's SQLite storage, as the store's database.
struct ObjectSql(SqlStorage);

impl Sql for ObjectSql {
    type Error = worker::Error;

    fn exec(&self, query: &str, bindings: Vec<SqlValue>) -> Result<Vec<Vec<SqlValue>>> {
        let bindings: Vec<SqlStorageValue> = bindings
            .into_iter()
            .map(|value| match value {
                SqlValue::Null => SqlStorageValue::Null,
                SqlValue::Integer(number) => SqlStorageValue::Integer(number),
                SqlValue::Text(text) => SqlStorageValue::String(text),
            })
            .collect();
        let cursor = self.0.exec(query, bindings)?;
        cursor
            .raw()
            .map(|row| {
                let row = row?.into_iter().map(|value| match value {
                    SqlStorageValue::Integer(number) => SqlValue::Integer(number),
                    SqlStorageValue::String(text) => SqlValue::Text(text),
                    // The store writes text and whole numbers and nothing
                    // else, so it reads nothing else.
                    SqlStorageValue::Null
                    | SqlStorageValue::Boolean(_)
                    | SqlStorageValue::Float(_)
                    | SqlStorageValue::Blob(_) => SqlValue::Null,
                });
                Ok(row.collect())
            })
            .collect()
    }
}

/// The Worker's `fetch`, as the way an upstream is asked.
struct WorkerFetch;

impl upstream::Fetch for WorkerFetch {
    async fn get(&self, url: &str) -> std::result::Result<String, String> {
        let request = Request::new(url, Method::Get).map_err(|error| error.to_string())?;
        let mut response = Fetch::Request(request)
            .send()
            .await
            .map_err(|error| error.to_string())?;
        let status = response.status_code();
        if !(200..300).contains(&status) {
            return Err(format!("status {status}"));
        }
        response.text().await.map_err(|error| error.to_string())
    }
}

/// What the Worker's variables say, as the host reads them.
fn config(env: &Env) -> std::result::Result<Config, String> {
    let said = |name: &str| env.var(name).map(|value| value.to_string());
    let needed = |name: &str| said(name).map_err(|_| format!("{name}: not set"));
    Config::read(
        &needed("LOOM")?,
        &needed("ENDPOINT")?,
        &said("SOURCES").unwrap_or_default(),
        &said("POLL").unwrap_or_default(),
    )
}

/// The host's response, as the Worker sends it.
fn sent(response: http::Response) -> Result<Response> {
    let mut builder = ResponseBuilder::new().with_status(response.status);
    if let Some(content_type) = response.content_type {
        builder = builder.with_header("content-type", content_type)?;
    }
    if let Some(allow) = response.allow {
        builder = builder.with_header("allow", allow)?;
    }
    if response.content_type.is_none() {
        return Ok(builder.empty());
    }
    Ok(builder.fixed(response.body.into_bytes()))
}

/// One loom: the Durable Object the Worker's requests go to.
#[durable_object]
pub struct LoomObject {
    state: State,
    /// The host, or why it did not start.
    host: RefCell<std::result::Result<Host<ObjectSql>, String>>,
}

impl LoomObject {
    /// Set the object's alarm to `at`, in Unix milliseconds. A time that
    /// has come is an alarm at once.
    async fn set_alarm(&self, at: u64) -> Result<()> {
        let wait = at.saturating_sub(Date::now().as_millis());
        let wait = i64::try_from(wait).unwrap_or(i64::MAX);
        self.state.storage().set_alarm(wait).await
    }
}

impl DurableObject for LoomObject {
    fn new(state: State, env: Env) -> Self {
        let sql = ObjectSql(state.storage().sql());
        let host = config(&env).and_then(|config| Host::start(&config, sql));
        Self {
            state,
            host: RefCell::new(host),
        }
    }

    /// Answer a request as the host says, and set the alarm when the host
    /// needs one sooner. Nothing is awaited between the step and the alarm
    /// being set, so the object keeps both or neither.
    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let url = req.url()?;
        let request = http::Request {
            method: req.method().to_string(),
            path: url.path().to_string(),
            query: url.query().map(str::to_string),
            content_type: req.headers().get("content-type")?,
            body: req.bytes().await?,
        };

        let answered = match &mut *self.host.borrow_mut() {
            Ok(host) => Ok(host.fetch(&request, Date::now().as_millis())),
            Err(reason) => Err(reason.clone()),
        };
        match answered {
            Ok((response, alarm)) => {
                if let Some(at) = alarm {
                    self.set_alarm(at).await?;
                }
                sent(response)
            }
            Err(reason) => Response::error(format!("this loom did not start: {reason}"), 500),
        }
    }

    /// Poll each upstream, hand the host what arrived, and set the alarm
    /// to the time it answers, or to none.
    async fn alarm(&self) -> Result<Response> {
        let asked = match &*self.host.borrow() {
            Ok(host) => Some(host.polls()),
            Err(_) => None,
        };
        let Some(upstreams) = asked else {
            return Response::empty();
        };
        let polled = upstream::poll(&WorkerFetch, upstreams).await;

        let alarm = match &mut *self.host.borrow_mut() {
            Ok(host) => host.alarm(polled, Date::now().as_millis()),
            Err(_) => Alarm::None,
        };
        match alarm {
            Alarm::At(at) => self.set_alarm(at).await?,
            Alarm::None => self.state.storage().delete_alarm().await?,
        }
        Response::empty()
    }
}

/// The Worker's fetch handler: every request goes to the loom's one object.
#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    let name = env
        .var("LOOM")
        .map_or_else(|_| "loom".to_string(), |value| value.to_string());
    env.durable_object(BINDING)?
        .get_by_name(&name)?
        .fetch_with_request(req)
        .await
}
