//! What a container may ask of the git host, case by case.
//!
//! The rule is a pure function of one request, so every case is here: the
//! four requests git's smart HTTP protocol makes for a fetch and a push of
//! the repository the work names, and everything that is not one of them.

use stoe_worker::git::{PUSHED, pushed, refused};

const REPOSITORY: &str = "https://git.test/owner/toy.git";

/// Whether `method url` is allowed, with no body.
fn allowed(method: &str, url: &str) -> bool {
    refused(method, url, REPOSITORY, false, &[]).is_none()
}

/// One line in git's packet framing.
fn packet(line: &str) -> Vec<u8> {
    format!("{:04x}{line}", line.len() + 4).into_bytes()
}

const OLD: &str = "0000000000000000000000000000000000000000";
const NEW: &str = "c0bf4f861a522fe6a9abf139ada9ebaf227f125c";

/// A push's body: a command for each of `refs`, the first with its
/// capabilities, the flush, and then a pack that is not read.
fn push(refs: &[&str]) -> Vec<u8> {
    let mut body = Vec::new();
    for (number, written) in refs.iter().enumerate() {
        let capabilities = if number == 0 {
            "\0report-status side-band-64k agent=git/2.47"
        } else {
            ""
        };
        body.extend(packet(&format!("{OLD} {NEW} {written}{capabilities}\n")));
    }
    body.extend(b"0000PACK\x00\x00\x00\x02 not read");
    body
}

/// A fetch of the repository the work names is its two requests, and both
/// are allowed.
#[test]
fn fetch_of_the_named_repository_is_allowed() {
    assert!(allowed(
        "GET",
        &format!("{REPOSITORY}/info/refs?service=git-upload-pack")
    ));
    assert!(allowed("POST", &format!("{REPOSITORY}/git-upload-pack")));
    // The body of a fetch is not read, whatever it is.
    let url = format!("{REPOSITORY}/git-upload-pack");
    assert_eq!(
        refused("POST", &url, REPOSITORY, true, b"\x1f\x8b gzip"),
        None
    );
    // The repository may be written with a trailing slash.
    let slashed = format!("{REPOSITORY}/");
    assert_eq!(refused("POST", &url, &slashed, false, &[]), None);
}

/// A push to a branch under `work/` of the repository the work names is
/// allowed: asking what there is to push to, and the push itself, whether
/// it writes one such branch or several, makes one or removes it.
#[test]
fn push_to_a_work_branch_of_the_named_repository_is_allowed() {
    assert!(allowed(
        "GET",
        &format!("{REPOSITORY}/info/refs?service=git-receive-pack")
    ));
    let url = format!("{REPOSITORY}/git-receive-pack");

    for refs in [
        vec!["refs/heads/work/w1"],
        vec!["refs/heads/work/w1", "refs/heads/work/deep/er"],
    ] {
        assert_eq!(
            refused("POST", &url, REPOSITORY, false, &push(&refs)),
            None,
            "{refs:?}"
        );
    }
    // A removal: the new ID is all zeros. A repository with 64-digit IDs.
    let removal = packet(&format!("{NEW} {OLD} refs/heads/work/w1\0report-status"));
    assert_eq!(pushed(&[removal, b"0000".to_vec()].concat()), Ok(()));
    let long = "a".repeat(64);
    let sha256 = packet(&format!("{long} {long} refs/heads/work/w1\n"));
    assert_eq!(pushed(&[sha256, b"0000".to_vec()].concat()), Ok(()));
    // No command at all writes nothing: git asks this way whether it may
    // push.
    assert_eq!(refused("POST", &url, REPOSITORY, false, b"0000"), None);
    assert_eq!(PUSHED, "refs/heads/work/");
}

/// A push that writes anything that is not a branch under `work/` is
/// refused whole, and the reason names the ref: the default branch, a tag,
/// a branch that only starts with the word, `work/` itself, or one such
/// ref among allowed ones.
#[test]
fn push_to_any_other_ref_is_refused() {
    let url = format!("{REPOSITORY}/git-receive-pack");
    for written in [
        "refs/heads/main",
        "refs/tags/v1",
        "refs/heads/workshop",
        "refs/heads/work/",
        "refs/heads/work",
        "refs/work/w1",
        "HEAD",
    ] {
        let reason = refused("POST", &url, REPOSITORY, false, &push(&[written]));
        let reason = reason.unwrap_or_default();
        assert!(
            reason.contains("only branches under work/"),
            "{written}: {reason}"
        );
        assert!(reason.contains(written), "{written}: {reason}");
    }
    let mixed = push(&["refs/heads/work/w1", "refs/heads/main"]);
    let reason = refused("POST", &url, REPOSITORY, false, &mixed).unwrap_or_default();
    assert!(reason.contains("refs/heads/main"), "{reason}");
}

/// A push whose commands cannot be read is refused: a body that is not in
/// packets, one that ends before its commands do, a packet shorter than it
/// says or too short to be one, a line that is not a command, a body that
/// is encoded.
#[test]
fn push_that_cannot_be_read_is_refused() {
    let command = format!("{OLD} {NEW} refs/heads/work/w1");
    let unread = "could not be read";
    let not_a_command = "may only write branches";
    let cases: [(Vec<u8>, &str); 11] = [
        (Vec::new(), unread),
        (b"PACK".to_vec(), unread),
        (b"00".to_vec(), unread),
        (packet(&command), unread),
        (b"00ff short".to_vec(), unread),
        (b"0004".to_vec(), unread),
        (b"0002".to_vec(), unread),
        (
            [b"0006\xff\xfe".to_vec(), b"0000".to_vec()].concat(),
            unread,
        ),
        (
            [packet("push-cert\0caps"), b"0000".to_vec()].concat(),
            not_a_command,
        ),
        (
            [packet(&format!("{OLD} {NEW}")), b"0000".to_vec()].concat(),
            not_a_command,
        ),
        (
            [
                packet(&format!("main {NEW} refs/heads/work/w1")),
                b"0000".to_vec(),
            ]
            .concat(),
            not_a_command,
        ),
    ];
    for (body, says_this) in cases {
        let reason = pushed(&body).err().unwrap_or_default();
        assert!(reason.contains(says_this), "{body:?}: {reason}");
    }
    let extra = packet(&format!("{command} and more"));
    let reason = pushed(&[extra, b"0000".to_vec()].concat())
        .err()
        .unwrap_or_default();
    assert!(reason.contains(not_a_command), "{reason}");

    let url = format!("{REPOSITORY}/git-receive-pack");
    let body = push(&["refs/heads/work/w1"]);
    let reason = refused("POST", &url, REPOSITORY, true, &body).unwrap_or_default();
    assert!(reason.contains("Content-Encoding"), "{reason}");
}

/// Nothing else is allowed at the repository the work names: another
/// service, a file of the repository, a path that climbs out, a query
/// where there is none, the wrong method.
#[test]
fn anything_else_at_the_named_repository_is_refused() {
    for (method, rest) in [
        ("GET", "/info/refs"),
        ("GET", "/info/refs?service=git-upload-archive"),
        ("GET", "/info/refs?service=git-upload-pack&more=1"),
        ("POST", "/info/refs?service=git-upload-pack"),
        ("GET", "/git-upload-pack"),
        ("GET", "/git-receive-pack"),
        ("POST", "/git-upload-pack?x=1"),
        ("POST", "/git-receive-pack?x=1"),
        ("POST", "/git-upload-archive"),
        ("GET", "/HEAD"),
        ("GET", "/objects/info/packs"),
        ("GET", "/../other.git/info/refs?service=git-upload-pack"),
        ("DELETE", "/git-upload-pack"),
        ("GET", "/"),
    ] {
        let url = format!("{REPOSITORY}{rest}");
        let reason = refused(method, &url, REPOSITORY, false, b"0000").unwrap_or_default();
        assert!(
            reason.contains("neither a fetch nor a push"),
            "{method} {rest}: {reason}"
        );
    }
}

/// Nothing is allowed anywhere else: another repository at the same host,
/// one whose name only starts the same, the repository itself with nothing
/// asked of it, the same path at another host or over another scheme. With
/// no repository named, nothing is allowed at all.
#[test]
fn any_other_repository_is_refused() {
    for url in [
        "https://git.test/owner/other.git/info/refs?service=git-upload-pack",
        "https://git.test/owner/toy.git.evil/info/refs?service=git-upload-pack",
        "https://git.test/owner/toy/info/refs?service=git-upload-pack",
        "https://git.test/owner/toy.git",
        "https://git.test/owner/toy.git?service=git-upload-pack",
        "https://git.test/info/refs?service=git-upload-pack",
        "https://evil.test/owner/toy.git/info/refs?service=git-upload-pack",
        "http://git.test/owner/toy.git/info/refs?service=git-upload-pack",
        "https://git.test/owner/other.git/git-receive-pack",
    ] {
        for method in ["GET", "POST"] {
            let reason = refused(method, url, REPOSITORY, false, b"0000").unwrap_or_default();
            assert!(
                reason.contains("only https://git.test/owner/toy.git"),
                "{url}: {reason}"
            );
        }
    }
    let url = "https://git.test/info/refs?service=git-upload-pack";
    for nothing in ["", "/"] {
        assert!(refused("GET", url, nothing, false, &[]).is_some());
    }
}
