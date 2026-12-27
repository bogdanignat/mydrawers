//! The arguments of a subscription: which kinds of items it is about.

use serde_json::{Map, Value, json};

use crate::tasks::inbox::Kind;

/// At least one kind, in the order of `Kind::ALL`.
#[derive(Debug, PartialEq, Eq)]
pub struct Filter(Vec<Kind>);

impl Filter {
    /// `None` if the arguments do not follow the schema of the event.
    pub fn parse(arguments: &Map<String, Value>) -> Option<Self> {
        if arguments.is_empty() {
            return Some(Self(Kind::ALL.to_vec()));
        }
        let names = arguments.get("kinds")?.as_array()?;
        let known = Kind::ALL.map(Kind::as_str);
        let valid = arguments.len() == 1
            && !names.is_empty()
            && names
                .iter()
                .all(|name| known.iter().any(|known| name == known))
            && (1..names.len()).all(|index| !names[..index].contains(&names[index]));
        let chosen = |kind: &Kind| names.iter().any(|name| name == kind.as_str());
        valid.then(|| Self(Kind::ALL.into_iter().filter(chosen).collect()))
    }

    /// The same text for all arguments that mean the same.
    pub fn canonical(&self) -> String {
        let names: Vec<_> = self.0.iter().map(|kind| kind.as_str()).collect();
        json!({ "kinds": names }).to_string()
    }

    pub fn accepts(&self, kind: Kind) -> bool {
        self.0.contains(&kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: Value) -> Option<Filter> {
        Filter::parse(arguments.as_object().unwrap())
    }

    #[test]
    fn arguments_with_the_same_meaning_have_one_form() {
        let all = parse(json!({})).unwrap();
        let listed = json!({ "kinds": ["task_assigned", "reminder", "list_shared"] });
        assert_eq!(all.canonical(), parse(listed).unwrap().canonical());
        let two = parse(json!({ "kinds": ["list_shared", "reminder"] })).unwrap();
        assert_eq!(two.canonical(), r#"{"kinds":["reminder","list_shared"]}"#);
        assert!(two.accepts(Kind::Reminder) && !two.accepts(Kind::TaskAssigned));
        let stored = serde_json::from_str(&two.canonical()).unwrap();
        assert_eq!(parse(stored), Some(two));
    }

    #[test]
    fn arguments_outside_the_schema_are_refused() {
        for invalid in [
            json!({ "kinds": [] }),
            json!({ "kinds": null }),
            json!({ "kinds": "reminder" }),
            json!({ "kinds": ["reminder", "reminder"] }),
            json!({ "kinds": ["other"] }),
            json!({ "kinds": [1] }),
            json!({ "kinds": ["reminder"], "list": "x" }),
            json!({ "list": "x" }),
        ] {
            assert_eq!(parse(invalid.clone()), None, "{invalid}");
        }
    }
}
