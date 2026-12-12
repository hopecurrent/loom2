//! The ways out of a command's container that the deployment names, case by
//! case (decision 0031, point 3).
//!
//! The decision is a pure function of `WAYS_OUT`, one request's URL and a
//! lookup of secrets, so every case is here. The secrets are stand-ins, and
//! no message may hold one.

use stol_worker::out::{Onward, WayOut, onward, ways_out, withheld};

const WAYS: &str = r#"[{ "at": "http://memory.stol.internal",
    "to": "CLICKHOUSE_LOOM_URL", "bearer": "CLICKHOUSE_LOOM_TOKEN" }]"#;

const ADDRESS: &str = "https://memory.example.com/";
const KEY: &str = "stand-in-key";

/// A lookup of the Worker's secrets by name.
type Lookup = dyn Fn(&str) -> Option<String>;

/// Both secrets set.
fn both(name: &str) -> Option<String> {
    match name {
        "CLICKHOUSE_LOOM_URL" => Some(ADDRESS.to_string()),
        "CLICKHOUSE_LOOM_TOKEN" => Some(KEY.to_string()),
        _ => None,
    }
}

/// Nothing set.
fn none(_: &str) -> Option<String> {
    None
}

/// That `said` holds neither the address nor the key.
fn holds_no_secret(said: &str) {
    assert!(!said.contains("memory.example.com"), "{said}");
    assert!(!said.contains(KEY), "{said}");
}

/// Decision 0031, point 3: a request to `at` goes on to the address the
/// secret holds, its method's path and query kept, with the key as its
/// bearer in place of what it carried.
#[test]
fn a_request_to_at_goes_on_with_the_key() {
    let gone = onward(
        WAYS,
        "http://memory.stol.internal/v1/health?deep=1&x=A",
        both,
    );
    assert_eq!(
        gone,
        Ok(Onward {
            url: "https://memory.example.com/v1/health?deep=1&x=A".to_string(),
            authorization: format!("Bearer {KEY}"),
        })
    );
    // The bare origin, a query alone, and an origin written in capitals.
    let url = |asked| onward(WAYS, asked, both).map(|onward| onward.url);
    assert_eq!(
        url("http://memory.stol.internal"),
        Ok("https://memory.example.com/".to_string())
    );
    assert_eq!(
        url("http://memory.stol.internal?q=1"),
        Ok("https://memory.example.com/?q=1".to_string())
    );
    assert_eq!(
        url("HTTP://Memory.stol.Internal/Path"),
        Ok("https://memory.example.com/Path".to_string())
    );
    // An address with a path of its own keeps it; spaces around a secret
    // are not part of it.
    let under = |name: &str| match name {
        "CLICKHOUSE_LOOM_URL" => Some(" https://example.com/memory \n".to_string()),
        other => both(other),
    };
    assert_eq!(
        onward(WAYS, "http://memory.stol.internal/v1/m", under).map(|onward| onward.url),
        Ok("https://example.com/memory/v1/m".to_string())
    );
}

/// Decision 0031, point 3: a request to any other origin is not one of the
/// ways out, and is refused as before; so is every request when there are
/// none.
#[test]
fn another_origin_is_not_a_way_out() {
    for asked in [
        "http://other.stol.internal/v1/health",
        "https://memory.stol.internal/v1/health",
        "http://memory.stol.internal.example.com/",
        "http://memory.stol.internal:8123/",
        "https://memory.example.com/v1/health",
    ] {
        let refusal = onward(WAYS, asked, both).err();
        assert_eq!(
            refusal.as_ref().map(|refusal| refusal.status),
            Some(403),
            "{asked}"
        );
        assert_eq!(
            refusal.map(|refusal| refusal.reason),
            Some("not one of the ways out".to_string())
        );
    }
    for nothing in ["", "  ", "[]"] {
        assert_eq!(ways_out(nothing), Ok(Vec::new()));
        let refusal = onward(nothing, "http://memory.stol.internal/", both).err();
        assert_eq!(refusal.map(|refusal| refusal.status), Some(403));
    }
}

/// Decision 0031, point 3: a way out whose secret is not set is refused
/// with 502, and says the secret by its name.
#[test]
fn a_secret_not_set_is_said_by_its_name() {
    let asked = "http://memory.stol.internal/v1/health";
    let refusal = onward(WAYS, asked, none).err();
    assert_eq!(refusal.as_ref().map(|refusal| refusal.status), Some(502));
    let reason = refusal.map(|refusal| refusal.reason).unwrap_or_default();
    assert!(reason.contains("CLICKHOUSE_LOOM_URL"), "{reason}");
    assert!(reason.contains("not set"), "{reason}");

    // The address set and the key not, or set to nothing.
    let no_key = |name: &str| match name {
        "CLICKHOUSE_LOOM_URL" => Some(ADDRESS.to_string()),
        "CLICKHOUSE_LOOM_TOKEN" => Some("  ".to_string()),
        _ => None,
    };
    let refusal = onward(WAYS, asked, no_key).err();
    assert_eq!(refusal.as_ref().map(|refusal| refusal.status), Some(502));
    let reason = refusal.map(|refusal| refusal.reason).unwrap_or_default();
    assert!(reason.contains("CLICKHOUSE_LOOM_TOKEN"), "{reason}");
    holds_no_secret(&reason);

    // A secret that holds no address is said by its name, not its value.
    let not_an_address = |name: &str| match name {
        "CLICKHOUSE_LOOM_URL" => Some("memory.example.com".to_string()),
        other => both(other),
    };
    let refusal = onward(WAYS, asked, not_an_address).err();
    assert_eq!(refusal.as_ref().map(|refusal| refusal.status), Some(502));
    let reason = refusal.map(|refusal| refusal.reason).unwrap_or_default();
    assert_eq!(
        reason,
        "the secret CLICKHOUSE_LOOM_URL does not hold an http or https address"
    );
    let scheme_alone = |name: &str| match name {
        "CLICKHOUSE_LOOM_URL" => Some("https://".to_string()),
        other => both(other),
    };
    let refusal = onward(WAYS, asked, scheme_alone).err();
    assert_eq!(refusal.map(|refusal| refusal.status), Some(502));
}

/// Decision 0031, point 3: `WAYS_OUT` that is not a list of ways out is
/// said, with what was wrong.
#[test]
fn ways_out_that_cannot_be_read_says_what_is_wrong() {
    let wrong = |text: &str| ways_out(text).err().unwrap_or_default();
    assert!(wrong("{").starts_with("WAYS_OUT: is not JSON"));
    assert_eq!(wrong("{}"), "WAYS_OUT: is not a list");
    assert_eq!(wrong("[1]"), "WAYS_OUT: item 0: is not an object");
    assert_eq!(
        wrong(r#"[{ "at": "http://a.internal", "to": "A" }]"#),
        "WAYS_OUT: item 0: bearer is missing"
    );
    assert_eq!(
        wrong(r#"[{ "at": "http://a.internal", "to": 1, "bearer": "B" }]"#),
        "WAYS_OUT: item 0: to is not a string with something in it"
    );
    assert_eq!(
        wrong(r#"[{ "at": "http://a.internal", "to": "A", "bearer": "B", "via": "C" }]"#),
        "WAYS_OUT: item 0: via is not one of at, to and bearer"
    );
    for at in [
        "a.internal",
        "ftp://a.internal",
        "http://",
        "http://a.internal/path",
        "http://user@a.internal",
    ] {
        let text = format!(r#"[{{ "at": "{at}", "to": "A", "bearer": "B" }}]"#);
        assert!(
            wrong(&text).contains("is not an origin"),
            "{at}: {}",
            wrong(&text)
        );
    }
    let twice = r#"[{ "at": "http://a.internal", "to": "A", "bearer": "B" },
                    { "at": "HTTP://A.internal/", "to": "C", "bearer": "D" }]"#;
    assert_eq!(
        wrong(twice),
        "WAYS_OUT: item 1: a second way out at http://a.internal"
    );

    // A request is refused with 500 when the list cannot be read.
    let refusal = onward("{}", "http://a.internal/", both).err();
    assert_eq!(refusal.map(|refusal| refusal.status), Some(500));

    // Read, an origin is lower case with no trailing slash.
    let read =
        ways_out(r#"[{ "at": "https://Memory.stol.Internal/", "to": " A ", "bearer": "B" }]"#);
    assert_eq!(
        read,
        Ok(vec![WayOut {
            at: "https://memory.stol.internal".to_string(),
            to: "A".to_string(),
            bearer: "B".to_string(),
        }])
    );
}

/// Decision 0031, point 3: no refusal holds an address or a key read from a
/// secret, whichever way the request is refused.
#[test]
fn no_message_holds_a_secret() {
    let asked = [
        "http://memory.stol.internal/v1/health",
        "http://other.stol.internal/",
    ];
    let lookups: [&Lookup; 3] = [
        &none,
        &|name: &str| (name == "CLICKHOUSE_LOOM_URL").then(|| ADDRESS.to_string()),
        &|name: &str| match name {
            "CLICKHOUSE_LOOM_URL" => Some("memory.example.com".to_string()),
            _ => Some(KEY.to_string()),
        },
    ];
    for url in asked {
        for lookup in lookups {
            if let Err(refusal) = onward(WAYS, url, lookup) {
                holds_no_secret(&refusal.reason);
            }
        }
    }
}

/// The secret that holds the address set to `address`, the key set.
fn at(address: &'static str) -> impl Fn(&str) -> Option<String> {
    move |name: &str| match name {
        "CLICKHOUSE_LOOM_URL" => Some(address.to_string()),
        other => both(other),
    }
}

/// Decision 0031, point 3, and issue 246, point 2: a secret that holds a
/// plain `http://` address is refused with 502, so the key never travels
/// in the clear; the refusal names the secret and not its value. `http://`
/// is taken only to this machine, a stand-in under `wrangler dev`.
#[test]
fn an_http_address_is_taken_only_to_this_machine() {
    let asked = "http://memory.stol.internal/v1/health";
    for address in [
        "http://memory.example.com",
        "HTTP://memory.example.com/memory",
        "http://memory.example.com:8123/",
        "http://localhost.memory.example.com/",
        "http://localhost@memory.example.com/",
        "http://127.0.0.1.memory.example.com/",
        "http://localhost:80@memory.example.com/",
        "http://[::1].memory.example.com/",
        "http://localhost:port/",
    ] {
        let refusal = onward(WAYS, asked, at(address)).err();
        assert_eq!(
            refusal.as_ref().map(|refusal| refusal.status),
            Some(502),
            "{address}"
        );
        let reason = refusal.map(|refusal| refusal.reason).unwrap_or_default();
        assert!(
            reason.starts_with("the secret CLICKHOUSE_LOOM_URL holds an http address"),
            "{reason}"
        );
        holds_no_secret(&reason);
    }
    for (address, onto) in [
        (
            "https://memory.example.com",
            "https://memory.example.com/v1/health",
        ),
        (
            "HTTPS://memory.example.com:8443/",
            "HTTPS://memory.example.com:8443/v1/health",
        ),
        ("http://localhost", "http://localhost/v1/health"),
        (
            "http://LocalHost:8787/memory",
            "http://LocalHost:8787/memory/v1/health",
        ),
        ("http://127.0.0.1:8123", "http://127.0.0.1:8123/v1/health"),
        ("http://[::1]:8123/", "http://[::1]:8123/v1/health"),
        ("http://[::1]", "http://[::1]/v1/health"),
    ] {
        assert_eq!(
            onward(WAYS, asked, at(address)).map(|onward| onward.url),
            Ok(onto.to_string()),
            "{address}"
        );
    }
}

/// Decision 0031, point 3, and issue 246, point 3: a redirect is not
/// followed (`runner/index.js` asks with `redirect: "manual"`), and its
/// `Location`, which may show the address, is not handed back to the
/// container. Every other header of the answer is.
#[test]
fn a_redirects_location_is_not_handed_back() {
    for name in ["location", "Location", "LOCATION", " location "] {
        assert!(withheld(name), "{name}");
    }
    for name in [
        "content-type",
        "content-length",
        "cache-control",
        "x-clickhouse-summary",
        "locations",
    ] {
        assert!(!withheld(name), "{name}");
    }
}

/// Decision 0031, point 3, and issue 246, point 4: with a path in the
/// secret's address, a request does not reach outside it.
///
/// Before this was built, each request below went on as written:
/// `https://example.com/memory/../other`, `.../memory/%2e%2e/other`,
/// `.../memory/..%2fother`, `.../memory/..\other`. `fetch` reads `..`,
/// `%2e%2e` and `\` as the URL standard says, so the first, the second and
/// the fourth reached `https://example.com/other`, outside `/memory`. Now
/// a path with a `..` part, read after its escapes are decoded, is refused
/// with 403 and nothing is sent.
#[test]
fn a_path_does_not_climb_out_of_the_address() {
    let under = at("https://example.com/memory");
    for path in [
        "/../other",
        "/v1/../../other",
        "/%2e%2e/other",
        "/%2E%2E/other",
        "/.%2e/other",
        "/..%2fother",
        "/..%5cother",
        "/..\\other",
        "/..",
        "/v1/..?q=1",
    ] {
        let asked = format!("http://memory.stol.internal{path}");
        let refusal = onward(WAYS, &asked, &under).err();
        assert_eq!(
            refusal.as_ref().map(|refusal| refusal.status),
            Some(403),
            "{path}"
        );
        let reason = refusal.map(|refusal| refusal.reason).unwrap_or_default();
        assert_eq!(
            reason,
            "the path asked of the way out at http://memory.stol.internal has a .. part"
        );
        holds_no_secret(&reason);
    }
    // Refused before a secret is read: no secret set, still 403.
    let refusal = onward(WAYS, "http://memory.stol.internal/../other", none).err();
    assert_eq!(refusal.map(|refusal| refusal.status), Some(403));

    // A doubled slash stays under the path, as does a dot that is not two,
    // a `..` within a part, a `%` that escapes nothing, and a `..` in the
    // query: each goes on as written.
    for path in [
        "//other",
        "/v1//other",
        "/./other",
        "/...",
        "/v1..x/a..",
        "/%zz/%2/%",
        "/v1?up=../other",
        "/v1?%2e%2e",
    ] {
        let asked = format!("http://memory.stol.internal{path}");
        assert_eq!(
            onward(WAYS, &asked, &under).map(|onward| onward.url),
            Ok(format!("https://example.com/memory{path}")),
            "{path}"
        );
    }
}
