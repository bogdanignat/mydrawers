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
    with_next("/login", target)
}

/// The start of the Google sign-in that leads back to `target`.
pub fn google_url(target: &str) -> String {
    with_next("/auth/google", target)
}

fn with_next(page: &str, target: &str) -> String {
    match target {
        "" | "/" => page.to_owned(),
        _ => format!(
            "{page}?next={}",
            byte_serialize(target.as_bytes()).collect::<String>()
        ),
    }
}
