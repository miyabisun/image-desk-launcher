//! The window: ComfyUI, installed, started and stopped with where it stands, how far its install
//! is and what it writes out; where the desk is installed, with the folder changed through the
//! system's folder picker or put back to the default; and the theme. Every choice is kept at
//! once.

mod theme;
// The window's tests find what is drawn by its `debug_selector`, which GPUI records in debug
// builds alone: built with `--release` they would find nothing, so they are not built there.
#[cfg(test)]
#[cfg(debug_assertions)]
mod tests;
mod widgets;

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    App, AppContext as _, Context, FocusHandle, Focusable, FontWeight, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, PathPromptOptions, Render, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TitlebarOptions,
    Window, WindowBounds, WindowOptions, actions, div, prelude::FluentBuilder as _, px, size,
};
use image_desk_paths::System;

use crate::{
    comfyui::{
        Machine, Stop, Tell, install,
        lines::Tail,
        phase::{Comfy, Event, Phase, elapsed},
        plan::{Layout, launch, plan},
    },
    folder,
    settings::{Settings, ThemeChoice},
};

pub use self::theme::Theme;
use self::{
    theme::{FONT, FS_BODY, FS_SM, RADIUS_SM, SP_1, SP_2, SP_3, SP_4, SP_5},
    widgets::{button, choice, group, log, note, progress, row, text, trouble},
};

actions!(launcher, [FocusNext, FocusPrev]);

/// The window's size as it opens, and the smallest it can be made.
const WINDOW: (f32, f32) = (640., 640.);
const SMALLEST: (f32, f32) = (360., 300.);

/// What the window says ComfyUI is, and what installing it takes.
const COMFYUI_NOTE: &str = "画像を描く ComfyUI と、それが動く Python・PyTorch をインストール先に入れて動かします。入れるには、モデルとは別に約 7 GB の空きが要ります。";

/// How many of the lines ComfyUI or the install wrote out the window keeps.
const LOG_LINES: usize = 500;

/// What the window says the install folder is for.
const INSTALL_NOTE: &str =
    "ComfyUI・モデル・サーバーを置く場所です。モデルは 1 つで数〜十数 GB あります。";

/// Where the launcher keeps its settings, and the folder it installs into unless the user
/// chooses another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub settings: PathBuf,
    pub default_folder: PathBuf,
}

impl Places {
    /// The places of the user running the launcher (`image_desk_paths`).
    ///
    /// # Panics
    ///
    /// When the environment names no folder for them, which a Windows or Linux session always
    /// does (`APPDATA` and `LOCALAPPDATA`, or `HOME`).
    #[must_use]
    pub fn of_this_user() -> Self {
        use image_desk_paths::{System, install, launcher};

        let system = System::this();
        let var = |key: &str| std::env::var_os(key);
        Self {
            settings: launcher(system, var).expect("the environment names a settings folder"),
            default_folder: install(system, var).expect("the environment names a data folder"),
        }
    }
}

pub struct Launcher {
    places: Places,
    settings: Settings,
    machine: Rc<dyn Machine>,
    comfy: Comfy,
    /// What stops the install or ComfyUI going on.
    activity: Option<Box<dyn Stop>>,
    /// Counts the installs and starts: what an earlier one tells late is not heeded.
    generation: u64,
    /// When the stage of the install going on began.
    stage_began: Option<Instant>,
    /// Whether the window is redrawn each second for the time a stage has taken.
    ticking: bool,
    /// The last lines the install or ComfyUI wrote out, and the file of all of them.
    lines: Tail,
    log_file: Option<PathBuf>,
    log_scroll: ScrollHandle,
    /// Why the settings file could not be read or kept, while it lasts.
    settings_trouble: Option<String>,
    /// Why the folder chosen last was not taken.
    folder_trouble: Option<String>,
    /// Whether the folder picker is open.
    choosing: bool,
    focus: FocusHandle,
    _quit: Subscription,
}

impl Launcher {
    /// The window's view over the settings kept at `places` (and why they could not be read),
    /// installing and starting ComfyUI by `machine`.
    pub fn new(
        places: Places,
        settings: Settings,
        settings_trouble: Option<String>,
        machine: Rc<dyn Machine>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // 自動 follows the system as it changes.
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        // The window takes the keyboard at once, for Tab to reach its parts.
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        // ComfyUI and the install end with the launcher.
        let quit = cx.on_app_quit(|this, _| {
            if let Some(activity) = this.activity.take() {
                activity.kill();
            }
            async {}
        });
        let mut launcher = Self {
            places,
            settings,
            machine,
            comfy: Comfy::found(Some(0)),
            activity: None,
            generation: 0,
            stage_began: None,
            ticking: false,
            lines: Tail::new(LOG_LINES),
            log_file: None,
            log_scroll: ScrollHandle::new(),
            settings_trouble: settings_trouble.map(|error| {
                format!("設定を読み込めなかったため、既定の設定で開いています: {error}")
            }),
            folder_trouble: None,
            choosing: false,
            focus,
            _quit: quit,
        };
        launcher.look_at_folder();
        launcher
    }

    /// Where ComfyUI and what it runs in are in the install folder.
    #[must_use]
    pub fn layout(&self) -> Layout {
        Layout::new(self.install_folder().to_path_buf(), System::this())
    }

    /// Finds how far ComfyUI is installed in the install folder, forgetting what went on in
    /// another.
    fn look_at_folder(&mut self) {
        let layout = self.layout();
        self.comfy = Comfy::found(plan(&layout).first_pending(install::marks(&layout)));
        self.lines.clear();
        self.log_file = None;
    }

    /// Installs ComfyUI into the install folder, from where an install before stopped.
    fn install(&mut self, cx: &mut Context<Self>) {
        if !self.comfy.begin_install() {
            return;
        }
        let layout = self.layout();
        tracing::info!("install into {}", layout.root().display());
        self.log_file = Some(layout.logs().join("install.log"));
        let tell = self.listen(cx);
        self.activity = Some(self.machine.install(plan(&layout), layout, tell));
        self.tick(cx);
        cx.notify();
    }

    /// Starts ComfyUI.
    fn start(&mut self, cx: &mut Context<Self>) {
        if !self.comfy.begin_start() {
            return;
        }
        let launch = launch(&self.layout(), self.settings.comfyui_port);
        tracing::info!("ComfyUI starts at {}", launch.url);
        self.log_file = Some(launch.log.clone());
        let tell = self.listen(cx);
        match self.machine.start(launch, tell) {
            Ok(activity) => self.activity = Some(activity),
            Err(why) => {
                tracing::warn!("ComfyUI cannot be started: {why}");
                self.comfy.start_failed(&why);
            }
        }
        cx.notify();
    }

    /// Stops the install or ComfyUI.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.comfy.begin_stop()
            && let Some(activity) = &self.activity
        {
            tracing::info!("stop asked");
            activity.stop();
        }
        cx.notify();
    }

    /// What an install or a start begun now tells is heeded, and what an earlier one tells
    /// no more.
    fn listen(&mut self, cx: &mut Context<Self>) -> Tell {
        self.generation += 1;
        self.lines.clear();
        let generation = self.generation;
        let (send, events) = async_channel::unbounded::<Event>();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let heeded = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        this.heed(event);
                        cx.notify();
                    }
                });
                if heeded.is_err() {
                    break;
                }
            }
        })
        .detach();
        Arc::new(move |event| {
            let _ = send.try_send(event);
        })
    }

    fn heed(&mut self, event: Event) {
        match event {
            Event::Log(line) => {
                let max = self.log_scroll.max_offset().y;
                let following = max <= px(0.) || -self.log_scroll.offset().y >= max - px(1.);
                self.lines.push(line);
                if following {
                    self.log_scroll.scroll_to_bottom();
                }
            }
            Event::InstallEnded(outcome) => {
                tracing::info!("install ended: {outcome:?}");
                let layout = self.layout();
                let pending = plan(&layout).first_pending(install::marks(&layout));
                self.comfy.install_ended(outcome, pending);
                self.activity = None;
                self.stage_began = None;
            }
            Event::Exited(ref how) => {
                tracing::info!("ComfyUI ended: {how}");
                self.comfy.apply(&event);
                self.activity = None;
            }
            Event::Stage { .. } => {
                self.stage_began = Some(Instant::now());
                self.comfy.apply(&event);
            }
            Event::Fetched { .. } | Event::Answered => self.comfy.apply(&event),
        }
    }

    /// Redraws the window each second while an install goes on, for the time its stage has
    /// taken.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let going = this.update(cx, |this, cx| {
                    let going =
                        matches!(this.comfy.phase, Phase::Installing { .. } | Phase::Stopping)
                            && this.activity.is_some();
                    this.ticking = going;
                    cx.notify();
                    going
                });
                if !matches!(going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The folder the desk is installed into.
    #[must_use]
    pub fn install_folder(&self) -> &Path {
        self.settings
            .install_folder
            .as_deref()
            .unwrap_or(&self.places.default_folder)
    }

    /// Opens the system's folder picker; the folder picked is taken if it can be written in.
    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        self.choosing = true;
        cx.notify();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("このフォルダにする".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| {
                this.choosing = false;
                match picked {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.take_folder(path);
                        }
                    }
                    Ok(Err(error)) => {
                        this.folder_trouble =
                            Some(format!("フォルダを選ぶ画面を開けませんでした: {error:#}"));
                    }
                    // closed without a folder
                    Ok(Ok(None)) | Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes `path` as the install folder if the desk can be installed there, and keeps it.
    fn take_folder(&mut self, path: PathBuf) {
        if let Err(error) = folder::check(&path) {
            self.folder_trouble = Some(format!(
                "このフォルダは使えません: {}（{error}）",
                path.display()
            ));
            return;
        }
        self.folder_trouble = None;
        self.settings.install_folder = (path != self.places.default_folder).then_some(path);
        self.keep();
        self.look_at_folder();
    }

    /// Puts the install folder back to the default and keeps it.
    fn reset_folder(&mut self, cx: &mut Context<Self>) {
        self.folder_trouble = None;
        self.settings.install_folder = None;
        self.keep();
        self.look_at_folder();
        cx.notify();
    }

    fn choose_theme(&mut self, choice: ThemeChoice, cx: &mut Context<Self>) {
        self.settings.theme = choice;
        self.keep();
        cx.notify();
    }

    /// Keeps the settings for the next start, or tells why they could not be.
    fn keep(&mut self) {
        self.settings_trouble = self
            .settings
            .save(&self.places.settings)
            .err()
            .map(|error| format!("設定を保存できませんでした: {error}"));
    }

    fn install_group(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let folder = SharedString::from(self.install_folder().display().to_string());
        // Nothing changes the folder while the picker is open, nor while ComfyUI is installed
        // or runs in it; the default cannot be put back.
        let can_change = !self.choosing && self.comfy.can_change_folder();
        let can_reset = can_change && self.settings.install_folder.is_some();
        let change = button(theme, "change-folder", "変更…", can_change).when(can_change, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx)))
        });
        let reset = button(theme, "reset-folder", "既定に戻す", can_reset).when(can_reset, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.reset_folder(cx)))
        });
        group(theme, "install", "インストール先")
            .child(note(theme, INSTALL_NOTE))
            .child(
                div()
                    .id("install-folder")
                    .debug_selector(|| "install-folder".to_owned())
                    .role(Role::Label)
                    .aria_label(folder.clone())
                    .px(SP_3)
                    .py(SP_2)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(RADIUS_SM)
                    .bg(theme.surface_raised)
                    .text_size(FS_BODY)
                    .line_height(gpui::relative(1.5))
                    .child(text(folder)),
            )
            .child(row().child(change).child(reset))
            .children(
                self.folder_trouble
                    .clone()
                    .map(|message| trouble(theme, "folder", message)),
            )
    }

    fn comfyui_group(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let comfy = &self.comfy;
        let url = format!("http://127.0.0.1:{}", self.settings.comfyui_port);
        let detail = comfy.detail(&url);
        let took = self
            .stage_began
            .filter(|_| matches!(comfy.phase, Phase::Installing { .. }))
            .map(|began| format!("経過 {}", elapsed(began.elapsed())));
        let state = div()
            .id("comfyui-state")
            .role(Role::Status)
            .aria_label(match &detail {
                Some(detail) => format!("{}: {detail}", comfy.state()),
                None => comfy.state().to_owned(),
            })
            .flex()
            .flex_col()
            .gap(SP_1)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(gpui::relative(1.5))
                    .child(text(comfy.state())),
            )
            .children(detail.map(|detail| {
                row()
                    .gap_x(SP_2)
                    .gap_y(px(0.))
                    .text_size(FS_SM)
                    .line_height(gpui::relative(1.5))
                    .text_color(theme.muted)
                    .child(text(detail))
                    .children(took.map(text))
            }));
        let (can_install, can_start, can_stop) =
            (comfy.can_install(), comfy.can_start(), comfy.can_stop());
        let can_open_log = self.log_file.as_deref().is_some_and(Path::is_file);
        let buttons = row()
            .child(
                button(theme, "install", comfy.install_label(), can_install)
                    .when(can_install, |b| {
                        b.on_click(cx.listener(|this, _, _, cx| this.install(cx)))
                    }),
            )
            .child(
                button(theme, "start", "起動", can_start).when(can_start, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.start(cx)))
                }),
            )
            .child(button(theme, "stop", "停止", can_stop).when(can_stop, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
            }))
            .child(
                button(theme, "open-log", "ログを開く", can_open_log).when(can_open_log, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| {
                        if let Some(file) = &this.log_file {
                            cx.open_with_system(file);
                        }
                    }))
                }),
            );
        group(theme, "comfyui", "ComfyUI")
            .child(note(theme, COMFYUI_NOTE))
            .child(state)
            .children(
                comfy
                    .progress()
                    .map(|done| progress(theme, "comfyui", done)),
            )
            .child(buttons)
            .children(
                comfy
                    .trouble
                    .clone()
                    .map(|message| trouble(theme, "comfyui", message)),
            )
            .when(!self.lines.is_empty(), |group| {
                group.child(log(theme, "comfyui", self.lines.iter(), &self.log_scroll))
            })
    }

    fn theme_group(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        group(theme, "theme", "テーマ").child(row().id("themes").role(Role::RadioGroup).children(
            ThemeChoice::ALL.into_iter().map(|(option, name)| {
                choice(theme, name, name, self.settings.theme == option)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_theme(option, cx)))
            }),
        ))
    }
}

impl Focusable for Launcher {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::chosen(self.settings.theme, window.appearance());
        div()
            .id("launcher")
            .key_context("Launcher")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &FocusNext, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPrev, window, cx| window.focus_prev(cx)))
            .size_full()
            .bg(theme.surface)
            .text_color(theme.on_surface)
            .font_family(FONT)
            .text_size(FS_BODY)
            .child(
                div()
                    .id("page")
                    .size_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(SP_5)
                    .p(SP_4)
                    .children(
                        self.settings_trouble
                            .clone()
                            .map(|message| trouble(&theme, "settings", message)),
                    )
                    .child(self.comfyui_group(&theme, cx))
                    .child(self.install_group(&theme, cx))
                    .child(self.theme_group(&theme, cx)),
            )
    }
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrev, None),
    ]);
}

/// The options the window opens with: centred on the main display at its first size.
pub fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(gpui::Bounds::centered(
            None,
            size(px(WINDOW.0), px(WINDOW.1)),
            cx,
        ))),
        window_min_size: Some(size(px(SMALLEST.0), px(SMALLEST.1))),
        titlebar: Some(TitlebarOptions {
            title: Some("image-desk".into()),
            ..Default::default()
        }),
        app_id: Some("image-desk-launcher".into()),
        ..Default::default()
    }
}

/// Runs the app: the window over the settings kept at `places`, installing and starting
/// ComfyUI by `machine`, until it is closed.
///
/// # Panics
///
/// When the system cannot open a window.
pub fn run(places: Places, machine: Rc<dyn Machine>) {
    let (settings, trouble) = Settings::load(&places.settings);
    gpui_platform::application().run(move |cx: &mut App| {
        bind_keys(cx);
        cx.open_window(window_options(cx), |window, cx| {
            cx.new(|cx| Launcher::new(places, settings, trouble, machine, window, cx))
        })
        .expect("the window opens");
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}
