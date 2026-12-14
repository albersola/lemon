use std::{collections::VecDeque, fmt::Write as _, num::NonZeroU16};

use unicode_width::UnicodeWidthChar;
use vt100::capture::{BasicFormattedCaptureState, RowContents};

struct Line {
    text: String,
    wrapped: bool,
}

struct Scrollback {
    lines: VecDeque<Line>,
    cap: usize,
    scrolled: usize,
}

impl Scrollback {
    fn clear(&mut self) {
        self.lines.clear();
        self.scrolled = 0;
    }
}

struct FirstChar(Option<char>);

impl std::fmt::Write for FirstChar {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        match s.chars().next() {
            Some(c) => {
                self.0 = Some(c);
                Err(std::fmt::Error)
            }
            None => Ok(()),
        }
    }
}

impl vt100::Callbacks for Scrollback {
    fn on_scroll(&mut self, row: RowContents<'_>, alternate_screen: bool) {
        if alternate_screen {
            return;
        }
        self.scrolled += 1;
        if self.cap == 0 {
            return;
        }
        let mut state = BasicFormattedCaptureState::new();
        let mut text = String::new();
        let _ = row.write_formatted_basic(&mut text, &mut state);
        let mut probe = FirstChar(None);
        let _ = row.write_formatted_basic(&mut probe, &mut state);
        let wrapped = probe.0 != Some('\n');
        if self.lines.len() >= self.cap {
            self.lines.pop_front();
        }
        self.lines.push_back(Line { text, wrapped });
    }
}

#[derive(Clone, Copy, Default)]
enum Scan {
    #[default]
    Ground,
    Esc,
    Csi { three: bool, len: u8 },
}

impl Scan {
    fn feed(&mut self, b: u8) -> bool {
        let (next, clear) = match (*self, b) {
            (_, 0x1b) => (Scan::Esc, false),
            (Scan::Ground, _) => (Scan::Ground, false),
            (Scan::Esc, b'[') => (Scan::Csi { three: false, len: 0 }, false),
            (Scan::Esc, b'c') => (Scan::Ground, true),
            (Scan::Esc, _) => (Scan::Ground, false),
            (Scan::Csi { len, .. }, 0x30..=0x3f) => {
                (Scan::Csi { three: len == 0 && b == b'3', len: len.saturating_add(1) }, false)
            }
            (Scan::Csi { len, .. }, 0x20..=0x2f) => (Scan::Csi { three: false, len: len.saturating_add(1) }, false),
            (Scan::Csi { three, .. }, b'J') => (Scan::Ground, three),
            (Scan::Csi { .. }, 0x40..=0x7e) => (Scan::Ground, false),
            (s @ Scan::Csi { .. }, _) => (s, false),
        };
        *self = next;
        clear
    }
}

pub struct Term {
    parser: vt100::Parser<Scrollback>,
    scan: Scan,
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).unwrap()
}

impl Term {
    pub fn new(cols: u16, rows: u16, scrollback_lines: usize) -> Term {
        let sb = Scrollback { lines: VecDeque::new(), cap: scrollback_lines, scrolled: 0 };
        Term { parser: vt100::Parser::new_with_callbacks(nz(rows), nz(cols), 0, sb), scan: Scan::Ground }
    }

    pub fn process(&mut self, data: &[u8]) {
        let mut start = 0;
        for (i, &b) in data.iter().enumerate() {
            if self.scan.feed(b) {
                self.parser.process(&data[start..=i]);
                self.parser.callbacks_mut().clear();
                start = i + 1;
            }
        }
        self.parser.process(&data[start..]);
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let old_rows = self.parser.screen().size().0.get();
        self.parser.set_size(nz(rows), nz(cols));
        if rows <= old_rows {
            return;
        }
        let sb = self.parser.callbacks_mut();
        let pulled = sb.scrolled.min(usize::from(rows - old_rows));
        sb.scrolled -= pulled;
        if pulled == 0 || self.parser.screen().alternate_screen() {
            return;
        }
        let sb = self.parser.callbacks_mut();
        let k = pulled.min(sb.lines.len());
        let lines: Vec<Line> = sb.lines.drain(sb.lines.len() - k..).collect();
        let screen = self.parser.screen();
        let (row, col) = screen.cursor_position();
        let mut seq = String::new();
        for (i, l) in lines.iter().enumerate() {
            let _ = write!(seq, "\x1b[{};1H\x1b[m{}", pulled - k + i + 1, truncate_formatted(&l.text, cols));
        }
        let _ = write!(seq, "\x1b[{};{}H\x1b[m{}", row + 1, col + 1, screen.attributes_formatted());
        self.parser.process(seq.as_bytes());
    }

    #[cfg(test)]
    pub fn size(&self) -> (u16, u16) {
        let (rows, cols) = self.parser.screen().size();
        (cols.get(), rows.get())
    }

    pub fn snapshot(&self) -> Vec<u8> {
        let screen = self.parser.screen();
        let rows = screen.size().0.get();
        let lines = &self.parser.callbacks().lines;
        let mut out = String::with_capacity(lines.iter().map(|l| l.text.len() + 6).sum::<usize>() + 4096);
        out.push_str("\x1bc");
        if !lines.is_empty() {
            for l in lines {
                out.push_str("\x1b[m");
                out.push_str(&l.text);
                if !l.wrapped {
                    out.push_str("\r\n");
                }
            }
            if lines.back().is_some_and(|l| l.wrapped) {
                out.push_str("\r\n");
            }
            out.push_str("\x1b[m");
            for _ in 1..rows {
                out.push('\n');
            }
        }
        if screen.alternate_screen() {
            out.push_str("\x1b[?1049h");
        }
        out.push_str(&screen.contents_formatted());
        out.push_str(&screen.input_mode_formatted());
        out.push_str(&screen.attributes_formatted());
        out.into_bytes()
    }

    #[cfg(test)]
    fn scrollback_text(&self) -> Vec<String> {
        self.parser
            .callbacks()
            .lines
            .iter()
            .map(|l| vt100::capture::basic_formatted_to_plain(&l.text).collect())
            .collect()
    }

    #[cfg(test)]
    fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }
}

fn truncate_formatted(text: &str, cols: u16) -> &str {
    let mut width = 0usize;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '\x1b' {
            for (_, c) in chars.by_ref() {
                if ('@'..='~').contains(&c) && c != '[' {
                    break;
                }
            }
            continue;
        }
        width += c.width().unwrap_or(0);
        if width > usize::from(cols) {
            return &text[..i];
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replay(t: &Term, scrollback: usize) -> Term {
        let (cols, rows) = t.size();
        let mut fresh = Term::new(cols, rows, scrollback);
        fresh.process(b"garbage that the RIS must wipe\r\n\x1b[?2004h\x1b[31m");
        fresh.process(&t.snapshot());
        fresh
    }

    fn assert_same(a: &Term, b: &Term) {
        assert_eq!(a.screen().contents(), b.screen().contents(), "visible text");
        assert_eq!(a.screen().contents_formatted(), b.screen().contents_formatted(), "formatted screen");
        assert_eq!(a.screen().cursor_position(), b.screen().cursor_position(), "cursor");
        assert_eq!(a.screen().input_mode_formatted(), b.screen().input_mode_formatted(), "input modes");
        assert_eq!(a.screen().alternate_screen(), b.screen().alternate_screen(), "alternate screen");
        assert_eq!(a.scrollback_text(), b.scrollback_text(), "scrollback");
    }

    #[test]
    fn plain_scrolling_output_roundtrips() {
        let mut t = Term::new(40, 10, 1000);
        for i in 0..100 {
            t.process(format!("line {i}\r\n").as_bytes());
        }
        t.process(b"$ \x1b[1;32mprompt\x1b[0m");
        let sb = t.scrollback_text();
        assert_eq!(sb.len(), 91);
        assert_eq!(sb[0], "line 0");
        assert_same(&t, &replay(&t, 1000));
    }

    #[test]
    fn scrollback_is_capped() {
        let mut t = Term::new(20, 5, 10);
        for i in 0..50 {
            t.process(format!("{i}\r\n").as_bytes());
        }
        let sb = t.scrollback_text();
        assert_eq!(sb.len(), 10);
        assert_eq!(sb[0], "36");
    }

    #[test]
    fn colors_wide_chars_and_soft_wraps_roundtrip() {
        let mut t = Term::new(20, 6, 1000);
        t.process(b"\x1b[38;5;208mabcdefghijklmnopqrstuvwxyz\x1b[0m\r\n");
        t.process("日本語のテキスト 🍋 lemon\r\n".as_bytes());
        for i in 0..10 {
            t.process(format!("\x1b[4{}mrow {i}\x1b[0m\r\n", i % 8).as_bytes());
        }
        let r = replay(&t, 1000);
        assert_same(&t, &r);
        assert!(!t.parser.callbacks().lines[0].text.is_empty());
        assert!(t.parser.callbacks().lines[0].wrapped, "first row soft-wrapped");
        assert!(!t.parser.callbacks().lines[1].wrapped);
    }

    #[test]
    fn tui_on_alternate_screen_roundtrips() {
        let mut t = Term::new(30, 8, 1000);
        for i in 0..20 {
            t.process(format!("shell {i}\r\n").as_bytes());
        }
        t.process(b"\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?1h\x1b[2J\x1b[H");
        t.process(b"\x1b[1;1H\x1b[7m header \x1b[0m\x1b[5;3Hbody\x1b[8;1H> ");
        t.process(b"\x1b[5;3HBODY");
        t.process(b"\x1b[?25l");
        let r = replay(&t, 1000);
        assert_same(&t, &r);
        assert!(r.screen().bracketed_paste());
        assert!(r.screen().hide_cursor());
        assert!(r.screen().contents().contains("BODY"));
        let before = t.scrollback_text().len();
        for _ in 0..20 {
            t.process(b"\r\n");
        }
        assert_eq!(t.scrollback_text().len(), before);
    }

    #[test]
    fn clearing_scrollback_is_honoured() {
        let mut t = Term::new(20, 4, 100);
        for i in 0..20 {
            t.process(format!("{i}\r\n").as_bytes());
        }
        t.process(b"\x1b[H\x1b[2J\x1b[");
        t.process(b"3Jafter1\r\nafter2\r\nafter3\r\nafter4\r\nafter5\r\n");
        assert_eq!(t.scrollback_text(), vec!["after1", "after2"]);
        t.process(b"\x1bc");
        assert!(t.scrollback_text().is_empty());
        for i in 0..10 {
            t.process(format!("{i}\r\n").as_bytes());
        }
        t.process(b"\x1b[2J\x1b[J\x1b[13J\x1b[?3J");
        assert_eq!(t.scrollback_text().len(), 7);
    }

    #[test]
    fn resize_then_snapshot() {
        let mut t = Term::new(80, 24, 1000);
        for i in 0..30 {
            t.process(format!("output {i}\r\n").as_bytes());
        }
        t.resize(100, 10);
        assert_eq!(t.size(), (100, 10));
        assert_eq!(t.scrollback_text().last().map(String::as_str), Some("output 20"));
        assert_same(&t, &replay(&t, 1000));
    }

    #[test]
    fn growing_pulls_lines_back_from_the_scrollback() {
        let mut t = Term::new(40, 10, 1000);
        for i in 0..30 {
            t.process(format!("\x1b[3{}mrow {i}\x1b[m\r\n", i % 7 + 1).as_bytes());
        }
        t.process(b"$ \x1b[1mbold");
        let before = t.screen().contents();
        t.resize(40, 15);
        let rows: Vec<String> = t.screen().rows(0, 40).collect();
        assert_eq!(rows[0], "row 16");
        assert_eq!(rows[4], "row 20");
        assert_eq!(rows[5], "row 21");
        assert_eq!(rows[14], "$ bold");
        assert_eq!(t.scrollback_text().last().map(String::as_str), Some("row 15"));
        assert!(t.screen().bold(), "drawing attributes kept");
        assert_eq!(t.screen().cursor_position(), (14, 6));
        t.resize(40, 10);
        assert_eq!(t.screen().contents(), before);
        assert_eq!(t.scrollback_text().len(), 21);
        assert_same(&t, &replay(&t, 1000));
        t.process(b"\r\nxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\r\n");
        t.resize(10, 12);
        let rows: Vec<String> = t.screen().rows(0, 10).collect();
        assert_eq!(rows.len(), 12);
        assert!(rows.iter().all(|r| r.chars().count() <= 10));
    }

    #[test]
    fn truncates_formatted_text_by_width() {
        assert_eq!(truncate_formatted("\x1b[31mabc\x1b[mdef", 4), "\x1b[31mabc\x1b[md");
        assert_eq!(truncate_formatted("日本語", 5), "日本");
        assert_eq!(truncate_formatted("short", 80), "short");
    }

    #[test]
    fn empty_terminal_snapshot() {
        let t = Term::new(80, 24, 1000);
        let snap = t.snapshot();
        assert!(snap.starts_with(b"\x1bc"));
        assert_same(&t, &replay(&t, 1000));
    }
}
