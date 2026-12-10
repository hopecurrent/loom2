//! The one shared token: how a host reads it, and which requests it lets
//! through. Both hosts ask [`allows`], so a request the laptop refuses the
//! Worker refuses too.
//!
//! The spec has no requirement id for the token yet: these tests cite
//! decision 0025, point 9.

use loom_engine::host::{CHALLENGE, FromEnv, HostDocument, OPEN_PATH, Token, allows};

/// The token `secret`, which is not empty.
fn token(secret: &str) -> Result<Token, String> {
    Token::new(secret).ok_or_else(|| format!("{secret:?} is not a token"))
}

/// Decision 0025, point 9. With no token, every request is served, with
/// or without an `Authorization` header.
#[test]
fn token_none_lets_every_request_through() {
    assert!(allows(None, "POST", "/records", None));
    assert!(allows(None, "GET", "/held", Some("Bearer anything")));
}

/// Decision 0025, point 9. With a token, a request is served only when it
/// carries `Authorization: Bearer <token>`: none, another scheme, another
/// token, or the token with a byte more or less is refused. The scheme is
/// read in any case.
#[test]
fn token_set_lets_through_only_the_bearer_of_it() -> Result<(), String> {
    let token = token("s3cret")?;
    let held = |authorization: Option<&str>| allows(Some(&token), "GET", "/held", authorization);

    assert!(held(Some("Bearer s3cret")));
    assert!(held(Some("bearer s3cret")));
    assert!(!held(None));
    assert!(!held(Some("Basic s3cret")));
    assert!(!held(Some("Bearer s3cre")));
    assert!(!held(Some("Bearer s3cret!")));
    assert!(!held(Some("Bearer S3cret")));
    assert!(!held(Some("Bearer ")));
    assert!(!held(Some("s3cret")));
    assert!(allows(
        Some(&token),
        "POST",
        "/records",
        Some("Bearer s3cret")
    ));
    Ok(())
}

/// Decision 0025, point 9. `GET /health` is open with a token set; any
/// other method on that path is not.
#[test]
fn token_set_leaves_get_health_open() -> Result<(), String> {
    let token = token("s3cret")?;

    assert_eq!(OPEN_PATH, "/health");
    assert!(allows(Some(&token), "GET", OPEN_PATH, None));
    assert!(allows(Some(&token), "HEAD", OPEN_PATH, None));
    assert!(!allows(Some(&token), "POST", OPEN_PATH, None));
    assert!(!allows(Some(&token), "GET", "/health/more", None));
    assert_eq!(CHALLENGE, ("www-authenticate", "Bearer"));
    Ok(())
}

/// Decision 0025. A threading names the variable a token is read from, and
/// never the token: `{ "env": "NAME" }`. A variable that is not set, or is
/// set to nothing, is an error that names it; an empty token is none. A
/// token is never written out.
#[test]
fn token_is_read_from_the_variable_the_threading_names() -> Result<(), String> {
    let document = HostDocument::from_json(r#"{ "token": { "env": "STOE_TOKEN" } }"#)
        .map_err(|error| error.to_string())?;
    let named = document.token.clone().ok_or("no token named")?;
    assert_eq!(
        named,
        FromEnv {
            env: "STOE_TOKEN".to_string()
        }
    );

    let read = named.read(|name| (name == "STOE_TOKEN").then(|| "s3cret".to_string()))?;
    assert_eq!(read, token("s3cret")?);
    assert_eq!(format!("{read:?}"), "Token(..)");

    let unset = named.read(|_| None).err().unwrap_or_default();
    assert!(unset.contains("STOE_TOKEN is not set"), "{unset}");
    let empty = named
        .read(|_| Some(String::new()))
        .err()
        .unwrap_or_default();
    assert!(empty.contains("STOE_TOKEN"), "{empty}");
    assert_eq!(Token::new(""), None);

    // A token written in the threading itself is not one.
    assert!(HostDocument::from_json(r#"{ "token": "s3cret" }"#).is_err());
    assert!(HostDocument::from_json(r#"{ "token": { "env": "A", "value": "s3cret" } }"#).is_err());

    // A token named over another stands; one named under none is kept.
    let other = HostDocument::from_json(r#"{ "token": { "env": "OTHER" } }"#)
        .map_err(|error| error.to_string())?;
    assert_eq!(other.clone().over(document.clone()).token, other.token);
    assert_eq!(
        HostDocument::default().over(document.clone()).token,
        document.token
    );
    Ok(())
}
