//! Names of downloaded files that are safe on any system.

const MAX_CHARS: usize = 100;
/// File systems allow 255 bytes.
const MAX_BYTES: usize = 240;
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// A file name made from a title, `extension` included.
pub fn clean(title: &str, extension: &str) -> String {
    let mut name = String::new();
    for character in stem(title).chars().take(MAX_CHARS - extension.len()) {
        if name.len() + character.len_utf8() + extension.len() > MAX_BYTES {
            break;
        }
        name.push(character);
    }
    // Windows drops these at the end of a name.
    name.truncate(name.trim_end_matches(['.', ' ']).len());
    name += extension;
    // Only now, because the cut can leave just the device from a longer title.
    match is_reserved(&name) {
        true => format!("_{name}"),
        false => name,
    }
}

fn stem(title: &str) -> String {
    let mut stem = String::new();
    for character in title.chars().filter(|character| !character.is_control()) {
        match character {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => stem.push('-'),
            '.' if stem.ends_with('.') => {}
            _ => stem.push(character),
        }
    }
    let stem = stem.trim_matches(|character: char| character == '.' || character.is_whitespace());
    match stem {
        "" => "Untitled".to_owned(),
        _ => stem.to_owned(),
    }
}

/// Windows device names, with or without an extension.
fn is_reserved(name: &str) -> bool {
    let device = name.split('.').next().unwrap_or_default().trim_end();
    let device = device.to_lowercase();
    let port = device.strip_prefix("com").or(device.strip_prefix("lpt"));
    RESERVED.contains(&device.as_str())
        || port.is_some_and(|port| {
            let mut port = port.chars();
            matches!(port.next(), Some('0'..='9' | '¹' | '²' | '³')) && port.next().is_none()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_titles_become_plain_file_names() {
        for (title, expected) in [
            ("../../etc/passwd", "-.-etc-passwd.md"),
            ("..\\..\\x", "-.-x.md"),
            ("/", "-.md"),
            ("..", "Untitled.md"),
            (" . ", "Untitled.md"),
            (".bashrc", "bashrc.md"),
            ("a\0b\u{85}c\n", "abc.md"),
            ("what? <now>: \"a|b*\"", "what- -now-- -a-b--.md"),
            ("CON", "_CON.md"),
            ("nul.txt", "_nul.txt.md"),
            ("Aux .x", "_Aux .x.md"),
            ("lpt¹", "_lpt¹.md"),
            ("com10", "com10.md"),
            ("Console", "Console.md"),
            ("Sărbători", "Sărbători.md"),
        ] {
            assert_eq!(clean(title, ".md"), expected, "{title:?}");
        }
    }

    #[test]
    fn long_names_are_cut() {
        let name = clean(&"a".repeat(200), ".md");
        assert_eq!(name, format!("{}.md", "a".repeat(MAX_CHARS - 3)));
        let name = clean(&"🎄".repeat(200), ".md");
        assert!(name.len() <= MAX_BYTES && name.ends_with("🎄.md"));
        // The cut leaves a dot at the end.
        let name = clean(&format!("{}.b", "a".repeat(99)), "");
        assert_eq!(name, "a".repeat(99));
        // Or a device name.
        let title = format!("con{}x", " ".repeat(196));
        assert_eq!(clean(&title, ".md"), "_con.md");
    }
}
