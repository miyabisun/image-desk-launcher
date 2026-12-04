//! The server in the window: the bar at the top, which stays in view as the page scrolls, with a
//! lamp for ComfyUI and one for the server, the button that starts both, the one that opens the
//! desk in the browser, and what stands in the way; and the server's group, started, stopped and
//! watched as ComfyUI's is, with its log. Both programs are asked every few seconds whether they
//! answer, which the lamps show.

use std::{sync::Arc, time::Duration};

use gpui::{
    Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
    px,
};

use super::{
    Launcher, Theme,
    theme::{FS_SM, SP_1, SP_2, SP_3},
    widgets::{button, group, log, row, text, trouble},
};
use crate::{
    child::Event,
    comfyui::phase::Phase as ComfyPhase,
    server::{
        board::{Lamp, Life, Ready, Tone, board, lamp},
        launch::{launch, url},
        phase::{Phase, Serve},
    },
};

/// How often ComfyUI and the server are asked whether they answer.
const PROBE_EVERY: Duration = Duration::from_secs(2);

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
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let heeded = this.update(cx, |this, cx| {
                    if this.serve_generation == generation {
                        this.heed_serve(event, cx);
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
    fn start_all(&mut self, cx: &mut Context<Self>) {
        // each starts only when it can
        self.start(cx);
        self.serve(cx);
    }

    /// What stands at the top: whether both can be started, the desk opened, and what is in
    /// the way.
    fn board(&self) -> crate::server::board::Board {
        let comfyui = match &self.comfy.phase {
            // nothing is started while an update takes the launcher over
            _ if self.update_takes_over() => Ready::Busy,
            ComfyPhase::Absent { .. } => Ready::Absent,
            ComfyPhase::Outdated => Ready::Outdated,
            ComfyPhase::Stopped | ComfyPhase::Crashed(_) => Ready::Startable,
            ComfyPhase::Starting | ComfyPhase::Running => Ready::Going,
            ComfyPhase::Installing { .. } => Ready::Installing,
            ComfyPhase::Stopping | ComfyPhase::Removing => Ready::Busy,
        };
        let server = match &self.serve.phase {
            Phase::Stopped | Phase::Crashed(_) => Ready::Startable,
            Phase::Starting | Phase::Running => Ready::Going,
            Phase::Stopping => Ready::Busy,
        };
        let any_model = self
            .catalog
            .models
            .iter()
            .any(|model| crate::models::plan::usable(model, &self.shelf));
        board(
            comfyui,
            server,
            any_model,
            self.answers.comfyui && self.answers.server,
        )
    }

    /// The lamps of ComfyUI and of the server.
    fn lamps(&self) -> [(&'static str, &'static str, Lamp); 2] {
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

    /// The bar at the top of the window, which stays in view: the lamps, the button that
    /// starts both, the one that opens the desk, and what stands in the way.
    pub(super) fn top_bar(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let board = self.board();
        let lamps = self
            .lamps()
            .map(|(id, name, lamp)| lamp_view(theme, id, name, lamp));
        let start = button(theme, "start-all", "まとめて起動", board.can_start_all)
            .when(board.can_start_all, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.start_all(cx)))
            });
        let open = button(theme, "open-desk", "ブラウザで開く", board.can_open).when(
            board.can_open,
            |b| {
                b.on_click(cx.listener(|this, _, _, cx| {
                    let url = this.desk_url();
                    this.machine.open_url(&url, cx);
                }))
            },
        );

        div()
            .id("top-bar")
            .debug_selector(|| "top-bar".to_owned())
            .role(Role::Group)
            .aria_label("ComfyUI とサーバーの状態")
            .flex_none()
            .flex()
            .flex_col()
            .gap(SP_2)
            .px(super::theme::SP_4)
            .py(SP_3)
            .bg(theme.surface_raised)
            .border_b_1()
            .border_color(theme.border)
            .child(
                row()
                    .justify_between()
                    .child(row().children(lamps))
                    .child(row().child(start).child(open)),
            )
            // the button of the settings beside those of the update, where it leaves the first
            // row on one line in a window of the usual width
            .child(self.update_row(theme, cx))
            .children(self.update_line(theme))
            // what the hint points to is on the page, not in the settings
            .children(board.hint.filter(|_| !self.form.open).map(|hint| {
                div()
                    .debug_selector(|| "top-hint".to_owned())
                    .text_size(FS_SM)
                    .line_height(gpui::relative(1.5))
                    .text_color(theme.muted)
                    .child(text(hint))
            }))
    }

    /// The button that opens and closes the settings.
    pub(super) fn settings_button(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // pressed while the settings are open, as a choice chosen; pressed again, the page
        let open = self.form.open;
        button(theme, "settings", "設定", true)
            .aria_toggled(if open {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .when(open, |button| {
                button.bg(theme.accent_subtle).border_color(theme.accent)
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_settings(cx)))
    }

    /// The server's group: where it stands, its buttons, why it could not start, and what it
    /// writes out.
    pub(super) fn server_group(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let serve: &Serve = &self.serve;
        let url = self.desk_url();
        let detail = serve.detail(&url);
        let state_name = serve.state();
        let state = div()
            .id("server-state")
            .role(Role::Status)
            .aria_label(match &detail {
                Some(detail) => format!("{}: {detail}", serve.state()),
                None => serve.state().to_owned(),
            })
            .flex()
            .flex_col()
            .gap(SP_1)
            // found by their own selectors, apart from the same words said of ComfyUI
            .child(
                div()
                    .debug_selector(move || format!("server-state:{state_name}"))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(gpui::relative(1.5))
                    .child(state_name),
            )
            .children(detail.map(|detail| {
                let selector = format!("server-detail:{detail}");
                div()
                    .debug_selector(move || selector.clone())
                    .text_size(FS_SM)
                    .line_height(gpui::relative(1.5))
                    .text_color(theme.muted)
                    .child(detail)
            }));
        let (can_start, can_stop) = (serve.can_start(), serve.can_stop());
        let can_open_log = self
            .serve_log
            .as_deref()
            .is_some_and(std::path::Path::is_file);
        let buttons = row()
            .child(
                button(theme, "serve", "起動", can_start).when(can_start, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.serve(cx)))
                }),
            )
            .child(
                button(theme, "stop-serving", "停止", can_stop).when(can_stop, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.stop_serving(cx)))
                }),
            )
            .child(
                button(theme, "server-log", "ログを開く", can_open_log).when(can_open_log, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| {
                        if let Some(file) = &this.serve_log {
                            this.machine.open(file, cx);
                        }
                    }))
                }),
            );
        group(theme, "server", "サーバー")
            .child(state)
            .child(buttons)
            .children(self.restart_notice(theme, "server", super::settings::SERVER, cx))
            .children(
                serve
                    .trouble
                    .clone()
                    .map(|why| trouble(theme, "server", why)),
            )
            .when(!self.serve_feed.is_empty(), |group| {
                group.child(log(theme, "server", &self.serve_feed))
            })
    }
}

/// A lamp: a dot in the colour of how its program stands, filled or a ring, with its name and
/// the state in words.
fn lamp_view(theme: &Theme, id: &str, name: &str, lamp: Lamp) -> impl IntoElement + use<> {
    let look = lamp.look();
    let colour: Hsla = match look.tone {
        Tone::Ok => theme.ok,
        Tone::Accent => theme.accent,
        Tone::Danger => theme.danger,
        Tone::Muted => theme.muted,
    };
    let said = format!("{name} {}", lamp.name());
    let selector = format!("lamp-{id}");
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Status)
        .aria_label(said.clone())
        .flex()
        .items_center()
        .gap(SP_2)
        .child(
            div()
                .flex_none()
                .size(LAMP)
                .rounded_full()
                .border_2()
                .border_color(colour)
                .when(look.filled, |dot| dot.bg(colour)),
        )
        .child(
            div()
                .text_size(FS_SM)
                .line_height(gpui::relative(1.5))
                .child(text(said)),
        )
}

/// The size of a lamp's dot.
const LAMP: gpui::Pixels = px(12.);
