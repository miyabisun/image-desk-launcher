//! The launcher's own log: what it did and every panic, kept in a file (`launcher.log` in the
//! state directory of the desk), since the released launcher has no console to write to. On
//! Windows a panic of the window is also shown in a message box, so that it does not end
//! without a word. Every log the launcher writes (its own, and those of the install, ComfyUI,
//! the server and the models) is opened alike (`open`): one grown past a mebibyte is kept once
//! as `<name>.old.log` and begun anew.

use std::{
    fs::OpenOptions,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// A log that has grown past this is kept once as `launcher.old.log` and begun anew.
const LIMIT: u64 = 1024 * 1024;

/// Where this user's launcher keeps its log: the state directory of the desk, or the system's
/// temporary folder when the environment names none.
#[must_use]
pub fn of_this_user() -> PathBuf {
    image_desk_paths::launcher_log(image_desk_paths::System::this(), |key| {
        std::env::var_os(key)
    })
    .unwrap_or_else(|| std::env::temp_dir().join("image-desk-launcher.log"))
}

/// Writes what the launcher logs, and every panic, to `path`.
///
/// # Errors
///
/// When the log cannot be written; panics are still told on the standard error then.
pub fn init(path: &Path) -> Result<(), String> {
    let opened = open(path);
    let hook = std::panic::take_hook();
    #[cfg(all(windows, not(debug_assertions)))]
    let log = path.to_path_buf();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("unnamed");
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!("panic in the thread {thread}: {info}\n{backtrace}");
        #[cfg(all(windows, not(debug_assertions)))]
        if thread == "main" {
            tell_in_a_box(&format!("{info}"), &log);
        }
        hook(info);
    }));
    let file = opened.map_err(|error| format!("{}: {error}", path.display()))?;
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .try_init()
        .map_err(|error| error.to_string())
}

/// Opens the log at `path` to add to it, making its folder; one grown too long is kept once
/// beside it and begun anew.
///
/// # Errors
///
/// When it cannot be opened or its folder made.
pub fn open(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    rotate(path, LIMIT);
    OpenOptions::new().create(true).append(true).open(path)
}

/// Keeps a log that has grown past `limit` once beside it, so that a new one begins.
fn rotate(path: &Path, limit: u64) {
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() > limit) {
        let _ = std::fs::rename(path, path.with_extension("old.log"));
    }
}

/// Shows that the launcher has to end, and where its log is, in a message box.
#[cfg(all(windows, not(debug_assertions)))]
fn tell_in_a_box(what: &str, log: &Path) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let text = wide(&format!(
        "image-desk-launcher は問題が起きたため終了します。\n\n{what}\n\nログ: {}",
        log.display()
    ));
    let caption = wide("image-desk");
    // SAFETY: both strings end with a nul and outlive the call; no owner window is given.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    const LOG: &str = "IMAGE_DESK_LAUNCHER_TEST_LOG";

    #[test]
    #[ignore = "run in a child process: the log and the panic hook are the process's own"]
    fn log_and_panic() {
        init(Path::new(&std::env::var_os(LOG).unwrap())).unwrap();
        tracing::info!("log-probe-info");
        let thread = std::thread::Builder::new()
            .name("worker".to_owned())
            .spawn(|| panic!("log-probe-panic"))
            .unwrap();
        let _ = thread.join();
    }

    #[test]
    fn what_is_logged_and_a_panic_are_written_to_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join("launcher.log");
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "logging::tests::log_and_panic", "--ignored"])
            .env(LOG, &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let log = std::fs::read_to_string(&path).unwrap();
        assert!(log.contains("log-probe-info"), "{log}");
        assert!(log.contains("log-probe-panic"), "{log}");
        assert!(log.contains("worker"), "the thread is named: {log}");
        assert!(log.contains("logging.rs"), "where: {log}");
    }

    #[test]
    fn a_log_is_opened_to_be_added_to_in_its_folder_and_begun_anew_once_grown_too_long() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs").join("server.log");
        std::io::Write::write_all(&mut open(&path).unwrap(), b"first\n").unwrap();
        std::io::Write::write_all(&mut open(&path).unwrap(), b"second\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\nsecond\n");

        std::fs::write(&path, vec![b'x'; usize::try_from(LIMIT).unwrap() + 1]).unwrap();
        std::io::Write::write_all(&mut open(&path).unwrap(), b"anew\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "anew\n");
        assert_eq!(
            std::fs::metadata(dir.path().join("logs").join("server.old.log"))
                .unwrap()
                .len(),
            LIMIT + 1
        );
    }

    #[test]
    fn a_log_grown_too_long_is_kept_once_beside_the_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("launcher.log");
        rotate(&path, 10);
        assert!(!path.exists(), "nothing to keep");

        std::fs::write(&path, "short").unwrap();
        rotate(&path, 10);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "short",
            "kept as it is"
        );

        std::fs::write(dir.path().join("launcher.old.log"), "older").unwrap();
        std::fs::write(&path, "grown too long").unwrap();
        rotate(&path, 10);
        assert!(!path.exists(), "begun anew");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("launcher.old.log")).unwrap(),
            "grown too long",
            "the one before is let go"
        );
    }
}
