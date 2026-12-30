//! Notes as HTML that is safe to put in a page, whoever wrote them.

use std::{
    collections::{HashMap, HashSet},
    fmt,
    sync::LazyLock,
};

use ammonia::{Builder, UrlRelative};
use askama::filters::HtmlSafe;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
use tokio::task::spawn_blocking;

const TAGS: [&str; 26] = [
    "a",
    "blockquote",
    "br",
    "code",
    "del",
    "div",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "li",
    "ol",
    "p",
    "pre",
    "strong",
    "table",
    "tbody",
    "td",
    "th",
    "thead",
    "tr",
    "ul",
];

/// Deeper elements lose their tags and keep their text: a line of thousands of `>` would take
/// minutes to sanitize.
const MAX_DEPTH: usize = 32;

/// Made only by `sanitized`, so templates show it without escaping it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeHtml(String);

impl HtmlSafe for SafeHtml {}

impl fmt::Display for SafeHtml {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// `render` for requests: a long note must not keep a thread of the server from other requests.
pub async fn render_in_background(markdown: String) -> anyhow::Result<SafeHtml> {
    Ok(spawn_blocking(move || render(&markdown)).await?)
}

/// The notes of an item in a drawer, in the background too. Many were written as plain text, so what
/// it has and Markdown would change stays as it was: line breaks, `~` and the numbers of a list.
pub async fn render_item_notes(notes: String) -> anyhow::Result<SafeHtml> {
    Ok(spawn_blocking(move || sanitized(as_written(&notes))).await?)
}

pub fn render(markdown: &str) -> SafeHtml {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    sanitized(Parser::new_ext(markdown, options))
}

fn as_written(notes: &str) -> impl Iterator<Item = Event<'_>> {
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

fn sanitized<'a>(events: impl Iterator<Item = Event<'a>>) -> SafeHtml {
    let mut depth = 0;
    let shallow = events.filter(move |event| match event {
        Event::Start(_) => {
            depth += 1;
            depth <= MAX_DEPTH
        }
        Event::End(_) => {
            depth -= 1;
            depth < MAX_DEPTH
        }
        _ => true,
    });
    let events = shallow.filter_map(|event| match event {
        Event::Html(text) | Event::InlineHtml(text) => Some(Event::Text(text)),
        // What remains of an image is its alternative text: loading it would tell its server who
        // reads the note.
        Event::Start(Tag::Image { .. }) | Event::End(TagEnd::Image) => None,
        Event::TaskListMarker(done) => Some(Event::Text(if done { "☑ " } else { "☐ " }.into())),
        event => Some(event),
    });
    let mut unsafe_html = String::new();
    html::push_html(&mut unsafe_html, events);
    // These are only tags, because `<` is escaped in the text and in the attributes.
    let unsafe_html = unsafe_html
        .replace("<th style=\"text-align: ", "<th align=\"")
        .replace("<td style=\"text-align: ", "<td align=\"")
        .replace("<table>", "<div><table>")
        .replace("</table>", "</table></div>");
    SafeHtml(SANITIZER.clean(&unsafe_html).to_string())
}

static SANITIZER: LazyLock<Builder<'static>> = LazyLock::new(|| {
    let align = HashMap::from([("align", HashSet::from(["left", "center", "right"]))]);
    let mut builder = Builder::default();
    builder
        .tags(HashSet::from(TAGS))
        .generic_attributes(HashSet::new())
        .tag_attributes(HashMap::from([
            ("a", HashSet::from(["href", "title"])),
            ("ol", HashSet::from(["start"])),
        ]))
        .tag_attribute_values(HashMap::from([("td", align.clone()), ("th", align)]))
        // What can be wider than the page is scrolled with the keyboard too.
        .set_tag_attribute_values(HashMap::from([
            ("pre", HashMap::from([("tabindex", "0")])),
            (
                "div",
                HashMap::from([
                    ("tabindex", "0"),
                    ("role", "group"),
                    ("aria-label", "Table"),
                ]),
            ),
        ]))
        .url_schemes(HashSet::from(["http", "https", "mailto"]))
        .url_relative(UrlRelative::Deny)
        .link_rel(Some("noopener noreferrer nofollow"));
    builder
});

#[cfg(test)]
mod tests {
    use super::*;

    fn html(markdown: &str) -> String {
        render(markdown).to_string()
    }

    #[test]
    fn markdown_becomes_html() {
        for (markdown, expected) in [
            ("# Hi *there*", "<h1>Hi <em>there</em></h1>\n"),
            (
                "~~old~~ **new**",
                "<p><del>old</del> <strong>new</strong></p>\n",
            ),
            ("3. three", "<ol start=\"3\">\n<li>three</li>\n</ol>\n"),
            (
                "- [x] done\n- [ ] open",
                "<ul>\n<li>☑ done</li>\n<li>☐ open</li>\n</ul>\n",
            ),
            (
                "```js\na < b\n```",
                "<pre tabindex=\"0\"><code>a &lt; b\n</code></pre>\n",
            ),
        ] {
            assert_eq!(html(markdown), expected, "{markdown}");
        }
    }

    #[test]
    fn notes_of_items_keep_what_plain_text_has() {
        for (notes, expected) in [
            ("One\nTwo", "<p>One<br>\nTwo</p>\n"),
            (
                "~250 ml, then ~300 ml, ~~all~~",
                "<p>~250 ml, then ~300 ml, ~~all~~</p>\n",
            ),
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
            let html = sanitized(as_written(notes)).to_string();
            assert_eq!(html, expected, "{notes}");
        }
    }

    #[test]
    fn tables_can_be_scrolled_and_keep_their_alignment() {
        let html = html("|a|b|c|d|\n|:-|:-:|-:|-|\n|1|2|3|`<td style=\"text-align: left\">`|");
        let (wrapper, table) = html.split_once("<table>").unwrap();
        for attribute in ["role=\"group\"", "aria-label=\"Table\"", "tabindex=\"0\""] {
            assert!(wrapper.contains(attribute), "{html}");
        }
        assert_eq!(
            table,
            "<thead><tr><th align=\"left\">a</th><th align=\"center\">b</th>\
             <th align=\"right\">c</th><th>d</th></tr></thead><tbody>\n\
             <tr><td align=\"left\">1</td><td align=\"center\">2</td><td align=\"right\">3</td>\
             <td><code>&lt;td style=\"text-align: left\"&gt;</code></td></tr>\n\
             </tbody></table></div>\n"
        );
    }

    #[test]
    fn raw_html_is_shown_as_text() {
        for markdown in [
            "<script>alert(1)</script>",
            "a <img src=x onerror=alert(1)> b",
            "<div style=\"color:red\" hx-get=\"/\">\n\n<svg onload=alert(1)>\n\n</div>",
            "<iframe src=\"https://example.com\"></iframe>",
            "<!-- <b> -->",
            "<pre tabindex=\"5\"><table><td align=\"left\">",
            "<a href=\"javascript:alert(1)\" data-hx-get=\"/\" onclick=alert(1)>x</a>",
            "<form action=\"/logout\"><math><mi>x</mi></math></form>",
        ] {
            let html = html(markdown);
            let tags = html.split('<').skip(1);
            for tag in tags {
                assert!(tag.trim_start_matches('/').starts_with("p>"), "{html}");
            }
            assert!(html.contains("&lt;"), "{html}");
        }
    }

    #[test]
    fn only_links_to_web_and_mail_addresses_remain() {
        for target in [
            "https://example.com/a",
            "http://example.com",
            "mailto:a@b.c",
        ] {
            assert_eq!(
                html(&format!("[x]({target})")),
                format!("<p><a href=\"{target}\" rel=\"noopener noreferrer nofollow\">x</a></p>\n")
            );
        }
        for target in [
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "JavaScript&#58;alert(1)",
            "< javascript:alert(1)>",
            "<java script:alert(1)>",
            "java&#10;script:alert(1)",
            "data:text/html,x",
            "vbscript:x",
            "file:///etc/passwd",
            "//example.com",
            "/logout",
            "#top",
        ] {
            assert!(
                !html(&format!("[x]({target})")).contains("href"),
                "{target}"
            );
        }
    }

    /// The parser never lets these through; the sanitizer has to stop them on its own.
    #[test]
    fn sanitizer_is_a_second_barrier() {
        let clean = |html: &str| SANITIZER.clean(html).to_string();
        for (html, expected) in [
            ("<p style=x class=x id=x onclick=x>a</p>", "<p>a</p>"),
            ("<p hx-get=/ data-hx-get=/ data-x=x>a</p>", "<p>a</p>"),
            ("<script>x</script><style>x</style>a", "a"),
            ("<img src=x onerror=x>a", "a"),
            ("<svg onload=x></svg><math></math>a", "a"),
            ("<iframe src=x></iframe><form action=/>a</form>", "a"),
        ] {
            assert_eq!(clean(html), expected, "{html}");
        }
        for address in [
            " JavaScript:x",
            "java\tscript:x",
            "\u{1}javascript:x",
            "data:x",
            "/x",
        ] {
            let html = clean(&format!("<a href=\"{address}\">a</a>"));
            assert!(!html.contains("href"), "{html}");
        }
    }

    #[test]
    fn images_become_their_alternative_text() {
        let expected = "<p>A <em>cat</em> here</p>\n";
        assert_eq!(html("![A *cat*](https://example.com/c.png) here"), expected);
    }

    #[test]
    fn nesting_is_limited_and_the_text_remains() {
        let html = html(&format!("{}deep\n\nafter", ">".repeat(256 * 1024)));
        assert_eq!(html.matches("<blockquote>").count(), MAX_DEPTH);
        assert_eq!(html.matches("</blockquote>").count(), MAX_DEPTH);
        assert!(html.contains("deep") && html.ends_with("<p>after</p>\n"));
    }
}
