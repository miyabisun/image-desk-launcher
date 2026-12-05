//! The fixed single-row header, home hero card, and the server card.

use std::{sync::Arc, time::Duration};

use gpui::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
    relative,
};

use super::{
    Launcher, Theme,
    theme::{FS_BODY, FS_SM, HEADER_HEIGHT, SP_1, SP_2, SP_4, tabular},
    view_model::{HeroInput, PrimaryAction, Tab, UpdateGate, header_summary, home_hero},
    widgets::{
        button, card, card_title, log, note, primary_button, quiet_button, row, status_dot,
        tab_button, text, trouble,
    },
};
use crate::{
    child::Event,
    comfyui::phase::Phase as ComfyPhase,
    server::{
        board::{Lamp, Life, Ready, board, lamp},
        launch::{launch, url},
        phase::{Phase, Serve},
    },
    update::updater::{Doing, Installed as ServerInstalled},
};

/// How often ComfyUI and the server are asked whether they answer.
const PROBE_EVERY: Duration = Duration::from_secs(2);

/// Width below which the header hides the text summary beside the two dots to stay on one line.
const NARROW_HEADER: gpui::Pixels = px(440.);

/// Whether ComfyUI and the server answered the last time they were asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Answers {
    pub comfyui: bool,
    pub server: bool,
}

impl Launcher {
    /// The address of the server the launcher starts.
    pub(super) fn desk_url(&self) -> String {
        url(self.server_port())
    }

    /// The port of the server: the one it was started on while it goes on, else the one kept.
    fn server_port(&self) -> u16 {
        match (&self.serve.phase, &self.ran.server) {
            (Phase::Starting | Phase::Running | Phase::Stopping, Some(started)) => started.port,
            _ => self.settings.server_port,
        }
    }

    /// The address of the ComfyUI the launcher starts: on the port it was started on while it
    /// goes on, else the one kept.
    pub(super) fn comfyui_url(&self) -> String {
        let port = match (&self.comfy.phase, self.ran.comfyui_port) {
            (ComfyPhase::Starting | ComfyPhase::Running | ComfyPhase::Stopping, Some(port)) => port,
            _ => self.settings.comfyui_port,
        };
        format!("http://127.0.0.1:{port}")
    }

    /// Asks ComfyUI and the server whether they answer now, and every few seconds from now on.
    pub(super) fn watch_answers(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                if this.update(cx, Self::probe).is_err() {
                    break;
                }
                cx.background_executor().timer(PROBE_EVERY).await;
            }
        })
        .detach();
    }

    /// Asks ComfyUI and the server whether they answer.
    fn probe(&mut self, cx: &mut Context<Self>) {
        for (url, server) in [
            (format!("{}/system_stats", self.comfyui_url()), false),
            (format!("{}/healthz", self.desk_url()), true),
        ] {
            let (send, answered) = async_channel::bounded(1);
            self.machine.probe(
                url,
                Box::new(move |answers| {
                    let _ = send.try_send(answers);
                }),
            );
            cx.spawn(async move |this, cx| {
                if let Ok(answers) = answered.recv().await {
                    let _ = this.update(cx, |this, cx| {
                        let was = this.answers;
                        if server {
                            this.answers.server = answers;
                        } else {
                            this.answers.comfyui = answers;
                        }
                        if this.answers != was {
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
    }

    /// Starts the server, if it can be now.
    pub(super) fn serve(&mut self, cx: &mut Context<Self>) {
        if self.update_takes_over() || !self.serve.begin_start() {
            return;
        }
        let layout = self.layout();
        let launch = launch(
            &self.places.server_program,
            layout.root(),
            &layout.logs(),
            &self.settings,
        );
        tracing::info!("the server starts at {}", launch.url);
        self.ran.server = Some(crate::server::options::Started::of(
            &self.settings,
            self.told(),
        ));
        self.serve_log = Some(launch.log.clone());
        self.serve_generation += 1;
        self.serve_feed.clear();
        let generation = self.serve_generation;
        let (send, events) = async_channel::unbounded::<Event>();
        super::heed_bursts(cx, events, move |this, event, cx| {
            if this.serve_generation == generation {
                this.heed_serve(event, cx);
            }
        });
        let tell = Arc::new(move |event| {
            let _ = send.try_send(event);
        });
        match self.machine.serve(launch, tell) {
            Ok(serving) => self.serving = Some(serving),
            Err(why) => {
                tracing::warn!("the server cannot be started: {why}");
                self.serve.start_failed(&why);
            }
        }
        cx.notify();
    }

    fn heed_serve(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Log(line) => self.serve_feed.push(line),
            Event::Exited(ref exit) => {
                tracing::info!("the server ended: {exit:?}");
                self.serve.apply(&event, self.server_port());
                if matches!(self.serve.phase, Phase::Crashed(_)) {
                    self.open.server_log = true;
                }
                self.serving = None;
                self.answers.server = false;
                self.swap_when_stopped(cx);
                self.restart_when_stopped(cx);
            }
            Event::Answered => {
                self.serve.apply(&event, self.server_port());
                self.answers.server = true;
            }
        }
        cx.notify();
    }

    /// Stops the server.
    pub(super) fn stop_serving(&mut self, cx: &mut Context<Self>) {
        if self.serve.begin_stop()
            && let Some(serving) = &self.serving
        {
            tracing::info!("the server is asked to stop");
            serving.stop();
        }
        cx.notify();
    }

    /// Starts ComfyUI and the server, those of them not started yet.
    pub(super) fn start_all(&mut self, cx: &mut Context<Self>) {
        self.start(cx);
        self.serve(cx);
    }

    /// Readiness of ComfyUI, the server, whether any model is usable, and the combined `Board`.
    fn readiness(&self) -> (Ready, Ready, bool, crate::server::board::Board) {
        let comfyui = match &self.comfy.phase {
            _ if self.update_takes_over() || self.bundle_nodes_busy() => Ready::Busy,
            ComfyPhase::Absent { .. } => Ready::Absent,
            ComfyPhase::Outdated => Ready::Outdated,
            ComfyPhase::Stopped | ComfyPhase::Crashed(_) => Ready::Startable,
            ComfyPhase::Starting | ComfyPhase::Running => Ready::Going,
            ComfyPhase::Installing { .. } => Ready::Installing,
            ComfyPhase::Stopping | ComfyPhase::Removing => Ready::Busy,
        };
        let server = match &self.serve.phase {
            Phase::Stopped | Phase::Crashed(_)
                if self.updater.installed == ServerInstalled::Absent =>
            {
                Ready::Absent
            }
            Phase::Stopped | Phase::Crashed(_) => Ready::Startable,
            Phase::Starting | Phase::Running => Ready::Going,
            Phase::Stopping => Ready::Busy,
        };
        let any_model = self
            .catalog
            .models
            .iter()
            .any(|model| crate::models::plan::usable(model.into(), &self.shelf));
        let b = board(
            comfyui,
            server,
            any_model,
            self.answers.comfyui && self.answers.server,
        );
        (comfyui, server, any_model, b)
    }

    /// The lamps of ComfyUI and of the server.
    pub(super) fn lamps(&self) -> [(&'static str, &'static str, Lamp); 2] {
        let comfyui = match &self.comfy.phase {
            ComfyPhase::Starting => Life::Starting,
            ComfyPhase::Running => Life::Up,
            ComfyPhase::Stopping => Life::Stopping,
            ComfyPhase::Crashed(_) => Life::Crashed,
            _ => Life::Off,
        };
        let server = match &self.serve.phase {
            Phase::Starting => Life::Starting,
            Phase::Running => Life::Up,
            Phase::Stopping => Life::Stopping,
            Phase::Crashed(_) => Life::Crashed,
            Phase::Stopped => Life::Off,
        };
        [
            ("comfyui", "ComfyUI", lamp(comfyui, self.answers.comfyui)),
            ("server", "サーバー", lamp(server, self.answers.server)),
        ]
    }

    /// Single-row fixed 44px header: 3 tabs on the left, compact status dots (+ summary on
    /// wider windows) on the right.
    pub(super) fn header_bar(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let [(_, _, comfy_lamp), (_, _, server_lamp)] = self.lamps();
        let summary = header_summary(comfy_lamp, server_lamp);
        let narrow = window.viewport_size().width < NARROW_HEADER;
        let tabs = div()
            .id("nav-tabs")
            .role(Role::TabList)
            .flex()
            .items_center()
            .h_full()
            .children(Tab::ALL.into_iter().map(|(tab, id, label)| {
                tab_button(theme, id, label, self.tab == tab)
                    .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
            }));

        let status = div()
            .id("header-status")
            .debug_selector(|| "header-status".to_owned())
            .role(Role::Status)
            .aria_label(format!(
                "ComfyUI {}・サーバー {}",
                comfy_lamp.name(),
                server_lamp.name()
            ))
            .flex_none()
            .flex()
            .items_center()
            .gap(SP_2)
            .child(
                div()
                    .id("lamp-comfyui")
                    .debug_selector(|| "lamp-comfyui".to_owned())
                    .role(Role::Status)
                    .aria_label(format!("ComfyUI {}", comfy_lamp.name()))
                    .child(status_dot(theme, comfy_lamp)),
            )
            .child(
                div()
                    .id("lamp-server")
                    .debug_selector(|| "lamp-server".to_owned())
                    .role(Role::Status)
                    .aria_label(format!("サーバー {}", server_lamp.name()))
                    .child(status_dot(theme, server_lamp)),
            )
            .when(!narrow, |s| {
                s.child(
                    div()
                        .debug_selector(|| "header-summary".to_owned())
                        .text_size(FS_SM)
                        .text_color(theme.muted)
                        .line_height(relative(1.2))
                        .child(text(summary)),
                )
            });

        div()
            .id("top-bar")
            .debug_selector(|| "top-bar".to_owned())
            .flex_none()
            .h(HEADER_HEIGHT)
            .px(SP_4)
            .bg(theme.surface_raised)
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(SP_2)
            .child(tabs)
            .child(status)
    }

    /// Home hero card: overall next-step guidance + at most one Primary action.
    pub(super) fn hero_card(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (comfy, server, any_model, b) = self.readiness();
        let comfy_resume = matches!(self.comfy.phase, ComfyPhase::Absent { partly: true });
        let update = if !matches!(self.updater.doing, Doing::Nothing | Doing::Failed(_)) {
            UpdateGate::Busy
        } else if self.updater.can_update(self.update_holds()) {
            UpdateGate::CanUpdate
        } else {
            UpdateGate::Idle
        };
        let hero = home_hero(HeroInput {
            comfy,
            server,
            board: b,
            comfy_resume,
            any_model,
            update,
        });

        let primary = hero.primary.map(|action| {
            primary_button(theme, action.button_id(), action.label(), true).on_click(cx.listener(
                move |this, _, _, cx| match action {
                    PrimaryAction::InstallServer => this.take_update(cx),
                    PrimaryAction::InstallComfy { .. } | PrimaryAction::UpdateComfy => {
                        this.install(cx);
                    }
                    PrimaryAction::StartAll => this.start_all(cx),
                    PrimaryAction::OpenDesk => {
                        let url = this.desk_url();
                        this.machine.open_url(&url, cx);
                    }
                },
            ))
        });

        let models_shortcut = (!any_model && !matches!(server, Ready::Absent)).then(|| {
            quiet_button(theme, "go-models", "モデルを取得する", true)
                .on_click(cx.listener(|this, _, _, cx| this.select_tab(Tab::Models, cx)))
        });

        card(theme, "hero-card", hero.title)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(SP_1)
                    .child(card_title(theme, hero.title))
                    .child(note(theme, hero.detail)),
            )
            .when(primary.is_some() || models_shortcut.is_some(), |c| {
                c.child(row().children(primary).children(models_shortcut))
            })
    }

    /// The server's card: status dot + name + state, 1-slot state toggle + quiet log toggle,
    /// restart notice, failure line, and collapsible log box.
    pub(super) fn server_card(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let serve: &Serve = &self.serve;
        let [_, (_, _, server_lamp)] = self.lamps();
        let url = self.desk_url();
        let server_absent = matches!(serve.phase, Phase::Stopped | Phase::Crashed(_))
            && self.updater.installed == ServerInstalled::Absent;
        let state_name = if server_absent {
            "未導入"
        } else {
            serve.state()
        };
        let detail = if server_absent {
            Some(
                "サーバーが未導入です。上の［サーバーを導入］または［設定］から導入できます。"
                    .to_owned(),
            )
        } else {
            serve.detail(&url)
        };
        let state = div()
            .id("server-state")
            .role(Role::Status)
            .aria_label(match &detail {
                Some(detail) => format!("{state_name}: {detail}"),
                None => state_name.to_owned(),
            })
            .flex()
            .items_center()
            .gap(SP_2)
            .child(status_dot(theme, server_lamp))
            .child(
                div()
                    .text_size(FS_BODY)
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(relative(1.4))
                    .child(text("サーバー")),
            )
            .child(
                div()
                    .debug_selector(move || format!("server-state:{state_name}"))
                    .text_size(FS_SM)
                    .text_color(theme.muted)
                    .line_height(relative(1.4))
                    .child(state_name),
            );

        let (can_start, can_stop) = (serve.can_start() && !server_absent, serve.can_stop());
        let action_slot = if can_stop {
            Some(
                button(theme, "stop-serving", "停止", true)
                    .on_click(cx.listener(|this, _, _, cx| this.stop_serving(cx))),
            )
        } else if can_start {
            Some(
                button(theme, "serve", "起動", true)
                    .on_click(cx.listener(|this, _, _, cx| this.serve(cx))),
            )
        } else {
            None
        };
        let can_open_log = self
            .serve_log
            .as_deref()
            .is_some_and(std::path::Path::is_file);
        let log_toggle = (!self.serve_feed.is_empty() || can_open_log).then(|| {
            let label = if self.open.server_log {
                "ログを閉じる"
            } else {
                "ログ"
            };
            quiet_button(theme, "toggle-server-log", label, true).on_click(cx.listener(
                |this, _, _, cx| {
                    this.open.server_log = !this.open.server_log;
                    cx.notify();
                },
            ))
        });

        card(theme, "group-server", "サーバー")
            .child(
                row()
                    .justify_between()
                    .child(state)
                    .child(row().children(action_slot).children(log_toggle)),
            )
            .children(detail.map(|detail| {
                let selector = format!("server-detail:{detail}");
                div()
                    .debug_selector(move || selector.clone())
                    .text_size(FS_SM)
                    .font_features(tabular())
                    .line_height(relative(1.5))
                    .text_color(theme.muted)
                    .child(detail)
            }))
            .children(self.restart_notice(theme, "server", super::settings::SERVER, cx))
            .children(
                serve
                    .trouble
                    .clone()
                    .map(|why| trouble(theme, "server", why)),
            )
            .children(self.server_log_panel(theme, can_open_log, cx))
    }

    fn server_log_panel(
        &self,
        theme: &Theme,
        can_open_log: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let has_log = !self.serve_feed.is_empty() || can_open_log;
        (self.open.server_log && has_log).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(SP_2)
                .when(!self.serve_feed.is_empty(), |c| {
                    c.child(log(theme, "server", &self.serve_feed))
                })
                .when(can_open_log, |c| {
                    c.child(row().child(
                        quiet_button(theme, "server-log", "ログファイルを開く", true).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(file) = &this.serve_log {
                                    this.machine.open(file, cx);
                                }
                            }),
                        ),
                    ))
                })
        })
    }
}
