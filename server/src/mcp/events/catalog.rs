//! The events as clients see them in the list.

use serde_json::{Value, json};

use crate::{events::ITEM_CREATED, tasks::inbox::Kind};

/// Only with the kinds that the app may read.
pub fn item_created(kinds: &[Kind]) -> Value {
    let kinds: Vec<_> = kinds.iter().map(|kind| kind.as_str()).collect();
    json!({
        "name": ITEM_CREATED,
        "description": "The user's inbox has something new to tell him: the moment of a reminder has \
            come, another member shared a list or assigned him a task, or the date of an item in a \
            drawer is near. The event says only which item it is; read the item with the tool inbox_read, with item_id as its id.",
        "delivery": ["webhook"],
        "inputSchema": {
            "type": "object",
            "properties": {
                "kinds": {
                    "type": "array",
                    "description": "Only items of these kinds. Leave it out for all of them.",
                    "items": { "type": "string", "enum": kinds },
                    "minItems": 1,
                    "uniqueItems": true,
                },
            },
            "additionalProperties": false,
        },
        "payloadSchema": {
            "type": "object",
            "properties": {
                "item_id": {
                    "type": "string",
                    "description": "The id of the item in inbox_read and for inbox_acknowledge.",
                },
                "kind": { "type": "string", "enum": kinds },
                "at": {
                    "type": "string",
                    "format": "date-time",
                    "description": "When the item came.",
                },
            },
            "required": ["item_id", "kind", "at"],
            "additionalProperties": false,
        },
    })
}
