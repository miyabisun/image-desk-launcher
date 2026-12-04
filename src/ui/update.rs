//! The update in the window: the latest release looked up as the window opens and when asked,
//! its archive fetched and checked on asking, ComfyUI and the server stopped, the files put in
//! their place and the launcher started anew, which starts again what ran before. A record of an
//! update cut off is mended as the window opens. All of it is told in a row of the top.

use std::sync::Arc;

use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};
use semver::Version;

use super::{
    Launcher, Theme,
    theme::FS_SM,
    widgets::{button, row, text},
};
use crate::{
    comfyui::phase::Phase as ComfyPhase,
    server::phase::Phase,
    update::{
        fetch::Job,
        release::{Os, asset, files},
        swap::{Mended, Record, Running},
        updater::{Doing, Event, Line},
    },
};

/// The launcher's own version.
pub(super) fn own_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("the package has a version")
}

impl Launcher {
    /// Looks up the latest release, if it can be now.
    pub(super) fn check_update(&mut self, cx: &mut Context<Self>) {
        if !self.updater.begin_check() {
            return;
        }
        let (send, answer) = async_channel::bounded(1);
        self.machine.latest(
            self.places.update_source.clone(),
            Box::new(move |latest| {
                let _ = send.try_send(latest);
            }),
        );
        cx.spawn(async move |this, cx| {
            if let Ok(latest) = answer.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if let Err(why) = &latest {
                        tracing::info!("the latest release cannot be looked up: {why}");
                    }
                    this.updater.checked(latest);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Whether something goes on that an update would cut off: an install or uninstall of
    /// ComfyUI, or a fetch of a model.
    pub(super) fn update_holds(&self) -> bool {
        matches!(
            self.comfy.phase,
            ComfyPhase::Installing { .. } | ComfyPhase::Removing
        ) || self.fetching.is_some()
    }

    /// Whether an update has taken the launcher over: ComfyUI and the server are not started
    /// meanwhile.
    pub(super) fn update_takes_over(&self) -> bool {
        matches!(self.updater.doing, Doing::Stopping | Doing::Swapping)
    }

    /// What runs now, to be started again after an update.
    fn running(&self) -> Running {
        Running {
            comfyui: matches!(self.comfy.phase, ComfyPhase::Starting | ComfyPhase::Running),
            server: matches!(self.serve.phase, Phase::Starting | Phase::Running),
        }
    }

    /// Begins to take the update to the latest release, if it can be now.
    fn take_update(&mut self, cx: &mut Context<Self>) {
        let Some(version) = self.updater.begin_update(self.update_holds()) else {
            return;
        };
        let Some(asset) = asset(Os::this()) else {
            self.updater
                .failed("このシステム向けの更新の成果物はありません".to_owned());
            cx.notify();
            return;
        };
        let (archive, sha256) = files(&self.places.update_source, &version, &asset);
        let job = Job {
            version,
            asset,
            archive,
            sha256,
            download: self.layout().update(),
            staged: self.places.swap().staged,
        };
        tracing::info!("the update to {} is taken: {}", job.version, job.archive);
        self.update_generation += 1;
        let generation = self.update_generation;
        let (send, events) = async_channel::unbounded::<Event>();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let heeded = this.update(cx, |this, cx| {
                    if this.update_generation == generation {
                        this.heard_update(&event, cx);
                    }
                });
                if heeded.is_err() {
                    break;
                }
            }
        })
        .detach();
        let tell = Arc::new(move |event| {
            let _ = send.try_send(event);
        });
        self.updating = Some(self.machine.fetch_update(job, tell));
        cx.notify();
    }

    /// Stops the fetch of the update.
    fn stop_update(&mut self, cx: &mut Context<Self>) {
        if self.updater.can_stop()
            && let Some(updating) = &self.updating
        {
            updating.stop();
        }
        cx.notify();
    }

    fn heard_update(&mut self, event: &Event, cx: &mut Context<Self>) {
        self.updater.heard(event);
        match event {
            Event::Ready => {
                self.updating = None;
                self.stop_for_update(cx);
            }
            Event::Failed(why) => {
                tracing::warn!("the update failed: {why}");
                self.updating = None;
            }
            Event::Stopped => self.updating = None,
            Event::Progress(_) | Event::Waiting { .. } | Event::Unpacking => {}
        }
        cx.notify();
    }

    /// Stops ComfyUI and the server for the files to take their place, noting what ran.
    fn stop_for_update(&mut self, cx: &mut Context<Self>) {
        self.before_update = self.running();
        self.updater.stopping();
        if self.comfy.can_stop() {
            self.stop(cx);
        }
        if self.serve.can_stop() {
            self.stop_serving(cx);
        }
        self.swap_when_stopped(cx);
    }

    /// Puts the files of the update in their place and starts the launcher anew, once ComfyUI
    /// and the server have ended.
    pub(super) fn swap_when_stopped(&mut self, cx: &mut Context<Self>) {
        let ends = |comfy: &ComfyPhase, serve: &Phase| {
            matches!(
                comfy,
                ComfyPhase::Starting | ComfyPhase::Running | ComfyPhase::Stopping
            ) || matches!(serve, Phase::Starting | Phase::Running | Phase::Stopping)
        };
        if self.updater.doing != Doing::Stopping || ends(&self.comfy.phase, &self.serve.phase) {
            return;
        }
        self.updater.swapping();
        cx.notify();
        let Some(to) = self.taking() else {
            return;
        };
        let mut record = Record {
            from: self.updater.current.to_string(),
            to: to.to_string(),
            running: self.before_update,
            places: self.places.swap(),
            done: 0,
        };
        let path = self.layout().update_record();
        tracing::info!("the files of {to} take their place");
        if let Err(why) = self.machine.swap(&path, &mut record) {
            tracing::warn!("the files of the update cannot take their place: {why}");
            self.updater.failed(why);
            self.start_again(self.before_update, cx);
            return;
        }
        let launcher = self.places.launcher_program.clone();
        if let Err(why) = self.machine.relaunch(&launcher, cx) {
            tracing::warn!("the launcher cannot be started anew: {why}");
            self.updater.failed(format!(
                "新しい版のランチャーを起動できませんでした。ランチャーを開き直してください: {why}"
            ));
        }
    }

    /// The version the update takes.
    fn taking(&self) -> Option<Version> {
        match &self.updater.known {
            crate::update::updater::Known::Newer(version) => Some(version.clone()),
            _ => None,
        }
    }

    /// Starts again what ran before an update.
    fn start_again(&mut self, running: Running, cx: &mut Context<Self>) {
        if running.server {
            self.serve(cx);
        }
        if running.comfyui {
            self.start(cx);
        }
    }

    /// Mends the record of an update cut off, and starts again what ran before an update.
    pub(super) fn mend_update(&mut self, cx: &mut Context<Self>) {
        let Some(mended) = self
            .machine
            .mend(&self.layout().update_record(), &self.places.swap())
        else {
            return;
        };
        tracing::info!("the update before: {mended:?}");
        let quiet = |text: String| Line {
            text,
            failed: false,
        };
        self.updater.note = Some(match &mended {
            Mended::Finished(record) => quiet(format!("v{} に更新しました", record.to)),
            Mended::Undone(record) => quiet(format!(
                "v{} への更新は途中で止まったため、v{} に戻しました",
                record.to, record.from
            )),
            Mended::Dropped(record) => quiet(format!(
                "この版と合わない更新（v{} から v{}）の記録を片付けました",
                record.from, record.to
            )),
            Mended::Failed(why) => Line {
                text: format!("前回の更新を直せませんでした: {why}"),
                failed: true,
            },
        });
        if let Mended::Finished(record) | Mended::Undone(record) = mended {
            self.start_again(record.running, cx);
        }
    }

    /// The row of the top about the update: where it stands, and its buttons, with the one of
    /// the settings after them.
    pub(super) fn update_row(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let holds = self.update_holds();
        let can_check = self.updater.can_check();
        let check = button(theme, "check-update", "更新を確認", can_check).when(can_check, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.check_update(cx)))
        });
        // the button of the update stops its fetch while it goes on
        let take = if self.updater.can_stop() {
            button(theme, "stop-update", "中止", true)
                .on_click(cx.listener(|this, _, _, cx| this.stop_update(cx)))
        } else {
            let can = self.updater.can_update(holds);
            button(theme, "update", "更新", can).when(can, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.take_update(cx)))
            })
        };
        let said = self.updater.said();
        row()
            .justify_between()
            .child(
                div()
                    .id("update-state")
                    .debug_selector(|| "update-state".to_owned())
                    // as long as it says, it wraps within the window
                    .flex_1()
                    .flex_basis(px(200.))
                    .min_w(px(0.))
                    .role(gpui::Role::Status)
                    .aria_label(said.clone())
                    .text_size(FS_SM)
                    .line_height(gpui::relative(1.5))
                    .child(text(said)),
            )
            .child(
                row()
                    .child(check)
                    .child(take)
                    .child(self.settings_button(theme, cx)),
            )
    }

    /// The line of the top under it about the update, if there is anything more to say.
    pub(super) fn update_line(&self, theme: &Theme) -> Option<impl IntoElement + use<>> {
        let line = self.updater.line(self.update_holds())?;
        Some(
            div()
                .debug_selector(|| "update-line".to_owned())
                .text_size(FS_SM)
                .line_height(gpui::relative(1.5))
                .text_color(if line.failed {
                    theme.danger
                } else {
                    theme.muted
                })
                .child(text(line.text)),
        )
    }
}
