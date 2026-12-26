//! Names of exported files that are safe to extract on any system.

use std::collections::HashMap;

use super::input::fold;

const MAX_CHARS: usize = 100;
/// File systems allow 255 bytes.
const MAX_BYTES: usize = 240;
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// One file or directory name made from a title, `extension` included.
pub fn clean(title: &str, extension: &str) -> String {
    numbered(&stem(title), 1, extension)
}

/// Gives every path in an archive only once, also on systems that ignore the case of names.
#[derive(Default)]
pub struct Paths {
    /// The last number given to each path.
    taken: HashMap<String, usize>,
}

impl Paths {
    /// `directory` is empty or ends with a slash.
    pub fn claim(&mut self, directory: &str, title: &str, extension: &str) -> String {
        let stem = stem(title);
        let path = |number| format!("{directory}{}", numbered(&stem, number, extension));
        let first = fold(&path(1));
        let mut number = self.taken.get(&first).copied().unwrap_or(0);
        loop {
            number += 1;
            let path = path(number);
            let key = fold(&path);
            if !self.taken.contains_key(&key) {
                self.taken.insert(key, 1);
                self.taken.insert(first, number);
                return path;
            }
        }
    }
}

fn numbered(stem: &str, number: usize, extension: &str) -> String {
    let suffix = match number {
        1 => extension.to_owned(),
        _ => format!(" ({number}){extension}"),
    };
    let mut name = String::new();
    for character in stem.chars().take(MAX_CHARS - suffix.len()) {
        if name.len() + character.len_utf8() + suffix.len() > MAX_BYTES {
            break;
        }
        name.push(character);
    }
    // Windows drops these at the end of a name.
    name.truncate(name.trim_end_matches(['.', ' ']).len());
    name += &suffix;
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
    fn long_names_are_cut_together_with_their_number() {
        let mut paths = Paths::default();
        let title = "a".repeat(200);
        for ending in ["aaaa.md", "aaaa (2).md"] {
            let name = paths.claim("", &title, ".md");
            assert_eq!(name.len(), MAX_CHARS);
            assert!(name.ends_with(ending), "{name}");
        }
        let name = clean(&"🎄".repeat(200), ".md");
        assert!(name.len() <= MAX_BYTES && name.ends_with("🎄.md"));
        // The cut leaves a dot at the end.
        let name = clean(&format!("{}.b", "a".repeat(99)), "");
        assert_eq!(name, "a".repeat(99));
        // Or a device name.
        let title = format!("con{}x", " ".repeat(196));
        assert_eq!(clean(&title, ".md"), "_con.md");
        assert_eq!(Paths::default().claim("Work/", &title, ""), "Work/_con");
    }

    #[test]
    fn repeated_paths_are_numbered_per_directory() {
        let mut paths = Paths::default();
        let mut claim = |directory, title| paths.claim(directory, title, ".md");
        assert_eq!(claim("", "Notă (2)"), "Notă (2).md");
        assert_eq!(claim("", "Notă"), "Notă.md");
        assert_eq!(claim("", "NOTĂ"), "NOTĂ (3).md");
        assert_eq!(claim("", "nota\u{306}"), "nota\u{306} (4).md");
        assert_eq!(claim("Work/", "Notă"), "Work/Notă.md");
    }
}
