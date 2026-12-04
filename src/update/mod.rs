//! Installing and updating the server and updating the launcher, each from the releases of its
//! own repository: which release of each is the latest and what of it this system takes
//! (`release`), the archives fetched and checked (`fetch`), where the update stands
//! (`updater`), and how the files take the place of the running ones, step by step with a record
//! kept so that an update cut off is put back or finished at the next start (`swap`).

pub mod fetch;
pub mod release;
pub mod swap;
pub mod updater;

use std::{path::Path, process::Command, sync::Arc};

/// What a fetch of an update tells the window, from any thread.
pub type Tell = Arc<dyn Fn(updater::Event) + Send + Sync>;

/// Starts the launcher at `launcher` on its own, so that it goes on once this one has ended:
/// out of the process group of this one on Unix, and out of its job object on Windows when the
/// job lets it.
///
/// # Errors
///
/// When it cannot be started.
pub fn relaunch(launcher: &Path) -> Result<(), String> {
    let command = || {
        let mut command = Command::new(launcher);
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let mut away = command();
        away.creation_flags(CREATE_BREAKAWAY_FROM_JOB);
        // a job that does not let a process out refuses the flag: then it is started within it
        if away.spawn().is_ok() {
            return Ok(());
        }
    }
    command()
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("{}: {error}", launcher.display()))
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    #[test]
    fn a_launcher_started_again_runs_on_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = dir.path().join("image-desk-launcher");
        let mark = dir.path().join("started");
        std::fs::write(
            &launcher,
            format!("#!/bin/sh\nps -o pgid= -p $$ > '{}'\n", mark.display()),
        )
        .unwrap();
        let mut permissions = std::fs::metadata(&launcher).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        std::fs::set_permissions(&launcher, permissions).unwrap();
        relaunch(&launcher).unwrap();
        let begun = std::time::Instant::now();
        while std::fs::read_to_string(&mark).map_or(true, |text| text.trim().is_empty()) {
            assert!(begun.elapsed().as_secs() < 10, "it started");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let group: i32 = std::fs::read_to_string(&mark)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // SAFETY: getpgrp only asks the group of this process.
        assert_ne!(group, unsafe { libc::getpgrp() }, "in a group of its own");
        assert!(relaunch(&dir.path().join("missing")).is_err());
    }
}
