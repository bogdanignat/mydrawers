//! Where to go after signing in, a value that anyone can put in a link.

use url::form_urlencoded::byte_serialize;

/// Returns the target only if it stays on this site. The rules look at the path; the query is
/// passed on as it is, because it can legitimately contain full URLs.
pub fn safe_next(target: &str) -> Option<&str> {
    let path = target.split(['?', '#']).next()?;
    let is_local = path.starts_with('/') && !path.starts_with("//") && !path.contains('\\');
    // Browsers drop some control characters, and none is valid anywhere in a URL.
    (is_local && !target.contains(char::is_control)).then_some(target)
}

/// The login page that leads back to `target`.
pub fn login_url(target: &str) -> String {
    match target {
        "/" => "/login".to_owned(),
        _ => format!(
            "/login?next={}",
            byte_serialize(target.as_bytes()).collect::<String>()
        ),
    }
}
