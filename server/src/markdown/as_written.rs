//! The notes of an item in a drawer. Many were written as plain text, so what Markdown would change or hide
//! in them stays as it was: line breaks, `~`, the numbers of a list, limits such as `>60`, units such as
//! `10*3/uL`.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::{SafeHtml, sanitized};

/// They stand for characters that are not Markdown here, and become these again in the HTML. They are from
/// the private use area of Unicode, so only a text made on purpose has them.
const STAR: char = '\u{E000}';
const BRACKET: char = '\u{E001}';
const ANGLE: char = '\u{E002}';
const PLUS: char = '\u{E003}';

pub fn render(notes: &str) -> SafeHtml {
    let SafeHtml(html) = sanitized(events(&protected(notes)));
    // In the address of a link, a character that is not ASCII is encoded.
    let html = html.replace("%EE%80%80", "*").replace(STAR, "*");
    let html = html.replace(BRACKET, "[").replace(PLUS, "+");
    SafeHtml(html.replace(ANGLE, "&gt;"))
}

/// Without quotes, lists with `+`, definitions of links, which are not shown, and `*` inside a word or a
/// number.
fn protected(notes: &str) -> String {
    // Before the `*`, if there are more of them.
    let mut previous = ' ';
    let chars = notes.char_indices().map(|(at, char)| {
        let rest = &notes[at + char.len_utf8()..];
        let is_definition = || {
            let label = rest.split_once(']');
            label.is_some_and(|(_, after)| after.starts_with(':'))
        };
        let is_inside = || {
            let next = rest.trim_start_matches('*');
            previous.is_alphanumeric() && next.starts_with(char::is_alphanumeric)
        };
        let safe = match char {
            '>' => ANGLE,
            '+' if rest.starts_with(char::is_whitespace) => PLUS,
            '[' if is_definition() => BRACKET,
            '*' if is_inside() => STAR,
            _ => char,
        };
        if char != '*' {
            previous = char;
        }
        safe
    });
    chars.collect()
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
            ("Raised: 2**3 and 4**5", "<p>Raised: 2**3 and 4**5</p>\n"),
            (
                "[here](https://example.com/a*b+c)",
                "<p><a href=\"https://example.com/a*b+c\" rel=\"noopener noreferrer nofollow\">here</a></p>\n",
            ),
            ("[1]: x", "<p>[1]: x</p>\n"),
            ("- [1]: x", "<ul>\n<li>[1]: x</li>\n</ul>\n"),
            ("Limit:\n>60 ml", "<p>Limit:<br>\n&gt;60 ml</p>\n"),
            ("- > 90\n- 5", "<ul>\n<li>&gt; 90</li>\n<li>5</li>\n</ul>\n"),
            ("+ 2 kg", "<p>+ 2 kg</p>\n"),
            ("\u{E000}\u{E002}script>", "<p>*&gt;script&gt;</p>\n"),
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
