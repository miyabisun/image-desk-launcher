//! The launcher window: a single-row fixed header with three tabs (`ホーム`, `モデル`, `設定`)
//! and compact status dots, a conditional update banner when action or confirmation is needed,
//! and tab content organised with cards and clear button hierarchy.

mod models;
mod scrollbar;
mod server;
mod settings;
mod text_input;
mod theme;
mod update;
mod view_model;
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
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement as _, PathPromptOptions, Pixels, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TitlebarOptions, Window,
    WindowBounds, WindowOptions, actions, div, prelude::FluentBuilder as _, px, relative, size,
};
use image_desk_catalog::Catalog;
use image_desk_paths::System;

use crate::{
    comfyui::{
        install,
        phase::{Comfy, Event, Phase, elapsed},
        plan::{Installed, Layout, launch, plan},
    },
    folder,
    machine::{Machine, Stop, Tell},
    models::{catalogs::LocalState, queue::Queue, shelf::Shelf},
    settings::{Settings, ThemeChoice},
};

pub use self::theme::Theme;
pub use self::view_model::Tab;
use self::{
    theme::{FONT, FS_BODY, FS_SM, RADIUS_SM, SCROLLBAR, SP_2, SP_3, SP_4, SP_5, tabular},
    view_model::ModelFilter,
    widgets::{
        button, card, choice, destructive_button, log, note, progress, quiet_button, row, section,
        status_dot, text, trouble,
    },
};

actions!(launcher, [FocusNext, FocusPrev]);

/// Heeds what `events` tells while the view is there, by `heed`. What has come by the time
/// one is taken is heeded with it in one update, so that a burst of lines (a program writing
/// many at once) is laid out and drawn once, not once for each.
fn heed_bursts<V: 'static, E: 'static>(
    cx: &mut Context<V>,
    events: async_channel::Receiver<E>,
    mut heed: impl FnMut(&mut V, E, &mut Context<V>) + 'static,
) {
    cx.spawn(async move |this, cx| {
        while let Ok(event) = events.recv().await {
            let mut burst = vec![event];
            while let Ok(more) = events.try_recv() {
                burst.push(more);
            }
            let heeded = this.update(cx, |this, cx| {
                for event in burst {
                    heed(this, event, cx);
                }
            });
            if heeded.is_err() {
                break;
            }
        }
    })
    .detach();
}

/// The window's size as it opens, and the smallest it can be made.
const WINDOW: (f32, f32) = (640., 640.);
const SMALLEST: (f32, f32) = (360., 300.);

/// What the window says ComfyUI is, and what installing it takes.
const COMFYUI_NOTE: &str = "画像を描く ComfyUI と、それが動く Python・PyTorch をインストール先に入れて動かします。入れるには、モデルとは別に約 7 GB の空きが要ります。インストール先は［設定］で変えられます。";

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
    /// The settings file of the image-desk server, which the launcher writes what it keeps
    /// for the server into.
    pub server_settings: PathBuf,
    /// The executable of the server the launcher starts.
    pub server_program: PathBuf,
    /// Where the server keeps the pictures and their history: its own state directory.
    pub server_state: PathBuf,
    /// The launcher's own executable, which an update takes the place of.
    pub launcher_program: PathBuf,
    /// Where the repositories of the launcher and the server are looked for
    /// (`update::release::host`).
    pub update_host: String,
    /// The system whose archives of the releases an update takes.
    pub os: crate::update::release::Os,
}

impl Places {
    /// Where an update moves the server and the launcher, and unpacks them first: beside them.
    #[must_use]
    pub fn swap(&self) -> crate::update::swap::Places {
        let beside = self
            .launcher_program
            .parent()
            .map_or_else(PathBuf::new, Path::to_path_buf);
        crate::update::swap::Places {
            server: self.server_program.clone(),
            launcher: self.launcher_program.clone(),
            staged: beside.join(crate::update::swap::STAGED),
        }
    }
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
        use image_desk_paths::{System, config, install, launcher, server_program, state};

        let system = System::this();
        let var = |key: &str| std::env::var_os(key);
        // the server is installed in the same folder as the launcher
        let exe = std::env::current_exe().unwrap_or_default();
        let beside = exe.parent().map(Path::to_path_buf).unwrap_or_default();
        Self {
            settings: launcher(system, var).expect("the environment names a settings folder"),
            default_folder: install(system, var).expect("the environment names a data folder"),
            server_settings: config(system, var).expect("the environment names a settings folder"),
            server_program: server_program(&beside, system),
            server_state: state(system, var).expect("the environment names a state folder"),
            launcher_program: exe,
            update_host: crate::update::release::host(var),
            os: crate::update::release::Os::this(),
        }
    }
}

/// What an uninstall removes and what it leaves, by name and path.
struct Uninstall {
    removed: Vec<(&'static str, PathBuf)>,
    kept: Vec<(&'static str, PathBuf)>,
}

/// Collapsible UI panels toggled by the user.
#[derive(Debug, Default)]
struct Disclosures {
    comfy_log: bool,
    server_log: bool,
    catalog_url: bool,
}

pub struct Launcher {
    places: Places,
    settings: Settings,
    machine: Rc<dyn Machine>,
    tab: Tab,
    model_filter: ModelFilter,
    open: Disclosures,
    comfy: Comfy,
    /// What stops the install or ComfyUI going on.
    activity: Option<Box<dyn Stop>>,
    /// Counts the installs and starts: what an earlier one tells late is not heeded.
    generation: u64,
    /// When the stage of the install going on began.
    stage_began: Option<Instant>,
    /// Whether the window is redrawn each second for the time a stage has taken.
    ticking: bool,
    /// What an uninstall would remove and leave, while the user is asked whether to go on.
    confirming: Option<Uninstall>,
    /// The last lines the install or ComfyUI wrote out, and the file of all of them.
    feed: widgets::Feed,
    log_file: Option<PathBuf>,
    page_scroll: ScrollHandle,
    /// Where the pointer took hold of the page's thumb, and how far the page was scrolled then.
    dragging: Option<(Pixels, f32)>,
    /// Why the settings file could not be read or kept, while it lasts.
    settings_trouble: Option<String>,
    /// Why the settings file of the server could not be written, while it lasts.
    server_trouble: Option<String>,
    /// Why the folder chosen last was not taken.
    folder_trouble: Option<String>,
    /// Whether the folder picker is open.
    choosing: bool,
    /// What has been written into the log of the models of why the catalog failed.
    logged: std::collections::BTreeSet<String>,
    /// The local catalog and how reading it went.
    catalog: Catalog,
    catalog_state: LocalState,
    /// Whether a catalog download is under way.
    catalog_fetching: bool,
    /// A catalog URL waiting for overwrite confirmation because `catalog.yaml` already exists.
    confirming_catalog: Option<String>,
    /// What the models folder holds.
    shelf: Shelf,
    /// The bytes free on the drive of the models folder, or why that is not known.
    free: Result<u64, String>,
    /// The models being fetched or waiting to be.
    queue: Queue,
    /// What stops the fetch going on.
    fetching: Option<Box<dyn Stop>>,
    /// Counts the fetches: what an earlier one tells late is not heeded.
    fetch_generation: u64,
    /// A model whose removal the user is asked about.
    removing: Option<models::Removing>,
    /// UI and install state for catalog bundles.
    bundles: models::BundleState,
    /// The URL field for fetching the catalog, and why the last fetch or input failed.
    catalog_field: Entity<text_input::TextInput>,
    catalog_trouble: Option<crate::fetch::Why>,
    /// Where the server stands, what stops it, its log file and last lines, and which of its
    /// starts is heeded.
    serve: crate::server::phase::Serve,
    serving: Option<Box<dyn Stop>>,
    serve_log: Option<PathBuf>,
    serve_feed: widgets::Feed,
    serve_generation: u64,
    /// Whether ComfyUI and the server answered the last time they were asked.
    answers: server::Answers,
    /// Where the update stands, what stops its fetch, which of its fetches is heeded, and what
    /// ran before it.
    updater: crate::update::updater::Updater,
    updating: Option<Box<dyn Stop>>,
    update_generation: u64,
    before_update: crate::update::swap::Running,
    /// The settings as the window shows them, and how what runs was started.
    form: settings::Form,
    ran: settings::Ran,
    restarting: crate::update::swap::Running,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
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
        // ComfyUI, the server, the install and a fetch end with the launcher.
        let quit = cx.on_app_quit(|this, _| {
            if let Some(activity) = this.activity.take() {
                activity.kill();
            }
            if let Some(serving) = this.serving.take() {
                serving.kill();
            }
            if let Some(updating) = this.updating.take() {
                updating.kill();
            }
            if let Some(fetching) = this.fetching.take() {
                fetching.kill();
            }
            if let Some(node_stop) = this.bundles.node_stop.take() {
                node_stop.kill();
            }
            async {}
        });
        let theme = Theme::chosen(settings.theme, window.appearance());
        let catalog_field =
            cx.new(|cx| text_input::TextInput::new("空欄で既定のカタログを取得", "", theme, cx));
        let submitted = cx.subscribe_in(
            &catalog_field,
            window,
            |this, _, _: &text_input::Submitted, window, cx| this.fetch_typed_catalog(window, cx),
        );
        let changed = cx.subscribe(&catalog_field, |this, _, _: &text_input::Changed, cx| {
            if this.catalog_trouble.take().is_some() {
                cx.notify();
            }
        });
        let (form, mut subscriptions) = settings::Form::new(&settings, theme, cx);
        subscriptions.extend([quit, submitted, changed]);
        let updater = crate::update::updater::Updater::new(update::own_version(), places.os);
        let mut launcher = Self {
            places,
            settings,
            machine,
            tab: Tab::Home,
            model_filter: ModelFilter::All,
            open: Disclosures::default(),
            comfy: Comfy::found(Installed::Nothing),
            confirming: None,
            activity: None,
            generation: 0,
            stage_began: None,
            ticking: false,
            feed: widgets::Feed::new(LOG_LINES),
            log_file: None,
            page_scroll: ScrollHandle::new(),
            dragging: None,
            settings_trouble: settings_trouble.map(|error| {
                format!("設定を読み込めなかったため、既定の設定で開いています: {error}")
            }),
            server_trouble: None,
            folder_trouble: None,
            choosing: false,
            logged: std::collections::BTreeSet::new(),
            catalog: Catalog::default(),
            catalog_state: LocalState::Absent,
            catalog_fetching: false,
            confirming_catalog: None,
            shelf: Shelf::default(),
            free: Err(String::new()),
            queue: Queue::default(),
            fetching: None,
            fetch_generation: 0,
            removing: None,
            bundles: models::BundleState::default(),
            catalog_field,
            catalog_trouble: None,
            serve: crate::server::phase::Serve::default(),
            serving: None,
            serve_log: None,
            serve_feed: widgets::Feed::new(LOG_LINES),
            serve_generation: 0,
            answers: server::Answers::default(),
            updater,
            updating: None,
            update_generation: 0,
            before_update: crate::update::swap::Running::default(),
            form,
            ran: settings::Ran::default(),
            restarting: crate::update::swap::Running::default(),
            focus,
            _subscriptions: subscriptions,
        };
        launcher.load_local_catalog();
        launcher.look_at_folder();
        launcher.mend_update(cx);
        launcher.check_update(cx);
        Self::watch_answers(cx);
        launcher
    }

    /// Switches the active top-level tab and resets scroll position.
    pub fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        if tab == Tab::Settings {
            self.revert_settings(cx);
            self.form.home_address = self.machine.home_address();
        }
        self.page_scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    /// Where ComfyUI and what it runs in are in the install folder.
    #[must_use]
    pub fn layout(&self) -> Layout {
        Layout::new(self.install_folder().to_path_buf(), System::this())
    }

    /// Whether optional custom nodes are currently being installed for a bundle.
    pub(super) fn bundle_nodes_busy(&self) -> bool {
        self.bundles.node_install.is_some()
    }

    /// Whether the install folder can be changed right now.
    fn can_change_folder(&self) -> bool {
        !self.choosing
            && self.comfy.can_change_folder()
            && self.queue.idle()
            && !self.bundle_nodes_busy()
    }

    /// Finds how far ComfyUI is installed in the install folder, forgetting what went on in
    /// another.
    fn look_at_folder(&mut self) {
        self.comfy = Comfy::found(self.installed());
        self.feed.clear();
        self.open.comfy_log = false;
        self.log_file = install::last_log(&self.layout());
        self.confirming = None;
        self.removing = None;
        self.confirming_catalog = None;
        self.bundles.trouble.clear();
        self.bundles.notice.clear();
        self.look_at_models();
        self.tell_server();
    }

    /// How far ComfyUI is installed in the install folder.
    fn installed(&self) -> Installed {
        let layout = self.layout();
        plan(&layout).installed(install::marks(&layout))
    }

    /// Asks whether to remove the program, telling what goes and what stays.
    fn ask_uninstall(&mut self, cx: &mut Context<Self>) {
        if self.bundle_nodes_busy() || !self.comfy.can_uninstall() {
            return;
        }
        let layout = self.layout();
        let mut kept = layout.kept();
        kept.push(("ランチャーの設定", self.places.settings.clone()));
        kept.push((
            "サーバーのデータ（描いた画像と履歴）",
            self.places.server_state.clone(),
        ));
        kept.push(("サーバーの設定", self.places.server_settings.clone()));
        self.confirming = Some(Uninstall {
            // what was never made, or was let go after the install, is not named
            removed: layout
                .program()
                .into_iter()
                .filter(|(_, path)| path.exists())
                .collect(),
            kept,
        });
        cx.notify();
    }

    /// Removes the program, as the user agreed to.
    fn uninstall(&mut self, cx: &mut Context<Self>) {
        self.confirming = None;
        if self.bundle_nodes_busy() || !self.comfy.begin_uninstall() {
            cx.notify();
            return;
        }
        let layout = self.layout();
        tracing::info!("uninstall from {}", layout.root().display());
        let tell = self.listen(cx);
        self.machine.uninstall(layout, tell);
        cx.notify();
    }

    /// Installs ComfyUI into the install folder, from where an install before stopped.
    pub(super) fn install(&mut self, cx: &mut Context<Self>) {
        if self.bundle_nodes_busy() || !self.comfy.begin_install() {
            return;
        }
        let layout = self.layout();
        tracing::info!("install into {}", layout.root().display());
        self.log_file = Some(layout.logs().join("install.log"));
        self.open.comfy_log = true;
        let tell = self.listen(cx);
        self.activity = Some(self.machine.install(plan(&layout), layout, tell));
        self.tick(cx);
        cx.notify();
    }

    /// Starts ComfyUI.
    fn start(&mut self, cx: &mut Context<Self>) {
        if self.update_takes_over() || self.bundle_nodes_busy() || !self.comfy.begin_start() {
            return;
        }
        let launch = launch(&self.layout(), self.settings.comfyui_port);
        tracing::info!("ComfyUI starts at {}", launch.url);
        self.ran.comfyui_port = Some(self.settings.comfyui_port);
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
        self.feed.clear();
        let generation = self.generation;
        let (send, events) = async_channel::unbounded::<Event>();
        heed_bursts(cx, events, move |this, event, cx| {
            if this.generation == generation {
                this.heed(event);
                this.swap_when_stopped(cx);
                this.restart_when_stopped(cx);
                cx.notify();
            }
        });
        Arc::new(move |event| {
            let _ = send.try_send(event);
        })
    }

    fn heed(&mut self, event: Event) {
        match event {
            Event::Log(line) => self.feed.push(line),
            Event::InstallEnded(outcome) => {
                tracing::info!("install ended: {outcome:?}");
                let installed = self.installed();
                self.comfy.install_ended(outcome, installed);
                self.activity = None;
                self.stage_began = None;
            }
            Event::Removed(result) => {
                tracing::info!("uninstall ended: {result:?}");
                let installed = self.installed();
                self.comfy.removed(result, installed);
                self.log_file = install::last_log(&self.layout());
            }
            Event::Exited(ref how) => {
                tracing::info!("ComfyUI ended: {how}");
                self.comfy.apply(&event);
                if matches!(self.comfy.phase, Phase::Crashed(_)) {
                    self.open.comfy_log = true;
                }
                self.activity = None;
                self.answers.comfyui = false;
            }
            Event::Stage { .. } => {
                self.stage_began = Some(Instant::now());
                self.comfy.apply(&event);
            }
            Event::Answered => {
                self.comfy.apply(&event);
                self.answers.comfyui = true;
            }
            Event::Fetched { .. } => self.comfy.apply(&event),
        }
    }

    /// Redraws the window each second while an install or a fetch goes on, for the time its
    /// stage has taken and how fast the files come.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let going = this.update(cx, |this, cx| {
                    let installing =
                        matches!(this.comfy.phase, Phase::Installing { .. } | Phase::Stopping)
                            && this.activity.is_some();
                    let going = installing || this.fetching.is_some();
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
        if !self.can_change_folder() {
            return;
        }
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
        if !self.comfy.can_change_folder() || !self.queue.idle() || self.bundle_nodes_busy() {
            return;
        }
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
        if !self.can_change_folder() {
            return;
        }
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

    pub(super) fn install_group(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let folder = SharedString::from(self.install_folder().display().to_string());
        let can_change = self.can_change_folder();
        let can_reset = can_change && self.settings.install_folder.is_some();
        let change = button(theme, "change-folder", "変更…", can_change).when(can_change, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx)))
        });
        let reset = button(theme, "reset-folder", "既定に戻す", can_reset).when(can_reset, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.reset_folder(cx)))
        });
        section(theme, "install", "インストール先").child(
            card(theme, "card-install", "インストール先")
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
                        .bg(theme.surface)
                        .text_size(FS_SM)
                        .line_height(relative(1.5))
                        .child(text(folder)),
                )
                .child(row().child(change).child(reset))
                .children(
                    self.folder_trouble
                        .clone()
                        .map(|message| trouble(theme, "folder", message)),
                ),
        )
    }

    /// ComfyUI status card on the home tab: dot + name + state, 1-slot state toggle + quiet log
    /// toggle, progress bar, restart notice, low-frequency quiet uninstall, confirmation panel,
    /// failure line, and collapsible log box.
    fn comfyui_card(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let comfy = &self.comfy;
        let [(_, _, comfy_lamp), _] = self.lamps();
        let url = self.comfyui_url();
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
            .items_center()
            .gap(SP_2)
            .child(status_dot(theme, comfy_lamp))
            .child(
                div()
                    .text_size(FS_BODY)
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(relative(1.4))
                    .child(text("ComfyUI")),
            )
            .child(
                div()
                    .text_size(FS_SM)
                    .text_color(theme.muted)
                    .line_height(relative(1.4))
                    .child(text(comfy.state())),
            );

        let action_slot = self.comfyui_action(theme, cx);
        let can_open_log = self.log_file.as_deref().is_some_and(Path::is_file);
        let log_toggle = (!self.feed.is_empty() || can_open_log).then(|| {
            let label = if self.open.comfy_log {
                "ログを閉じる"
            } else {
                "ログ"
            };
            quiet_button(theme, "toggle-comfy-log", label, true).on_click(cx.listener(
                |this, _, _, cx| {
                    this.open.comfy_log = !this.open.comfy_log;
                    cx.notify();
                },
            ))
        });

        let nodes_busy = self.bundle_nodes_busy();
        let can_uninstall = comfy.can_uninstall() && !nodes_busy && self.confirming.is_none();
        let uninstall = can_uninstall.then(|| {
            quiet_button(theme, "uninstall", "アンインストール", true)
                .on_click(cx.listener(|this, _, _, cx| this.ask_uninstall(cx)))
        });

        let confirm = self
            .confirming
            .as_ref()
            .filter(|_| comfy.can_uninstall() && !nodes_busy)
            .map(|asked| Self::confirm_uninstall(asked, theme, cx));

        card(theme, "group-comfyui", "ComfyUI")
            .child(
                row()
                    .justify_between()
                    .child(state)
                    .child(row().children(action_slot).children(log_toggle)),
            )
            .when(comfy.introduces(), |c| c.child(note(theme, COMFYUI_NOTE)))
            .when(nodes_busy, |c| {
                c.child(note(theme, "機能セットのカスタムノードを導入中です。"))
            })
            .children(detail.map(|detail| {
                div()
                    .debug_selector(|| "comfyui-detail".to_owned())
                    .text_size(FS_SM)
                    .font_features(tabular())
                    .line_height(relative(1.5))
                    .text_color(theme.muted)
                    .child(text(detail))
                    .children(took.map(text))
            }))
            .children(
                comfy
                    .progress()
                    .map(|done| progress(theme, "comfyui", done)),
            )
            .children(self.restart_notice(theme, "comfyui", settings::COMFYUI, cx))
            .children(
                comfy
                    .trouble
                    .clone()
                    .map(|message| trouble(theme, "comfyui", message)),
            )
            .children(uninstall.map(|btn| row().child(btn)))
            .children(confirm)
            .children(self.comfyui_log_panel(theme, can_open_log, cx))
    }

    fn comfyui_action(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        if self.bundle_nodes_busy() {
            return None;
        }
        let comfy = &self.comfy;
        if comfy.can_stop() {
            Some(
                button(theme, "stop", "停止", true)
                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
            )
        } else if comfy.can_start() {
            Some(
                button(theme, "start", "起動", true)
                    .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
            )
        } else if comfy.can_install() {
            Some(
                button(theme, "install", comfy.install_label(), true)
                    .on_click(cx.listener(|this, _, _, cx| this.install(cx))),
            )
        } else {
            None
        }
    }

    fn comfyui_log_panel(
        &self,
        theme: &Theme,
        can_open_log: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let has_log = !self.feed.is_empty() || can_open_log;
        (self.open.comfy_log && has_log).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(SP_2)
                .when(!self.feed.is_empty(), |c| {
                    c.child(log(theme, "comfyui", &self.feed))
                })
                .when(can_open_log, |c| {
                    c.child(row().child(
                        quiet_button(theme, "open-log", "ログファイルを開く", true).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(file) = &this.log_file {
                                    this.machine.open(file, cx);
                                }
                            }),
                        ),
                    ))
                })
        })
    }

    /// The view, the whole page and how far down it is scrolled, as last laid out.
    fn page_extent(&self) -> (f32, f32, f32) {
        let view = f32::from(self.page_scroll.bounds().size.height);
        let hidden = f32::from(self.page_scroll.max_offset().y).max(0.);
        (view, view + hidden, -f32::from(self.page_scroll.offset().y))
    }

    /// The bar along the right edge while the page is taller than the window, with its thumb,
    /// which is dragged to scroll the page.
    fn page_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (view, content, scrolled) = self.page_extent();
        let (top, length) = scrollbar::thumb(view, content, scrolled)?;
        let (muted, held) = (theme.muted, self.dragging.is_some());
        Some(
            div()
                .id("page-bar")
                .absolute()
                .top_0()
                .right_0()
                .h_full()
                .w(SCROLLBAR)
                .child(
                    div()
                        .id("page-thumb")
                        .debug_selector(|| "page-thumb".to_owned())
                        .absolute()
                        .top(px(top))
                        .right(px(2.))
                        .w(SCROLLBAR - px(4.))
                        .h(px(length))
                        .rounded(RADIUS_SM)
                        .bg(muted)
                        .opacity(if held { 1. } else { 0.6 })
                        .hover(|s| s.opacity(1.))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                let (_, _, scrolled) = this.page_extent();
                                this.dragging = Some((event.position.y, scrolled));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                ),
        )
    }

    /// Scrolls the page as the thumb is dragged.
    fn drag_thumb(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((began, from)) = self.dragging else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.dragging = None;
            cx.notify();
            return;
        }
        let (view, content, _) = self.page_extent();
        let moved = f32::from(event.position.y - began);
        let scrolled = scrollbar::dragged(view, content, from, moved);
        self.page_scroll
            .set_offset(gpui::point(px(0.), px(-scrolled)));
        cx.notify();
    }

    /// The question before an uninstall: what goes, what stays, and the two answers (destructive
    /// confirm + secondary cancel).
    fn confirm_uninstall(
        asked: &Uninstall,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let list = |title: &str, items: &[(&'static str, PathBuf)]| {
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text(title.to_owned())),
                )
                .children(items.iter().map(|(name, path)| {
                    div()
                        .text_color(theme.muted)
                        .child(text(format!("{name}: {}", path.display())))
                }))
        };
        div()
            .id("confirm-uninstall")
            .debug_selector(|| "confirm-uninstall".to_owned())
            .role(Role::Group)
            .aria_label("アンインストールの確認")
            .flex()
            .flex_col()
            .gap(SP_3)
            .p(SP_3)
            .border_1()
            .border_color(theme.danger)
            .rounded(RADIUS_SM)
            .bg(theme.surface)
            .text_size(FS_SM)
            .line_height(relative(1.5))
            .child(text("ComfyUI をアンインストールしますか？"))
            .child(list("消える物", &asked.removed))
            .child(list("残る物", &asked.kept))
            .child(
                row()
                    .child(
                        destructive_button(theme, "uninstall-go", "アンインストールする", true)
                            .on_click(cx.listener(|this, _, _, cx| this.uninstall(cx))),
                    )
                    .child(button(theme, "uninstall-cancel", "やめる", true).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.confirming = None;
                            cx.notify();
                        }),
                    )),
            )
    }

    pub(super) fn theme_group(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        section(theme, "theme", "テーマ").child(
            card(theme, "card-theme", "テーマ").child(
                row().id("themes").role(Role::RadioGroup).children(
                    ThemeChoice::ALL.into_iter().map(|(option, name)| {
                        choice(theme, name, name, self.settings.theme == option).on_click(
                            cx.listener(move |this, _, _, cx| this.choose_theme(option, cx)),
                        )
                    }),
                ),
            ),
        )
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
        for field in [
            &self.catalog_field,
            &self.form.server_port,
            &self.form.comfyui_port,
            &self.form.llm_url,
            &self.form.llm_model,
            &self.form.llm_key,
        ] {
            field.update(cx, |field, _| field.set_theme(theme));
        }
        // The thumb is drawn from the page as it was laid out the frame before: once this
        // frame is laid out, the window is drawn again if the page changed with it.
        let drawn = self.page_extent();
        let this = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            let _ = this.update(cx, |this, cx| {
                if this.page_extent() != drawn {
                    cx.notify();
                }
            });
        });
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
            .relative()
            // a drag of the thumb goes on over the whole window
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.drag_thumb(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.dragging = None;
                    cx.notify();
                }),
            )
            .flex()
            .flex_col()
            // the 44px header stays fixed; the tab body under it scrolls
            .child(self.header_bar(&theme, window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("page")
                            .track_scroll(&self.page_scroll)
                            .size_full()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(if self.tab == Tab::Settings {
                                SP_5
                            } else {
                                SP_4
                            })
                            .p(SP_4)
                            .children(
                                self.settings_trouble
                                    .clone()
                                    .map(|message| trouble(&theme, "settings", message)),
                            )
                            .children(
                                self.server_trouble
                                    .clone()
                                    .map(|message| trouble(&theme, "server-settings", message)),
                            )
                            .children(self.update_banner(&theme, cx))
                            .map(|page| match self.tab {
                                Tab::Home => page
                                    .child(self.hero_card(&theme, cx))
                                    .child(self.comfyui_card(&theme, cx))
                                    .child(self.server_card(&theme, cx)),
                                Tab::Models => page.child(self.models_page(&theme, window, cx)),
                                Tab::Settings => {
                                    page.children(self.settings_page(&theme, window, cx))
                                }
                            }),
                    )
                    .children(self.page_bar(&theme, cx)),
            )
    }
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrev, None),
    ]);
    text_input::bind_keys(cx);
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
