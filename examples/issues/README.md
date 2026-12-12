# Issues

A weave that takes an issue in and checks that it follows a format
(decision 0025, point 10). An issue is posted to `posted`, where the
command `validate` is run on it: it is `accepted` when it follows the
format, and `rejected` when it does not. The format is a `title`, a string
of 1 to 120 characters, a `body`, a string that is not empty, and, if it is
there, `labels`, an array of strings. `validate` is a small sh script in
`leaves/` that checks the issue with `jq`, says on stderr every rule it
breaks, and leaves the issue as it was posted.

- `issues.stol.json` — the weave.
- `threading.json` — the laptop host's threading: the weave, the port,
  and the image `validate` runs in. It names no leaf: the host finds
  `validate` in `leaves/`, beside the weave.
- `leaves/validate` — the check.
- `Dockerfile` — the image every command of the weave runs in, on a laptop
  as on a Worker (decision 0029). It holds `jq` at a written version,
  `leaves/validate`, the weave and `threading.fly.json`; nothing is
  installed on the machine but Docker.
- `threading.fly.json` and `fly.toml` — the same weave on Fly.io, in one
  image with the host (`containers/host/Dockerfile`), its journal on a
  volume at `/data` and its token the secret `STOL_TOKEN`.

Build the image once, and again when `leaves/validate` or the
`Dockerfile` changes, from the root of the repository:

```sh
scripts/build-command-image
docker build -t stol-issues:local examples/issues
```

Both are built for the machine's own platform, so nothing is emulated and
Docker prints no platform warning in a command's stderr. Fly.io and
Cloudflare run linux/amd64: that image is built where amd64 is native, in
a pipeline (`STOL_PLATFORM=linux/amd64 scripts/build-command-image`, then
`docker build --platform linux/amd64 …`).

Then, from the root:

```sh
cargo run --bin stol -- --host examples/issues/threading.json
```

Because the threading names `"image": "stol-issues:local"`, the host runs
each command in a new container of it, `docker run --rm -i --name
stol-<pid>-<number> --entrypoint "" stol-issues:local sh -c 'leaves/validate'`,
the issue on its stdin. A command past its limit, or still running when
the host stops, has its container killed with `docker kill`.

Post an issue that follows the format, one that does not, and see where
each is held:

```sh
curl -X POST localhost:3000/records -H 'content-type: application/json' -H 'Idempotency-Key: "issue-1"' -d '{"title":"The login page is slow","body":"It takes ten seconds to load.","labels":["bug"]}'
curl -X POST localhost:3000/records -H 'content-type: application/json' -d '{"title":"","labels":"bug"}'
curl localhost:3000/records
```

The body is the issue itself. `Idempotency-Key` is the post's own ID, a
string in double quotes: sent again with the same key, a post is answered
as it was the first time and no second issue is held. It may be left out,
as in the second post, and then every post is a new issue.

The first two answer `{"id":"1"}` and `{"id":"2"}`. The last answers each
issue beside its state:

```json
[{"id":"1","record":{"body":"It takes ten seconds to load.","labels":["bug"],"title":"The login page is slow"},"since":"2026-12-10T23:22:32.868Z","state":"accepted"},
 {"id":"2","record":{"labels":"bug","title":""},"since":"2026-12-10T23:22:32.873Z","state":"rejected"}]
```

The host prints what `validate` said of the second issue on its own stderr:

```text
stol: command 2: title: empty
body: missing
labels: not an array
```

The same words are kept in the rejected issue's log, beside the move they
explain. `GET /records/{id}` serves one issue with its log:

```sh
curl localhost:3000/records/2
```

```json
{"id":"2","log":[{"at":"2026-12-10T23:46:06.477Z","reason":"Posted","to":"posted"},{"at":"2026-12-10T23:46:06.494Z","command":"validate","exit":1,"from":"posted","reason":"Failed","stderr":"title: empty\nbody: missing\nlabels: not an array","to":"rejected"}],"record":{"labels":"bug","title":""},"since":"2026-12-10T23:46:06.494Z","state":"rejected"}
```

Being placed is the first entry, and each move is the next. How much of the
end of a command's stderr is kept is the threading's `log_keep`, 8 KB when
it says nothing; an entry that was cut says `"cut": true`. An ID nothing is
held under is answered 404, `{"error":"no record is held under \"7\""}`.
`GET /records` lists the issues without their logs, and
`GET /records?state=rejected` only those in `rejected`.

## On Fly.io

`scripts/test-fly-image` builds the image for the machine's own platform
(`STOL_PLATFORM` names another) and runs it as
Fly.io would, with a volume at `/data` and `STOL_TOKEN` set: it needs
Docker and no Fly.io account.

## Deploying

`scripts/deploy` deploys this directory, and asks the place's
`GET /health` until it serves this `issues.stol.json`. The directory holds both
`fly.toml` and `wrangler.jsonc`, so it is told which:

```sh
scripts/deploy examples/issues fly
scripts/deploy examples/issues cloudflare
```

Nothing names an app, an address or a secret: each is a variable, and one
not set stops the script, naming it, before anything runs. Fly.io reads
`FLY_API_TOKEN`, `FLY_APP` (the app; `fly.toml` names none) and
`STOL_IMAGE` (the host image, `containers/host/Dockerfile` on this
weave's image, built for linux/amd64 where that is native and pushed where
Fly.io pulls it); the app is created once, with its volume `stol_data`
and the secret `STOL_TOKEN`. Cloudflare reads `CLOUDFLARE_API_TOKEN`,
`CLOUDFLARE_ACCOUNT_ID` and `STOL_ENDPOINT` (the Worker's address), wants
`STOL_TOKEN` as the Worker's secret, and runs only on an amd64 machine,
since wrangler builds the container image for it. `--dry-run` checks the
same and prints each command without running it.
