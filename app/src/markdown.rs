//! The part of Markdown that Todoist's titles, descriptions and comments
//! use: bold, italic, struck, code and links in a line; headings, lists,
//! quotes and code by the line.

use std::ops::Range;

use olo_kit::{Font, FontWeight, Hsla, StrikethroughStyle, TextRun, UnderlineStyle, para::Para, px, style};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Look {
    bold: bool,
    italic: bool,
    struck: bool,
    code: bool,
    link: bool,
    quiet: bool,
}

/// Text to draw, how each part of it looks, and where its links go.
#[derive(Debug, Clone, PartialEq, Default)]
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
                && let Some(end) = inner[mid + 2..].find(')')
            {
                let (name, to) = (&inner[..mid], &inner[mid + 2..mid + 2 + end]);
                let from = self.text.len();
                self.inline(name, Look { link: true, ..base });
                self.links.push((from..self.text.len(), to.trim().to_owned()));
                rest = &inner[mid + 3 + end..];
                continue;
            }
            // (An address on its own, up to its end: its own underscores
            // and asterisks aren't marks.)
            if (rest.starts_with("http://") || rest.starts_with("https://"))
                && let Some(l) = olo_kit::links::find_with_policy(rest.split_whitespace().next().unwrap_or(""), olo_kit::links::Policy::WebOnly).first()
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

#[cfg(test)]
mod tests {
    use super::*;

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
