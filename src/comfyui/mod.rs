//! ComfyUI in the install folder: installed from pinned archives and locks by uv, started and
//! stopped, watched while it runs, and removed. The window asks for these of a `Machine`; `Real`
//! is the one that does them, on threads of its own, telling the window what happens through
//! `Event`s.

pub mod fetch;
pub mod install;
pub mod lines;
pub mod phase;
pub mod pins;
pub mod plan;
pub mod process;
pub mod run;
#[cfg(test)]
mod testing;
pub mod unpack;

use std::{
    panic::AssertUnwindSafe,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use self::{
    phase::{Event, Outcome},
    plan::{Launch, Layout, Plan},
};

/// Why a stage did not get done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    /// The user asked it to stop.
    Stopped,
    /// It failed, with why.
    Failed(String),
}

/// What is told the window, from any thread.
pub type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// What stops the install or ComfyUI going on.
pub trait Stop {
    /// Asks it to stop.
    fn stop(&self);
    /// Ends it at once, as the launcher quits.
    fn kill(&self);
}

/// What installs, starts and removes ComfyUI for the window, and opens its logs.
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
}

/// The machine that does it: fetching, unpacking and running uv and ComfyUI.
pub struct Real;

impl Machine for Real {
    fn install(&self, plan: Plan, layout: Layout, tell: Tell) -> Box<dyn Stop> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        std::thread::spawn(move || {
            let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
                install::install(&plan, &layout, &flag, &mut |event| tell(event))
            }))
            // the panic itself is in the launcher's log
            .unwrap_or_else(|_| Outcome::Failed("ランチャーの内部で問題が起きました".to_owned()));
            tell(Event::InstallEnded(outcome));
        });
        Box::new(Flag(stop))
    }

    fn start(&self, launch: Launch, tell: Tell) -> Result<Box<dyn Stop>, String> {
        let running = run::start(&launch, move |event| tell(event))?;
        Ok(Box::new(running))
    }

    fn uninstall(&self, layout: Layout, tell: Tell) {
        std::thread::spawn(move || {
            let removed = std::panic::catch_unwind(|| install::uninstall(&layout))
                .unwrap_or_else(|_| Err("ランチャーの内部で問題が起きました".to_owned()));
            tell(Event::Removed(removed));
        });
    }

    fn open(&self, path: &Path, cx: &gpui::App) {
        cx.open_with_system(path);
    }
}

/// Stops an install: it ends uv and leaves off between two reads of an archive.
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
