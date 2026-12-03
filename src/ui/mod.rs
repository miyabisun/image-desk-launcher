//! The window: where the desk is installed, with the folder changed through the system's folder
//! picker or put back to the default, and the theme. Every change is kept at once.

mod theme;
// The window's tests find what is drawn by its `debug_selector`, which GPUI records in debug
// builds alone: built with `--release` they would find nothing, so they are not built there.
#[cfg(test)]
#[cfg(debug_assertions)]
mod tests;
mod widgets;

use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext as _, Context, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, PathPromptOptions, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, TitlebarOptions, Window, WindowBounds,
    WindowOptions, actions, div, prelude::FluentBuilder as _, px, size,
};

use crate::{
    folder,
    settings::{Settings, ThemeChoice},
};

pub use self::theme::Theme;
use self::{
    theme::{FONT, FS_BODY, RADIUS_SM, SP_2, SP_3, SP_4, SP_5},
    widgets::{button, choice, group, note, row, text, trouble},
};

actions!(launcher, [FocusNext, FocusPrev]);

/// The window's size as it opens, and the smallest it can be made.
const WINDOW: (f32, f32) = (600., 400.);
const SMALLEST: (f32, f32) = (360., 300.);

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
    /// Why the settings file could not be read or kept, while it lasts.
    settings_trouble: Option<String>,
    /// Why the folder chosen last was not taken.
    folder_trouble: Option<String>,
    /// Whether the folder picker is open.
    choosing: bool,
    focus: FocusHandle,
}

impl Launcher {
    /// The window's view over the settings kept at `places` (and why they could not be read).
    pub fn new(
        places: Places,
        settings: Settings,
        settings_trouble: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // 自動 follows the system as it changes.
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        // The window takes the keyboard at once, for Tab to reach its parts.
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            places,
            settings,
            settings_trouble: settings_trouble.map(|error| {
                format!("設定を読み込めなかったため、既定の設定で開いています: {error}")
            }),
            folder_trouble: None,
            choosing: false,
            focus,
        }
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
    }

    /// Puts the install folder back to the default and keeps it.
    fn reset_folder(&mut self, cx: &mut Context<Self>) {
        self.folder_trouble = None;
        self.settings.install_folder = None;
        self.keep();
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
        // Nothing changes the folder while the picker is open; the default cannot be put back.
        let can_change = !self.choosing;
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

/// Runs the app: the window over the settings kept at `places`, until it is closed.
///
/// # Panics
///
/// When the system cannot open a window.
pub fn run(places: Places) {
    let (settings, trouble) = Settings::load(&places.settings);
    gpui_platform::application().run(move |cx: &mut App| {
        bind_keys(cx);
        cx.open_window(window_options(cx), |window, cx| {
            cx.new(|cx| Launcher::new(places, settings, trouble, window, cx))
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
