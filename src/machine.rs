//! What the window asks to be done on the machine, away from its own thread: ComfyUI installed,
//! started and removed, the models fetched, catalogs read from the web, files opened. A
//! `Machine` does it; `Real` is the one that does it for real, on threads of its own, telling the
//! window what happens, and the window's tests have one that writes down what it is asked.

use std::{
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    child::{self, Launch, run},
    comfyui::{
        install,
        phase::Event,
        plan::{Layout, Plan},
    },
    disk,
    fetch::{self, Why},
    models::download::{self, Job},
    update::{
        self,
        release::Latest,
        swap::{self, Mended, Record},
        updater::Installed,
    },
};

/// Why a piece of work did not get done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    /// The user asked it to stop.
    Stopped,
    /// It failed, with why.
    Failed(String),
}

/// How a piece of work ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Stopped,
    Failed(String),
}

/// What the install and ComfyUI tell the window, from any thread.
pub type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// What stops a piece of work going on.
pub trait Stop {
    /// Asks it to stop.
    fn stop(&self);
    /// Ends it at once, as the launcher quits.
    fn kill(&self);
}

/// What does the window's work on the machine.
pub trait Machine {
    /// Installs by `plan` into `layout`, from its first stage not done, telling `tell` what goes
    /// on and at last `Event::InstallEnded`.
    fn install(&self, plan: Plan, layout: Layout, tell: Tell) -> Box<dyn Stop>;

    /// Starts ComfyUI as `launch` says, telling `tell` what it writes out, when it answers and
    /// when it ends.
    ///
    /// # Errors
    ///
    /// Why it could not be started.
    fn start(&self, launch: Launch, tell: Tell) -> Result<Box<dyn Stop>, String>;

    /// Removes the program from `layout`, telling `tell` at last `Event::Removed`.
    fn uninstall(&self, layout: Layout, tell: Tell);

    /// Opens the file at `path` in the program the system has for it.
    fn open(&self, path: &Path, cx: &gpui::App);

    /// Fetches the files of the model of `job` not there yet, telling `tell` what goes on and
    /// at last `download::Event::Ended`.
    fn fetch(&self, job: Job, tell: download::Tell) -> Box<dyn Stop>;

    /// The bytes free on the drive `path` lies on, or would.
    ///
    /// # Errors
    ///
    /// Why the system could not tell.
    fn free(&self, path: &Path) -> Result<u64, String>;

    /// Reads the catalog at the web address `url`, handing `done` its text or why not.
    fn read(&self, url: String, done: Box<dyn FnOnce(Result<String, Why>) + Send>);

    /// Starts the server as `launch` says, telling `tell` what it writes out, when it answers
    /// and when it ends.
    ///
    /// # Errors
    ///
    /// Why it could not be started.
    fn serve(&self, launch: Launch, tell: child::Tell) -> Result<Box<dyn Stop>, String>;

    /// Asks `url` whether it answers, handing `done` whether it did, soon.
    fn probe(&self, url: String, done: Box<dyn FnOnce(bool) + Send>);

    /// Opens `url` in the system's browser.
    fn open_url(&self, url: &str, cx: &gpui::App);

    /// Looks up the latest release of the repository at `source`, handing `done` what it is or
    /// why it could not be looked up.
    fn latest(&self, source: String, done: Box<dyn FnOnce(Result<Latest, String>) + Send>);

    /// Asks the server at `program` its version, handing `done` what it tells.
    fn installed(&self, program: PathBuf, done: Box<dyn FnOnce(Installed) + Send>);

    /// Fetches, checks and unpacks the update `job`, telling `tell` how it goes on.
    fn fetch_update(&self, job: update::fetch::Job, tell: update::Tell) -> Box<dyn Stop>;

    /// Puts the files of the update `record` in place, recording each step at `path`.
    ///
    /// # Errors
    ///
    /// Why a step failed, the files then being as they were.
    fn swap(&self, path: &Path, record: &mut Record) -> Result<(), String>;

    /// Starts the launcher at `launcher` anew and ends this one.
    ///
    /// # Errors
    ///
    /// When it cannot be started: this one then goes on.
    fn relaunch(&self, launcher: &Path, cx: &mut gpui::App) -> Result<(), String>;

    /// Mends the record of an update cut off, at `path`, as the launcher starts, and clears away
    /// what an update left of the files at `places`: what came of it, if there was one.
    fn mend(&self, path: &Path, places: &swap::Places) -> Option<Mended>;

    /// This machine's address in the home, which the other machines reach it at, if it has one.
    fn home_address(&self) -> Option<std::net::IpAddr>;
}

/// The machine that does it: fetching, unpacking and running uv and ComfyUI.
pub struct Real;

impl Machine for Real {
    fn install(&self, plan: Plan, layout: Layout, tell: Tell) -> Box<dyn Stop> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        std::thread::spawn(move || {
            let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
                install::install(
                    &plan,
                    &layout,
                    &flag,
                    &mut |event| tell(event),
                    &mut |wait| pause(wait, &flag),
                )
            }))
            // the panic itself is in the launcher's log
            .unwrap_or_else(|_| Outcome::Failed(INTERNAL.to_owned()));
            tell(Event::InstallEnded(outcome));
        });
        Box::new(Flag(stop))
    }

    fn start(&self, launch: Launch, tell: Tell) -> Result<Box<dyn Stop>, String> {
        let running = run::start(&launch, move |event| tell(Event::from(event)))?;
        Ok(Box::new(running))
    }

    fn uninstall(&self, layout: Layout, tell: Tell) {
        std::thread::spawn(move || {
            let removed = std::panic::catch_unwind(|| install::uninstall(&layout))
                .unwrap_or_else(|_| Err(INTERNAL.to_owned()));
            tell(Event::Removed(removed));
        });
    }

    fn open(&self, path: &Path, cx: &gpui::App) {
        cx.open_with_system(path);
    }

    fn fetch(&self, job: Job, tell: download::Tell) -> Box<dyn Stop> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        std::thread::spawn(move || {
            let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
                download::download(&job, &flag, &mut |event| tell(event), &mut |wait| {
                    pause(wait, &flag)
                })
            }))
            .unwrap_or_else(|_| Outcome::Failed(INTERNAL.to_owned()));
            tell(download::Event::Ended(outcome));
        });
        Box::new(Flag(stop))
    }

    fn free(&self, path: &Path) -> Result<u64, String> {
        disk::free(path)
    }

    fn serve(&self, launch: Launch, tell: child::Tell) -> Result<Box<dyn Stop>, String> {
        if !launch.run.program.is_file() {
            return Err(format!(
                "サーバーが未導入です（［更新］で導入できます）: {}",
                launch.run.program.display()
            ));
        }
        let running = run::start(&launch, move |event| tell(event))?;
        Ok(Box::new(running))
    }

    fn probe(&self, url: String, done: Box<dyn FnOnce(bool) + Send>) {
        std::thread::spawn(move || {
            let answers = reqwest::blocking::Client::builder()
                .no_proxy()
                .timeout(std::time::Duration::from_secs(2))
                .build()
                .is_ok_and(|client| {
                    client
                        .get(&url)
                        .send()
                        .is_ok_and(|response| response.status().is_success())
                });
            done(answers);
        });
    }

    fn open_url(&self, url: &str, cx: &gpui::App) {
        cx.open_url(url);
    }

    fn latest(&self, source: String, done: Box<dyn FnOnce(Result<Latest, String>) + Send>) {
        std::thread::spawn(move || done(update::fetch::latest(&source)));
    }

    fn installed(&self, program: PathBuf, done: Box<dyn FnOnce(Installed) + Send>) {
        std::thread::spawn(move || done(update::fetch::installed(&program)));
    }

    fn fetch_update(&self, job: update::fetch::Job, tell: update::Tell) -> Box<dyn Stop> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        std::thread::spawn(move || {
            let staged = std::panic::catch_unwind(AssertUnwindSafe(|| {
                update::fetch::stage(&job, &flag, &|event| tell(event), &mut |wait| {
                    pause(wait, &flag)
                })
            }))
            .unwrap_or_else(|_| Err(Halt::Failed(INTERNAL.to_owned())));
            tell(match staged {
                Ok(()) => update::updater::Event::Ready,
                Err(Halt::Stopped) => update::updater::Event::Stopped,
                Err(Halt::Failed(why)) => update::updater::Event::Failed(why),
            });
        });
        Box::new(Flag(stop))
    }

    fn swap(&self, path: &Path, record: &mut Record) -> Result<(), String> {
        swap::swap(path, record, &mut |done| {
            // to try an update cut off between its steps: a debug build waits after the step
            // this names, to be ended meanwhile
            if cfg!(debug_assertions)
                && std::env::var(PAUSE_AFTER_STEP).is_ok_and(|step| step == done.to_string())
            {
                tracing::info!("waiting after step {done} of the update ({PAUSE_AFTER_STEP})");
                std::thread::sleep(std::time::Duration::from_mins(2));
            }
        })
    }

    fn relaunch(&self, launcher: &Path, cx: &mut gpui::App) -> Result<(), String> {
        update::relaunch(launcher)?;
        cx.quit();
        Ok(())
    }

    fn home_address(&self) -> Option<std::net::IpAddr> {
        // the address the system sends from towards an address of the documentation's: a
        // socket of UDP sends nothing as it is connected
        let socket = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
        socket.connect(("192.0.2.1", 9)).ok()?;
        let address = socket.local_addr().ok()?.ip();
        (!address.is_unspecified() && !address.is_loopback()).then_some(address)
    }

    fn mend(&self, path: &Path, places: &swap::Places) -> Option<Mended> {
        let mended = swap::mend_at(path, env!("CARGO_PKG_VERSION"));
        let left = [swap::aside(&places.server), swap::aside(&places.launcher)]
            .iter()
            .any(|path| path.exists())
            || places.staged.exists();
        let clears = matches!(mended, None | Some(Mended::Finished(_) | Mended::Undone(_)));
        if left && clears {
            let places = places.clone();
            // the launcher before may still be at its end, its file in use on Windows
            std::thread::spawn(move || {
                for _ in 0..60 {
                    match swap::clear(&places) {
                        Ok(()) => return,
                        Err(why) => tracing::info!("left of the update before: {why}"),
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
            });
        }
        mended
    }

    fn read(&self, url: String, done: Box<dyn FnOnce(Result<String, Why>) + Send>) {
        std::thread::spawn(move || {
            let read = std::panic::catch_unwind(|| fetch::text(&url)).unwrap_or_else(|_| {
                Err(Why {
                    short: INTERNAL.to_owned(),
                    full: format!("{url}: {INTERNAL}"),
                })
            });
            done(read);
        });
    }
}

/// Waits `wait` unless `stop` is set meanwhile: whether it ran its course.
fn pause(wait: std::time::Duration, stop: &AtomicBool) -> bool {
    let until = std::time::Instant::now() + wait;
    while std::time::Instant::now() < until {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    !stop.load(Ordering::Relaxed)
}

/// The variable of the environment that has a debug build wait after a step of an update.
const PAUSE_AFTER_STEP: &str = "IMAGE_DESK_UPDATE_PAUSE_AFTER_STEP";

/// What a thread that panicked tells; the panic itself is in the launcher's log.
const INTERNAL: &str = "ランチャーの内部で問題が起きました";

/// Stops a piece of work done on a thread: it leaves off between two reads, or ends the process
/// it runs.
struct Flag(Arc<AtomicBool>);

impl Stop for Flag {
    fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn kill(&self) {
        self.stop();
    }
}

impl Stop for run::Running {
    fn stop(&self) {
        Self::stop(self);
    }

    fn kill(&self) {
        Self::kill(self);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_server_that_is_not_there_is_told_with_where_it_was_looked_for() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("image-desk");
        let launch = crate::server::launch::launch(
            &program,
            dir.path(),
            &dir.path().join("logs"),
            &crate::settings::Settings::default(),
        );
        let Err(why) = Real.serve(launch, Arc::new(|_| {})) else {
            panic!("started");
        };
        assert_eq!(
            why,
            format!(
                "サーバーが未導入です（［更新］で導入できます）: {}",
                program.display()
            )
        );
        assert!(!dir.path().join("logs").exists(), "nothing is begun");
    }
}
