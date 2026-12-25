//! The part of Markdown that Todoist's titles, descriptions and comments
//! use: bold, italic, struck, code and links in a line; headings, lists,
//! quotes and code by the line.

use std::ops::Range;

use olo_kit::{Font, FontWeight, Hsla, StrikethroughStyle, TextRun, UnderlineStyle, links::Policy, para::Para, px, style};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
struct Look {
    bold: bool,
    italic: bool,
    struck: bool,
    code: bool,
    link: bool,
    quiet: bool,
}

/// Text to draw, how each part of it looks, and where its links go.
#[derive(Debug, Clone, PartialEq, Hash, Default)]
pub struct Rich {
    pub text: String,
    parts: Vec<(usize, Look)>,
    pub links: Vec<(Range<usize>, String)>,
}

impl Rich {
    fn push(&mut self, text: &str, look: Look) {
        if text.is_empty() {
            return;
        }
        self.text.push_str(text);
        match self.parts.last_mut() {
            Some((n, l)) if *l == look => *n += text.len(),
            _ => self.parts.push((text.len(), look)),
        }
    }

    /// A line's own marks, inside `base`.
    fn inline(&mut self, s: &str, base: Look) {
        let mut rest = s;
        while !rest.is_empty() {
            // What a mark holds, when it closes on this line.
            let held = |mark: &str| -> Option<(&str, &str)> {
                let inner = rest.strip_prefix(mark)?;
                let end = inner.find(mark).filter(|e| *e > 0)?;
                (!inner.starts_with(' ') && !inner[..end].ends_with(' ')).then(|| (&inner[..end], &inner[end + mark.len()..]))
            };
            if let Some((t, after)) = held("`") {
                self.push(t, Look { code: true, ..base });
                rest = after;
                continue;
            }
            if let Some((t, after)) = held("**").or_else(|| held("__")) {
                self.inline(t, Look { bold: true, ..base });
                rest = after;
                continue;
            }
            if let Some((t, after)) = held("~~") {
                self.inline(t, Look { struck: true, ..base });
                rest = after;
                continue;
            }
            // (An underscore inside a word is part of the word.)
            let inside = self.text.chars().next_back().is_some_and(char::is_alphanumeric);
            if let Some((t, after)) = held("*").or_else(|| if inside { None } else { held("_") }) {
                self.inline(t, Look { italic: true, ..base });
                rest = after;
                continue;
            }
            if let Some(inner) = rest.strip_prefix('[')
                && let Some(mid) = inner.find("](")
                && let Some(end) = closing(&inner[mid + 2..])
            {
                let (name, to) = (&inner[..mid], inner[mid + 2..mid + 2 + end].trim());
                let from = self.text.len();
                // (What wouldn't open doesn't look as if it does.)
                let opens = Policy::WebOnly.allows(to);
                self.inline(name, Look { link: opens, ..base });
                if opens {
                    self.links.push((from..self.text.len(), to.to_owned()));
                }
                rest = &inner[mid + 3 + end..];
                continue;
            }
            // (An address on its own, up to its end: its own underscores
            // and asterisks aren't marks.)
            if (rest.starts_with("http://") || rest.starts_with("https://"))
                && let Some(l) = olo_kit::links::find_with_policy(rest.split_whitespace().next().unwrap_or(""), Policy::WebOnly).first()
                && l.range.start == 0
            {
                let from = self.text.len();
                self.push(&rest[l.range.clone()], Look { link: true, ..base });
                self.links.push((from..self.text.len(), l.target.clone()));
                rest = &rest[l.range.end..];
                continue;
            }
            let c = rest.chars().next().unwrap_or(' ').len_utf8();
            self.push(&rest[..c], base);
            rest = &rest[c..];
        }
    }

    /// One line, as a title is.
    pub fn line(s: &str) -> Rich {
        let mut r = Rich::default();
        r.inline(s, Look::default());
        r
    }

    /// A description or a comment.
    pub fn text(s: &str) -> Rich {
        let mut r = Rich::default();
        let mut code = false;
        for (n, line) in s.trim_end().lines().enumerate() {
            if n > 0 {
                r.push("\n", Look::default());
            }
            let t = line.trim_start();
            if t.starts_with("```") {
                code = !code;
                continue;
            }
            if code {
                r.push(line, Look { code: true, ..Look::default() });
                continue;
            }
            let indent = " ".repeat((line.len() - t.len()).min(12));
            if let Some(h) = t.strip_prefix('#').map(|h| h.trim_start_matches('#')).and_then(|h| h.strip_prefix(' ')) {
                r.inline(h, Look { bold: true, ..Look::default() });
            } else if let Some(i) = ["- ", "* ", "+ "].iter().find_map(|m| t.strip_prefix(m)) {
                r.push(&format!("{indent}•  "), Look::default());
                r.inline(i, Look::default());
            } else if let Some(q) = t.strip_prefix("> ") {
                r.push("   ", Look::default());
                r.inline(q, Look { italic: true, quiet: true, ..Look::default() });
            } else {
                r.push(&indent, Look::default());
                r.inline(t, Look::default());
            }
        }
        r
    }

    /// Laid out `width` wide in `ink`.
    pub fn para(&self, size: f32, base: Font, ink: Hsla, width: f32, most: Option<usize>, done: bool) -> Para {
        let p = olo_kit::theme::palette();
        let runs: Vec<TextRun> = self
            .parts
            .iter()
            .map(|(len, l)| {
                let mut font = if l.code { olo_kit::Font { family: style::MONO_FONT.into(), ..base.clone() } } else { base.clone() };
                if l.bold {
                    font.weight = FontWeight::BOLD;
                }
                if l.italic {
                    font = font.italic();
                }
                let color = if l.link {
                    style::c(p.hue_text(olo_theme::Hue::Blue))
                } else if l.quiet {
                    style::secondary_text(&p)
                } else {
                    ink
                };
                TextRun {
                    len: *len,
                    font,
                    color,
                    background_color: l.code.then(|| style::c(olo_theme::mix(p.document_background, p.panel_text, 0.1))),
                    underline: l.link.then(|| UnderlineStyle { thickness: px(1.0), color: Some(color), wavy: false }),
                    strikethrough: (l.struck || done).then(|| StrikethroughStyle { thickness: px(1.0), color: Some(color) }),
                    size: None,
                }
            })
            .collect();
        Para::new(&self.text, size, &runs, width, most)
    }

    /// The text as far as `end`, and “…”.
    fn until(&self, end: usize) -> Rich {
        let mut cut = Rich { text: self.text[..end].trim_end().to_owned(), ..Rich::default() };
        let (mut left, mut last) = (cut.text.len(), Look::default());
        for (n, look) in &self.parts {
            if left == 0 {
                break;
            }
            cut.parts.push(((*n).min(left), *look));
            (left, last) = (left - (*n).min(left), *look);
        }
        cut.push("…", last);
        cut
    }

    /// Laid out as one line no wider than `width`, and whether it is cut.
    /// It is cut where the room ends, inside a word too: an address is one
    /// long word, and would be gone as a whole.
    pub fn one_line(&self, size: f32, base: &Font, ink: Hsla, width: f32, done: bool) -> (Para, bool) {
        let para = |r: &Rich| r.para(size, base.clone(), ink, 100_000.0, Some(1), done);
        let whole = para(self);
        if whole.w <= width.ceil() {
            return (whole, false);
        }
        let room = width - style::text_width_app("…", size, base);
        let mut end = whole.index_at(olo_kit::point(px(room.max(0.0)), px(whole.lh / 2.0))).unwrap_or(0).min(self.text.len());
        loop {
            let cut = para(&self.until(end));
            if end == 0 || cut.w <= width.ceil() {
                return (cut, true);
            }
            end = self.text[..end].char_indices().next_back().map_or(0, |c| c.0);
        }
    }

    /// A title for a card or a small row, whose lines are measured as
    /// plain words: of its marks only the links are left.
    pub fn title(s: &str) -> Rich {
        let words = s.trim_start_matches(['#', '>']).split_whitespace().collect::<Vec<_>>().join(" ");
        let mut r = Rich::line(&words);
        for (_, look) in &mut r.parts {
            *look = Look { link: look.link, ..Look::default() };
        }
        r
    }

    /// Broken into lines no wider than `room`, `most` of them. (Each is
    /// only to be drawn: where a link goes, the whole knows.)
    pub fn lines(&self, size: f32, font: &Font, room: f32, most: usize) -> Vec<Rich> {
        let mut at = 0;
        let part = |line: String| {
            let from = at + self.text[at..].find(&line)?;
            at = from + line.len();
            let (mut out, mut stands) = (Rich::default(), 0);
            for (n, look) in &self.parts {
                let (a, b) = (stands.max(from), (stands + n).min(at));
                if a < b {
                    out.push(&self.text[a..b], *look);
                }
                stands += n;
            }
            Some(out)
        };
        crate::marks::wrapped(&self.text, size, font, room, most).into_iter().filter_map(part).collect()
    }

    /// The link under a byte of the text.
    pub fn link_at(&self, i: usize) -> Option<&str> {
        self.links.iter().find(|(r, _)| r.contains(&i)).map(|(_, to)| to.as_str())
    }
}

/// A line without its marks, for a row.
pub fn plain(s: &str) -> String {
    let t = s.trim_start_matches(['#', '>']).trim_start();
    // (Most have none: nothing to read.)
    if t.contains(['*', '_', '`', '~', '[']) { Rich::line(t).text } else { t.to_owned() }
}

/// Where a link's address ends: at the bracket that closes it, not at one
/// that closes another inside it (“…/Mercury_(planet)”).
fn closing(s: &str) -> Option<usize> {
    let mut open = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => open += 1,
            ')' if open == 0 => return Some(i),
            ')' => open -= 1,
            _ => {}
        }
    }
    s.find(')')
}

/// Whether a description has a link that opens. (A title shows its own.)
pub fn has_link(description: &str) -> bool {
    description.contains("://") && !Rich::text(description).links.is_empty()
}

/// The links of a title and a description for a menu: what each is called
/// there, and where it goes. One that is in both is there once.
pub fn links(title: &str, description: &str) -> Vec<(String, String)> {
    // (Most tasks have none, and a menu is made for each picture.)
    if !title.contains("://") && !description.contains("://") {
        return Vec::new();
    }
    let short = |s: &str| if s.chars().count() > 40 { s.chars().take(39).collect::<String>().trim_end().to_owned() + "…" } else { s.to_owned() };
    let mut all: Vec<(String, String)> = Vec::new();
    for r in [Rich::line(title), Rich::text(description)] {
        for (range, to) in &r.links {
            if all.iter().any(|(_, t)| t == to) {
                continue;
            }
            let (name, bare) = (r.text[range.clone()].trim(), to.split_once("://").map_or(to.as_str(), |(_, b)| b));
            let bare = bare.strip_prefix("www.").unwrap_or(bare).trim_end_matches('/');
            // (The site after a name says where it goes. It also keeps a
            // name such as “Copy” from being read as a word of Olo's own.)
            let said = if name.is_empty() || name.contains("://") { short(bare) } else { format!("{} ({})", short(name), short(bare.split(['/', '?', '#']).next().unwrap_or(bare))) };
            all.push((said, to.clone()));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An address with brackets of its own is whole, and one that nothing
    /// here opens doesn't look like a link.
    #[test]
    fn a_link_goes_where_it_says() {
        let r = Rich::line("Read [Mercury](https://example.org/Mercury_(planet)) (twice)");
        assert_eq!((r.text.as_str(), r.link_at(6)), ("Read Mercury (twice)", Some("https://example.org/Mercury_(planet)")));
        let r = Rich::line("[the plan](plan.txt) and [a note](notes://1)");
        assert_eq!((r.text.as_str(), r.links.len(), r.parts.len()), ("the plan and a note", 0, 1));
        let said = links("[Copy](https://www.example.org/a) it", "See https://example.org/b/ or [this](https://www.example.org/a).\nhttps://example.org/a-long-address-that-goes-on-and-on");
        let said: Vec<&str> = said.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(said, ["Copy (example.org)", "example.org/b", "example.org/a-long-address-that-goes-on…"]);
    }

    /// A title on a card has all its words, broken as plain ones are, and
    /// its link is one on each line that it goes on.
    #[test]
    fn a_title_on_lines_keeps_its_link() {
        let title = Rich::title("Read **all** of  [the plan for the garden](https://example.org/a) today");
        assert_eq!(title.text, "Read all of the plan for the garden today");
        let lines = title.lines(12.0, &crate::marks::plain(), 110.0, 3);
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" "), title.text);
        let linked: String = lines.iter().flat_map(|l| {
            let mut at = 0;
            l.parts.iter().map(move |(n, look)| { at += n; (at - n..at, look.link) }).filter(|p| p.1).map(|p| l.text[p.0].to_owned()).collect::<Vec<_>>()
        }).collect::<Vec<_>>().join(" ");
        assert!(lines.len() > 1, "{lines:?}");
        assert_eq!(linked, "the plan for the garden");
        assert!(has_link("Call first.\nSee [the plan](https://example.org/a).") && !has_link("See [the plan](plan.txt), not notes://1"));
    }

    /// A title shows its words and its link's name, never the marks or the
    /// address; and what only looks like a mark stays as it was typed.
    #[test]
    fn marks_are_read_and_ordinary_text_is_left() {
        assert_eq!(plain("Read **this** and [the plan](https://example.org/a_b)"), "Read this and the plan");
        assert_eq!(plain("Rename file_name_old to 2 * 3 * 4"), "Rename file_name_old to 2 * 3 * 4");
        assert_eq!(plain("A `code_x` ~~gone~~ _so_"), "A code_x gone so");
        assert_eq!(plain("**not closed"), "**not closed");
        let r = Rich::line("See https://example.org/a_b_c now");
        assert_eq!(r.text, "See https://example.org/a_b_c now");
        assert_eq!(r.link_at(6), Some("https://example.org/a_b_c"));
        assert_eq!(r.link_at(31), None);
        let r = Rich::text("# Plan\n- one\n> said\n```\na_b_\n```");
        assert_eq!(r.text, "Plan\n•  one\n   said\n\na_b_\n");
    }
}
