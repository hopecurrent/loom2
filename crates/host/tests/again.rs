//! An ending the store could not keep, said again by the host itself
//! (decision 0035, "Where the two hosts differ"; finding 130).
//!
//! **`STOL-exit`.** A place hands each ending in once. One the store could
//! not keep the host remembers, asks to be woken a second on, and says
//! again at that wake, before its step, until it is kept. The contract
//! (`support/contract.rs`) holds every place to the whole of it; these are
//! the turns it does not take: a wake that comes early, a retry the store
//! fails again, a place that says the ending again first, and a wake whose
//! own step fails while an ending is owed.

#[path = "support/contract.rs"]
mod contract;

use std::error::Error;

use serde_json::{Value, json};
use stol_engine::define::Weave;
use stol_host::event::LOG_KEEP;
use stol_host::host::{End, Host, Ran, Told, placed, reasons};
use stol_host::request::Request;
use stol_host::serve::WeaveId;
use stol_host::threading::RETRY_MS;

use contract::{Breaker, Flaky, T0};

type TestResult = Result<(), Box<dyn Error>>;

type Hosted = Host<Value, Flaky>;

/// The host over the contract's weave and a store whose writes fail as
/// the breaker says, with no adapter.
fn host() -> Result<(Hosted, Breaker), Box<dyn Error>> {
    let parts = Weave::from_json(contract::WEAVE)?
        .parts::<Value, ()>(contract::NAME)
        .map_err(reasons)?;
    let stol = placed(parts, contract::ENDPOINT)?;
    let told = Told {
        weave: WeaveId::of(contract::NAME, contract::WEAVE.as_bytes()),
        written: Some(contract::WEAVE.to_string()),
        token: None,
        adapters: Vec::new(),
        log_keep: LOG_KEEP,
    };
    let breaker = Breaker::default();
    Ok((Host::new(stol, Flaky::new(breaker.clone()), told), breaker))
}

/// A record posted to `completes` at [`T0`], and the number of the command
/// it started.
fn started(host: &mut Hosted) -> Result<u64, Box<dyn Error>> {
    let body = json!({ "id": "c1" }).to_string();
    let mut request = Request::post("/records", body);
    request.query = Some("state=completes".to_string());
    let (response, _) = host.fetch(&request, T0);
    assert_eq!(response.status, 201, "{}", response.body);
    let commands = host.commands();
    let first = commands.first().ok_or("no command started")?;
    Ok(first.number)
}

/// Exit 0, nothing printed.
fn completed() -> Ran {
    Ran {
        end: End::Status(0),
        stdout: Vec::new(),
        stderr: Vec::new(),
        timed_out: false,
    }
}

/// The state of each record held.
fn states(host: &mut Hosted, now: u64) -> Result<Vec<String>, Box<dyn Error>> {
    let (response, _) = host.fetch(&Request::get("/records"), now);
    let held: Vec<Value> = serde_json::from_str(&response.body)?;
    Ok(held
        .iter()
        .filter_map(|held| held["state"].as_str().map(str::to_string))
        .collect())
}

/// **`STOL-exit`** / finding 130. An ending not kept asks for a wake a
/// second on, and is not said again before it; one the store fails again
/// at that wake is owed again, a second later; the next is kept, and the
/// record moves by it. Each time it was not kept is a line in the log.
#[test]
fn finding_130_an_ending_not_kept_is_said_again_until_it_is() -> TestResult {
    let (mut host, breaker) = host()?;
    let number = started(&mut host)?;

    breaker.after(0);
    let (kept, wake) = host.command_ended(number, &completed(), T0 + 10);
    assert!(kept.is_err());
    assert_eq!(wake, Some(T0 + 10 + RETRY_MS));

    // Woken early: nothing is said again, and the time it asked stands.
    assert_eq!(host.alarm(T0 + 500), Some(T0 + 10 + RETRY_MS));
    assert_eq!(states(&mut host, T0 + 500)?, ["completes"]);

    // Said again, and not kept again: owed a second on.
    breaker.after(0);
    let again = T0 + 10 + RETRY_MS;
    assert_eq!(host.alarm(again), Some(again + RETRY_MS));
    assert_eq!(states(&mut host, again)?, ["completes"]);

    // Kept: nothing is owed, and the stol is idle.
    assert_eq!(host.alarm(again + RETRY_MS), None);
    assert_eq!(states(&mut host, again + RETRY_MS)?, ["done"]);
    let not_kept = host
        .log()
        .iter()
        .filter(|line| line.contains("its ending was not kept, and is said again"))
        .count();
    assert_eq!(not_kept, 2);
    Ok(())
}

/// **`STOL-exit`** / finding 130. An ending the place says again itself,
/// and is kept, is owed no longer: the wake the host asked for says
/// nothing again, and nothing is logged for it.
#[test]
fn finding_130_an_ending_said_again_by_the_place_is_owed_no_longer() -> TestResult {
    let (mut host, breaker) = host()?;
    let number = started(&mut host)?;
    breaker.after(0);
    let (kept, _) = host.command_ended(number, &completed(), T0 + 10);
    assert!(kept.is_err());
    let (kept, _) = host.command_ended(number, &completed(), T0 + 20);
    assert_eq!(kept, Ok(()));
    let _ = host.log();

    assert_eq!(host.alarm(T0 + 10 + RETRY_MS), None);
    assert!(host.log().is_empty());
    assert_eq!(states(&mut host, T0 + 10 + RETRY_MS)?, ["done"]);
    Ok(())
}

/// **`STOL-timeout`** / finding 130. A wake whose own step the store could
/// not keep, with an ending owed for later, is woken again at the sooner
/// of the two.
#[test]
fn finding_130_a_wake_not_kept_with_an_ending_owed_wakes_at_the_sooner() -> TestResult {
    let (mut host, breaker) = host()?;
    let number = started(&mut host)?;
    breaker.after(0);
    let (_, wake) = host.command_ended(number, &completed(), T0 + 10);
    assert_eq!(wake, Some(T0 + 10 + RETRY_MS));

    // Woken early, and its step fails: the ending owed is sooner than a
    // second on.
    breaker.after(0);
    assert_eq!(host.alarm(T0 + 500), Some(T0 + 10 + RETRY_MS));
    Ok(())
}
