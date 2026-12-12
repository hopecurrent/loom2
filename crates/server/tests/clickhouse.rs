//! `adapters/clickhouse/setup`, run against a throwaway ClickHouse in
//! Docker.
//!
//! No requirement id names the script: each test cites decision 0037. The
//! proof that the table takes stol's events is here, not on a service: a
//! ClickHouse is started for the test and removed after it, the script
//! makes the table and the users, every event of `adapters/examples.jsonl`
//! is posted as a writer and read back as a reader, what a weave named of
//! a record (decision 0039) with it, and `stol dash` reads them as the
//! reader and is refused as the writer. The test that needs
//! Docker is skipped, and says so, when `docker` cannot be run; the
//! pipeline's runner has it.

use std::error::Error;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

/// The ClickHouse the adapter is proved against.
const IMAGE: &str = "clickhouse/clickhouse-server:26.11.9.22";

/// The fields `data` may hold (decision 0025, "Read without asking").
const DATA_FIELDS: [&str; 8] = [
    "from",
    "to",
    "reason",
    "message",
    "command",
    "exit",
    "stderr",
    "duration_ms",
];

/// What `data` holds of what a weave says (decision 0039, point 9;
/// decision 0046, point 10): the name a way out said, and `record_cut`
/// when `record` was too long.
const CARRIED: [&str; 2] = ["say", "record_cut"];

/// What `adapters/README.md` gives as a query over what events carry: a
/// number summed by a name, both fields of the record.
const SUMMED: &str = "SELECT data.record.model::String AS model, \
    sum(data.record.usage.in::UInt64) AS tokens_in, count() AS answers \
    FROM stol_events \
    WHERE type = 'stol.record.said' AND data.say = 'answered' \
    GROUP BY model ORDER BY model FORMAT JSONEachRow";

fn adapters() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../adapters")
}

/// `setup <args>`, told the ClickHouse at `endpoint` with `key`.
fn setup(endpoint: &str, key: &str, args: &[&str]) -> Result<Output, Failure> {
    Ok(Command::new("bash")
        .arg(adapters().join("clickhouse/setup"))
        .args(args)
        .env("CLICKHOUSE_ENDPOINT", endpoint)
        .env("CLICKHOUSE_ADMIN_KEY", key)
        .stdin(Stdio::null())
        .output()?)
}

/// `setup <args>`, which must succeed: its stdout.
fn setup_ok(endpoint: &str, key: &str, args: &[&str]) -> Result<String, Failure> {
    let ran = setup(endpoint, key, args)?;
    let stderr = String::from_utf8_lossy(&ran.stderr);
    if !ran.status.success() {
        return Err(format!("setup {args:?} failed:\n{stderr}").into());
    }
    Ok(String::from_utf8(ran.stdout)?)
}

/// `setup credentials <role>`: the user's name and its password, from
/// stdout's two lines and nothing else. Its stderr never holds the
/// password.
fn credentials(endpoint: &str, key: &str, role: &str) -> Result<(String, String), Failure> {
    let ran = setup(endpoint, key, &["credentials", role])?;
    assert!(ran.status.success(), "credentials {role} failed");
    let stdout = String::from_utf8(ran.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(stdout.ends_with('\n'));
    let [user, password] = lines.as_slice() else {
        return Err(format!("credentials {role} wrote {} lines, not 2", lines.len()).into());
    };
    assert!(user.starts_with(&format!("stol_{role}_")), "{user}");
    assert_eq!(password.len(), 40);
    assert!(password.chars().all(|c| c.is_ascii_alphanumeric()));
    assert!(!String::from_utf8_lossy(&ran.stderr).contains(password));
    Ok((user.to_string(), password.to_string()))
}

/// 24 letters and digits from `/dev/urandom`: the throwaway `default`'s
/// password.
fn random() -> Result<String, Failure> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = [0u8; 24];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes
        .iter()
        .map(|b| char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]))
        .collect())
}

/// A ClickHouse in Docker, removed when dropped.
struct ClickHouse {
    name: String,
    endpoint: String,
    key: String,
}

impl Drop for ClickHouse {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "-f", &self.name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Whether `docker` can be run here. When it cannot, the test says on
/// stderr that it is skipped.
fn docker_is_here(test: &str) -> bool {
    let here = Command::new("docker")
        .args(["version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !here {
        eprintln!("{test}: skipped, because docker cannot be run here");
    }
    here
}

/// Start a ClickHouse whose `default` has a random password, published on
/// a free port of 127.0.0.1, and wait until it answers.
async fn start(client: &reqwest::Client) -> Result<ClickHouse, Failure> {
    let key = random()?;
    let name = format!("stol-clickhouse-test-{}", std::process::id());
    // The password reaches docker in its environment, not as an argument.
    let started = Command::new("docker")
        .args(["run", "-d", "--name", &name])
        .args(["--ulimit", "nofile=262144:262144", "-p", "127.0.0.1::8123"])
        .args(["-e", "CLICKHOUSE_PASSWORD"])
        .args(["-e", "CLICKHOUSE_DEFAULT_ACCESS_MANAGEMENT=1", IMAGE])
        .env("CLICKHOUSE_PASSWORD", &key)
        .stdout(Stdio::null())
        .output()?;
    let mut clickhouse = ClickHouse {
        name,
        endpoint: String::new(),
        key,
    };
    if !started.status.success() {
        return Err(format!(
            "docker run {IMAGE} failed: {}",
            String::from_utf8_lossy(&started.stderr)
        )
        .into());
    }
    let port = Command::new("docker")
        .args(["port", &clickhouse.name, "8123/tcp"])
        .output()?;
    let port = String::from_utf8(port.stdout)?;
    let port = port
        .lines()
        .next()
        .and_then(|line| line.rsplit(':').next())
        .ok_or("docker port named no port")?;
    clickhouse.endpoint = format!("http://localhost:{port}");
    for _ in 0..600 {
        let ping = client
            .get(format!("{}/ping", clickhouse.endpoint))
            .send()
            .await;
        if let Ok(answer) = ping
            && answer.status().is_success()
        {
            return Ok(clickhouse);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err("the ClickHouse did not answer in two minutes".into())
}

/// What `stol dash` says of ClickHouse's history for a stol of the issues
/// weave whose adapter posts to `address` as `writer`, `stol dash` told the
/// reader `reader` in `CLICKHOUSE_READER_USER` and `CLICKHOUSE_READER_KEY`,
/// or neither when `None`: the history, and all `stol dash` wrote and
/// served, for the test to look for what must not be there.
async fn dash_reads(
    address: &str,
    writer: (&str, &str),
    reader: Option<(&str, &str)>,
) -> Result<(Value, String), Failure> {
    use tokio::io::AsyncBufReadExt;
    let weave = adapters().join("../examples/issues/issues.stol.json");
    let nothing = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = nothing.local_addr()?.port();
    drop(nothing);
    let threading = serde_json::json!({
        "weave": weave,
        "port": port,
        "adapters": [{
            "url": { "env": "CLICKHOUSE_URL" },
            "headers": {
                "X-ClickHouse-User": { "env": "CLICKHOUSE_USER" },
                "X-ClickHouse-Key": { "env": "CLICKHOUSE_KEY" }
            }, "hears": ["trace"]
        }]
    });
    let path = std::env::temp_dir().join(format!(
        "stol-clickhouse-dash-{}-{}.json",
        std::process::id(),
        reader.map_or("none", |reader| reader.0)
    ));
    std::fs::write(&path, threading.to_string())?;
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_stol"));
    command
        .arg("dash")
        .arg(&path)
        .args(["--port", "0"])
        .env("CLICKHOUSE_URL", address)
        .env("CLICKHOUSE_USER", writer.0)
        .env("CLICKHOUSE_KEY", writer.1)
        .env_remove("CLICKHOUSE_READER_USER")
        .env_remove("CLICKHOUSE_READER_KEY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some((user, key)) = reader {
        command
            .env("CLICKHOUSE_READER_USER", user)
            .env("CLICKHOUSE_READER_KEY", key);
    }
    let mut process = command.spawn()?;
    let stdout = process.stdout.take().ok_or("dash has no stdout")?;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut said = String::new();
    let url = loop {
        let line = lines.next_line().await?.ok_or("dash never listened")?;
        said.push_str(&line);
        said.push('\n');
        if let Some(url) = line.strip_prefix("dash listening on ") {
            break url.to_string();
        }
    };
    let body = reqwest::get(format!("{url}/stols")).await?.text().await?;
    drop(process);
    let _ = std::fs::remove_file(&path);
    let stols: Value = serde_json::from_str(&body)?;
    let history = stols[0]["history"][0].clone();
    assert_eq!(history["adapter"], "clickhouse", "{body}");
    assert_eq!(history["at"], "ClickHouse", "{body}");
    Ok((history, format!("{said}{body}")))
}

/// `body` posted to `url` as `user` with `password`, and `params` added to
/// its query: the status and the answer.
async fn ask(
    client: &reqwest::Client,
    url: &str,
    (user, password): (&str, &str),
    params: &[(&str, &str)],
    body: String,
) -> Result<(u16, String), Failure> {
    let answer = client
        .post(reqwest::Url::parse_with_params(url, params)?)
        .header("X-ClickHouse-User", user)
        .header("X-ClickHouse-Key", password)
        .body(body)
        .send()
        .await?;
    Ok((answer.status().as_u16(), answer.text().await?))
}

/// Decision 0037. The table and the users made by the script, every event
/// of `adapters/examples.jsonl` posted as a writer to the address the
/// script writes, each read back as a reader with each field in its column
/// and, by decision 0039, point 14, `data.record`, `data.say` and
/// `data.record_cut` as they were sent, with no migration, and a carried
/// number summed by a carried name; the writer may not read and the reader may not write; a new key never
/// locks out the user in use; a user given more than its grant is brought
/// back to it, and one given a role stops `users`; `intended` takes its
/// source as a parameter.
#[tokio::test]
async fn decision_0037_setup_makes_a_clickhouse_take_every_event() -> TestResult {
    if !docker_is_here("setup makes a ClickHouse take every event") {
        return Ok(());
    }
    let client = reqwest::Client::new();
    let ch = start(&client).await?;
    let (endpoint, admin) = (ch.endpoint.as_str(), ch.key.as_str());
    let query = format!("{endpoint}/");

    // `table`, twice: the second applies nothing and finds the same.
    for _ in 0..2 {
        assert_eq!(
            setup_ok(endpoint, admin, &["table"])?,
            "the database is what schema.sql says\n"
        );
    }
    assert!(
        !setup(endpoint, admin, &["credentials", "writer"])?
            .status
            .success()
    );
    let users = setup_ok(endpoint, admin, &["users"])?;
    assert_eq!(
        users,
        "GRANT INSERT ON default.stol_events TO stol_writer_a\n\
         GRANT INSERT ON default.stol_events TO stol_writer_b\n\
         GRANT SELECT ON default.stol_events TO stol_reader_a\n\
         GRANT SELECT ON default.stol_events TO stol_reader_b\n"
    );
    let address = setup_ok(endpoint, admin, &["address"])?;
    assert_eq!(address.lines().count(), 1);
    let address = address.trim_end();
    assert!(address.starts_with(&format!("{endpoint}/?query=INSERT")));

    let (writer, writer_key) = credentials(endpoint, admin, "writer")?;
    let (reader, reader_key) = credentials(endpoint, admin, "reader")?;
    let as_writer = (writer.as_str(), writer_key.as_str());
    let as_reader = (reader.as_str(), reader_key.as_str());

    // Every event, posted alone as an address adapter posts it.
    let events = std::fs::read_to_string(adapters().join("examples.jsonl"))?;
    for line in events.lines() {
        let (status, answer) = ask(&client, address, as_writer, &[], line.to_string()).await?;
        assert_eq!(status, 200, "{line}: {answer}");
    }

    // Each read back as the reader, each field in its column.
    let read = "SELECT specversion, source, type, subject, \
        toUInt8(time = parseDateTime64BestEffort({time:String}, 3, 'UTC')) AS same_time, \
        data.from AS from, data.to AS to, data.reason AS reason, data.message AS message, \
        data.command AS command, data.exit AS exit, data.stderr AS stderr, \
        data.duration_ms AS duration_ms, \
        data.^record AS record, data.say AS say, data.record_cut AS record_cut \
        FROM stol_events WHERE id = {id:String} FORMAT JSONEachRow";
    for line in events.lines() {
        let event: Value = serde_json::from_str(line)?;
        let id = event["id"].as_str().ok_or("an event with no id")?;
        let time = event["time"].as_str().ok_or("an event with no time")?;
        let (status, answer) = ask(
            &client,
            &query,
            as_reader,
            &[
                ("param_id", id),
                ("param_time", time),
                ("output_format_json_quote_64bit_integers", "0"),
            ],
            read.to_string(),
        )
        .await?;
        assert_eq!(status, 200, "{answer}");
        let rows: Vec<Value> = answer
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        let [row] = &rows[..] else {
            return Err(format!("{id}: {} rows, not 1", rows.len()).into());
        };
        for field in ["specversion", "source", "type", "subject"] {
            assert_eq!(row[field], event[field], "{id}: {field}");
        }
        assert_eq!(row["same_time"], 1, "{id}: time");
        for field in DATA_FIELDS {
            let sent = event["data"].get(field).cloned().unwrap_or(Value::Null);
            assert_eq!(row[field], sent, "{id}: data.{field}");
        }
        // Decision 0039, point 14: what a weave names is taken as it is,
        // with no migration, and reads back whole.
        let record = event["data"].get("record").cloned();
        assert_eq!(
            row["record"],
            record.unwrap_or_else(|| json!({})),
            "{id}: data.record"
        );
        for field in CARRIED {
            let sent = event["data"].get(field).cloned().unwrap_or(Value::Null);
            assert_eq!(row[field], sent, "{id}: data.{field}");
        }
    }

    // A number the records carry, summed by a name they carry.
    let (status, answer) = ask(
        &client,
        &query,
        as_reader,
        &[("output_format_json_quote_64bit_integers", "0")],
        SUMMED.to_string(),
    )
    .await?;
    assert_eq!(status, 200, "{answer}");
    let summed: Value = serde_json::from_str(answer.trim_end())?;
    assert_eq!(
        summed,
        json!({ "model": "m", "tokens_in": 5000, "answers": 2 })
    );

    // `stol dash` reads them as the reader its two variables hold, newest
    // first; as the writer, which the adapter's headers name, it is
    // refused; with neither variable set, it says so by their names.
    // Neither the address, its port nor a key is in what it says.
    let port = endpoint.rsplit(':').next().ok_or("no port")?;
    let (at_name, at_ip) = (format!("localhost:{port}"), format!("127.0.0.1:{port}"));
    let (history, said) = dash_reads(address, as_writer, Some(as_reader)).await?;
    assert!(history.get("error").is_none(), "{said}");
    let ids: Vec<&str> = history["events"]
        .as_array()
        .ok_or("no events")?
        .iter()
        .filter_map(|event| event["id"].as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "0b6f1c2e-0006",
            "0b6f1c2e-0012",
            "0b6f1c2e-0011",
            "0b6f1c2e-0010",
            "0b6f1c2e-0009",
            "0b6f1c2e-0008",
            "0b6f1c2e-0007",
            "0b6f1c2e-0005",
            "0b6f1c2e-0004",
            "0b6f1c2e-0003",
            "0b6f1c2e-0002",
            "0b6f1c2e-0001"
        ],
        "{said}"
    );
    let (refused, said_refused) = dash_reads(address, as_writer, Some(as_writer)).await?;
    let error = refused["error"].as_str().unwrap_or_default();
    assert!(
        error.contains("ACCESS_DENIED") || error.contains("Not enough privileges"),
        "{said_refused}"
    );
    assert_eq!(refused["events"], serde_json::json!([]));
    let (unset, said_unset) = dash_reads(address, as_writer, None).await?;
    let error = unset["error"].as_str().unwrap_or_default();
    assert!(
        error.starts_with(
            "the environment variables CLICKHOUSE_READER_USER and CLICKHOUSE_READER_KEY are not set"
        ),
        "{said_unset}"
    );
    for text in [&said, &said_refused, &said_unset] {
        for secret in [
            &at_name,
            &at_ip,
            writer_key.as_str(),
            reader_key.as_str(),
            admin,
        ] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }

    // The writer may not read; the reader may not write.
    let count = "SELECT count() FROM stol_events".to_string();
    let (status, answer) = ask(&client, &query, as_writer, &[], count.clone()).await?;
    assert_ne!(status, 200, "the writer read: {answer}");
    assert!(answer.contains("ACCESS_DENIED") || answer.contains("Not enough privileges"));
    let first = events.lines().next().ok_or("no event")?.to_string();
    let (status, answer) = ask(&client, address, as_reader, &[], first.clone()).await?;
    assert_ne!(status, 200, "the reader wrote: {answer}");
    assert!(answer.contains("ACCESS_DENIED") || answer.contains("Not enough privileges"));

    // A new key never locks out the user in use: it goes to the other of
    // the pair, and the one in use keeps its own until the next time.
    let (next, next_key) = credentials(endpoint, admin, "writer")?;
    assert_ne!(next, writer);
    let as_next = (next.as_str(), next_key.as_str());
    for who in [as_writer, as_next] {
        let (status, answer) = ask(&client, address, who, &[], first.clone()).await?;
        assert_eq!(status, 200, "{}: {answer}", who.0);
    }
    let (again, again_key) = credentials(endpoint, admin, "writer")?;
    assert_eq!(again, writer);
    let (status, _) = ask(&client, address, as_writer, &[], first.clone()).await?;
    assert_ne!(status, 200, "the key two turns old still works");
    for who in [as_next, (again.as_str(), again_key.as_str())] {
        let (status, answer) = ask(&client, address, who, &[], first.clone()).await?;
        assert_eq!(status, 200, "{}: {answer}", who.0);
    }

    // A grant beyond the one is revoked by `users`; a role stops it.
    let grant = |sql: &str| ask(&client, &query, ("default", admin), &[], sql.to_string());
    assert_eq!(
        grant("GRANT SELECT ON default.* TO stol_writer_a").await?.0,
        200
    );
    assert_eq!(setup_ok(endpoint, admin, &["users"])?, users);
    for sql in [
        "CREATE ROLE stol_test_reads",
        "GRANT SELECT ON *.* TO stol_test_reads",
        "GRANT stol_test_reads TO stol_reader_b",
    ] {
        assert_eq!(grant(sql).await?.0, 200, "{sql}");
    }
    let refused = setup(endpoint, admin, &["users"])?;
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("stol_reader_b may do more"));

    // `intended`: the source is a parameter, so a quote in it is only a
    // name no event has.
    let weave = adapters().join("../examples/issues/issues.stol.json");
    let weave = weave.to_str().ok_or("a path that is not UTF-8")?;
    let said = setup_ok(endpoint, admin, &["intended", weave, "issues"])?;
    assert!(
        said.contains("never seen") && said.contains("broken"),
        "{said}"
    );
    let said = setup_ok(endpoint, admin, &["intended", weave, "it's'; DROP TABLE x"])?;
    assert!(!said.contains("broken"), "{said}");
    Ok(())
}

/// Decision 0037. A password goes over a plain connection only to this
/// machine: `http://` is taken for `localhost`, `127.0.0.1` and `[::1]`,
/// and anything else must be `https://`. `address` asks nothing of
/// ClickHouse, so this runs without Docker.
#[test]
fn decision_0037_http_only_to_this_machine() -> TestResult {
    for (endpoint, taken) in [
        ("https://clickhouse.example:8443", true),
        ("http://localhost:8123", true),
        ("http://127.0.0.1:8123/", true),
        ("http://[::1]:8123", true),
        ("http://clickhouse.example:8123", false),
        ("http://10.0.0.1:8123", false),
        ("http://localhost.example:8123", false),
        ("http://127.0.0.1:1@clickhouse.example", false),
        ("ftp://clickhouse.example", false),
        ("", false),
    ] {
        let ran = setup(endpoint, "", &["address"])?;
        assert_eq!(ran.status.success(), taken, "{endpoint}");
        let stdout = String::from_utf8(ran.stdout)?;
        if taken {
            assert_eq!(stdout.lines().count(), 1, "{endpoint}");
            assert!(stdout.starts_with(endpoint.trim_end_matches('/')));
        } else {
            assert_eq!(stdout, "", "{endpoint}");
        }
    }
    Ok(())
}
