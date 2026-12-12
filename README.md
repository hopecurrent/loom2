# stoe

A stoe reads one weave, holds records, and moves them as the weave says.
A weave is a file of data, not code: the states a record may be in, the
ways out of each, and the one command a state may run. A record is any
JSON object, posted over HTTP.

Use it where work goes through stages with rules, and no stage may be
skipped: a record reaches a state only by a way out the weave writes, and
every move is kept in the record's log. The same weave runs on a laptop,
in a container, on Fly.io or on a Cloudflare Worker.

stoe is the project: the stoe, the hosts that run it, and the tools that
check and draw a weave.

## Status

stoe has not been released, and nothing is published: no binary, no
image. It is built from a checkout. It runs on a laptop; no deploy to
Fly.io or Cloudflare has been made yet
([where a stoe runs](guides/running-a-stoe.md#where-a-stoe-runs)). The
first release candidate, `v0.1.0-rc.1`, is being readied, to deploy
from ([its notes](design/releases/v0.1.0-rc.1.md)).

## Install

You need `git`, and macOS with Homebrew or Linux. `scripts/setup`
installs the rest, the Rust toolchain included, and says what is there.

```bash
git clone https://github.com/hopecurrent/stoe.git
cd stoe
scripts/setup
cargo build --release --bin stoe
```

The binary is `target/release/stoe`. The commands below are written as
`stoe`: put the binary on your `PATH`, or write
`cargo run --bin stoe --` in its place.

## Quick start

[`examples/issues/`](examples/issues) is a weave that takes an issue in
and checks that it follows a format, with `jq`. From the root of the
repository, start it:

```bash
stoe examples/issues/issues.stoe.json
```

In another terminal, post one issue that follows the format and one that
does not, then ask what is held:

```bash
curl -X POST localhost:3000/records -H 'content-type: application/json' \
  -d '{"title":"The login page is slow","body":"It takes ten seconds to load."}'
curl -X POST localhost:3000/records -H 'content-type: application/json' -d '{"title":""}'
curl localhost:3000/held
```

The first issue is held in `accepted` and the second in `rejected`.
`curl localhost:3000/records/2` shows the second with its log, the
command's reasons included.

## Usage

| command | what it does |
|---|---|
| `stoe <weave>` | serves a weave on `127.0.0.1:3000` |
| `stoe --host <threading>` | serves a weave as its threading says: the port, where records are kept, what each command is |
| `stoe check <weave>` | prints every fault in a weave, and starts nothing |
| `stoe graph <weave>` | draws a weave, as Mermaid, DOT or SVG |
| `stoe test <cases>…` | runs a weave's cases with no command run and no wait, and says each record's trace and the ways out no case took |
| `stoe lsp` | a language server for weaves, for an editor |
| `stoe dash <threading>…` | one page that shows each stoe, the records it holds, and its events from a file or ClickHouse |

`stoe --help` says every flag.

A stoe says what happens as six events, CloudEvents, to the adapters its
threading lists: a record posted, refused, moved or gone, a command
started or ended. A weave's `event` key names fields of the record that
its events carry ([adapters](adapters/README.md)).

A weave can run commands. Do not run a weave you do not trust.

## Documentation

- [Weavecode](guides/weavecode.md): the language a weave is written in.
- [Running a stoe](guides/running-a-stoe.md): the threading, what a stoe
  serves over HTTP, how it fails, and where it runs.
- [The dev example](guides/dev-example.md): work done by an agent, in a
  container.
- [The issues example](examples/issues/README.md): one weave with its
  command in a container, and on Fly.io.
- [Adapters](adapters/README.md): where a stoe's events go.
- [The Cloudflare guide](guides/runner-on-cloudflare.md): a stoe on a
  Worker.

## Development

```bash
./check
```

`./check` is what every commit passes: fmt, clippy, every test, and the
coverage floor. [`AGENTS.md`](AGENTS.md) says what each crate holds and
the rules of the repository; [`design/`](design) holds the glossary and
the decisions, and [`roadmap/stoe.md`](roadmap/stoe.md) the plan.

## License

[MIT](LICENSE)
