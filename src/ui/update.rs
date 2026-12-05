//! Updates for the launcher and server: automatic checks on startup, conditional top banner
//! when action or a previous update result needs attention, and manual check/update controls in
//! the settings tab.

use std::sync::Arc;

use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px, relative,
};
use semver::Version;

use super::{
    Launcher, Theme,
    theme::{FS_SM, RADIUS_SM, SP_2, SP_3, SP_4, tabular},
    view_model::show_update_banner,
    widgets::{button, card, row, section, text},
};
use crate::{
    comfyui::phase::Phase as ComfyPhase,
    server::phase::Phase,
    update::{
        fetch::{Job, parts},
        swap::{Mended, Running},
        updater::{Doing, Event, Installed, mended},
    },
};

/// The launcher's own version.
pub(super) fn own_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("the package has a version")
}

impl Launcher {
    /// Asks the server beside the launcher its version and looks up the latest releases, if they
    /// can be looked up now.
    pub(super) fn check_update(&mut self, cx: &mut Context<Self>) {
        let Some(programs) = self.updater.begin_check() else {
            return;
        };
        let (send, answer) = async_channel::bounded(1);
        self.machine.installed(
            self.places.server_program.clone(),
            Box::new(move |installed| {
                let _ = send.try_send(installed);
            }),
        );
        cx.spawn(async move |this, cx| {
            if let Ok(installed) = answer.recv().await {
                let _ = this.update(cx, |this, cx| {
                    tracing::info!("the server beside the launcher: {installed:?}");
                    this.updater.found(installed);
                    cx.notify();
                });
            }
        })
        .detach();
        for program in programs {
            let (send, answer) = async_channel::bounded(1);
            self.machine.latest(
                program.source(&self.places.update_host),
                Box::new(move |latest| {
                    let _ = send.try_send(latest);
                }),
            );
            cx.spawn(async move |this, cx| {
                if let Ok(latest) = answer.recv().await {
                    let _ = this.update(cx, |this, cx| {
                        if let Err(why) = &latest {
                            tracing::info!(
                                "the latest release of the {program:?} cannot be looked up: {why}"
                            );
                        }
                        this.updater.checked(program, latest);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    /// Whether something goes on that an update would cut off: an install or uninstall of
    /// ComfyUI, an optional node install, or a fetch of a model.
    pub(super) fn update_holds(&self) -> bool {
        matches!(
            self.comfy.phase,
            ComfyPhase::Installing { .. } | ComfyPhase::Removing
        ) || self.fetching.is_some()
            || self.bundle_nodes_busy()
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

    /// Begins to take the update to the latest releases, if it can be now.
    pub(super) fn take_update(&mut self, cx: &mut Context<Self>) {
        let Some(taking) = self.updater.begin_update(self.update_holds()) else {
            return;
        };
        let job = Job {
            parts: parts(&taking, self.places.os, &self.places.update_host),
            download: self.layout().update(),
            staged: self.places.swap().staged,
        };
        for part in &job.parts {
            tracing::info!(
                "the update takes the {:?} of {}: {}",
                part.program,
                part.version,
                part.archive
            );
        }
        self.update_generation += 1;
        let generation = self.update_generation;
        let (send, events) = async_channel::unbounded::<Event>();
        super::heed_bursts(cx, events, move |this, event, cx| {
            if this.update_generation == generation {
                this.heard_update(&event, cx);
            }
        });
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
            Event::Progress(..) | Event::Waiting { .. } | Event::Unpacking(_) => {}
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
        let Some(mut record) = self.updater.record(self.before_update, self.places.swap()) else {
            return;
        };
        let path = self.layout().update_record();
        tracing::info!(
            "the files of the update take their place: the launcher {:?}, the server {:?}",
            record.launcher,
            record.server
        );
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
                "ランチャーを起動し直せませんでした。ランチャーを開き直してください: {why}"
            ));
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
        let Some(done) = self
            .machine
            .mend(&self.layout().update_record(), &self.places.swap())
        else {
            return;
        };
        tracing::info!("the update before: {done:?}");
        self.updater.note = Some(mended(&done));
        if let Mended::Finished(record) | Mended::Undone(record) = done {
            self.start_again(record.running, cx);
        }
    }

    /// Conditional top-of-page banner shown only when an update is offered, in progress, failed,
    /// or has a result note from the previous restart.
    pub(super) fn update_banner(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !show_update_banner(&self.updater, self.tab) {
            return None;
        }
        let holds = self.update_holds();
        let said = self.updater.said();
        let action = if self.updater.can_stop() {
            Some(
                button(theme, "stop-update", "中止", true)
                    .on_click(cx.listener(|this, _, _, cx| this.stop_update(cx))),
            )
        } else if self.updater.offer().is_some() {
            let can = self.updater.can_update(holds);
            let label = if self.updater.installed == Installed::Absent {
                "導入"
            } else {
                "更新"
            };
            Some(button(theme, "update", label, can).when(can, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.take_update(cx)))
            }))
        } else {
            None
        };
        let failed = matches!(self.updater.doing, Doing::Failed(_));

        Some(
            div()
                .id("update-banner")
                .debug_selector(|| "update-banner".to_owned())
                .role(Role::Status)
                .aria_label(said.clone())
                .flex()
                .flex_col()
                .gap(SP_2)
                .px(SP_4)
                .py(SP_3)
                .rounded(RADIUS_SM)
                .border_1()
                .border_color(if failed { theme.danger } else { theme.border })
                .bg(if failed {
                    theme.danger_subtle
                } else {
                    theme.surface_raised
                })
                .child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .id("update-state")
                                .debug_selector(|| "update-state".to_owned())
                                .flex_1()
                                .flex_basis(px(200.))
                                .min_w(px(0.))
                                .text_size(FS_SM)
                                .font_features(tabular())
                                .line_height(relative(1.5))
                                .text_color(if failed {
                                    theme.danger
                                } else {
                                    theme.on_surface
                                })
                                .child(text(said)),
                        )
                        .children(action),
                )
                .children(self.update_line(theme)),
        )
    }

    /// Version and manual update section inside the settings tab.
    pub(super) fn update_group(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let holds = self.update_holds();
        let can_check = self.updater.can_check();
        let check = button(theme, "check-update", "更新を確認", can_check).when(can_check, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.check_update(cx)))
        });
        let take = if self.updater.can_stop() {
            Some(
                button(theme, "settings-stop-update", "中止", true)
                    .on_click(cx.listener(|this, _, _, cx| this.stop_update(cx))),
            )
        } else {
            let can = self.updater.can_update(holds);
            self.updater.offer().map(|_| {
                button(theme, "settings-update", "更新", can).when(can, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.take_update(cx)))
                })
            })
        };
        let said = self.updater.said();
        section(theme, "update", "バージョンと更新").child(
            card(theme, "card-update", "バージョンと更新")
                .child(
                    div()
                        .id("settings-update-state")
                        .debug_selector(|| "settings-update-state".to_owned())
                        .role(Role::Status)
                        .aria_label(said.clone())
                        .text_size(FS_SM)
                        .font_features(tabular())
                        .line_height(relative(1.5))
                        .text_color(theme.on_surface)
                        .child(text(said)),
                )
                .children(self.update_line(theme))
                .child(row().child(check).children(take)),
        )
    }

    /// The secondary update line, if there is a failure, hold notice, or previous update result.
    pub(super) fn update_line(&self, theme: &Theme) -> Option<impl IntoElement + use<>> {
        let line = self.updater.line(self.update_holds())?;
        Some(
            div()
                .debug_selector(|| "update-line".to_owned())
                .text_size(FS_SM)
                .font_features(tabular())
                .line_height(relative(1.5))
                .text_color(if line.failed {
                    theme.danger
                } else {
                    theme.muted
                })
                .child(text(line.text)),
        )
    }
}
