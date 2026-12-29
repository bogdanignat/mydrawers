//! Addresses of the filtered lists, written the same way everywhere so that they can be compared.

use url::form_urlencoded::Serializer;

pub const NOTES: &str = "/notes";

pub fn folder(id: &str) -> String {
    list([("folder", id)])
}

pub fn tag(tag: &str) -> String {
    list([("tag", tag)])
}

pub fn list<'a>(filters: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let query = Serializer::new(String::new())
        .extend_pairs(filters)
        .finish();
    match query.as_str() {
        "" => NOTES.to_owned(),
        _ => format!("{NOTES}?{query}"),
    }
}
