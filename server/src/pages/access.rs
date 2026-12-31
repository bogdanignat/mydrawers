//! How pages show the access to each module, and how they ask for it.

use crate::{
    auth::scopes::{Access, Scopes},
    config::Module,
};

type Choices = &'static [(&'static str, &'static str)];

const CHOICES: Choices = &[
    ("none", "No access"),
    ("read", "Read"),
    ("write", "Read and write"),
];

/// The choice for one module, in a form that is read as `Scopes`.
pub struct Field {
    pub name: &'static str,
    pub label: &'static str,
    pub explanation: &'static str,
    pub choices: Choices,
    pub chosen: &'static str,
}

/// One for each module in `offered`, with nothing above the access that is offered.
pub fn fields(offered: &Scopes, chosen: &Scopes) -> Vec<Field> {
    let modules = Module::ALL.into_iter();
    let offered = modules.filter_map(|module| {
        let choices = match offered.access(module) {
            Access::None => return None,
            Access::Read => &CHOICES[..2],
            Access::Write => CHOICES,
        };
        Some(Field {
            name: module.as_str(),
            label: label(module),
            explanation: explanation(module),
            choices,
            chosen: chosen.access(module).as_str(),
        })
    });
    offered.collect()
}

pub fn label(module: Module) -> &'static str {
    match module {
        Module::Notes => "Notes",
        Module::Tasks => "Tasks",
        Module::Drawers => "Drawers",
    }
}

fn explanation(module: Module) -> &'static str {
    match module {
        Module::Notes => {
            "Your notes and the notes shared with you. Writing means to create, share and change \
             notes, and to move them to the trash."
        }
        Module::Tasks => {
            "Your lists, tasks and reminders, and the lists shared with you. Writing means to \
             create, share, change and complete them, and to move tasks to the trash."
        }
        Module::Drawers => {
            "Your drawers with their items, and the drawers shared with you. Writing means to \
             create, share and change them, to move them to the trash and to restore your own. \
             Only comments, the texts of files and the values that items have over time can also \
             be deleted forever."
        }
    }
}

/// Such as `notes: read and write, tasks: read only`, for the scopes of a token or an app.
pub fn summary(scopes: &str) -> String {
    let scopes = Scopes::parse(scopes).unwrap_or_default();
    let modules = Module::ALL.into_iter().filter_map(|module| {
        let access = match scopes.access(module) {
            Access::None => return None,
            Access::Read => "read only",
            Access::Write => "read and write",
        };
        Some(format!("{}: {access}", module.as_str()))
    });
    match modules.collect::<Vec<_>>() {
        modules if modules.is_empty() => "no access".to_owned(),
        modules => modules.join(", "),
    }
}
