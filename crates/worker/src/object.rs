//! The Durable Object: the Worker's types, handed to the host.
//!
//! Nothing is decided here. A request is read into a
//! [`Request`](stol_host::request::Request) and the host's result written back;
//! the object's SQLite storage is the host's [`Sql`]; the alarm is set to
//! the time the host says. This module is built for WebAssembly only, so no native test
//! reaches it.
//!
//! One Worker serves one stol. Its variables say which, and the Worker
//! knows no weave by name: it is handed the one it serves as data.
//!
//! | variable | what it says | when it is left out |
//! |---|---|---|
//! | `WEAVE` | the stol's weave, as JSON: an object in the Worker's configuration, or the text of one, as `wrangler deploy --var` hands it over | no request is replied to |
//! | `DEFINITION` | the name `WEAVE` had before item 23.23e: set with no `WEAVE`, it is refused, "DEFINITION is not read: the weave is the variable WEAVE" | nothing |
//! | `ENDPOINT` | the address the Worker is reached at | no request is replied to |
//! | `HOST` | a threading, as JSON: the one a native host is started with. It is the only way to say `leaves` and `adapters`. Its `weave` is not read: the weave is `WEAVE` | no leaf is given, and no event is posted |
//!
//! **An event** (decision 0025, points 1 and 2). An adapter of `HOST` is an
//! address: one that names a command stops the start, as a Worker has no
//! shell. A header's `{ "env": "NAME" }` is the Worker's secret, or else
//! its variable, `NAME`. Each event the host says is posted to each address
//! that takes its type, through `ctx.waitUntil` on the object's state: the
//! post is under way at once, the reply waits for none, and the object is
//! not evicted while one is in flight, for up to 15 minutes (Cloudflare's
//! `DurableObjectState` and Durable Object lifecycle documents). Each post
//! is given up after [`POST_LIMIT`]. A post that fails, is slow, or is
//! answered with anything but a success stops nothing, fails no request
//! and moves no record: it is one line in the Worker's log.
//!
//! Every request goes to the one object, [`OBJECT`], so the stol has one
//! writer (decision 0009).
//!
//! **A leaf.** For each state's command the host says to start, the object
//! of the class bound as [`CONTAINERS`] that is named by its number is told
//! to run it, through the Worker's own binding. That object says
//! how the command ended at [`RESULTS_PATH`], which is replied to here and
//! nowhere else: the Worker's fetch handler replies to that path with 404, so a
//! request from outside never reaches it. The container class and what a
//! container may reach are not in this crate: workers-rs has no way to
//! write them, and they are the JavaScript beside the Worker's
//! configuration.
//!
//! The host is borrowed only between two awaits, never across one: while a
//! container object is told to start the object may be handed another
//! request, and that request finds the host free.

use std::cell::RefCell;

use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use worker::{
    AbortSignal, Context, Date, DurableObject, Env, Fetch, Headers, Method, Request, RequestInit,
    Response, ResponseBuilder, Result, SqlStorage, SqlStorageValue, State, console_log,
    durable_object, event,
};

use stol_host::request as http;
use stol_host::serve;
use stol_host::threading::Token;

use crate::git;
use crate::host::{Alarm, Config, Host, POST_LIMIT, Post};
use crate::leaf::{self, CONTAINERS, RESULTS_PATH};
use crate::sql::{Sql, SqlValue};

/// The binding the Worker reaches its Durable Object by.
const BINDING: &str = "STOL_OBJECT";

/// The name [`BINDING`] had before decision 0033. A Worker that binds it
/// and not [`BINDING`] is refused in words that say what to bind.
const OLD_BINDING: &str = "LOOM_OBJECT";

/// The name of the one object every request goes to.
const OBJECT: &str = "stol";

#[wasm_bindgen]
extern "C" {
    /// A Durable Object's storage, for the one call workers-rs does not
    /// bind.
    type SyncStorage;

    /// `ctx.storage.transactionSync(callback)`: run `callback` at once, in
    /// a transaction that is rolled back when it throws.
    #[wasm_bindgen(method, catch, js_name = transactionSync)]
    fn transaction_sync(
        this: &SyncStorage,
        callback: &mut dyn FnMut() -> std::result::Result<(), JsValue>,
    ) -> std::result::Result<JsValue, JsValue>;
}

/// A Durable Object's SQLite storage, as the store's database: its SQL,
/// and the storage it is part of, which runs a transaction.
#[derive(Clone)]
struct ObjectSql {
    sql: SqlStorage,
    storage: JsValue,
}

impl ObjectSql {
    /// The storage of the object whose state is `state`.
    fn of(state: &State) -> Self {
        let storage = worker::js_sys::Reflect::get(state.as_raw(), &JsValue::from_str("storage"))
            .unwrap_or(JsValue::UNDEFINED);
        Self {
            sql: state.storage().sql(),
            storage,
        }
    }
}

impl Sql for ObjectSql {
    type Error = worker::Error;

    /// `work` is run inside `transactionSync`. When it fails, the callback
    /// throws, so what it wrote is rolled back, and its error is kept
    /// aside to be replied.
    fn transaction<T, E>(
        &self,
        work: impl FnOnce() -> std::result::Result<T, E>,
    ) -> Result<std::result::Result<T, E>> {
        let mut work = Some(work);
        let mut done = None;
        let mut callback = || {
            let replied = work.take().map(|work| work());
            let failed = matches!(replied, Some(Err(_)));
            done = replied;
            if failed {
                Err(JsValue::from_str("the work failed, and is rolled back"))
            } else {
                Ok(())
            }
        };
        let storage: &SyncStorage = self.storage.unchecked_ref();
        let ran = storage.transaction_sync(&mut callback);
        match (ran, done) {
            (_, Some(Err(error))) => Ok(Err(error)),
            (Ok(_), Some(Ok(kept))) => Ok(Ok(kept)),
            (Err(thrown), _) => Err(worker::Error::from(thrown)),
            (Ok(_), None) => Err(worker::Error::RustError(
                "transactionSync did not run its callback".to_string(),
            )),
        }
    }

    fn exec(&self, query: &str, bindings: Vec<SqlValue>) -> Result<Vec<Vec<SqlValue>>> {
        let bindings: Vec<SqlStorageValue> = bindings
            .into_iter()
            .map(|value| match value {
                SqlValue::Null => SqlStorageValue::Null,
                SqlValue::Integer(number) => SqlStorageValue::Integer(number),
                SqlValue::Text(text) => SqlStorageValue::String(text),
            })
            .collect();
        let cursor = self.sql.exec(query, bindings)?;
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
    let weave = Config::weave_of(json("WEAVE").ok(), json("DEFINITION").ok())?;
    // A header's or an adapter's address's `{ "env": "NAME" }` (decision
    // 0031, point 2): the Worker's secret, or its variable.
    let lookup = |name: &str| {
        env.secret(name)
            .or_else(|_| env.var(name))
            .ok()
            .map(|value| value.to_string())
    };
    let mut config = match json("HOST") {
        Ok(document) => Config::document_in(&document, &weave, &needed("ENDPOINT")?, lookup)?,
        Err(_) => Config::read(&weave, &needed("ENDPOINT")?),
    };
    // Decision 0025, point 9: the one shared token, a secret of the Worker's.
    config.token = env
        .secret("STOL_TOKEN")
        .ok()
        .and_then(|secret| Token::new(secret.to_string()));
    if config.token.is_none() {
        console_log!(
            "stol: no token is set: STOL_TOKEN is not a secret of this Worker, and this stol is open"
        );
    }
    Ok(config)
}

/// Post one event, given up after [`POST_LIMIT`]. A post not made is one
/// line in the log, and nothing else.
async fn post(post: Post) {
    let sent = async {
        let headers = Headers::new();
        headers.set("content-type", Post::CONTENT_TYPE)?;
        for (name, value) in &post.headers {
            headers.set(name, value)?;
        }
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(JsValue::from_str(&post.body)));
        let request = Request::new_with_init(&post.url, &init)?;
        let limit = u32::try_from(POST_LIMIT.as_millis()).unwrap_or(u32::MAX);
        let signal = AbortSignal::from(worker::web_sys::AbortSignal::timeout_with_u32(limit));
        Fetch::Request(request).send_with_signal(&signal).await
    };
    match sent.await {
        Ok(response) if (200..300).contains(&response.status_code()) => {}
        Ok(mut response) => {
            let status = response.status_code();
            let body = response.text().await.unwrap_or_default();
            let said: String = body.trim().chars().take(200).collect();
            console_log!(
                "{}",
                post.failed(&format!("the address answered {status}: {said}"))
            );
        }
        Err(error) => console_log!("{}", post.failed(&error.to_string())),
    }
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
    if let Some(challenge) = response.challenge {
        builder = builder.with_header("www-authenticate", challenge)?;
    }
    if response.content_type.is_none() {
        return Ok(builder.empty());
    }
    Ok(builder.fixed(response.body.into_bytes()))
}

/// One stol: the Durable Object the Worker's requests go to.
#[durable_object]
pub struct StolObject {
    state: State,
    /// The Worker's bindings: a container object is reached by one.
    env: Env,
    /// The host, or why it did not start.
    host: RefCell<std::result::Result<Host<ObjectSql>, String>>,
}

impl StolObject {
    /// Set the object's alarm to `at`, in Unix milliseconds. A time that
    /// has come is an alarm at once.
    async fn set_alarm(&self, at: u64) -> Result<()> {
        let wait = at.saturating_sub(Date::now().as_millis());
        let wait = i64::try_from(wait).unwrap_or(i64::MAX);
        self.state.storage().set_alarm(wait).await
    }

    /// Have each state's command the host says to start run in its
    /// container, and hand the host an ending for each that could not be,
    /// once: one the store could not keep the host says again itself, at the
    /// alarm it asks for, which is set here. Then write what the host says
    /// to the log.
    async fn start_commands(&self) -> Result<()> {
        loop {
            let commands = match &mut *self.host.borrow_mut() {
                Ok(host) => host.commands(),
                Err(_) => Vec::new(),
            };
            if commands.is_empty() {
                break;
            }
            let lost = leaf::start(&Bound(&self.env), commands).await;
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
        let log = match &mut *self.host.borrow_mut() {
            Ok(host) => host.log(),
            Err(_) => Vec::new(),
        };
        // R11 and `STOL-gone`: the end of a command's standard error, and a
        // line for each record that is gone. Nothing of either is kept.
        for line in log {
            console_log!("{line}");
        }
        self.post_events();
        Ok(())
    }

    /// Post each event the host has said, off to one side: each post is
    /// under way at once, and nothing waits for it.
    fn post_events(&self) {
        let posts = match &mut *self.host.borrow_mut() {
            Ok(host) => host.posts(),
            Err(_) => Vec::new(),
        };
        for each in posts {
            self.state.wait_until(post(each));
        }
    }
}

impl DurableObject for StolObject {
    fn new(state: State, env: Env) -> Self {
        let sql = ObjectSql::of(&state);
        let host = read_config(&env).and_then(|config| Host::start(&config, sql));
        Self {
            state,
            env,
            host: RefCell::new(host),
        }
    }

    /// Reply to a request as the host says, and set the alarm when the host
    /// needs one sooner. Nothing is awaited between the step and the alarm
    /// being set, so the object keeps both or neither. Each container the
    /// step says to start is told before the result goes.
    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let url = req.url()?;
        let request = http::Request {
            method: req.method().to_string(),
            path: url.path().to_string(),
            query: url.query().map(str::to_string),
            content_type: req.headers().get("content-type")?,
            authorization: req.headers().get("authorization")?,
            idempotency_key: req.headers().get(serve::IDEMPOTENCY_KEY)?,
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
                Ok((response, alarm))
            }
            Err(reason) => Err(reason.clone()),
        };
        match replied {
            Ok((response, alarm)) => {
                if let Some(at) = alarm {
                    self.set_alarm(at).await?;
                }
                self.start_commands().await?;
                to_response(response)
            }
            Err(reason) => Response::error(format!("this stol did not start: {reason}"), 500),
        }
    }

    /// Have the host step, and set the alarm to the time it returns, or to
    /// none.
    async fn alarm(&self) -> Result<Response> {
        let alarm = match &mut *self.host.borrow_mut() {
            Ok(host) => host.alarm(Date::now().as_millis()),
            Err(_) => return Response::empty(),
        };
        match alarm {
            Alarm::At(at) => self.set_alarm(at).await?,
            Alarm::None => self.state.storage().delete_alarm().await?,
        }
        self.start_commands().await?;
        Response::empty()
    }
}

/// The Worker's fetch handler: every request goes to the stol's one object,
/// but one for [`RESULTS_PATH`], which is for a container object and is not
/// served.
#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    if req.path() == RESULTS_PATH {
        return Response::error("Not Found", 404);
    }
    if env.durable_object(BINDING).is_err() && env.durable_object(OLD_BINDING).is_ok() {
        return Response::error(
            format!("{OLD_BINDING} is not read: bind the class StolObject as {BINDING}"),
            500,
        );
    }
    env.durable_object(BINDING)?
        .get_by_name(OBJECT)?
        .fetch_with_request(req)
        .await
}
