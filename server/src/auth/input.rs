//! Validation of what people type; the errors are shown to them as they are.

type Checked<T> = Result<T, &'static str>;

/// Emails are compared and stored only in this form.
pub fn email(raw: &str) -> Checked<String> {
    let email = raw.trim().to_lowercase();
    let well_formed = email.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty() && !domain.is_empty() && !domain.contains('@')
    });
    if !well_formed || email.len() > 254 || email.contains(unprintable) {
        return Err("Enter a valid email address.");
    }
    Ok(email)
}

pub fn name(raw: &str) -> Checked<String> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > 100 || name.contains(char::is_control) {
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

fn unprintable(character: char) -> bool {
    character.is_whitespace() || character.is_control()
}
