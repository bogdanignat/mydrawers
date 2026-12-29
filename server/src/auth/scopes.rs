use std::fmt;

use serde::Deserialize;

use crate::config::Module;

/// How much of a module can be used. Each level includes the ones before it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    #[default]
    None,
    Read,
    Write,
}

impl Access {
    /// In forms and in the names of scopes.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

/// The access to each module, written as a space separated list such as `notes:read notes:write`.
/// Forms send it with one field for each module; what is missing gives no access.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Scopes {
    notes: Access,
    tasks: Access,
    drawers: Access,
}

impl Scopes {
    fn each(access: impl Fn(Module) -> Access) -> Self {
        Self {
            notes: access(Module::Notes),
            tasks: access(Module::Tasks),
            drawers: access(Module::Drawers),
        }
    }

    /// The same access to all these modules, and none to the others.
    pub fn to(modules: &[Module], access: Access) -> Self {
        Self::each(|module| match modules.contains(&module) {
            true => access,
            false => Access::None,
        })
    }

    /// Returns `None` if any scope is unknown. An empty list gives no access.
    pub fn parse(list: &str) -> Option<Self> {
        let known = Self::to(&Module::ALL, Access::Write).names();
        let mut names = list.split_whitespace();
        names
            .all(|name| known.iter().any(|known| known == name))
            .then(|| Self::parse_known(list))
    }

    /// For lists from OAuth clients, where unknown scopes are ignored.
    pub fn parse_known(list: &str) -> Self {
        let has = |module: Module, access: Access| {
            let name = scope(module, access);
            list.split_whitespace().any(|one| one == name)
        };
        Self::each(|module| match module {
            _ if has(module, Access::Write) => Access::Write,
            _ if has(module, Access::Read) => Access::Read,
            _ => Access::None,
        })
    }

    pub fn access(&self, module: Module) -> Access {
        match module {
            Module::Notes => self.notes,
            Module::Tasks => self.tasks,
            Module::Drawers => self.drawers,
        }
    }

    pub fn allows(&self, module: Module, wanted: Access) -> bool {
        self.access(module) >= wanted
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// What both allow.
    pub fn common(&self, other: &Self) -> Self {
        Self::each(|module| self.access(module).min(other.access(module)))
    }

    pub fn is_within(&self, limit: &Self) -> bool {
        self.common(limit) == *self
    }

    pub fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for module in Module::ALL {
            for access in [Access::Read, Access::Write] {
                if self.allows(module, access) {
                    names.push(scope(module, access));
                }
            }
        }
        names
    }
}

fn scope(module: Module, access: Access) -> String {
    format!("{}:{}", module.as_str(), access.as_str())
}

impl fmt::Display for Scopes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.names().join(" "))
    }
}
