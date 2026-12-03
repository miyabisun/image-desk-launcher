//! A program the launcher runs (uv, ComfyUI's Python) with every process it starts: they are
//! stopped together, so that none is left behind. On Unix they are a process group, sent
//! SIGTERM to stop and SIGKILL to kill, and on Linux the program ends with the launcher; on
//! Windows a job object, ended at once, which also keeps their console windows hidden and ends
//! them with the launcher.

use std::{
    ffi::OsString,
    io,
    process::{ChildStderr, ChildStdout, Command, ExitStatus, Stdio},
};

use super::plan::Run;

/// A program running, with the processes it started.
pub struct Process {
    #[cfg(unix)]
    child: std::process::Child,
    #[cfg(windows)]
    child: Box<dyn process_wrap::std::ChildWrapper>,
    /// How it ended, once it has: nothing is signalled after, as its id may be another's then.
    ended: Option<ExitStatus>,
}

impl Process {
    /// Starts `run`, with what it writes out to read from, in an environment of the user's
    /// without the variables that would make Python, pip or uv do other than asked.
    ///
    /// # Errors
    ///
    /// When it cannot be started.
    pub fn spawn(run: &Run) -> io::Result<(Self, ChildStdout, ChildStderr)> {
        let mut command = Command::new(&run.program);
        command
            .args(&run.args)
            .current_dir(&run.dir)
            .env_clear()
            .envs(inherited(std::env::vars_os()))
            .envs(run.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut process = Self::start(command)?;
        let missing = || io::Error::other("the output of the process cannot be read");
        let stdout = process.stdout().ok_or_else(missing)?;
        let stderr = process.stderr().ok_or_else(missing)?;
        Ok((process, stdout, stderr))
    }

    /// The id of the program's process.
    #[must_use]
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// How it ended, once it has. What it started and left running is ended with it.
    ///
    /// # Errors
    ///
    /// When the system cannot tell.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.ended.is_none() {
            let status = self.child.try_wait()?;
            if status.is_some() {
                // at once: its id stays its own for this while
                self.signal_kill();
                self.ended = status;
            }
        }
        Ok(self.ended)
    }

    /// Asks it and the processes it started to end: SIGTERM on Unix, at once on Windows.
    pub fn stop(&mut self) {
        if self.ended.is_none() {
            self.signal_stop();
        }
    }

    /// Ends it and the processes it started at once.
    pub fn kill(&mut self) {
        if self.ended.is_none() {
            self.signal_kill();
        }
    }
}

#[cfg(unix)]
impl Process {
    fn start(mut command: Command) -> io::Result<Self> {
        use std::os::unix::process::CommandExt as _;

        // its own group, led by it, which the processes it starts join
        command.process_group(0);
        #[cfg(target_os = "linux")]
        {
            let launcher = std::process::id();
            // SAFETY: between fork and exec, only prctl and getppid are called, which are
            // async-signal-safe and touch no memory of the parent.
            unsafe {
                command.pre_exec(move || {
                    // It ends with the launcher, however the launcher ends, as a job does on
                    // Windows. Linux sends the signal when the thread that started it ends: a
                    // program is started from a thread that lasts as long as it is to run.
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    // the launcher ended before that was set
                    if u32::try_from(libc::getppid()).ok() != Some(launcher) {
                        return Err(io::Error::other("the launcher has ended"));
                    }
                    Ok(())
                });
            }
        }
        Ok(Self {
            child: command.spawn()?,
            ended: None,
        })
    }

    fn stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    fn stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    fn signal_stop(&self) {
        self.signal(libc::SIGTERM);
    }

    fn signal_kill(&self) {
        self.signal(libc::SIGKILL);
    }

    fn signal(&self, signal: libc::c_int) {
        let Ok(group) = libc::pid_t::try_from(self.child.id()) else {
            return;
        };
        // SAFETY: killpg only sends a signal, to the group the child leads; a group that is
        // gone makes it fail with ESRCH, which is nothing to act on.
        unsafe {
            libc::killpg(group, signal);
        }
    }

    fn reap(&mut self) {
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
impl Process {
    fn start(command: Command) -> io::Result<Self> {
        use process_wrap::std::{CommandWrap, CreationFlags, JobObject, KillOnDrop};

        /// No console window for a console program started by the launcher, which has none.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = CommandWrap::from(command);
        command
            .wrap(CreationFlags(CREATE_NO_WINDOW))
            .wrap(JobObject)
            .wrap(KillOnDrop);
        Ok(Self {
            child: command.spawn()?,
            ended: None,
        })
    }

    fn stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout().take()
    }

    fn stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr().take()
    }

    /// A job is ended at once: Windows has no polite stop for a program without a window.
    fn signal_stop(&mut self) {
        self.signal_kill();
    }

    fn signal_kill(&mut self) {
        let _ = self.child.start_kill();
    }

    fn reap(&mut self) {
        let _ = self.child.wait();
    }
}

impl Drop for Process {
    /// Nothing it started outlives it.
    fn drop(&mut self) {
        if self.ended.is_none() {
            self.signal_kill();
            self.reap();
        }
    }
}

/// The variables of the environment `vars` a program the launcher runs keeps: all but those of
/// Python, pip, uv and conda, which would make them use other places or settings than given.
pub fn inherited(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    vars.into_iter()
        .filter(|(key, _)| {
            // Windows does not tell the case of a variable's name apart
            let key = key.to_string_lossy().to_ascii_uppercase();
            !(key.starts_with("PYTHON")
                || key.starts_with("PIP_")
                || key.starts_with("UV_")
                || key.starts_with("CONDA_")
                || key == "VIRTUAL_ENV")
        })
        .collect()
}

/// How a program ended, as the window says it.
#[must_use]
pub fn describe(status: ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;

        if let Some(signal) = status.signal() {
            return format!("シグナル {signal} で終了");
        }
    }
    match status.code() {
        // a Windows status such as 0xC0000005 is read best in hexadecimal
        Some(code) if code < 0 => format!("終了コード 0x{code:08X}"),
        Some(code) => format!("終了コード {code}"),
        None => "終了".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variables_of_python_pip_uv_and_conda_are_left_out() {
        let vars = [
            ("PATH", "/usr/bin"),
            ("HOME", "/home/one"),
            ("HTTPS_PROXY", "http://proxy:3128"),
            ("PYTHONPATH", "/elsewhere"),
            ("PythonHome", "/elsewhere"),
            ("PYTHONUTF8", "1"),
            ("VIRTUAL_ENV", "/home/one/.venv"),
            ("CONDA_PREFIX", "/opt/conda"),
            ("PIP_INDEX_URL", "https://mirror"),
            ("UV_INDEX_URL", "https://mirror"),
            ("uv_cache_dir", "/tmp"),
            ("UVX", "kept: not a variable of uv"),
        ]
        .map(|(key, value)| (OsString::from(key), OsString::from(value)));
        let kept: Vec<_> = inherited(vars)
            .into_iter()
            .map(|(key, _)| key.into_string().unwrap())
            .collect();
        assert_eq!(kept, ["PATH", "HOME", "HTTPS_PROXY", "UVX"]);
    }

    #[cfg(unix)]
    #[test]
    fn an_end_is_told_by_its_code_or_its_signal() {
        use std::os::unix::process::ExitStatusExt as _;

        assert_eq!(describe(ExitStatus::from_raw(1 << 8)), "終了コード 1");
        assert_eq!(describe(ExitStatus::from_raw(0)), "終了コード 0");
        assert_eq!(describe(ExitStatus::from_raw(9)), "シグナル 9 で終了");
    }

    /// As a job object does on Windows: a launcher that ends however it ends leaves no uv or
    /// ComfyUI behind.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_ends_once_what_started_it_has_ended() {
        let run = Run {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "sleep 300".into()],
            dir: std::env::temp_dir(),
            env: Vec::new(),
        };
        // started by a thread that ends, without stopping it
        let pid = std::thread::spawn(move || {
            let (process, _, _) = Process::spawn(&run).unwrap();
            let pid = libc::pid_t::try_from(process.id()).unwrap();
            std::mem::forget(process);
            pid
        })
        .join()
        .unwrap();
        let begun = std::time::Instant::now();
        let mut status = 0;
        // SAFETY: waits for the child started above, which is this process's own.
        while unsafe { libc::waitpid(pid, &raw mut status, libc::WNOHANG) } == 0 {
            assert!(begun.elapsed().as_secs() < 5, "it is still running");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(libc::WIFSIGNALED(status), "{status}");
        assert_eq!(libc::WTERMSIG(status), libc::SIGKILL);
    }
}
