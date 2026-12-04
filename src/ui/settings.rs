//! The settings of the window, opened from the top in place of the page: how the server is
//! started (the restricted categories, video-desk, the ports, whether the other machines of the
//! home reach it), kept on 保存 once each field checks; where the desk is installed; and the theme.
//! While what runs was started otherwise than the settings now say, the window says that a
//! restart brings them in, and restarts it on asking.

use gpui::{
    AppContext as _, Context, Entity, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, prelude::FluentBuilder as _,
};

use super::{
    Launcher, Theme,
    text_input::{Changed, Submitted, TextInput},
    theme::{NUMBER_FIELD, SP_1, SP_2},
    widgets::{button, choice, field, group, note, row, switch, text, trouble},
};
use crate::{
    comfyui::phase::Phase as ComfyPhase,
    server::{
        options::{Draft, Field, Started, home_url, keep},
        phase::Phase,
    },
    settings::Settings,
    update::swap::Running,
};

/// What the settings say of the address the server listens on, and of its other machines.
pub(super) const HOME_NOTE: &str = "Windows がファイアウォールの許可を求めます。サーバーには認証が無いので、家の LAN の中だけで使ってください。ComfyUI はこの PC だけで待ち受けます。";

/// What the settings of the server say once kept.
pub(super) const SAVED_NOTE: &str = "保存しました。止まっている物は次の起動から使います。";

/// What is said of what runs otherwise than the settings now say.
const RESTART_NOTE: &str = "保存した設定は、再起動すると反映されます。";

/// The settings as the window shows them: whether they are open in place of the page, the
/// settings of the server as typed, what is wrong with them, whether they were just kept, the
/// fields they are typed in, and this machine's address in the home.
pub(super) struct Form {
    pub open: bool,
    pub draft: Draft,
    pub wrong: Vec<(Field, String)>,
    pub saved: bool,
    pub server_port: Entity<TextInput>,
    pub comfyui_port: Entity<TextInput>,
    pub video_desk: Entity<TextInput>,
    pub home_address: Option<std::net::IpAddr>,
}

impl Form {
    /// The settings as `settings` say, closed, their fields drawn in `theme`; with what the
    /// window heeds of the fields.
    pub(super) fn new(
        settings: &Settings,
        theme: Theme,
        cx: &mut Context<Launcher>,
    ) -> (Self, Vec<Subscription>) {
        let mut subscriptions = Vec::new();
        let mut field = |placeholder: &str, field: Field| {
            let input = cx.new(|cx| TextInput::new(placeholder.to_owned(), "", theme, cx));
            subscriptions.push(cx.subscribe(&input, move |this, _, _: &Changed, cx| {
                this.field_changed(field, cx);
            }));
            subscriptions.push(cx.subscribe(&input, |this, _, _: &Submitted, cx| {
                this.save_settings(cx);
            }));
            input
        };
        let form = Self {
            open: false,
            draft: Draft::of(settings),
            wrong: Vec::new(),
            saved: false,
            server_port: field("5020", Field::ServerPort),
            comfyui_port: field("8188", Field::ComfyuiPort),
            video_desk: field("http://192.168.1.10:5018", Field::VideoDeskUrl),
            home_address: None,
        };
        (form, subscriptions)
    }
}

/// How what runs was started: the server, and whether its settings file was written since; and
/// the port of ComfyUI.
#[derive(Debug, Default)]
pub(super) struct Ran {
    pub server: Option<Started>,
    pub told_since_server: bool,
    pub comfyui_port: Option<u16>,
}

/// What a restart notice is about.
pub(super) const COMFYUI: Running = Running {
    comfyui: true,
    server: false,
};
pub(super) const SERVER: Running = Running {
    comfyui: false,
    server: true,
};
const BOTH: Running = Running {
    comfyui: true,
    server: true,
};

impl Launcher {
    /// Opens the settings in place of the page, as they are kept, or closes them.
    pub(super) fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.form.open = !self.form.open;
        if self.form.open {
            self.revert_settings(cx);
            self.form.home_address = self.machine.home_address();
        }
        cx.notify();
    }

    /// Shows the settings of the server as they are kept, forgetting what was typed.
    fn revert_settings(&mut self, cx: &mut Context<Self>) {
        self.form.draft = Draft::of(&self.settings);
        self.form.wrong.clear();
        self.form.saved = false;
        for (field, text) in [
            (&self.form.server_port, self.form.draft.server_port.clone()),
            (
                &self.form.comfyui_port,
                self.form.draft.comfyui_port.clone(),
            ),
            (
                &self.form.video_desk,
                self.form.draft.video_desk_url.clone(),
            ),
        ] {
            field.update(cx, |field, cx| field.set_text(&text, cx));
        }
        cx.notify();
    }

    /// The settings as typed in the fields.
    fn typed(&self, cx: &Context<Self>) -> Draft {
        let text = |field: &Entity<TextInput>| field.read(cx).text().to_owned();
        Draft {
            server_port: text(&self.form.server_port),
            comfyui_port: text(&self.form.comfyui_port),
            video_desk_url: text(&self.form.video_desk),
            ..self.form.draft.clone()
        }
    }

    /// Keeps the settings of the server as typed, if each field checks.
    pub(super) fn save_settings(&mut self, cx: &mut Context<Self>) {
        let draft = self.typed(cx);
        match keep(&draft, &self.settings) {
            Ok(settings) => {
                tracing::info!("the settings of the server are kept: {draft:?}");
                self.settings = settings;
                self.keep();
                self.tell_server();
                self.revert_settings(cx);
                self.form.saved = true;
            }
            Err(wrong) => {
                self.form.saved = false;
                self.form.wrong = wrong;
            }
        }
        cx.notify();
    }

    /// A field was changed: what was wrong with it and the word that the settings were kept go.
    pub(super) fn field_changed(&mut self, field: Field, cx: &mut Context<Self>) {
        let before = self.form.wrong.len();
        self.form.wrong.retain(|(wrong, _)| *wrong != field);
        if self.form.wrong.len() != before || self.form.saved {
            self.form.saved = false;
            cx.notify();
        }
    }

    /// Changes a setting of the switches and the choices.
    fn set(&mut self, change: impl FnOnce(&mut Draft), cx: &mut Context<Self>) {
        change(&mut self.form.draft);
        self.form.saved = false;
        cx.notify();
    }

    /// Whether the server runs otherwise than the settings now say: started with other values,
    /// or its settings file written since.
    pub(super) fn server_stale(&self) -> bool {
        matches!(self.serve.phase, Phase::Starting | Phase::Running)
            && (self.ran.server.as_ref() != Some(&Started::of(&self.settings))
                || self.ran.told_since_server)
    }

    /// Whether ComfyUI runs on another port than the settings now say.
    pub(super) fn comfyui_stale(&self) -> bool {
        matches!(self.comfy.phase, ComfyPhase::Starting | ComfyPhase::Running)
            && self.ran.comfyui_port != Some(self.settings.comfyui_port)
    }

    /// Stops what of `which` runs otherwise than the settings now say, to start it again as they
    /// say.
    fn restart_stale(&mut self, which: Running, cx: &mut Context<Self>) {
        self.restarting = Running {
            comfyui: which.comfyui && self.comfyui_stale(),
            server: which.server && self.server_stale(),
        };
        tracing::info!(
            "started again to follow the settings: {:?}",
            self.restarting
        );
        if self.restarting.comfyui {
            self.stop(cx);
        }
        if self.restarting.server {
            self.stop_serving(cx);
        }
        self.restart_when_stopped(cx);
    }

    /// Starts again what was stopped to follow the settings, once it has ended.
    pub(super) fn restart_when_stopped(&mut self, cx: &mut Context<Self>) {
        if self.restarting.server && self.serve.can_start() {
            self.restarting.server = false;
            self.serve(cx);
        }
        if self.restarting.comfyui && self.comfy.can_start() {
            self.restarting.comfyui = false;
            self.start(cx);
        }
    }

    /// What says that a restart brings in the settings, with the button that restarts, while
    /// what of `which` runs is stale; `id` tells it apart from the others.
    pub(super) fn restart_notice(
        &self,
        theme: &Theme,
        id: &str,
        which: Running,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let stale =
            (which.comfyui && self.comfyui_stale()) || (which.server && self.server_stale());
        if !stale {
            return None;
        }
        let restarting = self.restarting.comfyui || self.restarting.server;
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(SP_2)
                .child(note(theme, RESTART_NOTE))
                .child(
                    button(theme, &format!("restart-{id}"), "再起動", !restarting).when(
                        !restarting,
                        |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                this.restart_stale(which, cx);
                            }))
                        },
                    ),
                ),
        )
    }

    /// The settings, in place of the page.
    pub(super) fn settings_page(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        vec![
            self.start_group(theme, window, cx).into_any_element(),
            self.install_group(theme, cx).into_any_element(),
            self.theme_group(theme, cx).into_any_element(),
        ]
    }

    /// What is wrong with `field`, under it.
    fn wrong_with(
        &self,
        theme: &Theme,
        field: Field,
        id: &str,
    ) -> Option<impl IntoElement + use<>> {
        self.form
            .wrong
            .iter()
            .find(|(wrong, _)| *wrong == field)
            .map(|(_, why)| trouble(theme, id, why.clone()))
    }

    /// The settings of how the server is started.
    fn start_group(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let draft = &self.form.draft;
        let label = |words: &str| {
            div()
                .font_weight(FontWeight::MEDIUM)
                .line_height(gpui::relative(1.5))
                .child(text(words.to_owned()))
        };
        let setting = |words: &str| row().justify_between().child(label(words));
        let restricted = switch(
            theme,
            "restricted",
            "成人向けカテゴリの辞書",
            draft.restricted_categories,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.set(
                |draft| draft.restricted_categories = !draft.restricted_categories,
                cx,
            );
        }));
        let video_desk = switch(theme, "video-desk", "video-desk へ渡す", draft.video_desk)
            .on_click(cx.listener(|this, _, _, cx| {
                this.set(|draft| draft.video_desk = !draft.video_desk, cx);
            }));
        let saved = self.form.saved.then(|| note(theme, SAVED_NOTE));
        group(theme, "start", "サーバーの起動")
            .child(note(
                theme,
                "保存すると、次にサーバーや ComfyUI を起動したときから使います。",
            ))
            .child(setting("成人向けカテゴリの辞書").child(restricted))
            .child(setting("video-desk へ渡す").child(video_desk))
            .when(draft.video_desk, |group| {
                group
                    .child(setting_field(
                        theme,
                        window,
                        cx,
                        ("video-desk", &self.form.video_desk),
                        false,
                    ))
                    .children(self.wrong_with(theme, Field::VideoDeskUrl, "video-desk"))
            })
            .child(setting("サーバーのポート").child(setting_field(
                theme,
                window,
                cx,
                ("server-port", &self.form.server_port),
                true,
            )))
            .children(self.wrong_with(theme, Field::ServerPort, "server-port"))
            .child(setting("ComfyUI のポート").child(setting_field(
                theme,
                window,
                cx,
                ("comfyui-port", &self.form.comfyui_port),
                true,
            )))
            .children(self.wrong_with(theme, Field::ComfyuiPort, "comfyui-port"))
            .child(label("サーバーの待ち受け先"))
            .child(self.listen_part(theme, cx))
            .child(
                row()
                    .child(
                        button(theme, "save-settings", "保存", true)
                            .on_click(cx.listener(|this, _, _, cx| this.save_settings(cx))),
                    )
                    .child(
                        button(theme, "revert-settings", "元に戻す", true)
                            .on_click(cx.listener(|this, _, _, cx| this.revert_settings(cx))),
                    ),
            )
            .children(saved)
            .children(self.restart_notice(theme, "settings", BOTH, cx))
    }

    /// The choice of where the server listens, and what opening it to the home means.
    fn listen_part(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let draft = &self.form.draft;
        let listen = row()
            .id("listen")
            .role(Role::RadioGroup)
            .child(
                choice(theme, "this-pc", "この PC だけ", !draft.open_to_lan).on_click(
                    cx.listener(|this, _, _, cx| this.set(|draft| draft.open_to_lan = false, cx)),
                ),
            )
            .child(
                choice(theme, "home", "家の中の機器からも開く", draft.open_to_lan).on_click(
                    cx.listener(|this, _, _, cx| this.set(|draft| draft.open_to_lan = true, cx)),
                ),
            );
        // where the other machines of the home open it, at the port as kept
        let home = draft.open_to_lan.then(|| {
            let address = self.form.home_address.map_or_else(
                || "この PC のアドレス".to_owned(),
                |address| home_url(address, self.settings.server_port),
            );
            div()
                .flex()
                .flex_col()
                .gap(SP_1)
                .child(note(theme, HOME_NOTE))
                .child(note(
                    theme,
                    &format!("家の中の機器からは {address} で開きます。"),
                ))
        });
        div()
            .flex()
            .flex_col()
            .gap(SP_2)
            .child(listen)
            .children(home)
    }
}

/// A text field of a setting, framed: as wide as a few digits for a `number`, else as wide
/// as the group.
fn setting_field(
    theme: &Theme,
    window: &Window,
    cx: &Context<Launcher>,
    (id, input): (&str, &Entity<TextInput>),
    number: bool,
) -> impl IntoElement + use<> {
    let focused = input.focus_handle(cx).is_focused(window);
    let frame = field(theme, id, focused).child(input.clone());
    if number {
        frame.w(NUMBER_FIELD)
    } else {
        frame.w_full()
    }
}
