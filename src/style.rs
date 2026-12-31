//! What the terminal can show, and how to fit text to it.

use std::io::IsTerminal;

use unicode_width::UnicodeWidthChar;

/// How to draw a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub color: bool,
    /// Draw with ASCII characters only.
    pub ascii: bool,
    /// Terminal columns.
    pub width: usize,
}

impl Style {
    /// Colors need a terminal; `plain`, `NO_COLOR` and `TERM=dumb` turn them
    /// off. A terminal whose locale is not UTF-8, or the Linux console, gets
    /// ASCII.
    pub fn detect(plain: bool) -> Style {
        let tty = std::io::stdout().is_terminal();
        let term = std::env::var("TERM").unwrap_or_default();
        Style {
            color: tty && !plain && env_text("NO_COLOR").is_none() && term != "dumb",
            ascii: !locale_is_utf8() || (tty && (term == "dumb" || term == "linux")),
            width: if tty { columns() } else { 80 },
        }
    }

    pub fn paint(self, ink: Ink, text: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\x1b[{}m{text}\x1b[0m", ink.code())
        } else {
            text.to_string()
        }
    }
}

/// An environment variable that is set and not empty.
fn env_text(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The first of the three that is set decides. When none is, UTF-8 is the better
/// guess.
fn locale_is_utf8() -> bool {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .find_map(env_text)
        .is_none_or(|value| {
            let value = value.to_ascii_lowercase();
            value.contains("utf-8") || value.contains("utf8")
        })
}

/// Between 40 and 100, or 80 when the terminal doesn't say.
fn columns() -> usize {
    terminal_size::terminal_size_of(std::io::stdout())
        .map_or(80, |(width, _)| usize::from(width.0).clamp(40, 100))
}

/// Colors that nearly every terminal knows. The user's theme picks the shades.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Bold,
    Dim,
    Green,
    Yellow,
    Red,
    Cyan,
    Magenta,
    /// Cyan that stands back. A terminal without dim shows it as cyan.
    DimCyan,
    BoldCyan,
}

impl Ink {
    /// The SGR parameters.
    fn code(self) -> &'static str {
        match self {
            Ink::Bold => "1",
            Ink::Dim => "2",
            Ink::Green => "32",
            Ink::Yellow => "33",
            Ink::Red => "31",
            Ink::Cyan => "36",
            Ink::Magenta => "35",
            Ink::DimCyan => "2;36",
            Ink::BoldCyan => "1;36",
        }
    }
}

/// The drawing characters as ASCII, one for one, so columns stay in place. Other
/// characters become `?`, twice when they are two columns wide.
pub fn to_ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        out.push_str(match c {
            '█' | '▇' | '▆' => "#",
            '▅' | '▄' | '▃' | '▌' => ":",
            '▂' | '▁' => ".",
            '·' | '–' | '─' => "-",
            '│' => "|",
            '…' => "~",
            '✓' => "+",
            '✗' | '×' => "x",
            _ if c.is_ascii() => {
                out.push(c);
                continue;
            }
            _ => &"??"[..char_width(c)],
        });
    }
    out
}

/// Terminal columns that `text` takes. Counts each character on its own, as most
/// terminals do.
pub fn width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// Columns for one character. `unicode-width` measures some characters as part
/// of a cluster: spacing marks, prepended signs and flag halves. Here each one
/// has the width it takes alone, as in the peer version of kusage, whose
/// screens must match.
#[rustfmt::skip]
fn char_width(c: char) -> usize {
    match u32::from(c) {
        0x2028..=0x2029 | 0x2d7f | 0xfff9..=0xfffb | 0x13430..=0x1343f => 0,
        0xad | 0x605 | 0x70f | 0x890..=0x891 | 0x8e2 | 0x9be | 0x9d7 | 0xb3e | 0xb57 | 0xbbe
        | 0xbd7 | 0xcc0 | 0xcc2 | 0xcc7..=0xcc8 | 0xcca..=0xccb | 0xcd5..=0xcd6 | 0xd3e | 0xd4e
        | 0xd57 | 0xdcf | 0xddf | 0x1715 | 0x1734 | 0x17a4 | 0x17d8 | 0x1b35 | 0x1b3b | 0x1b3d
        | 0x1b43..=0x1b44 | 0x1baa | 0x1bf2..=0x1bf3 | 0xa8fa | 0xa953 | 0xa9c0 | 0xffa0
        | 0x111c0 | 0x111c2..=0x111c3 | 0x11235 | 0x1133e | 0x1134d | 0x11357 | 0x113b8 | 0x113c2
        | 0x113c5 | 0x113c7..=0x113c9 | 0x113cf | 0x113d1 | 0x114b0 | 0x114bd | 0x115af | 0x116b6
        | 0x11930 | 0x1193d | 0x1193f | 0x11941 | 0x11a84..=0x11a89 | 0x11d46 | 0x11f02 | 0x11f41
        | 0x1d165..=0x1d166 | 0x1d16d..=0x1d172 | 0x1d250..=0x1d252 | 0x1d25f
        | 0x1d280..=0x1d281 => 1,
        0x302e..=0x302f | 0x3164 | 0x16ff0..=0x16ff1 | 0x1f1e6..=0x1f1ff => 2,
        _ => c.width().unwrap_or(0),
    }
}

/// `text`, then spaces up to `n` columns.
pub fn left(text: &str, n: usize) -> String {
    format!("{text}{}", " ".repeat(n.saturating_sub(width(text))))
}

/// Spaces, then `text`, `n` columns in all.
pub fn right(text: &str, n: usize) -> String {
    format!("{}{text}", " ".repeat(n.saturating_sub(width(text))))
}

/// Whether a character can move the cursor, start an escape code, or reorder the
/// text around it (C0, DEL and C1 controls, line separators, bidi marks).
pub fn is_unsafe(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `text` with a space for each unsafe character, so that text from a session
/// file can't control the terminal.
pub fn clean(text: &str) -> String {
    text.replace(is_unsafe, " ")
}

/// Fit `text` to exactly `n` columns: clean it, then pad it or cut its end with
/// `…`.
pub fn fit(text: &str, n: usize) -> String {
    let text = clean(text);
    if width(&text) <= n {
        return left(&text, n);
    }
    left(&format!("{}…", head(&text, n - 1)), n)
}

/// Like `fit`, but cuts the middle. The end of a path is often what tells two of
/// them apart.
pub fn fit_middle(text: &str, n: usize) -> String {
    let text = clean(text);
    let total = width(&text);
    if total <= n {
        return left(&text, n);
    }
    let start = head(&text, (n - 1) / 2);
    let skip = total - (n - 1 - width(start));
    let mut at = 0;
    let end: String = text
        .chars()
        .filter(|&c| {
            let keep = at >= skip;
            at += char_width(c);
            keep
        })
        .collect();
    left(&format!("{start}…{end}"), n)
}

/// As much of the start of `text` as fits in `n` columns.
fn head(text: &str, n: usize) -> &str {
    let mut used = 0;
    let end = text.char_indices().find(|&(_, c)| {
        used += char_width(c);
        used > n
    });
    &text[..end.map_or(text.len(), |(i, _)| i)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_blanks_every_control_character() {
        assert_eq!(
            clean("a\x1b[31m\u{202e}/\n\t\u{9b}2J\x7f"),
            "a [31m /   2J "
        );
        assert_eq!(clean("日本語 é…"), "日本語 é…");
    }

    #[test]
    fn fit_pads_and_cuts_by_display_width() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("abcdef", 5), "abcd…");
        assert_eq!(fit("a\nb", 3), "a b");
        // Each CJK character takes two columns.
        assert_eq!(fit("日本語の", 6), "日本… ");
    }

    #[test]
    fn fit_middle_keeps_both_ends() {
        assert_eq!(fit_middle("team/app", 10), "team/app  ");
        assert_eq!(fit_middle("abcdefghij", 7), "abc…hij");
        assert_eq!(fit_middle("日本語のタイトル", 9), "日本…トル");
        for n in 5..20 {
            assert_eq!(width(&fit_middle("mixed 日本 text タイトル", n)), n);
        }
    }

    #[test]
    fn ascii_keeps_the_columns() {
        let text = "█▌▂·│…✗×– é日a";
        assert_eq!(to_ascii(text), "#:.-|~xx- ???a");
        assert_eq!(width(&to_ascii(text)), width(text));
    }

    #[test]
    fn characters_are_measured_alone() {
        assert_eq!(width("🇩🇪"), 4);
        assert_eq!((width("e\u{301}"), width("\u{ad}"), width("👍")), (1, 1, 2));
    }

    #[test]
    fn paint_only_adds_codes_in_color() {
        let mut style = Style {
            color: false,
            ascii: false,
            width: 80,
        };
        assert_eq!(style.paint(Ink::Red, "x"), "x");
        style.color = true;
        assert_eq!(style.paint(Ink::BoldCyan, "x"), "\x1b[1;36mx\x1b[0m");
        assert_eq!(style.paint(Ink::Red, ""), "");
    }
}
