//! What a container may ask of the git host: a rule over one request.
//!
//! A container that does a piece of work holds no credential for the
//! repository. Its requests to the git host leave through the Worker, which
//! adds the repository token to the ones this rule allows and refuses the
//! rest. The rule is all of the decision, and reads nothing but the request:
//! [`refused`] is a pure function, so a native test holds every case.
//!
//! What is allowed is git's smart HTTP protocol against the one repository
//! the work names, and no more:
//!
//! | request | what it is | allowed |
//! |---|---|---|
//! | `GET <repository>/info/refs?service=git-upload-pack` | what there is to fetch | yes |
//! | `POST <repository>/git-upload-pack` | a fetch | yes |
//! | `GET <repository>/info/refs?service=git-receive-pack` | what there is to push to | yes |
//! | `POST <repository>/git-receive-pack` | a push | when every branch it writes is under [`PUSHED`] |
//! | anything else, there or at any other repository | | no |
//!
//! Which branch a push writes is not in its URL: it is in the commands at
//! the start of its body, so [`refused`] is handed the body too.

/// The only refs a push may write: the branches the work is pushed to.
pub const PUSHED: &str = "refs/heads/work/";

/// What fetching asks for.
const UPLOAD: &str = "git-upload-pack";

/// What pushing asks for.
const RECEIVE: &str = "git-receive-pack";

/// Why the request is refused, or `None` when it is allowed.
///
/// `method` and `url` are the request's. `repository` is the URL of the
/// repository the work names, as the lease writes it. `encoded` is whether
/// the request has a `Content-Encoding`, and `body` its body as it was
/// sent: both are read only for a push.
#[must_use]
pub fn refused(
    method: &str,
    url: &str,
    repository: &str,
    encoded: bool,
    body: &[u8],
) -> Option<String> {
    let (address, query) = match url.split_once('?') {
        Some((address, query)) => (address, Some(query)),
        None => (url, None),
    };
    let repository = repository.trim_end_matches('/');
    let other = || Some(format!("only {repository} may be fetched and pushed to"));
    if repository.is_empty() {
        return other();
    }
    let Some(asked) = address
        .strip_prefix(repository)
        .and_then(|rest| rest.strip_prefix('/'))
    else {
        return other();
    };

    match (method, asked, query) {
        ("GET", "info/refs", Some(query))
            if [UPLOAD, RECEIVE]
                .iter()
                .any(|service| query == format!("service={service}")) =>
        {
            None
        }
        ("POST", UPLOAD, None) => None,
        ("POST", RECEIVE, None) if encoded => {
            Some("a push with a Content-Encoding is not read, and so is refused".to_string())
        }
        ("POST", RECEIVE, None) => pushed(body).err(),
        _ => Some(format!(
            "{method} {asked} is neither a fetch nor a push: nothing else is allowed"
        )),
    }
}

/// Check the commands at the start of a push's body: every ref one writes
/// is under [`PUSHED`].
///
/// A push's body is its commands, each a line `<old> <new> <ref>` in git's
/// packet framing (four hex digits of length, then the line), ended by a
/// flush packet, `0000`; the pack follows and is not read. A body with no
/// command writes nothing, and is allowed: git sends one to ask whether it
/// may push at all.
///
/// # Errors
///
/// Why the push is refused: a ref outside [`PUSHED`], a line that is not a
/// command, or commands with no end.
pub fn pushed(body: &[u8]) -> Result<(), String> {
    let mut rest = body;
    loop {
        let unread = || "the push's commands could not be read".to_string();
        let (length, after) = rest.split_at_checked(4).ok_or_else(unread)?;
        let length = std::str::from_utf8(length)
            .ok()
            .and_then(|hex| usize::from_str_radix(hex, 16).ok())
            .ok_or_else(unread)?;
        if length == 0 {
            return Ok(());
        }
        let (line, after) = length
            .checked_sub(4)
            .filter(|payload| *payload > 0)
            .and_then(|payload| after.split_at_checked(payload))
            .ok_or_else(unread)?;
        rest = after;

        // The first command carries the capabilities after a NUL.
        let command = line.split(|byte| *byte == 0).next().unwrap_or_default();
        let command = std::str::from_utf8(command).map_err(|_| unread())?;
        let mut fields = command.trim_end_matches('\n').split(' ');
        let (Some(old), Some(new), Some(written), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(format!(
                "a push may only write branches: {command:?} is not that"
            ));
        };
        if ![old, new].iter().all(|id| is_object_id(id)) {
            return Err(format!(
                "a push may only write branches: {command:?} is not that"
            ));
        }
        if written.len() <= PUSHED.len() || !written.starts_with(PUSHED) {
            return Err(format!(
                "a push may write only branches under work/: {written} is not one"
            ));
        }
    }
}

/// Whether `id` is written as git writes an object's ID: 40 hex digits, or
/// 64.
fn is_object_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}
