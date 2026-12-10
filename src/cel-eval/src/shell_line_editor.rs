//! Cross-platform terminal editing for an entire Cel Shell submission.
use rustyline::completion::Completer;
use rustyline::config::Behavior;
use rustyline::error::ReadlineError;
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::history::{History, MemHistory};
use rustyline::validate::{ValidationContext, ValidationResult, Validator};
use rustyline::{CompletionType, Config, Context, Editor, Helper};
use std::io;
use std::sync::{Arc, Mutex};

pub(crate) enum ReadOutcome {
    Line(String),
    Interrupted,
    Jcl(String),
    Eof,
}

pub(crate) struct LineEditor {
    config: Config,
    history: MemHistory,
}

impl LineEditor {
    pub(crate) fn supports_editing() -> bool {
        // Rustyline uses plain reads on these terminals and ignores the initial draft.
        // Route them through the Shell's own line reader to retain partial requests.
        !std::env::var("TERM").is_ok_and(|term| {
            ["dumb", "cons25", "emacs"]
                .iter()
                .any(|name| term.eq_ignore_ascii_case(name))
        })
    }

    pub(crate) fn new() -> Self {
        let config = Config::builder()
            .max_history_size(1000)
            .expect("valid in-memory history size")
            .behavior(Behavior::PreferTerm)
            .completion_type(CompletionType::List)
            .completion_show_all_if_ambiguous(true)
            .build();
        let history = MemHistory::with_config(&config);
        Self { config, history }
    }

    pub(crate) fn push_history(&mut self, source: &str) {
        // History retains complete submissions, including those that fail to evaluate.
        let _ = self.history.add(source.trim_end_matches(['\r', '\n']));
    }

    pub(crate) fn read_line(
        &mut self,
        prompt: &str,
        initial: &str,
        candidates: impl Fn(&str) -> Vec<String>,
        is_complete: impl Fn(&str) -> bool,
    ) -> io::Result<ReadOutcome> {
        // The callbacks borrow the current session for this read. Transfer the history
        // in and out without copying it or keeping a borrow across evaluation.
        let mut editor = Editor::with_history(self.config.clone(), MemHistory::new())
            .map_err(io::Error::other)?;
        std::mem::swap(editor.history_mut(), &mut self.history);
        let job_control = Arc::new(Mutex::new(None));
        editor.bind_sequence(
            rustyline::KeyEvent::ctrl('G'),
            rustyline::EventHandler::Conditional(Box::new(JobControlKey(Arc::clone(&job_control)))),
        );
        editor.set_helper(Some(ShellHelper {
            candidates: &candidates,
            is_complete: &is_complete,
        }));
        let result = editor.readline_with_initial(prompt, (initial, ""));
        std::mem::swap(editor.history_mut(), &mut self.history);
        match result {
            Ok(mut source) => {
                source.push('\n');
                Ok(ReadOutcome::Line(source))
            }
            Err(ReadlineError::Interrupted) => Ok(match job_control.lock().unwrap().take() {
                Some(draft) => ReadOutcome::Jcl(draft),
                None => ReadOutcome::Interrupted,
            }),
            Err(ReadlineError::Eof) => Ok(ReadOutcome::Eof),
            Err(ReadlineError::Io(error)) => Err(error),
            Err(error) => Err(io::Error::other(error)),
        }
    }
}

// Leave raw editing before the job-control prompt reads stdin. Ctrl+C uses
// rustyline's normal interrupt path and leaves no draft to resume.
struct JobControlKey(Arc<Mutex<Option<String>>>);

impl rustyline::ConditionalEventHandler for JobControlKey {
    fn handle(
        &self,
        _: &rustyline::Event,
        _: rustyline::RepeatCount,
        _: bool,
        ctx: &rustyline::EventContext<'_>,
    ) -> Option<rustyline::Cmd> {
        *self.0.lock().unwrap() = Some(ctx.line().to_owned());
        Some(rustyline::Cmd::Interrupt)
    }
}

struct ShellHelper<'a> {
    candidates: &'a dyn Fn(&str) -> Vec<String>,
    is_complete: &'a dyn Fn(&str) -> bool,
}

impl Helper for ShellHelper<'_> {}
impl Highlighter for ShellHelper<'_> {}
impl Hinter for ShellHelper<'_> {
    type Hint = String;
}

impl Completer for ShellHelper<'_> {
    type Candidate = String;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<String>)> {
        let prefix = &line[..pos];
        Ok((
            crate::shell::completion_start(prefix),
            (self.candidates)(prefix),
        ))
    }
}

impl Validator for ShellHelper<'_> {
    fn validate(&self, ctx: &mut ValidationContext<'_>) -> rustyline::Result<ValidationResult> {
        Ok(if (self.is_complete)(ctx.input()) {
            ValidationResult::Valid(None)
        } else {
            ValidationResult::Incomplete
        })
    }
}

#[cfg(unix)]
pub(crate) use unix::{RawModeGuard, poll_raw_byte};
#[cfg(unix)]
mod unix {
    use std::io;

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

}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyline::history::SearchDirection;

    #[test]
    fn history_keeps_the_whole_request_as_one_editable_entry() {
        let mut editor = LineEditor::new();
        editor.push_history("twice(x: i64): i64 ->\n  x * 2.\r\n");
        editor.push_history("twice(x: i64): i64 ->\n  x * 2.\n");
        assert_eq!(editor.history.len(), 1);
        let entry = editor
            .history
            .get(0, SearchDirection::Forward)
            .unwrap()
            .unwrap();
        assert_eq!(entry.entry, "twice(x: i64): i64 ->\n  x * 2.");
    }

    #[test]
    fn completion_preserves_the_multiline_context_and_only_replaces_the_token() {
        let expected_prefix = "name = \"你好\",\n  std.table:loo";
        let candidates = |prefix: &str| {
            assert_eq!(prefix, expected_prefix);
            vec!["std.table:lookup".to_owned()]
        };
        let helper = ShellHelper {
            candidates: &candidates,
            is_complete: &|_| true,
        };
        let history = MemHistory::new();
        let line = format!("{expected_prefix}(t, k).");
        let (offset, items) = helper
            .complete(&line, expected_prefix.len(), &Context::new(&history))
            .unwrap();
        assert_eq!(&line[offset..expected_prefix.len()], "std.table:loo");
        assert_eq!(items, ["std.table:lookup"]);
    }
}
