use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    NotesRead,
    NotesWrite,
}

impl Scope {
    pub const ALL: [Self; 2] = [Self::NotesRead, Self::NotesWrite];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotesRead => "notes:read",
            Self::NotesWrite => "notes:write",
        }
    }

    /// Whether a space separated list names this scope. The list may have unknown names too.
    pub fn is_in(self, list: &str) -> bool {
        list.split_whitespace().any(|name| name == self.as_str())
    }
}

/// What a token may do, written as a space separated list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scopes(Vec<Scope>);

impl Default for Scopes {
    fn default() -> Self {
        Self(vec![Scope::NotesRead])
    }
}

impl Scopes {
    /// Returns `None` if any scope is unknown. An empty list means the default.
    pub fn parse(list: &str) -> Option<Self> {
        let scopes: Vec<Scope> = list
            .split_whitespace()
            .map(|name| match name {
                "notes:read" => Some(Scope::NotesRead),
                "notes:write" => Some(Scope::NotesWrite),
                _ => None,
            })
            .collect::<Option<_>>()?;
        Some(match scopes.is_empty() {
            true => Self::default(),
            false => Self(scopes),
        })
    }

    pub fn all() -> Self {
        Self(Scope::ALL.to_vec())
    }

    /// Writing includes reading.
    pub fn allows(&self, wanted: Scope) -> bool {
        self.0.contains(&wanted)
            || (wanted == Scope::NotesRead && self.0.contains(&Scope::NotesWrite))
    }
}

impl fmt::Display for Scopes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.0.iter().map(|scope| scope.as_str()).collect();
        formatter.write_str(&names.join(" "))
    }
}
