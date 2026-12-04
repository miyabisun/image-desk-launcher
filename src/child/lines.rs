//! What uv and ComfyUI write out, as the lines the window shows: a line a progress bar redraws
//! with carriage returns shows what a terminal would leave of it, and the window keeps the last
//! lines alone.

use std::{
    collections::VecDeque,
    io::{BufRead as _, BufReader, Read},
};

/// The line a terminal would leave of `raw`, one line read up to its newline: the text after
/// its last carriage return, without the line ending and the escapes a terminal takes (colours,
/// titles, links).
#[must_use]
pub fn shown(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let text = text.trim_end_matches(['\n', '\r']);
    plain(text.rsplit('\r').next().unwrap_or_default())
        .trim_end()
        .to_owned()
}

/// `text` without its escape sequences: CSI (ESC [ … a letter), OSC (ESC ] … BEL or ESC \) and
/// any other ESC with the character after it.
fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' || (c == '\x1b' && chars.next().is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    plain
}

/// Reads `output` up to its end, giving `each` every line as it is shown.
pub fn read(output: impl Read, mut each: impl FnMut(String)) {
    let mut reader = BufReader::new(output);
    let mut raw = Vec::new();
    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw) {
            Ok(0) | Err(_) => break,
            Ok(_) => each(shown(&raw)),
        }
    }
}

/// The last lines, at most so many.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tail {
    lines: VecDeque<String>,
    most: usize,
}

impl Tail {
    #[must_use]
    pub fn new(most: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            most,
        }
    }

    /// Adds a line, letting the oldest go when there are too many.
    pub fn push(&mut self, line: String) {
        self.lines.push_back(line);
        while self.lines.len() > self.most {
            self.lines.pop_front();
        }
    }

    /// Adds a line while the user reads the lines before it: none is let go, so that what
    /// they read stays where it is, until there are four times as many as are kept.
    pub fn hold(&mut self, line: String) {
        self.lines.push_back(line);
        while self.lines.len() > self.most * 4 {
            self.lines.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_loses_its_ending_and_keeps_what_follows_its_last_carriage_return() {
        assert_eq!(
            shown(b"Resolved 30 packages in 2.1s\n"),
            "Resolved 30 packages in 2.1s"
        );
        assert_eq!(shown(b"Starting server\r\n"), "Starting server", "Windows");
        assert_eq!(
            shown(b" 10%|#   | 1/10\r 50%|#####   | 5/10\r100%|##########| 10/10\n"),
            "100%|##########| 10/10"
        );
        assert_eq!(shown(b"no newline at the end"), "no newline at the end");
        assert_eq!(shown(b"\n"), "");
        assert_eq!(
            shown(b"caf\xc3\xa9 \xff\n"),
            "café \u{fffd}",
            "bad bytes are replaced"
        );
    }

    #[test]
    fn the_colours_and_titles_a_terminal_would_take_are_left_out() {
        assert_eq!(
            shown(b"\x1b[32m[INFO]\x1b[0m Starting server\n"),
            "[INFO] Starting server"
        );
        assert_eq!(
            shown(b"\x1b[1;31mred\x1b[0m and \x1b[?25lplain\n"),
            "red and plain"
        );
        assert_eq!(shown(b"\x1b]0;a title\x07text\n"), "text");
        assert_eq!(
            shown(b"\x1b]8;;https://x\x1b\\link\x1b]8;;\x1b\\\n"),
            "link"
        );
        assert_eq!(shown(b"[brackets] stay\n"), "[brackets] stay");
    }

    #[test]
    fn every_line_written_is_read_to_the_end() {
        let mut lines = Vec::new();
        read(&b"one\r\ntwo\n\n50%\r100%\nlast"[..], |line| {
            lines.push(line);
        });
        assert_eq!(lines, ["one", "two", "", "100%", "last"]);
    }

    #[test]
    fn the_tail_keeps_the_last_lines() {
        let mut tail = Tail::new(3);
        assert!(tail.is_empty());
        for line in ["one", "two", "three", "four"] {
            tail.push(line.to_owned());
        }
        assert_eq!(tail.iter().collect::<Vec<_>>(), ["two", "three", "four"]);
        tail.clear();
        assert!(tail.is_empty());
    }

    #[test]
    fn lines_looked_at_are_held_until_the_end_is_followed_again() {
        let mut tail = Tail::new(3);
        for line in ["one", "two", "three", "four"] {
            tail.hold(line.to_owned());
        }
        assert_eq!(
            tail.iter().collect::<Vec<_>>(),
            ["one", "two", "three", "four"],
            "none let go while the user reads them"
        );
        tail.push("five".to_owned());
        assert_eq!(tail.iter().collect::<Vec<_>>(), ["three", "four", "five"]);

        let mut tail = Tail::new(2);
        for line in 0..20 {
            tail.hold(line.to_string());
        }
        assert_eq!(
            tail.iter().collect::<Vec<_>>(),
            ["12", "13", "14", "15", "16", "17", "18", "19"],
            "at most four times as many"
        );
    }
}
