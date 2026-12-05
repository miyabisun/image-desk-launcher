//! The settings tab: server launch options (with Primary 保存 + Secondary 元に戻す),
//! install folder, theme, and version/update controls, each in a section card.

use gpui::{
    AppContext as _, Context, Entity, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, prelude::FluentBuilder as _, relative,
};

use super::{
    Launcher, Theme,
    text_input::{Changed, Submitted, TextInput},
    theme::{NUMBER_FIELD, SP_1, SP_2, tabular},
    widgets::{
        button, card, choice, divider, field, note, primary_button, row, section, switch, text,
        trouble,
    },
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

/// What the settings say of the LLM.
pub(super) const LLM_NOTE: &str =
    "タグと文章の変換に使う、OpenAI 互換の API の URL です。空なら使いません。";

/// What the settings of the server say once kept.
pub(super) const SAVED_NOTE: &str = "保存しました。止まっている物は次の起動から使います。";

/// What is said of what runs otherwise than the settings now say.
const RESTART_NOTE: &str = "保存した設定は、再起動すると反映されます。";

/// The settings as the window shows them: the settings of the server as typed, what is wrong
/// with them, whether they were just kept, the fields they are typed in, and this machine's
/// address in the home.
pub(super) struct Form {
    pub draft: Draft,
    pub wrong: Vec<(Field, String)>,
    pub saved: bool,
    pub server_port: Entity<TextInput>,
    pub comfyui_port: Entity<TextInput>,
    pub llm_url: Entity<TextInput>,
    pub llm_model: Entity<TextInput>,
    /// Shown as dots: the key is told to the server alone.
    pub llm_key: Entity<TextInput>,
    pub home_address: Option<std::net::IpAddr>,
}

impl Form {
    /// The settings as `settings` say, their fields drawn in `theme`; with what the window heeds
    /// of the fields.
    pub(super) fn new(
        settings: &Settings,
        theme: Theme,
        cx: &mut Context<Launcher>,
    ) -> (Self, Vec<Subscription>) {
        let mut subscriptions = Vec::new();
        let mut field = |placeholder: &str, field: Option<Field>, hidden: bool| {
            let input = cx.new(|cx| {
                let input = TextInput::new(placeholder.to_owned(), "", theme, cx);
                if hidden { input.hidden() } else { input }
            });
            subscriptions.push(cx.subscribe(&input, move |this, _, _: &Changed, cx| {
                this.field_changed(field, cx);
            }));
            subscriptions.push(cx.subscribe(&input, |this, _, _: &Submitted, cx| {
                this.save_settings(cx);
            }));
            input
        };
        let form = Self {
            draft: Draft::of(settings),
            wrong: Vec::new(),
            saved: false,
            server_port: field("5020", Some(Field::ServerPort), false),
            comfyui_port: field("8188", Some(Field::ComfyuiPort), false),
            llm_url: field("http://192.168.1.10:8000/v1", Some(Field::LlmUrl), false),
            llm_model: field("モデル名（任意）", None, false),
            llm_key: field("キー（任意）", None, true),
            home_address: None,
        };
        (form, subscriptions)
    }
}

/// How what runs was started: the server, and the port of ComfyUI.
#[derive(Debug, Default)]
pub(super) struct Ran {
    pub server: Option<Started>,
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
    /// Shows the settings of the server as they are kept, forgetting what was typed.
    pub(super) fn revert_settings(&mut self, cx: &mut Context<Self>) {
        self.form.draft = Draft::of(&self.settings);
        self.form.wrong.clear();
        self.form.saved = false;
        for (field, text) in [
            (&self.form.server_port, self.form.draft.server_port.clone()),
            (
                &self.form.comfyui_port,
                self.form.draft.comfyui_port.clone(),
            ),
            (&self.form.llm_url, self.form.draft.llm_url.clone()),
            (&self.form.llm_model, self.form.draft.llm_model.clone()),
            (&self.form.llm_key, self.form.draft.llm_key.clone()),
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
            llm_url: text(&self.form.llm_url),
            llm_model: text(&self.form.llm_model),
            llm_key: text(&self.form.llm_key),
            ..self.form.draft.clone()
        }
    }

    /// Keeps the settings of the server as typed, if each field checks.
    pub(super) fn save_settings(&mut self, cx: &mut Context<Self>) {
        let draft = self.typed(cx);
        match keep(&draft, &self.settings) {
            Ok(settings) => {
                // the key of the LLM is not written down here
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
    pub(super) fn field_changed(&mut self, field: Option<Field>, cx: &mut Context<Self>) {
        let before = self.form.wrong.len();
        self.form.wrong.retain(|(wrong, _)| Some(*wrong) != field);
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

    /// Whether the server runs otherwise than the settings now say: started with other values
    /// of its environment, or having read other values of its settings file.
    pub(super) fn server_stale(&self) -> bool {
        matches!(self.serve.phase, Phase::Starting | Phase::Running)
            && self.ran.server.as_ref() != Some(&Started::of(&self.settings, self.told()))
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
        if self.restarting.comfyui && !self.bundle_nodes_busy() && self.comfy.can_start() {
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

    /// The settings tab sections.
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
            self.update_group(theme, cx).into_any_element(),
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
        let setting = |words: &str| row().justify_between().child(setting_label(words));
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
        let saved = self.form.saved.then(|| note(theme, SAVED_NOTE));
        section(theme, "start", "サーバーの起動").child(
            card(theme, "card-start", "サーバーの起動")
                .child(note(
                    theme,
                    "保存すると、次にサーバーや ComfyUI を起動したときから使います。",
                ))
                .child(setting("成人向けカテゴリの辞書").child(restricted))
                .child(divider(theme))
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
                .child(divider(theme))
                .child(setting_label("サーバーの待ち受け先"))
                .child(self.listen_part(theme, cx))
                .child(divider(theme))
                .child(self.llm_part(theme, window, cx))
                .child(divider(theme))
                .child(
                    row()
                        .child(
                            primary_button(theme, "save-settings", "保存", true)
                                .on_click(cx.listener(|this, _, _, cx| this.save_settings(cx))),
                        )
                        .child(
                            button(theme, "revert-settings", "元に戻す", true)
                                .on_click(cx.listener(|this, _, _, cx| this.revert_settings(cx))),
                        ),
                )
                .children(saved)
                .children(self.restart_notice(theme, "settings", BOTH, cx)),
        )
    }

    /// The address of the LLM, and its model and key once there is one.
    fn llm_part(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let field = |id: &str, input: &Entity<TextInput>| {
            setting_field(theme, window, cx, (id, input), false)
        };
        div()
            .flex()
            .flex_col()
            .gap(SP_2)
            .child(setting_label("LLM の接続先"))
            .child(note(theme, LLM_NOTE))
            .child(field("llm-url", &self.form.llm_url))
            .children(self.wrong_with(theme, Field::LlmUrl, "llm-url"))
            .when(
                !self.form.llm_url.read(cx).text().trim().is_empty(),
                |part| {
                    part.child(setting_label("モデル名（任意）"))
                        .child(field("llm-model", &self.form.llm_model))
                        .child(setting_label("キー（任意）"))
                        .child(field("llm-key", &self.form.llm_key))
                },
            )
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
                    format!("家の中の機器からは {address} で開きます。"),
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
        frame.w(NUMBER_FIELD).font_features(tabular())
    } else {
        frame.w_full()
    }
}

/// The name of a setting.
fn setting_label(words: &str) -> gpui::Div {
    div()
        .font_weight(FontWeight::MEDIUM)
        .line_height(relative(1.5))
        .child(text(words.to_owned()))
}
