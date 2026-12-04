//! A program running (ComfyUI, the server): started from its environment, what it writes out kept
//! in its log and told to the window, asked whether it answers until it does, and watched until
//! it ends, on its own or when it is stopped, with the last error it wrote when it failed.

use std::{
    io::Write as _,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use super::{
    Event, Exit, Launch, lines,
    process::{Process, describe},
};

/// How long a program has to end once asked before it is ended at once.
const GRACE: Duration = Duration::from_secs(10);
/// How often it is looked at to see whether it has ended.
const LOOK: Duration = Duration::from_millis(200);
/// How often it is asked whether it answers, until it does.
const ASK: Duration = Duration::from_millis(500);

/// A program started.
pub struct Running {
    process: Arc<Mutex<Process>>,
    id: u32,
}

/// Starts a program as `launch` says, telling `tell` each line it writes out, when it answers and
/// when it ends.
///
/// # Errors
///
/// When its log cannot be written or it cannot be started.
pub fn start(
    launch: &Launch,
    tell: impl Fn(Event) + Send + Sync + 'static,
) -> Result<Running, String> {
    let mut log = crate::logging::open(&launch.log)
        .map_err(|error| format!("{}: {error}", launch.log.display()))?;
    let _ = writeln!(log, "== start {}", launch.url);
    prepare(launch)?;
    let (process, stdout, stderr) = Process::spawn(&launch.run)
        .map_err(|error| format!("{} を起動できません: {error}", launch.run.program.display()))?;
    let id = process.id();
    let process = Arc::new(Mutex::new(process));
    let log = Arc::new(Mutex::new(log));
    let tell = Arc::new(tell);
    // the last line it wrote as an error, which says why when it fails
    let last_error = Arc::new(Mutex::new(None::<String>));
    let note = {
        let (log, tell) = (Arc::clone(&log), Arc::clone(&tell));
        move |line: String| {
            let _ = writeln!(lock(&log), "{line}");
            tell(Event::Log(line));
        }
    };
    // each output tells when it has been read to its end
    let (read, outputs_read) = std::sync::mpsc::channel();
    for (output, errors) in [
        (Box::new(stdout) as Box<dyn std::io::Read + Send>, false),
        (Box::new(stderr), true),
    ] {
        let (note, last_error, read) = (note.clone(), Arc::clone(&last_error), read.clone());
        std::thread::spawn(move || {
            lines::read(output, |line| {
                if errors && !line.trim().is_empty() {
                    *lock(&last_error) = Some(line.clone());
                }
                note(line);
            });
            let _ = read.send(());
        });
    }
    let ended = Arc::new(AtomicBool::new(false));
    {
        let (process, ended, tell) = (Arc::clone(&process), Arc::clone(&ended), Arc::clone(&tell));
        std::thread::spawn(move || {
            let (how, code) = loop {
                std::thread::sleep(LOOK);
                match lock(&process).try_wait() {
                    Ok(None) => {}
                    Ok(Some(status)) => break (describe(status), status.code()),
                    Err(error) => break (error.to_string(), None),
                }
            };
            // what it wrote last is read before it is told, unless a process it started
            // holds its outputs open
            for _ in 0..2 {
                let _ = outputs_read.recv_timeout(Duration::from_millis(500));
            }
            ended.store(true, Ordering::Relaxed);
            let _ = writeln!(lock(&log), "== ended: {how}");
            tell(Event::Exited(Exit::of(how, code, lock(&last_error).take())));
        });
    }
    let url = launch.probe.clone();
    std::thread::spawn(move || {
        // long enough for an answer ComfyUI gives late while it is still starting
        let Ok(client) = reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
        else {
            return;
        };
        while !ended.load(Ordering::Relaxed) {
            let answers = client
                .get(&url)
                .send()
                .is_ok_and(|response| response.status().is_success());
            if answers {
                tell(Event::Answered);
                return;
            }
            std::thread::sleep(ASK);
        }
    });
    Ok(Running { process, id })
}

/// Makes the folders and writes the files the program is started with.
fn prepare(launch: &Launch) -> Result<(), String> {
    for folder in &launch.folders {
        std::fs::create_dir_all(folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    for (path, text) in &launch.files {
        let at = |error: std::io::Error| format!("{}: {error}", path.display());
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(at)?;
        }
        std::fs::write(path, text).map_err(at)?;
    }
    Ok(())
}

/// The value behind `mutex`, also after a thread that held it panicked.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Running {
    /// The id of its process.
    #[must_use]
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Asks it to end, and ends it at once if it has not after a while.
    pub fn stop(&self) {
        lock(&self.process).stop();
        let process = Arc::clone(&self.process);
        std::thread::spawn(move || {
            std::thread::sleep(GRACE);
            // nothing, once it has ended
            lock(&process).kill();
        });
    }

    /// Ends it at once: as the launcher quits.
    pub fn kill(&self) {
        lock(&self.process).kill();
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::{path::PathBuf, time::Instant};

    use super::*;
    use crate::{child::Run, testing::Server};

    struct Watch {
        events: Arc<Mutex<Vec<Event>>>,
    }

    impl Watch {
        fn new() -> (Self, impl Fn(Event) + Send + Sync + 'static) {
            let events = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&events);
            (Self { events }, move |event| {
                sink.lock().unwrap().push(event);
            })
        }

        /// Waits for an event `wanted` picks.
        fn until(&self, what: &str, wanted: impl Fn(&Event) -> bool) -> Event {
            let begun = Instant::now();
            loop {
                if let Some(event) = self
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|event| wanted(event))
                {
                    return event.clone();
                }
                assert!(
                    begun.elapsed() < Duration::from_secs(20),
                    "{what}: {:?}",
                    self.events.lock().unwrap()
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn exited(&self) -> String {
            self.exit().how
        }

        fn exit(&self) -> Exit {
            match self.until("it ends", |event| matches!(event, Event::Exited(_))) {
                Event::Exited(exit) => exit,
                _ => unreachable!(),
            }
        }
    }

    fn shell(dir: &std::path::Path, script: &str, url: String) -> Launch {
        Launch {
            run: Run {
                program: PathBuf::from("/bin/sh"),
                args: vec!["-c".into(), script.into()],
                dir: dir.to_path_buf(),
                env: Vec::new(),
            },
            probe: format!("{url}/system_stats"),
            url,
            log: dir.join("logs").join("comfyui.log"),
            folders: Vec::new(),
            files: Vec::new(),
        }
    }

    fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 only asks whether the process is there.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    #[test]
    fn comfyui_that_answers_and_is_ended_from_outside_has_crashed() {
        let server = Server::start(vec![("/system_stats", b"{}".to_vec())]);
        let dir = tempfile::tempdir().unwrap();
        let launch = shell(
            dir.path(),
            "echo 'loading 50%\rloading 100%'; exec sleep 300",
            server.url(""),
        );
        let (watch, tell) = Watch::new();
        let running = start(&launch, tell).unwrap();
        watch.until("it answers", |event| *event == Event::Answered);
        watch.until("its output", |event| {
            *event == Event::Log("loading 100%".to_owned())
        });
        assert!(server.asked().iter().all(|path| path == "/system_stats"));

        // SAFETY: the process is the sleep started above.
        unsafe { libc::kill(i32::try_from(running.id()).unwrap(), libc::SIGKILL) };
        assert_eq!(watch.exited(), "シグナル 9 で終了");
        let log = std::fs::read_to_string(&launch.log).unwrap();
        assert!(log.contains("loading 100%"), "{log}");
        assert!(log.contains("シグナル 9 で終了"), "{log}");
    }

    #[test]
    fn comfyui_that_ends_by_itself_is_told_with_its_code_and_was_never_answering() {
        let dir = tempfile::tempdir().unwrap();
        let launch = shell(
            dir.path(),
            "echo cannot load >&2; sleep 0.2; echo done; exit 3",
            "http://127.0.0.1:1".to_owned(),
        );
        let (watch, tell) = Watch::new();
        let _running = start(&launch, tell).unwrap();
        assert_eq!(
            watch.exit(),
            Exit {
                how: "終了コード 3".to_owned(),
                last: Some("cannot load".to_owned())
            },
            "with the last error it wrote"
        );
        watch.until("its error", |event| {
            *event == Event::Log("cannot load".to_owned())
        });
        assert!(!watch.events.lock().unwrap().contains(&Event::Answered));
    }

    #[test]
    fn comfyui_stopped_ends_with_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let pid = dir.path().join("child.pid");
        let script = format!(
            "sleep 300 & echo $! > '{}'; echo started; wait",
            pid.display()
        );
        let launch = shell(dir.path(), &script, "http://127.0.0.1:1".to_owned());
        let (watch, tell) = Watch::new();
        let running = start(&launch, tell).unwrap();
        watch.until("it began", |event| {
            *event == Event::Log("started".to_owned())
        });
        let child: i32 = std::fs::read_to_string(&pid)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(alive(child));
        let begun = Instant::now();
        running.stop();
        assert_eq!(watch.exited(), "シグナル 15 で終了");
        assert!(begun.elapsed() < GRACE, "it ended when asked");
        let begun = Instant::now();
        while alive(child) {
            assert!(
                begun.elapsed() < Duration::from_secs(5),
                "what it started ended too"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn comfyui_that_does_not_end_when_asked_is_ended() {
        let dir = tempfile::tempdir().unwrap();
        let launch = shell(
            dir.path(),
            "trap '' TERM; echo deaf; while :; do sleep 1; done",
            "http://127.0.0.1:1".to_owned(),
        );
        let (watch, tell) = Watch::new();
        let running = start(&launch, tell).unwrap();
        watch.until("it began", |event| *event == Event::Log("deaf".to_owned()));
        running.kill();
        assert_eq!(watch.exited(), "シグナル 9 で終了");
    }

    #[test]
    fn its_folders_and_files_are_made_before_comfyui_starts() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = shell(
            dir.path(),
            "cat models.yaml; ls -d models/vae",
            "http://127.0.0.1:1".to_owned(),
        );
        launch.folders = vec![dir.path().join("models").join("vae")];
        launch.files = vec![(
            dir.path().join("models.yaml"),
            "image-desk: {}\n".to_owned(),
        )];
        let (watch, tell) = Watch::new();
        let _running = start(&launch, tell).unwrap();
        assert_eq!(watch.exited(), "終了コード 0");
        watch.until("the file", |event| {
            *event == Event::Log("image-desk: {}".to_owned())
        });
        watch.until("the folder", |event| {
            *event == Event::Log("models/vae".to_owned())
        });
    }

    #[test]
    fn a_comfyui_that_cannot_be_started_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = shell(dir.path(), "", "http://127.0.0.1:1".to_owned());
        launch.run.program = dir.path().join("venv/bin/python");
        let (_watch, tell) = Watch::new();
        let Err(why) = start(&launch, tell) else {
            panic!("started");
        };
        assert!(why.contains("venv/bin/python"), "{why}");
    }
}
