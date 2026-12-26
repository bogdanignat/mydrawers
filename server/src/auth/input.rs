//! Validation of what people type; the errors are shown to them as they are.

type Checked<T> = Result<T, &'static str>;

/// In characters.
pub const MAX_NAME: usize = 100;

/// Emails are compared and stored only in this form. Accepts what `<input type="email">` accepts,
/// so that every stored email can be typed in the login form.
pub fn email(raw: &str) -> Checked<String> {
    let email = raw.trim().to_ascii_lowercase();
    let well_formed = email.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && local.chars().all(is_local_character)
            && domain.split('.').all(is_domain_label)
    });
    if !well_formed || email.len() > 254 {
        return Err("Enter a valid email address.");
    }
    Ok(email)
}

pub fn name(raw: &str) -> Checked<String> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.contains(char::is_control) {
        return Err("Enter a name of at most 100 characters.");
    }
    Ok(name.to_owned())
}

pub fn new_password(raw: &str) -> Checked<()> {
    match raw.chars().count() {
        12..=128 => Ok(()),
        _ => Err("The password must have between 12 and 128 characters."),
    }
}

fn is_local_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(character)
}

fn is_domain_label(label: &str) -> bool {
    let allowed = |character: char| character.is_ascii_alphanumeric() || character == '-';
    (1..=63).contains(&label.len())
        && label.chars().all(allowed)
        && !label.starts_with('-')
        && !label.ends_with('-')
}
