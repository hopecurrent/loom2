// The runner stoe on Cloudflare: the Rust host, and beside it the one part
// Rust cannot write.
//
// The stoe and its host are the Rust crate, built into ../build and
// exported from here unchanged. A leaf is what it is on the native host, a
// command. A Worker has no shell to run one in, so it runs each command in
// a container that exists only while the command runs. workers-rs 0.9 has
// no binding for a container's outbound intercepts or for `ctx.exports`,
// and no way to export a WorkerEntrypoint class, which an intercept must be
// handed. So the container's class and its ways out are JavaScript, and
// nothing else is.
//
// Each decision is made in Rust and is tested there:
//
//   - what a command's ending comes to, and that it is taken once
//     (crates/worker/src/leaf.rs, crates/worker/src/host.rs);
//   - which requests to the git host are allowed (crates/worker/src/git.rs);
//   - where a request to a way out the deployment names goes on to, and
//     with what key (crates/worker/src/out.rs).
//
// What is here is the platform's API, called in order. The first two
// classes are any Worker host's, and know no stoe:
//
//   CommandObject  One Durable Object for each command, named by a state's
//                  command's number. It starts the container with the
//                  internet off, keeps the time limit on its alarm, tells
//                  the stoe's object how the command ended, by the number
//                  it was told and never with a record, destroys the
//                  container, and forgets it.
//                  Everything it knows is in its storage, so it may be
//                  dropped at any moment.
//   Command        An address that exists only inside the container, where
//                  `stoe-command` asks for the command, a line or a list,
//                  and the record it is handed, and says how the command
//                  ended.
//
// The other two are this deployment's: what the runner's work may reach.
//
//   ModelApi       The model API host: a request goes on with the model
//                  key added.
//   GitHost        The git host: a fetch of the repository the lease names
//                  or a push to its work/ branches goes on with the
//                  repository token added; anything else is refused.
//   WayOut         The ways out the deployment names in WAYS_OUT (decision
//                  0031, point 3): a request to an origin that exists only
//                  inside the container goes on to the address a secret
//                  holds, with the key another secret holds as its bearer.
//                  Only an https address is taken (http only to this
//                  machine), a path with a `..` part is refused, and a
//                  redirect's Location is not handed back.
//
// The container holds neither the keys nor the token nor those addresses,
// and reaches no other address.

import { DurableObject, WorkerEntrypoint } from "cloudflare:workers";
import * as stoe from "../build/index.js";

export default stoe.default;
export const StoeObject = stoe.StoeObject;

// The address `stoe-command` reaches its host at. No such host exists: the
// name is one only inside a container, where it leads to `Command`.
const AT = "http://command.stoe.internal/";

// The binding of the class below: crates/worker/src/leaf.rs names the same.
const CONTAINERS = "COMMAND_OBJECT";

// How long between two tries at telling the stoe how a command ended, and
// how long it is tried before an ending nobody took is dropped.
const RETRY_MS = 5_000;
const GIVE_UP_MS = 10 * 60_000;

// A container stops soon after its Durable Object goes idle unless it is
// told how long it may run on: its limit and a little more, and never more
// than the six hours the platform allows.
const MARGIN_MS = 10_000;
const LONGEST_MS = 6 * 60 * 60_000;

const said = (status, text) => new Response(`${text}\n`, { status });

export class CommandObject extends DurableObject {
  async fetch(request) {
    const { pathname } = new URL(request.url);
    const storage = this.ctx.storage;
    if (request.method === "POST" && pathname === "/start") {
      return this.start(await request.json());
    }
    const work = await storage.get("work");
    if (!work) {
      return said(409, "no command is running here");
    }
    if (request.method === "GET") {
      const served = serve(work, pathname);
      if (served) {
        return served;
      }
    }
    if (request.method === "POST" && pathname === "/ended") {
      return this.ended(await request.formData());
    }
    return said(404, "Not Found");
  }

  // Run `command` in a container, a line or a list, to be handed `record`,
  // for no longer than `limit_ms`; `file` is what the container runs in
  // its place when its image has it. A state's command is told its
  // `number`, which is said back with how it ended. Told a second time,
  // nothing is started. When the container cannot be started nothing is
  // kept, and the reply says why.
  async start({ number, command, file = null, record = null, limit_ms }) {
    const storage = this.ctx.storage;
    if (await storage.get("work")) {
      return said(200, "already started");
    }
    const deadline = Date.now() + limit_ms;
    await storage.put("work", {
      number,
      command,
      file,
      record,
      deadline,
    });
    await storage.setAlarm(deadline);
    try {
      // This deployment's ways out read the repository from the record.
      await this.run(record, limit_ms);
    } catch (error) {
      await storage.deleteAlarm();
      await storage.deleteAll();
      return said(500, String(error));
    }
    return said(202, "started");
  }

  // The container itself: its ways out, then the image's entry,
  // `stoe-command`, with the deployment's variables.
  async run(record, limit_ms) {
    const container = this.ctx.container;
    const out = this.ctx.exports;
    const id = this.ctx.id.toString();
    await intercept(container, AT, out.Command({ props: { id } }));
    await egress(container, out, this.env, record);

    const env = { ...JSON.parse(this.env.CONTAINER_ENV || "{}"), STOE_COMMAND_AT: AT };
    container.start({ enableInternet: false, env });
    await container.setInactivityTimeout?.(Math.min(limit_ms + MARGIN_MS, LONGEST_MS));
    this.ctx.waitUntil(
      container.monitor().then(
        () => this.exited(0),
        (error) => this.exited(error?.exitCode ?? null),
      ),
    );
  }

  // `stoe-command` says how the command ended. The first time is the
  // ending; any other is refused.
  async ended(form) {
    const storage = this.ctx.storage;
    if (await storage.get("ended")) {
      return said(409, "this command has ended already");
    }
    const ran = {
      status: Number.parseInt(form.get("status"), 10),
      stdout: String(form.get("stdout") ?? ""),
      stderr: String(form.get("stderr") ?? ""),
    };
    if (!Number.isInteger(ran.status)) {
      return said(400, "status is not a number");
    }
    await storage.put("ended", { ran });
    // The alarm tells the stoe, destroys the container and forgets the
    // command. It is not waited for: the container has its result first.
    await storage.setAlarm(Date.now());
    return said(200, "taken");
  }

  // The container ended. When nothing was heard of the command, that is
  // its ending.
  async exited(status) {
    const storage = this.ctx.storage;
    if (!(await storage.get("work"))) {
      return;
    }
    if (!(await storage.get("ended"))) {
      await storage.put("ended", { lost: status });
    }
    await storage.setAlarm(Date.now());
  }

  // The time limit, and whatever is left to do after an ending: destroy
  // the container, tell the stoe until it has taken it, and forget the
  // command.
  async alarm() {
    const storage = this.ctx.storage;
    const work = await storage.get("work");
    if (!work) {
      return;
    }
    if (!(await storage.get("ended"))) {
      await storage.put("ended", "limit");
    }
    // Destroyed whether or not it has ended by itself: nothing is left
    // running once the command has an ending.
    await this.ctx.container.destroy().catch(() => {});
    if (!(await storage.get("handed"))) {
      await this.hand_over();
    }
    if ((await storage.get("handed")) || Date.now() > work.deadline + GIVE_UP_MS) {
      await storage.deleteAlarm();
      await storage.deleteAll();
    } else {
      await storage.setAlarm(Date.now() + RETRY_MS);
    }
  }

  // Tell the stoe's object how the command ended: by the number it was
  // told, never with a record. It is told again, by the alarm, only when
  // it could not keep the ending.
  async hand_over() {
    const storage = this.ctx.storage;
    const work = await storage.get("work");
    const ended = await storage.get("ended");
    // Decision 0033: the binding was LOOM_OBJECT and the variable LOOM.
    // One still set is refused, in words, and the ending is tried again.
    if (this.env.STOE_OBJECT === undefined && this.env.LOOM_OBJECT !== undefined) {
      console.log("LOOM_OBJECT is not read: bind the class StoeObject as STOE_OBJECT");
      return;
    }
    if (this.env.LOOM !== undefined) {
      console.log("LOOM is not read: the stoe's object is named by the variable STOE");
      return;
    }
    const stoe_object = this.env.STOE_OBJECT.getByName(this.env.STOE || "stoe");
    try {
      const result = await stoe_object.fetch("https://stoe/results", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ number: work.number, ended }),
      });
      if (result.status < 500) {
        if (!result.ok) {
          console.log(`the stoe refused how the command ended: ${await result.text()}`);
        }
        await storage.put("handed", true);
      }
    } catch (error) {
      console.log(`the stoe could not be told how the command ended: ${error}`);
    }
  }
}

export class Command extends WorkerEntrypoint {
  async fetch(request) {
    const containers = this.env[CONTAINERS];
    const object = containers.get(containers.idFromString(this.ctx.props.id));
    const { pathname } = new URL(request.url);
    return object.fetch(`https://container${pathname}`, {
      method: request.method,
      headers: request.headers,
      body: request.body,
    });
  }
}

// What `stoe-command` asks of the command it runs, from `work`, what the
// object was told; null for a path that is none of these:
//
//   /form          `line` when the command is a string, `list` when it is a
//                  list: the program and each argument
//   /command       the line, when the command is a string
//   /arguments     how many items the list has, when it is a list
//   /argument/<i>  item i of the list, the first 0
//   /file          the file to run in place of the line, or of the list's
//                  first item, when the image has it; empty when there is
//                  none
//   /record        what the command is handed on its standard input, as
//                  JSON: the record
function serve(work, pathname) {
  const list = Array.isArray(work.command) ? work.command : null;
  if (pathname === "/form") {
    return new Response(list ? "list" : "line");
  }
  if (pathname === "/command" && !list) {
    return new Response(work.command);
  }
  if (pathname === "/arguments" && list) {
    return new Response(String(list.length));
  }
  const item = /^\/argument\/(\d+)$/.exec(pathname);
  if (item && list && Number(item[1]) < list.length) {
    return new Response(list[Number(item[1])]);
  }
  if (pathname === "/file") {
    return new Response(work.file ?? "");
  }
  if (pathname === "/record") {
    return Response.json(work.record);
  }
  return null;
}

// Send what the container asks of `origin`, and nothing else it asks, to
// `handler`.
async function intercept(container, origin, handler) {
  const { protocol, host } = new URL(origin);
  if (protocol === "https:") {
    await container.interceptOutboundHttps(host, handler);
  } else {
    await container.interceptOutboundHttp(host, handler);
  }
}

// ---------------------------------------------------------------------------
// This deployment's: what the runner's work may reach.
// ---------------------------------------------------------------------------

// The ways out of a container that does the runner's work, beside the one
// to its host. This is the one place that reads a record: the repository a
// container may fetch and push to is the one the record it is handed names.
async function egress(container, out, env, record) {
  if (env.MODEL_ORIGIN) {
    await intercept(container, env.MODEL_ORIGIN, out.ModelApi({ props: {} }));
  }
  if (env.GIT_ORIGIN) {
    const props = { repository: String(record?.repository ?? "") };
    await intercept(container, env.GIT_ORIGIN, out.GitHost({ props }));
  }
  // Throws, and so stops the start, when WAYS_OUT cannot be read.
  for (const at of stoe.WayOutRule.origins(waysOut(env))) {
    await intercept(container, at, out.WayOut({ props: {} }));
  }
}

// WAYS_OUT as text: written as a string of JSON, or as JSON itself.
function waysOut(env) {
  const written = env.WAYS_OUT ?? "";
  return typeof written === "string" ? written : JSON.stringify(written);
}

// The same request, to go on with `authorization` as its credential. A
// redirect is handed back and not followed: the credential goes to the
// address asked and no other.
function authorized(request, authorization, url = request.url, body = request.body) {
  const headers = new Headers(request.headers);
  headers.set("authorization", authorization);
  return fetch(url, { method: request.method, headers, body, redirect: "manual" });
}

export class ModelApi extends WorkerEntrypoint {
  async fetch(request) {
    if (new URL(request.url).origin !== new URL(this.env.MODEL_ORIGIN).origin) {
      return said(403, "not the model API");
    }
    return authorized(request, `Bearer ${this.env.MODEL_KEY}`);
  }
}

export class GitHost extends WorkerEntrypoint {
  async fetch(request) {
    const url = new URL(request.url);
    if (url.origin !== new URL(this.env.GIT_ORIGIN).origin) {
      return said(403, "not the git host");
    }
    // A push says which branches it writes in its body, so the body is read
    // whole before the request is judged.
    const body = request.method === "POST" ? new Uint8Array(await request.arrayBuffer()) : null;
    const refused = stoe.GitRule.refused(
      request.method,
      request.url,
      this.ctx.props.repository,
      request.headers.has("content-encoding"),
      body ?? new Uint8Array(),
    );
    if (refused) {
      return said(403, refused);
    }
    // GIT_UPSTREAM is where the git host is really reached, when that is not
    // the address the lease writes.
    const to = this.env.GIT_UPSTREAM
      ? `${this.env.GIT_UPSTREAM.replace(/\/+$/, "")}${url.pathname}${url.search}`
      : request.url;
    const token = btoa(`x-access-token:${this.env.GIT_TOKEN}`);
    return authorized(request, `Basic ${token}`, to, body);
  }
}

export class WayOut extends WorkerEntrypoint {
  async fetch(request) {
    // A secret is a string; anything else is not set.
    const secret = (name) => (typeof this.env[name] === "string" ? this.env[name] : undefined);
    const way = JSON.parse(stoe.WayOutRule.onward(waysOut(this.env), request.url, secret));
    if (way.status) {
      return said(way.status, way.reason);
    }
    // What the container sent as its credential, and its host, are not
    // sent on: the key replaces the one, the address the other.
    const headers = new Headers(request.headers);
    headers.delete("host");
    headers.set("authorization", way.authorization);
    // A redirect is not followed, and what the answer says of where it
    // leads (its Location) is not handed back: it may show the address.
    const answer = await fetch(way.url, {
      method: request.method,
      headers,
      body: request.body,
      redirect: "manual",
    });
    const kept = new Headers(answer.headers);
    for (const name of [...kept.keys()]) {
      if (stoe.WayOutRule.withheld(name)) {
        kept.delete(name);
      }
    }
    return new Response(answer.body, {
      status: answer.status,
      statusText: answer.statusText,
      headers: kept,
    });
  }
}
