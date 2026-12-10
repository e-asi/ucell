//! Lightweight interactive line editor for `cel shell`.
//! Supports UTF-8 in-line editing, command history (Up/Down), and Tab completion
//! using Unix `termios` (via `libc`, already a dependency) with a plain fallback on non-Unix.
use std::io::{self, Write};

pub(crate) enum ReadOutcome {
    Line(String),
    Interrupted,
    Jcl,
    Eof,
}

#[derive(Default)]
pub(crate) struct LineEditor {
    history: Vec<String>,
}

impl LineEditor {
    pub(crate) fn new() -> Self {
        Self { history: Vec::new() }
    }

    pub(crate) fn push_history(&mut self, line: &str) {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            return;
        }
        if self.history.last().is_some_and(|prev| prev == trimmed) {
            return;
        }
        self.history.push(trimmed.to_owned());
        if self.history.len() > 1000 {
            let excess = self.history.len() - 1000;
            self.history.drain(..excess);
        }
    }

    pub(crate) fn read_line<F>(
        &mut self,
        prompt: &str,
        complete: F,
    ) -> io::Result<ReadOutcome>
    where
        F: Fn(&str) -> Vec<String>,
    {
        #[cfg(unix)]
        {
            self.read_line_unix(prompt, complete)
        }
        #[cfg(not(unix))]
        {
            let _ = complete;
            let mut err = io::stderr().lock();
            err.write_all(prompt.as_bytes())?;
            err.flush()?;
            let mut line = String::new();
            let n = io::stdin().read_line(&mut line)?;
            if n == 0 {
                return Ok(ReadOutcome::Eof);
            }
            Ok(ReadOutcome::Line(line))
        }
    }
}

/// Pure editing buffer state (separated from terminal I/O for unit testing).
pub(crate) struct EditState {
    buf: Vec<char>,
    cursor: usize,
    history_index: Option<usize>,
    draft: Vec<char>,
}

impl EditState {
    pub(crate) fn new() -> Self {
        Self {
            buf: Vec::new(),
            cursor: 0,
            history_index: None,
            draft: Vec::new(),
        }
    }

    pub(crate) fn text(&self) -> String {
        self.buf.iter().collect()
    }


    pub(crate) fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub(crate) fn insert_char(&mut self, ch: char) {
        self.buf.insert(self.cursor, ch);
        self.cursor += 1;
    }

    pub(crate) fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        self.buf.remove(self.cursor);
        true
    }

    pub(crate) fn delete(&mut self) -> bool {
        if self.cursor >= self.buf.len() {
            return false;
        }
        self.buf.remove(self.cursor);
        true
    }

    pub(crate) fn move_left(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        true
    }

    pub(crate) fn move_right(&mut self) -> bool {
        if self.cursor >= self.buf.len() {
            return false;
        }
        self.cursor += 1;
        true
    }

    pub(crate) fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub(crate) fn move_end(&mut self) {
        self.cursor = self.buf.len();
    }

    pub(crate) fn kill_to_end(&mut self) {
        self.buf.truncate(self.cursor);
    }

    pub(crate) fn kill_to_start(&mut self) {
        self.buf.drain(..self.cursor);
        self.cursor = 0;
    }

    pub(crate) fn delete_prev_word(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let mut pos = self.cursor;
        while pos > 0 && self.buf[pos - 1].is_whitespace() {
            pos -= 1;
        }
        while pos > 0 && !self.buf[pos - 1].is_whitespace() {
            pos -= 1;
        }
        self.buf.drain(pos..self.cursor);
        self.cursor = pos;
    }

    pub(crate) fn history_prev(&mut self, history: &[String]) -> bool {
        if history.is_empty() {
            return false;
        }
        let next = match self.history_index {
            None => {
                self.draft = self.buf.clone();
                history.len() - 1
            }
            Some(0) => return false,
            Some(idx) => idx - 1,
        };
        self.history_index = Some(next);
        self.buf = history[next].chars().collect();
        self.cursor = self.buf.len();
        true
    }

    pub(crate) fn history_next(&mut self, history: &[String]) -> bool {
        let Some(idx) = self.history_index else {
            return false;
        };
        if idx + 1 >= history.len() {
            self.history_index = None;
            self.buf = std::mem::take(&mut self.draft);
            self.cursor = self.buf.len();
        } else {
            let next = idx + 1;
            self.history_index = Some(next);
            self.buf = history[next].chars().collect();
            self.cursor = self.buf.len();
        }
        true
    }

    /// Returns `(token_start_char_idx, token_string)` immediately before the cursor.
    pub(crate) fn completion_token(&self) -> (usize, String) {
        let mut start = self.cursor;
        while start > 0 && is_completion_char(self.buf[start - 1]) {
            start -= 1;
        }
        let token: String = self.buf[start..self.cursor].iter().collect();
        (start, token)
    }

    /// Applies Tab completion. Returns `Some(candidates)` if multiple candidates
    /// remain and should be displayed to the user.
    pub(crate) fn apply_completion<F>(&mut self, complete: &F) -> Option<Vec<String>>
    where
        F: Fn(&str) -> Vec<String>,
    {
        let (start, token) = self.completion_token();
        let candidates = complete(&token);
        if candidates.is_empty() {
            return None;
        }
        if candidates.len() == 1 {
            self.replace_range(start, self.cursor, &candidates[0]);
            return None;
        }
        let lcp = longest_common_prefix(&candidates);
        if lcp.len() > token.len() {
            self.replace_range(start, self.cursor, &lcp);
            return None;
        }
        Some(candidates)
    }

    fn replace_range(&mut self, start: usize, end: usize, replacement: &str) {
        let chars: Vec<char> = replacement.chars().collect();
        let new_cursor = start + chars.len();
        self.buf.splice(start..end, chars);
        self.cursor = new_cursor;
    }
}

fn is_completion_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':')
}

fn longest_common_prefix(items: &[String]) -> String {
    let Some(first) = items.first() else {
        return String::new();
    };
    let mut prefix: Vec<char> = first.chars().collect();
    for item in &items[1..] {
        let mut matched = 0;
        for (a, b) in prefix.iter().zip(item.chars()) {
            if *a == b {
                matched += 1;
            } else {
                break;
            }
        }
        prefix.truncate(matched);
        if prefix.is_empty() {
            break;
        }
    }
    prefix.into_iter().collect()
}

fn char_display_width(c: char) -> usize {
    let cp = c as u32;
    if cp < 0x20 || cp == 0x7f {
        0
    } else if (0x1100..=0x115f).contains(&cp)
        || (0x2e80..=0xa4cf).contains(&cp)
        || (0xac00..=0xd7a3).contains(&cp)
        || (0xf900..=0xfaff).contains(&cp)
        || (0xfe10..=0xfe19).contains(&cp)
        || (0xfe30..=0xfe6f).contains(&cp)
        || (0xff00..=0xff60).contains(&cp)
        || (0xffe0..=0xffe6).contains(&cp)
        || (0x20000..=0x2fffd).contains(&cp)
        || (0x30000..=0x3fffd).contains(&cp)
    {
        2
    } else {
        1
    }
}

fn str_display_width(s: &str) -> usize {
    s.chars().map(char_display_width).sum()
}

#[cfg(unix)]
pub(crate) use unix::{RawModeGuard, poll_raw_byte};
#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::io::AsRawFd;

    pub(crate) struct RawModeGuard {
        fd: libc::c_int,
        original: libc::termios,
    }

    impl RawModeGuard {
        pub(crate) fn enter(fd: libc::c_int) -> io::Result<Self> {
            unsafe {
                let mut orig: libc::termios = std::mem::zeroed();
                if libc::tcgetattr(fd, &mut orig) != 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut raw = orig;
                raw.c_iflag &= !(libc::BRKINT | libc::ICRNL | libc::INPCK | libc::ISTRIP | libc::IXON);
                raw.c_cflag |= libc::CS8;
                raw.c_lflag &= !(libc::ECHO | libc::ICANON | libc::IEXTEN | libc::ISIG);
                raw.c_cc[libc::VMIN] = 1;
                raw.c_cc[libc::VTIME] = 0;
                if libc::tcsetattr(fd, libc::TCSAFLUSH, &raw) != 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self { fd, original: orig })
            }
        }
    }

    impl Drop for RawModeGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = libc::tcsetattr(self.fd, libc::TCSAFLUSH, &self.original);
            }
        }
    }

    /// Poll `fd` for up to `timeout_ms` ms and read a single byte if available.
    pub(crate) fn poll_raw_byte(fd: libc::c_int, timeout_ms: i32) -> io::Result<Option<u8>> {
        let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                return Ok(None);
            }
            return Err(err);
        }
        if rc == 0 || (pfd.revents & libc::POLLIN) == 0 {
            return Ok(None);
        }
        read_byte(fd)
    }

    fn read_byte(fd: libc::c_int) -> io::Result<Option<u8>> {
        let mut b = 0u8;
        loop {
            let n = unsafe { libc::read(fd, (&mut b as *mut u8).cast(), 1) };
            if n == 1 {
                return Ok(Some(b));
            }
            if n == 0 {
                return Ok(None);
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
    }

    fn read_utf8_char(fd: libc::c_int, first: u8) -> io::Result<Option<char>> {
        let len = if first & 0x80 == 0 {
            1
        } else if first & 0xe0 == 0xc0 {
            2
        } else if first & 0xf0 == 0xe0 {
            3
        } else if first & 0xf8 == 0xf0 {
            4
        } else {
            return Ok(None);
        };
        let mut bytes = [0u8; 4];
        bytes[0] = first;
        for slot in bytes.iter_mut().take(len).skip(1) {
            let Some(next) = read_byte(fd)? else {
                return Ok(None);
            };
            *slot = next;
        }
        Ok(std::str::from_utf8(&bytes[..len]).ok().and_then(|s| s.chars().next()))
    }

    fn redraw(err: &mut impl Write, prompt: &str, state: &EditState) -> io::Result<()> {
        let text = state.text();
        let prompt_cols = str_display_width(prompt);
        let cursor_cols: usize = state.buf[..state.cursor].iter().copied().map(char_display_width).sum();
        let target_col = prompt_cols + cursor_cols;
        write!(err, "\r\x1b[2K{prompt}{text}")?;
        if target_col == 0 {
            write!(err, "\r")?;
        } else {
            write!(err, "\r\x1b[{target_col}C")?;
        }
        err.flush()
    }

    fn print_candidates(err: &mut impl Write, candidates: &[String]) -> io::Result<()> {
        write!(err, "\r\n")?;
        let max_show = 40usize;
        let shown = candidates.len().min(max_show);
        for (i, item) in candidates.iter().take(shown).enumerate() {
            if i > 0 {
                write!(err, "  ")?;
            }
            write!(err, "{item}")?;
        }
        if candidates.len() > max_show {
            write!(err, "  ... (+{})", candidates.len() - max_show)?;
        }
        write!(err, "\r\n")?;
        err.flush()
    }

    impl LineEditor {
        pub(super) fn read_line_unix<F>(
            &mut self,
            prompt: &str,
            complete: F,
        ) -> io::Result<ReadOutcome>
        where
            F: Fn(&str) -> Vec<String>,
        {
            let stdin_fd = io::stdin().as_raw_fd();
            let Ok(_guard) = RawModeGuard::enter(stdin_fd) else {
                let mut err = io::stderr().lock();
                err.write_all(prompt.as_bytes())?;
                err.flush()?;
                let mut line = String::new();
                let n = io::stdin().read_line(&mut line)?;
                return Ok(if n == 0 { ReadOutcome::Eof } else { ReadOutcome::Line(line) });
            };
            let mut state = EditState::new();
            let mut err = io::stderr().lock();
            redraw(&mut err, prompt, &state)?;
            loop {
                let Some(b) = read_byte(stdin_fd)? else {
                    write!(err, "\r\n")?;
                    err.flush()?;
                    return Ok(ReadOutcome::Eof);
                };
                match b {
                    b'\r' | b'\n' => {
                        write!(err, "\r\n")?;
                        err.flush()?;
                        let mut line = state.text();
                        line.push('\n');
                        return Ok(ReadOutcome::Line(line));
                    }
                    0x03 => {
                        // Ctrl-C
                        write!(err, "^C\r\n")?;
                        err.flush()?;
                        return Ok(ReadOutcome::Interrupted);
                    }
                    0x07 => {
                        // Ctrl-G (Erlang-style JCL user switch)
                        write!(err, "^G\r\n")?;
                        err.flush()?;
                        return Ok(ReadOutcome::Jcl);
                    }
                    0x04 => {
                        // Ctrl-D
                        if state.is_empty() {
                            write!(err, "\r\n")?;
                            err.flush()?;
                            return Ok(ReadOutcome::Eof);
                        }
                        if state.delete() {
                            redraw(&mut err, prompt, &state)?;
                        }
                    }
                    b'\t' => {
                        if let Some(candidates) = state.apply_completion(&complete) {
                            print_candidates(&mut err, &candidates)?;
                        }
                        redraw(&mut err, prompt, &state)?;
                    }
                    0x7f | 0x08 => {
                        if state.backspace() {
                            redraw(&mut err, prompt, &state)?;
                        }
                    }
                    0x01 => {
                        state.move_home();
                        redraw(&mut err, prompt, &state)?;
                    }
                    0x05 => {
                        state.move_end();
                        redraw(&mut err, prompt, &state)?;
                    }
                    0x0b => {
                        state.kill_to_end();
                        redraw(&mut err, prompt, &state)?;
                    }
                    0x15 => {
                        state.kill_to_start();
                        redraw(&mut err, prompt, &state)?;
                    }
                    0x17 => {
                        state.delete_prev_word();
                        redraw(&mut err, prompt, &state)?;
                    }
                    0x0c => {
                        // Ctrl-L clear screen
                        write!(err, "\x1b[2J\x1b[H")?;
                        redraw(&mut err, prompt, &state)?;
                    }
                    0x10 => {
                        // Ctrl-P previous history
                        if state.history_prev(&self.history) {
                            redraw(&mut err, prompt, &state)?;
                        }
                    }
                    0x0e => {
                        // Ctrl-N next history
                        if state.history_next(&self.history) {
                            redraw(&mut err, prompt, &state)?;
                        }
                    }
                    0x1b => {
                        let Some(next) = read_byte(stdin_fd)? else {
                            continue;
                        };
                        if next == b'[' {
                            let Some(code) = read_byte(stdin_fd)? else {
                                continue;
                            };
                            match code {
                                b'A' => {
                                    if state.history_prev(&self.history) {
                                        redraw(&mut err, prompt, &state)?;
                                    }
                                }
                                b'B' => {
                                    if state.history_next(&self.history) {
                                        redraw(&mut err, prompt, &state)?;
                                    }
                                }
                                b'C' => {
                                    if state.move_right() {
                                        redraw(&mut err, prompt, &state)?;
                                    }
                                }
                                b'D' => {
                                    if state.move_left() {
                                        redraw(&mut err, prompt, &state)?;
                                    }
                                }
                                b'H' => {
                                    state.move_home();
                                    redraw(&mut err, prompt, &state)?;
                                }
                                b'F' => {
                                    state.move_end();
                                    redraw(&mut err, prompt, &state)?;
                                }
                                b'1'..=b'9' => {
                                    let mut tilde = read_byte(stdin_fd)?;
                                    // Handle extended sequences like \x1b[1;5C
                                    while let Some(ch) = tilde {
                                        if ch == b'~' || ch.is_ascii_alphabetic() {
                                            break;
                                        }
                                        tilde = read_byte(stdin_fd)?;
                                    }
                                    match (code, tilde) {
                                        (b'1' | b'7', Some(b'~')) => {
                                            state.move_home();
                                            redraw(&mut err, prompt, &state)?;
                                        }
                                        (b'4' | b'8', Some(b'~')) => {
                                            state.move_end();
                                            redraw(&mut err, prompt, &state)?;
                                        }
                                        (b'3', Some(b'~')) => {
                                            if state.delete() {
                                                redraw(&mut err, prompt, &state)?;
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                _ => {}
                            }
                        } else if next == b'O' {
                            if let Some(code) = read_byte(stdin_fd)? {
                                match code {
                                    b'H' => {
                                        state.move_home();
                                        redraw(&mut err, prompt, &state)?;
                                    }
                                    b'F' => {
                                        state.move_end();
                                        redraw(&mut err, prompt, &state)?;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    byte if byte >= 0x20 => {
                        if let Some(ch) = read_utf8_char(stdin_fd, byte)? {
                            state.insert_char(ch);
                            redraw(&mut err, prompt, &state)?;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_state_history_and_inline_editing() {
        let mut editor = LineEditor::new();
        editor.push_history("[1, 2, 3].");
        editor.push_history("#{1 => 2}.");
        let mut state = EditState::new();
        for ch in "abc".chars() {
            state.insert_char(ch);
        }
        assert!(state.history_prev(&editor.history));
        assert_eq!(state.text(), "#{1 => 2}.");
        assert!(state.history_prev(&editor.history));
        assert_eq!(state.text(), "[1, 2, 3].");
        // Edit previous history line in place
        state.move_left();
        state.move_left();
        state.insert_char(',');
        state.insert_char(' ');
        state.insert_char('4');
        assert_eq!(state.text(), "[1, 2, 3, 4].");
        // Return to draft
        assert!(state.history_next(&editor.history));
        assert_eq!(state.text(), "#{1 => 2}.");
        assert!(state.history_next(&editor.history));
        assert_eq!(state.text(), "abc");
    }

    #[test]
    fn edit_state_tab_completion_expands_common_prefix_and_lists_candidates() {
        let mut state = EditState::new();
        for ch in "std.ma".chars() {
            state.insert_char(ch);
        }
        let complete = |tok: &str| -> Vec<String> {
            ["std.maps", "std.math"]
                .into_iter()
                .filter(|s| s.starts_with(tok))
                .map(str::to_owned)
                .collect()
        };
        // Already at longest common prefix "std.ma", returns candidates
        let shown = state.apply_completion(&complete).unwrap();
        assert_eq!(shown, vec!["std.maps", "std.math"]);
        // Type 't' -> unique match "std.math"
        state.insert_char('t');
        assert!(state.apply_completion(&complete).is_none());
        assert_eq!(state.text(), "std.math");
    }
}
