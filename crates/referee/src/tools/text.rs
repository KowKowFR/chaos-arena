//! The text of the outputs: escaping what comes from the cluster, cutting it
//! without breaking a character, and fitting an output in its budget.
//!
//! Everything an output quotes from the cluster or from Prometheus (log
//! lines, event messages, label values, environment variables) is
//! adversary-controlled. It goes through [`escape`] or [`clip`] before it is
//! written, so that it stays on its line, cannot hide text and holds no NUL:
//! one item of data is one line of output, whatever it contains.

use std::fmt::Write as _;

use common::Timestamp;

/// Marks the place where text was cut.
pub(crate) const ELLIPSIS: char = '…';

/// Whether `c` draws nothing, or changes how the text around it is drawn or
/// read: control characters (NUL, escape, backspace, carriage return, ...),
/// Unicode format characters (bidirectional overrides and isolates,
/// zero-width spaces and joiners, byte order mark), line and paragraph
/// separators, blank fillers, variation selectors and the tag characters
/// that can carry hidden ASCII.
pub(crate) fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061C}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{08E2}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{17B4}'
                | '\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// Appends `c` to `out`, escaped when it is invisible: `\n`, `\r`, `\t`, or
/// `\u{hex}` like the terminal of the web UI.
fn push_escaped(out: &mut String, c: char) {
    match c {
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        c if is_invisible(c) => {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
        }
        c => out.push(c),
    }
}

/// The number of characters of `text`, the unit of every budget here.
pub(crate) fn width(text: &str) -> usize {
    text.chars().count()
}

/// `text` on one line, with every invisible character escaped. Backslashes
/// are kept as they are.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        push_escaped(&mut out, c);
    }
    out
}

/// [`escape`]d `text` in at most `max` characters: when it is longer, it is
/// cut between two characters (never inside an escape sequence) and ends
/// with `…`.
pub(crate) fn clip(text: &str, max: usize) -> String {
    let escaped = escape(text);
    if width(&escaped) <= max {
        return escaped;
    }
    let mut out = String::new();
    let mut used = 0;
    let mut piece = String::new();
    for c in text.chars() {
        piece.clear();
        push_escaped(&mut piece, c);
        let size = width(&piece);
        if used + size + 1 > max {
            break;
        }
        out.push_str(&piece);
        used += size;
    }
    if max > 0 {
        out.push(ELLIPSIS);
    }
    out
}

/// `text` between double quotes, [`clip`]ped to `max` characters inside the
/// quotes, with its own quotes and backslashes escaped so that the value
/// cannot end early.
pub(crate) fn quoted(text: &str, max: usize) -> String {
    let protected = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", clip(&protected, max))
}

/// `text` as one cell of a table: escaped, clipped to `max`, every space
/// replaced with `_` so that splitting a row on whitespace gives its cells
/// back, and `-` when it is empty.
pub(crate) fn token(text: &str, max: usize) -> String {
    let cell: String = clip(text, max)
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect();
    if cell.is_empty() {
        "-".to_owned()
    } else {
        cell
    }
}

/// Rows of cells as lines of a table: every column but the last is padded to
/// its widest cell, with two spaces between columns and none at the end.
pub(crate) fn table(rows: &[Vec<String>]) -> Vec<String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths = vec![0; columns];
    for row in rows {
        for (column, cell) in row.iter().enumerate() {
            widths[column] = widths[column].max(width(cell));
        }
    }
    rows.iter()
        .map(|row| {
            let mut line = String::new();
            for (column, cell) in row.iter().enumerate() {
                line.push_str(cell);
                if column + 1 < row.len() {
                    let padding = widths[column] - width(cell) + 2;
                    line.extend(std::iter::repeat_n(' ', padding));
                }
            }
            line
        })
        .collect()
}

/// Where the note that says what was left out goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Note {
    /// After the items: for lists whose most useful items come first.
    After,
    /// Before the items: for lists whose most useful items come last, like
    /// the most recent lines of a log.
    Before,
}

/// The lines of one output, before they are fitted in their budget.
///
/// `head` and `tail` are always kept. Of `items`, those listed in
/// `drop_order` are given up in that order while the output is longer than
/// its budget; the others are always kept. When items are given up, the line
/// `note` returns for them (it receives their indices) says what is missing.
pub(crate) struct Lines<F> {
    pub head: Vec<String>,
    pub items: Vec<String>,
    pub tail: Vec<String>,
    pub drop_order: Vec<usize>,
    pub note_at: Note,
    pub note: F,
}

impl<F: Fn(&[usize]) -> String> Lines<F> {
    /// The output in at most `max` characters.
    ///
    /// Items are given up first, in their drop order. If what is left is
    /// still too long, the output is cut at the last line that fits and ends
    /// with a line saying so: the bound holds whatever the lines contain.
    pub(crate) fn fit(self, max: usize) -> String {
        let fixed: usize = self.head.iter().chain(&self.tail).map(|l| width(l)).sum();
        let item_widths: Vec<usize> = self.items.iter().map(|item| width(item)).collect();
        let mut kept = vec![true; self.items.len()];
        let lines = self.head.len() + self.items.len() + self.tail.len();
        let mut length = fixed + item_widths.iter().sum::<usize>() + lines.saturating_sub(1);
        let mut kept_lines = lines;

        let mut dropped: Vec<usize> = Vec::new();
        let mut note = None;
        if length > max {
            for &index in &self.drop_order {
                if !kept.get(index).copied().unwrap_or(false) {
                    continue;
                }
                kept[index] = false;
                dropped.push(index);
                // The item and its line break; the last line has none.
                length = length.saturating_sub(item_widths[index] + 1);
                kept_lines -= 1;
                let text = (self.note)(&dropped);
                // The note is one more line.
                let with_note = length + width(&text) + usize::from(kept_lines > 0);
                note = Some(text);
                if with_note <= max {
                    break;
                }
            }
        }

        let mut out: Vec<&str> = self.head.iter().map(String::as_str).collect();
        if self.note_at == Note::Before {
            out.extend(note.as_deref());
        }
        out.extend(
            self.items
                .iter()
                .zip(&kept)
                .filter(|(_, kept)| **kept)
                .map(|(item, _)| item.as_str()),
        );
        if self.note_at == Note::After {
            out.extend(note.as_deref());
        }
        out.extend(self.tail.iter().map(String::as_str));
        cut(&out.join("\n"), max)
    }
}

/// `text` in at most `max` characters: whole lines while they fit, then a
/// line saying that the output was cut. Never cuts inside a character.
pub(crate) fn cut(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_owned();
    }
    let marker = format!("{ELLIPSIS} output cut at {max} characters");
    let room = max.saturating_sub(width(&marker) + 1);
    let mut out = String::new();
    let mut used = 0;
    for line in text.split('\n') {
        let size = width(line) + usize::from(!out.is_empty());
        if used + size > room {
            if out.is_empty() {
                // Not even the first line fits: keep its start.
                out = clip(line, room);
            }
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
        used += size;
    }
    if out.is_empty() {
        return clip(&marker, max);
    }
    format!("{out}\n{marker}")
}

/// How long ago `then` was, the way `kubectl` writes ages: `45s`, `3m20s`,
/// `42m`, `5h7m`, `30h`, `12d`. `-` when the time is unknown, `0s` when it is
/// in the future (clocks of two machines).
pub(crate) fn age(now: Timestamp, then: Option<Timestamp>) -> String {
    let Some(then) = then else {
        return "-".to_owned();
    };
    duration(u64::try_from((now - then).num_seconds()).unwrap_or(0))
}

/// A number of seconds the way [`age`] writes it.
pub(crate) fn duration(seconds: u64) -> String {
    let (minutes, hours, days) = (seconds / 60, seconds / 3_600, seconds / 86_400);
    match seconds {
        0..120 => format!("{seconds}s"),
        120..600 if seconds.is_multiple_of(60) => format!("{minutes}m"),
        120..600 => format!("{minutes}m{}s", seconds % 60),
        600..10_800 => format!("{minutes}m"),
        10_800..28_800 if minutes.is_multiple_of(60) => format!("{hours}h"),
        10_800..28_800 => format!("{hours}h{}m", minutes % 60),
        28_800..172_800 => format!("{hours}h"),
        _ => format!("{days}d"),
    }
}

/// A sample value with the precision a reader needs: integers as they are,
/// 1,000 and more rounded to the unit, smaller values to four significant
/// digits; `NaN`, `+Inf` and `-Inf` the way Prometheus writes them.
pub(crate) fn number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "+Inf" } else { "-Inf" }.to_owned();
    }
    let magnitude = value.abs();
    if magnitude >= 1e15 {
        return format!("{value:.3e}");
    }
    if value.fract() == 0.0 || magnitude >= 1_000.0 {
        return format!("{value:.0}");
    }
    if magnitude < 1e-4 {
        return trim_zeros(&format!("{value:.3e}"));
    }
    // Four significant digits: as many decimals as the magnitude leaves.
    let exponent = magnitude.log10().floor();
    let decimals = usize::try_from((3.0 - exponent) as i64).unwrap_or(0);
    trim_zeros(&format!("{value:.decimals$}"))
}

/// `1.2300` as `1.23`, `2.000` as `2`, `1.200e-5` as `1.2e-5`.
fn trim_zeros(text: &str) -> String {
    let (mantissa, exponent) = match text.split_once('e') {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (text, None),
    };
    let mantissa = if mantissa.contains('.') {
        mantissa.trim_end_matches('0').trim_end_matches('.')
    } else {
        mantissa
    };
    match exponent {
        Some(exponent) => format!("{mantissa}e{exponent}"),
        None => mantissa.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        age, clip, cut, duration, escape, is_invisible, number, quoted, table, token, width, Lines,
        Note,
    };

    fn at(rfc_3339: &str) -> common::Timestamp {
        rfc_3339.parse().unwrap()
    }

    #[test]
    fn escape_keeps_printable_text() {
        assert_eq!(
            escape("GET /api/tasks 200 — ok ✓ 日本"),
            "GET /api/tasks 200 — ok ✓ 日本"
        );
        assert_eq!(escape(r"C:\path"), r"C:\path");
    }

    #[test]
    fn escape_puts_every_line_break_and_control_on_one_line() {
        assert_eq!(escape("a\nb\r\nc\td"), "a\\nb\\r\\nc\\td");
        assert_eq!(escape("nul\0here"), "nul\\u{0}here");
        assert_eq!(escape("\u{1b}[31mred\u{1b}[0m"), "\\u{1b}[31mred\\u{1b}[0m");
        assert_eq!(escape("\u{7f}\u{85}\u{9b}"), "\\u{7f}\\u{85}\\u{9b}");
    }

    #[test]
    fn escape_shows_text_that_would_be_invisible_or_reordered() {
        // Right-to-left override, zero-width space, byte order mark, line
        // separator, a tag character and a variation selector.
        let hidden = "a\u{202e}b\u{200b}c\u{feff}d\u{2028}e\u{e0041}f\u{fe0f}";

        assert_eq!(
            escape(hidden),
            "a\\u{202e}b\\u{200b}c\\u{feff}d\\u{2028}e\\u{e0041}f\\u{fe0f}"
        );
        assert!(escape(hidden).chars().all(|c| !is_invisible(c)));
    }

    #[test]
    fn clip_cuts_between_characters_and_says_so() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("exactly ten", 11), "exactly ten");
        assert_eq!(clip("0123456789abc", 10), "012345678…");
        assert_eq!(clip("日本語のテキスト", 4), "日本語…");
        assert_eq!(width(&clip("日本語のテキスト", 4)), 4);
    }

    #[test]
    fn clip_never_splits_an_escape_sequence() {
        let clipped = clip("ab\u{1b}cd", 6);

        assert_eq!(clipped, "ab…");
        assert_eq!(clip("ab\u{1b}cd", 9), "ab\\u{1b}…");
        assert!(width(&clip("\u{1b}\u{1b}\u{1b}", 7)) <= 7);
    }

    #[test]
    fn quoted_values_cannot_end_early() {
        assert_eq!(quoted("plain", 20), "\"plain\"");
        assert_eq!(
            quoted("say \"done\" \\ now", 40),
            "\"say \\\"done\\\" \\\\ now\""
        );
        assert_eq!(quoted("line\nbreak", 40), "\"line\\nbreak\"");
    }

    #[test]
    fn token_is_one_word() {
        assert_eq!(token("CrashLoopBackOff", 20), "CrashLoopBackOff");
        assert_eq!(token("two words", 20), "two_words");
        assert_eq!(token("", 20), "-");
        assert_eq!(token("tab\there", 20), "tab\\there");
    }

    #[test]
    fn table_aligns_every_column_but_the_last() {
        let rows = vec![
            vec!["NAME".to_owned(), "STATUS".to_owned(), "AGE".to_owned()],
            vec!["tasks-1".to_owned(), "Running".to_owned(), "3h".to_owned()],
            vec![
                "a".to_owned(),
                "CrashLoopBackOff".to_owned(),
                "12s".to_owned(),
            ],
        ];

        assert_eq!(
            table(&rows),
            [
                "NAME     STATUS            AGE",
                "tasks-1  Running           3h",
                "a        CrashLoopBackOff  12s",
            ]
        );
    }

    fn numbered(count: usize, size: usize) -> Vec<String> {
        (0..count).map(|index| format!("{index:0>size$}")).collect()
    }

    #[test]
    fn fit_keeps_everything_that_fits() {
        let lines = Lines {
            head: vec!["head".to_owned()],
            items: numbered(3, 4),
            tail: vec!["tail".to_owned()],
            drop_order: vec![2, 1, 0],
            note_at: Note::After,
            note: |dropped: &[usize]| format!("… {} not shown", dropped.len()),
        };

        assert_eq!(lines.fit(100), "head\n0000\n0001\n0002\ntail");
    }

    #[test]
    fn fit_gives_up_items_in_their_order_and_says_how_many() {
        let lines = Lines {
            head: vec!["head".to_owned()],
            items: numbered(10, 9),
            tail: vec!["tail".to_owned()],
            // The first items are given up first, like old log lines.
            drop_order: (0..10).collect(),
            note_at: Note::Before,
            note: |dropped: &[usize]| format!("… {} earlier lines not shown", dropped.len()),
        };

        let text = lines.fit(60);

        assert_eq!(
            text,
            "head\n… 8 earlier lines not shown\n000000008\n000000009\ntail"
        );
        assert!(width(&text) <= 60);
    }

    #[test]
    fn fit_keeps_the_items_that_are_not_droppable() {
        let lines = Lines {
            head: vec![],
            items: numbered(6, 9),
            tail: vec![],
            drop_order: vec![5, 3, 1],
            note_at: Note::After,
            note: |dropped: &[usize]| format!("… {dropped:?}"),
        };

        assert_eq!(
            lines.fit(45),
            "000000000\n000000002\n000000004\n… [5, 3, 1]"
        );
    }

    #[test]
    fn fit_can_give_up_every_item() {
        let lines = Lines {
            head: vec![],
            items: vec!["x".repeat(50)],
            tail: vec![],
            drop_order: vec![0],
            note_at: Note::After,
            note: |dropped: &[usize]| format!("… {} line not shown", dropped.len()),
        };

        assert_eq!(lines.fit(20), "… 1 line not shown");
    }

    #[test]
    fn fit_cuts_what_cannot_be_given_up() {
        let lines = Lines {
            head: vec!["x".repeat(40), "y".repeat(40)],
            items: vec![],
            tail: vec![],
            drop_order: vec![],
            note_at: Note::After,
            note: |_: &[usize]| String::new(),
        };

        let text = lines.fit(70);

        assert_eq!(
            text,
            format!("{}\n… output cut at 70 characters", "x".repeat(40))
        );
        assert!(width(&text) <= 70);
    }

    #[test]
    fn cut_respects_the_bound_whatever_the_text() {
        for text in ["", "a", &"x".repeat(5_000), &"日本\n".repeat(900), "\n\n\n"] {
            for max in [0, 1, 10, 40, 2_000] {
                assert!(width(&cut(text, max)) <= max, "{max}");
            }
        }
        assert_eq!(
            cut(&"z".repeat(100), 50),
            format!("{}…\n… output cut at 50 characters", "z".repeat(19))
        );
    }

    #[test]
    fn ages_read_like_kubectl() {
        let now = at("2026-01-01T12:00:00Z");
        let ago = |seconds: i64| Some(now - chrono::Duration::seconds(seconds));

        assert_eq!(age(now, None), "-");
        assert_eq!(age(now, ago(0)), "0s");
        assert_eq!(age(now, ago(-30)), "0s");
        assert_eq!(age(now, ago(45)), "45s");
        assert_eq!(age(now, ago(119)), "119s");
        assert_eq!(age(now, ago(200)), "3m20s");
        assert_eq!(age(now, ago(300)), "5m");
        assert_eq!(age(now, ago(2_520)), "42m");
        assert_eq!(age(now, ago(18_420)), "5h7m");
        assert_eq!(age(now, ago(21_600)), "6h");
        assert_eq!(age(now, ago(108_000)), "30h");
        assert_eq!(age(now, ago(1_036_800)), "12d");
        assert_eq!(duration(599), "9m59s");
        assert_eq!(duration(10_799), "179m");
    }

    #[test]
    fn numbers_keep_a_sensible_precision() {
        let cases = [
            (0.0, "0"),
            (2.0, "2"),
            (-3.0, "-3"),
            (268_435_456.0, "268435456"),
            (12_345.678, "12346"),
            (999.95, "1000"),
            (123.456, "123.5"),
            (19.876_54, "19.88"),
            (0.4567, "0.4567"),
            (0.041_234, "0.04123"),
            (0.1, "0.1"),
            (0.000_123_46, "0.0001235"),
            (0.000_012_3, "1.23e-5"),
            (1e20, "1.000e20"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "+Inf"),
            (f64::NEG_INFINITY, "-Inf"),
        ];

        for (value, expected) in cases {
            assert_eq!(number(value), expected, "{value}");
        }
    }
}
