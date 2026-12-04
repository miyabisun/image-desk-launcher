//! A program the launcher starts and watches (ComfyUI, the server, uv): spawned so that it and
//! all it starts are stopped together (`process`), what it writes out read line by line
//! (`lines`), and, once started, asked whether it answers and watched until it ends (`run`).

pub mod lines;
pub mod process;
pub mod run;

use std::{ffi::OsString, path::PathBuf, sync::Arc};

/// What a program started tells the window, from any thread.
pub type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// A program to run: what, with what, where, with which variables added to the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub dir: PathBuf,
    pub env: Vec<(OsString, OsString)>,
}

/// A program as the launcher starts it to answer on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub run: Run,
    /// Where it answers.
    pub url: String,
    /// What is asked until it answers, to know it is ready.
    pub probe: String,
    /// What it writes out is kept here.
    pub log: PathBuf,
    /// The folders made before it starts.
    pub folders: Vec<PathBuf>,
    /// The files written before it starts.
    pub files: Vec<(PathBuf, String)>,
}

/// What a program started tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A line it wrote out.
    Log(String),
    /// It answers.
    Answered,
    /// It ended.
    Exited(Exit),
}

/// How a program ended: in a few words, and the last error it wrote when it ended failing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub how: String,
    pub last: Option<String>,
}

impl Exit {
    /// The end told as `how`, of a program that ended with `code` (none for a signal), whose
    /// last line written as an error was `last_error`: that line is kept when it failed.
    #[must_use]
    pub fn of(how: String, code: Option<i32>, last_error: Option<String>) -> Self {
        let failed = code.is_some_and(|code| code != 0);
        Self {
            how,
            last: last_error.filter(|_| failed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_error_is_kept_of_a_program_that_failed_alone() {
        let last = || Some("image-desk: 127.0.0.1:5020: Address already in use".to_owned());
        assert_eq!(
            Exit::of("終了コード 1".to_owned(), Some(1), last()).last,
            last()
        );
        for (how, code) in [("終了コード 0", Some(0)), ("シグナル 9 で終了", None)] {
            assert_eq!(
                Exit::of(how.to_owned(), code, last()),
                Exit {
                    how: how.to_owned(),
                    last: None
                },
                "{how}: what it wrote last says nothing of why"
            );
        }
    }
}
