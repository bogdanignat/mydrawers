//! The notes of an item in a drawer. Many were written as plain text, so what it has and Markdown would
//! change or hide stays as it was: line breaks, `~`, the numbers of a list, units such as `10*3/uL`.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::{SafeHtml, sanitized};

/// They stand for `*` and `[` where these are not Markdown. From the private use area of Unicode, so no
/// text has them.
const STAR: char = '\u{E000}';
const BRACKET: char = '\u{E001}';

pub fn render(notes: &str) -> SafeHtml {
    let SafeHtml(html) = sanitized(events(&protected(notes)));
    SafeHtml(html.replace(STAR, "*").replace(BRACKET, "["))
}

/// Without a `*` between two letters or digits, which would make a text italic, and without lines such as
/// `[1]: text`, which would not be shown.
fn protected(notes: &str) -> String {
    let mut safe = String::with_capacity(notes.len());
    for line in notes.split_inclusive('\n') {
        let label = line.trim_start().strip_prefix('[');
        let rest = label.and_then(|label| label.split_once(']'));
        let mut is_definition = rest.is_some_and(|(_, rest)| rest.starts_with(':'));
        let mut previous = ' ';
        let mut chars = line.chars().peekable();
        while let Some(char) = chars.next() {
            let is_inside = previous.is_alphanumeric()
                && chars.peek().is_some_and(|next| next.is_alphanumeric());
            safe.push(match char {
                '*' if is_inside => STAR,
                '[' if std::mem::take(&mut is_definition) => BRACKET,
                _ => char,
            });
            previous = char;
        }
    }
    safe
}

fn events(notes: &str) -> impl Iterator<Item = Event<'_>> {
    // What each open list would give to its next item, if it has numbers.
    let mut lists = Vec::new();
    let parser = Parser::new_ext(notes, Options::ENABLE_TABLES).into_offset_iter();
    parser.flat_map(move |(event, range)| match event {
        Event::SoftBreak => vec![Event::HardBreak],
        Event::Html(text) | Event::InlineHtml(text) => html_lines(&text),
        Event::Start(Tag::List(first)) => {
            lists.push(first);
            vec![event]
        }
        Event::End(TagEnd::List(_)) => {
            lists.pop();
            vec![event]
        }
        Event::Start(Tag::Item) => {
            let Some(Some(next)) = lists.last_mut() else {
                return vec![event];
            };
            let number = leading_number(&notes[range]).unwrap_or(*next);
            let expected = std::mem::replace(next, number + 1);
            if number == expected {
                return vec![event];
            }
            // Markdown counts from the first item, so another number needs another list.
            let restart = Event::Start(Tag::List(Some(number)));
            vec![Event::End(TagEnd::List(true)), restart, event]
        }
        _ => vec![event],
    })
}

/// HTML is shown as text, so its lines are kept like the others.
fn html_lines(html: &str) -> Vec<Event<'static>> {
    let lines = html.split_inclusive('\n').flat_map(|line| {
        let end = line.ends_with('\n').then_some(Event::HardBreak);
        let text = line.trim_end_matches('\n').to_owned();
        [Some(Event::Html(text.into())), end]
    });
    lines.flatten().collect()
}

/// Of an item in a list, such as 15 for `15. text`.
fn leading_number(item: &str) -> Option<u64> {
    let item = item.trim_start();
    let end = item.find(|c: char| !c.is_ascii_digit())?;
    item[..end].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_of_items_keep_what_plain_text_has() {
        for (notes, expected) in [
            ("One\nTwo", "<p>One<br>\nTwo</p>\n"),
            (
                "~250 ml, then ~300 ml, ~~all~~",
                "<p>~250 ml, then ~300 ml, ~~all~~</p>\n",
            ),
            (
                "RBC 4.1 x10*6/uL, WBC 7 x10*3/uL, **bold**",
                "<p>RBC 4.1 x10*6/uL, WBC 7 x10*3/uL, <strong>bold</strong></p>\n",
            ),
            ("[1]: a note", "<p>[1]: a note</p>\n"),
            ("- [x] done", "<ul>\n<li>[x] done</li>\n</ul>\n"),
            (
                "2 * 3 < 7 & a_b_c > 1",
                "<p>2 * 3 &lt; 7 &amp; a_b_c &gt; 1</p>\n",
            ),
            (
                "15. a\n16. b\n18. c",
                "<ol start=\"15\">\n<li>a</li>\n<li>b</li>\n</ol>\n\
                 <ol start=\"18\">\n<li>c</li>\n</ol>\n",
            ),
            (
                "<div onclick=x>\n<script>x</script>\nend",
                "&lt;div onclick=x&gt;<br>\n&lt;script&gt;x&lt;/script&gt;<br>\nend",
            ),
        ] {
            let html = render(notes).to_string();
            assert_eq!(html, expected, "{notes}");
        }
    }
}
