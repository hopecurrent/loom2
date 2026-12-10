//! The Durable Object: the Worker's types, handed to the host.
//!
//! Nothing is decided here. A request is read into a
//! [`Request`](crate::http::Request) and the host's result written back;
//! the object's SQLite storage is the host's [`Sql`]; the alarm is set to
//! the time the host says; an upstream is fetched, and a downstream notified,
//! with the Worker's `fetch`. This module is built for WebAssembly only, so no native test
//! reaches it.
//!
//! One Worker serves one loom. Its variables say which, and the Worker
//! knows no definition by name: it is handed the one it serves as data.
//!
//! | variable | what it says | when it is left out |
//! |---|---|---|
//! | `DEFINITION` | the loom's definition, as JSON: an object in the Worker's configuration, or the text of one, as `wrangler deploy --var` hands it over | no request is replied to |
//! | `ENDPOINT` | the address the Worker is reached at | no request is replied to |
//! | `SOURCES` | as JSON, the entry state of each record type that is posted (`posted`) and of each type each upstream is asked for (`upstreams`, by address) | every record is refused and none is polled |
//! | `POLL` | how long between two polls of each upstream, as `10s` or `1m`, or `off`: one is polled only when it notifies | one second |
//! | `NOTIFY` | as a JSON array, the address of each downstream to notify when the loom has something new | none is notified |
//! | `HOST` | a host document, as JSON: the one a native host is started with. It stands in place of `SOURCES`, `POLL` and `NOTIFY`, and is the only way to say `leaves`. Its `loom` is not read: the definition is `DEFINITION` | the three variables are read |
//!
//! Every request goes to the one object, [`OBJECT`], so the loom has one
//! writer (decision 0009).
//!
//! **A leaf.** For each command the host says to start, the object of the
//! class bound as [`CONTAINERS`] that is named by the effect envelope's ID,
//! or for a state's command by its number, is told to run it, through the
//! Worker's own binding. That object says
//! how the command ended at [`RESULTS_PATH`], which is replied to here and
//! nowhere else: the Worker's fetch handler replies to that path with 404, so a
//! request from outside never reaches it. The container class and what a
//! container may reach are not in this crate: workers-rs has no way to
//! write them, and they are the JavaScript beside the Worker's
//! configuration.
//!
//! The host is borrowed only between two awaits, never across one: while a
//! fetch to an upstream is awaited the object may be handed another
//! request, and that request finds the host free.

use std::cell::RefCell;

use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;
use worker::{
    Context, Date, DurableObject, Env, Fetch, Headers, Method, Request, RequestInit, Response,
    ResponseBuilder, Result, SqlStorage, SqlStorageValue, State, console_log, durable_object,
    event,
};

use crate::git;
use crate::host::{Alarm, Config, Host};
use crate::http;
use crate::leaf::{self, CONTAINERS, RESULTS_PATH};
use crate::sql::{Sql, SqlValue};
use crate::upstream;

/// The binding the Worker reaches its Durable Object by.
const BINDING: &str = "LOOM_OBJECT";

/// The name of the one object every request goes to.
const OBJECT: &str = "loom";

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

    async fn post(&self, url: &str, body: String) -> std::result::Result<(), String> {
        let headers = Headers::new();
        headers
            .set("content-type", "application/json")
            .map_err(|error| error.to_string())?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(JsValue::from_str(&body)));
        let request = Request::new_with_init(url, &init).map_err(|error| error.to_string())?;
        let response = Fetch::Request(request)
            .send()
            .await
            .map_err(|error| error.to_string())?;
        let status = response.status_code();
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(format!("status {status}"))
        }
    }
}

/// The Worker's bindings, as the way a container object is told to start.
struct Bound<'a>(&'a Env);

impl leaf::Containers for Bound<'_> {
    async fn start(&self, name: &str, body: &str) -> std::result::Result<(), String> {
        let told = async {
            let object = self.0.durable_object(CONTAINERS)?.get_by_name(name)?;
            let mut init = RequestInit::new();
            init.with_method(Method::Post)
                .with_body(Some(JsValue::from_str(body)));
            // The address is read by nobody: the binding is what reaches
            // the object.
            let request = Request::new_with_init("https://container/start", &init)?;
            object.fetch_with_request(request).await
        };
        let status = told.await.map_err(|error| error.to_string())?.status_code();
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(format!("status {status}"))
        }
    }
}

/// The rule of [`crate::git`], for the JavaScript that stands between a
/// container and its repository's host. It is a class because a class is
/// what the Worker's build exports by name.
#[wasm_bindgen]
pub struct GitRule;

#[wasm_bindgen]
impl GitRule {
    /// [`git::refused`]: why the request is refused, or nothing when it is
    /// allowed.
    #[must_use]
    pub fn refused(
        method: &str,
        url: &str,
        repository: &str,
        encoded: bool,
        body: &[u8],
    ) -> Option<String> {
        git::refused(method, url, repository, encoded, body)
    }
}

/// What the Worker's variables say, as the host reads them.
fn read_config(env: &Env) -> std::result::Result<Config, String> {
    let said = |name: &str| env.var(name).map(|value| value.to_string());
    let needed = |name: &str| said(name).map_err(|_| format!("{name}: not set"));
    // Written in the Worker's configuration as JSON, or handed over as the
    // text of it.
    let json = |name: &str| {
        env.object_var::<serde_json::Value>(name)
            .map(|document| document.to_string())
            .or_else(|_| said(name))
    };
    let definition = json("DEFINITION").map_err(|_| "DEFINITION: not set".to_string())?;
    if let Ok(document) = json("HOST") {
        return Config::document(&document, &definition, &needed("ENDPOINT")?);
    }
    Config::read(
        &definition,
        &needed("ENDPOINT")?,
        // A variable that is not set is empty, and empty is the default
        // each one documents.
        &said("SOURCES").unwrap_or_default(),
        &said("POLL").unwrap_or_default(),
        &said("NOTIFY").unwrap_or_default(),
    )
}

/// The host's response, as the Worker sends it.
fn to_response(response: http::Response) -> Result<Response> {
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
    /// The Worker's bindings: a container object is reached by one.
    env: Env,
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

    /// Send `notifications`, when there are any, off to one side: the object stays
    /// up until they are sent, and nothing waits for them. One that is
    /// lost is logged and not sent again.
    fn notify(&self, notifications: Option<upstream::Notifications>) {
        let Some(notifications) = notifications else {
            return;
        };
        self.state.wait_until(async move {
            for lost in upstream::notify(&WorkerFetch, &notifications).await {
                console_log!("{lost}");
            }
        });
    }

    /// Have each command the host says to start, an effect's or a state's,
    /// run in its container, and hand the host a result for each that
    /// could not be. Then notify of whatever that produced, and write what
    /// the host says to the log.
    async fn carry_out(&self) -> Result<()> {
        loop {
            let (starts, commands) = match &mut *self.host.borrow_mut() {
                Ok(host) => (host.starts(), host.commands()),
                Err(_) => (Vec::new(), Vec::new()),
            };
            if starts.is_empty() && commands.is_empty() {
                break;
            }
            let mut lost = leaf::start(&Bound(&self.env), starts).await;
            lost.extend(leaf::start(&Bound(&self.env), commands).await);
            for lost in lost {
                let alarm = match &mut *self.host.borrow_mut() {
                    Ok(host) => host.ended(lost, Date::now().as_millis()).1,
                    Err(_) => None,
                };
                if let Some(at) = alarm {
                    self.set_alarm(at).await?;
                }
            }
        }
        let (notifications, log) = match &mut *self.host.borrow_mut() {
            Ok(host) => (host.notifications(), host.log()),
            Err(_) => (None, Vec::new()),
        };
        self.notify(notifications);
        // R11 and `LOOM-gone`: the end of a command's standard error, and a
        // line for each record that is gone. Nothing of either is kept.
        for line in log {
            console_log!("{line}");
        }
        Ok(())
    }
}

impl DurableObject for LoomObject {
    fn new(state: State, env: Env) -> Self {
        let sql = ObjectSql(state.storage().sql());
        let host = read_config(&env).and_then(|config| Host::start(&config, sql));
        Self {
            state,
            env,
            host: RefCell::new(host),
        }
    }

    /// Reply to a request as the host says, and set the alarm when the host
    /// needs one sooner. Nothing is awaited between the step and the alarm
    /// being set, so the object keeps both or neither. What the step
    /// produced is notified about without the result waiting, and each
    /// container it says to start is told before the result goes.
    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let url = req.url()?;
        let request = http::Request {
            method: req.method().to_string(),
            path: url.path().to_string(),
            query: url.query().map(str::to_string),
            content_type: req.headers().get("content-type")?,
            body: req.bytes().await?,
        };

        let replied = match &mut *self.host.borrow_mut() {
            Ok(host) => {
                let now = Date::now().as_millis();
                let (response, alarm) = if request.path == RESULTS_PATH {
                    host.finished(&request.body, now)
                } else {
                    host.fetch(&request, now)
                };
                Ok((response, alarm, host.notifications()))
            }
            Err(reason) => Err(reason.clone()),
        };
        match replied {
            Ok((response, alarm, notifications)) => {
                self.notify(notifications);
                if let Some(at) = alarm {
                    self.set_alarm(at).await?;
                }
                self.carry_out().await?;
                to_response(response)
            }
            Err(reason) => Response::error(format!("this loom did not start: {reason}"), 500),
        }
    }

    /// Poll each upstream, hand the host what arrived, and set the alarm
    /// to the time it returns, or to none.
    async fn alarm(&self) -> Result<Response> {
        let asked = match &mut *self.host.borrow_mut() {
            Ok(host) => Some(host.polls()),
            Err(_) => None,
        };
        let Some(upstreams) = asked else {
            return Response::empty();
        };
        let polled = upstream::poll(&WorkerFetch, upstreams).await;

        let (alarm, notifications) = match &mut *self.host.borrow_mut() {
            Ok(host) => (
                host.alarm(polled, Date::now().as_millis()),
                host.notifications(),
            ),
            Err(_) => (Alarm::None, None),
        };
        self.notify(notifications);
        match alarm {
            Alarm::At(at) => self.set_alarm(at).await?,
            Alarm::None => self.state.storage().delete_alarm().await?,
        }
        self.carry_out().await?;
        Response::empty()
    }
}

/// The Worker's fetch handler: every request goes to the loom's one object,
/// but one for [`RESULTS_PATH`], which is for a container object and is not
/// served.
#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    if req.path() == RESULTS_PATH {
        return Response::error("Not Found", 404);
    }
    env.durable_object(BINDING)?
        .get_by_name(OBJECT)?
        .fetch_with_request(req)
        .await
}
