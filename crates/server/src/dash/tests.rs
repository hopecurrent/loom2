//! The dashboard's own tests: how a threading is read, reached in-process.
//! What `loom dash` serves is tested through the binary, in
//! `crates/server/tests/dash.rs`.

use super::*;

/// Decision 0026, point 5. A loom is asked where its threading says it
/// listens; one that listens on every interface is asked on loopback, and
/// an IPv6 address is written in brackets.
#[test]
fn a_loom_is_asked_where_it_listens() {
    assert_eq!(base_url("127.0.0.1", 3000), "http://127.0.0.1:3000");
    assert_eq!(base_url("0.0.0.0", 3000), "http://127.0.0.1:3000");
    assert_eq!(base_url("::", 80), "http://[::1]:80");
    assert_eq!(base_url("[::]", 80), "http://[::1]:80");
    assert_eq!(base_url("::1", 80), "http://[::1]:80");
    assert_eq!(base_url("[fe80::1]", 80), "http://[fe80::1]:80");
    assert_eq!(base_url("loom.local", 9), "http://loom.local:9");
}

/// Decision 0026, point 5. From a threading the dashboard learns the
/// loom's address, as a host settles it when the threading says none, the
/// variable its token is read from, and its draft. A variable that is not
/// set is said, not read as no token.
#[test]
fn a_threading_says_where_the_loom_is_and_its_token() -> Result<(), String> {
    let file = std::env::temp_dir().join(format!("loom-dash-unit-{}.json", std::process::id()));
    std::fs::write(
        &file,
        r#"{ "loom": "a/draft.json", "token": { "env": "DASH_UNIT_TOKEN" } }"#,
    )
    .map_err(|error| error.to_string())?;
    let set = watched(&file, |_| Some("s3cret".to_string()));
    let unset = watched(&file, |_| None);
    let _ = std::fs::remove_file(&file);
    let set = set?;
    assert_eq!(set.base, "http://127.0.0.1:3000");
    assert_eq!(set.named.as_deref(), Some("DASH_UNIT_TOKEN"));
    assert_eq!(set.token, Ok(Some("s3cret".to_string())));
    assert_eq!(set.draft, PathBuf::from("a/draft.json"));
    let unset = unset?;
    assert!(
        unset
            .token
            .as_ref()
            .is_err_and(|reason| reason.contains("DASH_UNIT_TOKEN")),
        "{:?}",
        unset.token
    );
    Ok(())
}
