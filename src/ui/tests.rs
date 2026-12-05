//! The window as a user drives it: what it shows, what the folder picker and the choices change,
//! what is kept in the settings file for the next start, and how ComfyUI is installed, started
//! and stopped, with a machine that does nothing but write down what it is asked and lets the
//! test tell what happens.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, px, size};
use image_desk_paths::System;

use super::{Launcher, Places, bind_keys};
use crate::{
    child,
    comfyui::{
        phase::Event,
        plan::{Launch, Layout, Plan, plan},
    },
    machine::{Machine, Outcome, Stop, Tell},
    models::{
        download::{self, Job},
        plan::wants,
        shelf,
    },
    settings::{Settings, ThemeChoice},
    update::{
        release::{Latest, Os, Program},
        swap::{Mended, NewServer, Record},
        updater::Installed,
    },
};

/// A machine that writes down what it is asked: the test tells the window what happens through
/// `tell`, and counts the stops.
#[derive(Default)]
struct Fake {
    installs: RefCell<Vec<(Plan, Layout)>>,
    starts: RefCell<Vec<Launch>>,
    tell: RefCell<Option<Tell>>,
    stops: Arc<AtomicUsize>,
    kills: Arc<AtomicUsize>,
    /// Why a start fails, if it does.
    refuse: Option<String>,
    uninstalls: RefCell<Vec<Layout>>,
    opened: RefCell<Vec<PathBuf>>,
    /// The models asked to be fetched, and what tells the window of the last one.
    fetches: RefCell<Vec<Job>>,
    fetch_tell: RefCell<Option<download::Tell>>,
    /// The bytes free on the drive: plenty unless set.
    free: Option<u64>,
    /// The catalogs asked of the web, each with what answers it.
    reads: RefCell<Vec<(String, Reply)>>,
    /// The servers started, what tells the window of the last one, why a start fails if it
    /// does, and the stops and kills of the server.
    serves: RefCell<Vec<Launch>>,
    serve_tell: RefCell<Option<child::Tell>>,
    serve_refuse: Option<String>,
    serve_stops: Arc<AtomicUsize>,
    serve_kills: Arc<AtomicUsize>,
    /// The addresses that answer when asked, and every address asked.
    answering: RefCell<Vec<String>>,
    probes: RefCell<Vec<String>>,
    /// The addresses opened in the browser.
    browsed: RefCell<Vec<String>>,
    /// The lookups of the latest releases, each with what answers it.
    lookups: RefCell<Vec<(String, Lookup)>>,
    /// The asks of the server's version, each with what answers it.
    versions_asked: RefCell<Vec<(PathBuf, Asked)>>,
    /// The updates fetched, what tells the window of the last one, and its stops.
    update_jobs: RefCell<Vec<crate::update::fetch::Job>>,
    update_tell: RefCell<Option<crate::update::Tell>>,
    update_stops: Arc<AtomicUsize>,
    /// The updates put in place, and why one fails, if it does.
    swaps: RefCell<Vec<(PathBuf, Record)>>,
    swap_refuse: Option<String>,
    /// The launchers started anew.
    relaunched: RefCell<Vec<PathBuf>>,
    /// What came of the update before, told once as the window opens, and where it was asked.
    mended: RefCell<Option<Mended>>,
    mend_asked: RefCell<Vec<(PathBuf, crate::update::swap::Places)>>,
}

/// What answers a lookup of the latest release.
type Lookup = Box<dyn FnOnce(Result<Latest, String>) + Send>;

/// What answers the ask of the server's version.
type Asked = Box<dyn FnOnce(Installed) + Send>;

/// What answers a catalog asked of the web.
type Reply = Box<dyn FnOnce(Result<String, crate::fetch::Why>) + Send>;

/// Why a catalog of the web could not be read, as the machine tells it.
fn unread(short: &str) -> crate::fetch::Why {
    crate::fetch::Why {
        short: short.to_owned(),
        full: format!("https://example.com: {short}: the whole story"),
    }
}

struct Counted {
    stops: Arc<AtomicUsize>,
    kills: Arc<AtomicUsize>,
}

impl Stop for Counted {
    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::Relaxed);
    }

    fn kill(&self) {
        self.kills.fetch_add(1, Ordering::Relaxed);
    }
}

impl Fake {
    fn counted(&self) -> Box<dyn Stop> {
        Box::new(Counted {
            stops: Arc::clone(&self.stops),
            kills: Arc::clone(&self.kills),
        })
    }

    fn stops(&self) -> usize {
        self.stops.load(Ordering::Relaxed)
    }
}

impl Machine for Fake {
    fn install(&self, plan: Plan, layout: Layout, tell: Tell) -> Box<dyn Stop> {
        self.installs.borrow_mut().push((plan, layout));
        *self.tell.borrow_mut() = Some(tell);
        self.counted()
    }

    fn start(&self, launch: Launch, tell: Tell) -> Result<Box<dyn Stop>, String> {
        self.starts.borrow_mut().push(launch);
        if let Some(why) = &self.refuse {
            return Err(why.clone());
        }
        *self.tell.borrow_mut() = Some(tell);
        Ok(self.counted())
    }

    fn uninstall(&self, layout: Layout, tell: Tell) {
        self.uninstalls.borrow_mut().push(layout);
        *self.tell.borrow_mut() = Some(tell);
    }

    fn open(&self, path: &Path, _: &gpui::App) {
        self.opened.borrow_mut().push(path.to_path_buf());
    }

    fn fetch(&self, job: Job, tell: download::Tell) -> Box<dyn Stop> {
        self.fetches.borrow_mut().push(job);
        *self.fetch_tell.borrow_mut() = Some(tell);
        self.counted()
    }

    fn free(&self, _: &Path) -> Result<u64, String> {
        Ok(self.free.unwrap_or(1 << 40))
    }

    fn read(&self, url: String, done: Reply) {
        self.reads.borrow_mut().push((url, done));
    }

    fn serve(&self, launch: Launch, tell: child::Tell) -> Result<Box<dyn Stop>, String> {
        self.serves.borrow_mut().push(launch);
        if let Some(why) = &self.serve_refuse {
            return Err(why.clone());
        }
        *self.serve_tell.borrow_mut() = Some(tell);
        Ok(Box::new(Counted {
            stops: Arc::clone(&self.serve_stops),
            kills: Arc::clone(&self.serve_kills),
        }))
    }

    fn probe(&self, url: String, done: Box<dyn FnOnce(bool) + Send>) {
        let answers = self.answering.borrow().contains(&url);
        self.probes.borrow_mut().push(url);
        done(answers);
    }

    fn open_url(&self, url: &str, _: &gpui::App) {
        self.browsed.borrow_mut().push(url.to_owned());
    }

    fn latest(&self, source: String, done: Lookup) {
        self.lookups.borrow_mut().push((source, done));
    }

    fn installed(&self, program: PathBuf, done: Asked) {
        self.versions_asked.borrow_mut().push((program, done));
    }

    fn fetch_update(
        &self,
        job: crate::update::fetch::Job,
        tell: crate::update::Tell,
    ) -> Box<dyn Stop> {
        self.update_jobs.borrow_mut().push(job);
        *self.update_tell.borrow_mut() = Some(tell);
        Box::new(Counted {
            stops: Arc::clone(&self.update_stops),
            kills: Arc::new(AtomicUsize::new(0)),
        })
    }

    fn swap(&self, path: &Path, record: &mut Record) -> Result<(), String> {
        self.swaps
            .borrow_mut()
            .push((path.to_path_buf(), record.clone()));
        self.swap_refuse.clone().map_or(Ok(()), Err)
    }

    fn relaunch(&self, launcher: &Path, _: &mut gpui::App) -> Result<(), String> {
        self.relaunched.borrow_mut().push(launcher.to_path_buf());
        Ok(())
    }

    fn home_address(&self) -> Option<std::net::IpAddr> {
        Some(std::net::IpAddr::from([192, 0, 2, 7]))
    }

    fn mend(&self, path: &Path, places: &crate::update::swap::Places) -> Option<Mended> {
        self.mend_asked
            .borrow_mut()
            .push((path.to_path_buf(), places.clone()));
        self.mended.borrow_mut().take()
    }
}

/// A window tall enough for every group to be on the screen.
const TALL: f32 = 2400.;

/// The places of a window in `dir`, apart from every other test's.
fn places(dir: &Path) -> Places {
    Places {
        settings: dir.join("config").join("image-desk").join("launcher.yaml"),
        default_folder: dir.join("data").join("image-desk"),
        server_settings: dir.join("config").join("image-desk").join("config.yaml"),
        server_program: dir.join("program").join("image-desk"),
        server_state: dir.join("state").join("image-desk"),
        launcher_program: dir.join("program").join("image-desk-launcher"),
        update_host: "https://example.com".to_owned(),
        // where the releases have archives of both
        os: Os::Windows,
    }
}

/// The window over what `places` keeps, as it opens.
fn open<'a>(
    cx: &'a mut TestAppContext,
    places: &Places,
) -> (Entity<Launcher>, &'a mut VisualTestContext) {
    open_with(cx, places, Rc::new(Fake::default()))
}

/// The window over what `places` keeps, as it opens, with `machine`.
fn open_with<'a>(
    cx: &'a mut TestAppContext,
    places: &Places,
    machine: Rc<Fake>,
) -> (Entity<Launcher>, &'a mut VisualTestContext) {
    let (settings, trouble) = Settings::load(&places.settings);
    cx.update(bind_keys);
    let places = places.clone();
    let (launcher, vcx) = cx.add_window_view(move |window, cx| {
        Launcher::new(places, settings, trouble, machine, window, cx)
    });
    // tall enough for every group to be on the screen
    vcx.simulate_resize(size(px(640.), px(TALL)));
    vcx.run_until_parked();
    (launcher, vcx)
}

fn leak(selector: String) -> &'static str {
    Box::leak(selector.into_boxed_str())
}

fn bounds(vcx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    vcx.run_until_parked();
    vcx.debug_bounds(leak(selector.to_owned()))
}

/// Whether this text is on the screen.
fn shows(vcx: &mut VisualTestContext, text: &str) -> bool {
    bounds(vcx, &format!("text:{text}")).is_some()
}

fn shown_folder(vcx: &mut VisualTestContext, folder: &Path) -> bool {
    shows(vcx, &folder.display().to_string())
}

fn click(vcx: &mut VisualTestContext, selector: &str) {
    let at = bounds(vcx, selector)
        .unwrap_or_else(|| panic!("{selector} is not on the screen"))
        .center();
    vcx.simulate_click(at, Modifiers::none());
    vcx.run_until_parked();
}

/// Keys pressed and released one after another, as a keyboard sends them ("tab enter"): a
/// button answers Enter as it is released.
fn keys(vcx: &mut VisualTestContext, keystrokes: &str) {
    for stroke in keystrokes.split_whitespace() {
        let keystroke = gpui::Keystroke::parse(leak(stroke.to_owned())).expect("a keystroke");
        vcx.simulate_keystrokes(stroke);
        vcx.simulate_event(gpui::KeyUpEvent { keystroke });
        vcx.run_until_parked();
    }
}

/// Answers the folder picker with `folder` (none: closed without one), checking that it asks
/// for one folder.
fn pick(vcx: &mut VisualTestContext, folder: Option<&Path>) {
    assert!(vcx.did_prompt_for_paths(), "the folder picker is open");
    vcx.simulate_path_prompt_response(|options| {
        assert!(
            options.directories && !options.files && !options.multiple,
            "one folder is asked for"
        );
        folder.map(|folder| vec![folder.to_path_buf()])
    });
    vcx.run_until_parked();
}

/// Switches to the Settings tab (when `open` is true) or back to the Home tab.
fn settings_view(vcx: &mut VisualTestContext, open: bool) {
    if open {
        click(vcx, "tab-settings");
    } else {
        click(vcx, "tab-home");
    }
    assert_eq!(
        bounds(vcx, "group-start").is_some(),
        open,
        "the settings are open: {open}"
    );
}

/// Switches to the Models tab.
fn models_view(vcx: &mut VisualTestContext) {
    click(vcx, "tab-models");
    assert!(
        bounds(vcx, "group-models").is_some(),
        "the models tab is open"
    );
}

fn kept(places: &Places) -> (Settings, Option<String>) {
    Settings::load(&places.settings)
}

#[gpui::test]
fn with_nothing_kept_it_shows_the_default_folder_and_writes_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(
        !shown_folder(vcx, &places.default_folder),
        "in the settings"
    );
    settings_view(vcx, true);
    assert!(shown_folder(vcx, &places.default_folder));
    assert!(shows(vcx, "インストール先") && shows(vcx, "テーマ"));
    for name in ["自動", "ライト", "ダーク"] {
        assert!(bounds(vcx, &format!("choice-{name}")).is_some(), "{name}");
    }
    assert!(bounds(vcx, "trouble-settings").is_none());
    // the default cannot be put back: nothing happens
    click(vcx, "button-reset-folder");
    assert!(shown_folder(vcx, &places.default_folder));
    assert!(!places.settings.exists(), "nothing was chosen to keep");
}

#[gpui::test]
fn a_folder_picked_is_shown_kept_and_put_back_to_the_default(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let picked = dir.path().join("ドライブ D").join("image-desk");
    std::fs::create_dir_all(&picked).unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    pick(vcx, Some(&picked));
    assert!(shown_folder(vcx, &picked));
    assert!(!shown_folder(vcx, &places.default_folder));
    assert_eq!(kept(&places).0.install_folder, Some(picked.clone()));

    // the next start opens on it
    let mut next = TestAppContext::single();
    let (_, again) = open(&mut next, &places);
    settings_view(again, true);
    assert!(shown_folder(again, &picked));

    click(vcx, "button-reset-folder");
    assert!(shown_folder(vcx, &places.default_folder));
    assert_eq!(kept(&places), (Settings::default(), None));
}

#[gpui::test]
fn picking_the_default_folder_keeps_no_folder(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    std::fs::create_dir_all(&places.default_folder).unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    pick(vcx, Some(&places.default_folder));
    assert!(shown_folder(vcx, &places.default_folder));
    assert_eq!(kept(&places).0.install_folder, None, "the default follows");
}

#[gpui::test]
fn a_folder_it_cannot_install_into_is_refused_and_the_one_before_stays(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let missing = dir.path().join("missing");
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    pick(vcx, Some(&missing));
    assert!(shown_folder(vcx, &places.default_folder));
    assert!(shows(
        vcx,
        &format!(
            "このフォルダは使えません: {}（フォルダではありません）",
            missing.display()
        )
    ));
    assert!(!places.settings.exists(), "nothing was kept");

    // another pick that works takes the trouble away
    let picked = dir.path().join("picked");
    std::fs::create_dir(&picked).unwrap();
    click(vcx, "button-change-folder");
    pick(vcx, Some(&picked));
    assert!(shown_folder(vcx, &picked));
    assert!(bounds(vcx, "trouble-folder").is_none());
}

#[gpui::test]
fn closing_the_picker_changes_nothing_and_it_opens_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    // pressed again while it is open: the one picker stays
    click(vcx, "button-change-folder");
    pick(vcx, None);
    assert!(!vcx.did_prompt_for_paths(), "one picker was opened");
    assert!(shown_folder(vcx, &places.default_folder));
    assert!(!places.settings.exists());
    click(vcx, "button-change-folder");
    assert!(vcx.did_prompt_for_paths(), "it opens again");
}

#[gpui::test]
fn the_keyboard_reaches_the_install_and_the_folder_picker(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    // Header tabs come first: tab-home, tab-models, tab-settings.
    keys(vcx, "tab tab tab enter");
    assert!(
        bounds(vcx, "group-start").is_some(),
        "Tab to settings tab then Enter opens the settings"
    );
    // From tab-settings: 2 Shift+Tabs pass tab-models and tab-home, wrapping to the end of
    // settings (choice-ダーク, choice-ライト, choice-自動; reset is disabled), then change-folder.
    keys(
        vcx,
        "shift-tab shift-tab shift-tab shift-tab shift-tab shift-tab enter",
    );
    assert!(
        vcx.did_prompt_for_paths(),
        "Shift+Tab to change-folder then Enter opens it"
    );
    pick(vcx, None);
    assert!(fake.installs.borrow().is_empty());

    let mut again = TestAppContext::single();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(&mut again, &places, Rc::clone(&fake));
    // Past the 3 header tabs, the first action button is the hero primary button (ComfyUI を導入).
    keys(vcx, "tab tab tab tab enter");
    assert_eq!(
        fake.installs.borrow().len(),
        1,
        "Tab past header tabs to hero primary, then Enter installs"
    );
}

#[gpui::test]
fn each_theme_chosen_is_kept(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    settings_view(vcx, true);
    for (choice, name) in ThemeChoice::ALL.into_iter().rev() {
        click(vcx, &format!("choice-{name}"));
        assert_eq!(kept(&places).0.theme, choice, "{name}");
    }
}

#[gpui::test]
fn a_settings_file_it_cannot_read_is_told_until_the_settings_are_kept(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    std::fs::create_dir_all(places.settings.parent().unwrap()).unwrap();
    std::fs::write(&places.settings, "theme: [dark\n").unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    let trouble = bounds(vcx, "trouble-settings").expect("the trouble is told");
    assert!(trouble.size.width > px(0.));
    settings_view(vcx, true);
    assert!(
        bounds(vcx, "trouble-settings").is_some(),
        "in the settings too"
    );
    assert!(shown_folder(vcx, &places.default_folder), "the defaults");
    click(vcx, "choice-ダーク");
    assert!(bounds(vcx, "trouble-settings").is_none(), "kept anew");
    assert_eq!(kept(&places).0.theme, ThemeChoice::Dark);
}

#[gpui::test]
fn settings_it_cannot_keep_are_told(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("not a folder");
    std::fs::write(&blocked, "").unwrap();
    let places = Places {
        settings: blocked.join("launcher.yaml"),
        ..places(dir.path())
    };
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    settings_view(vcx, true);
    click(vcx, "choice-ライト");
    assert!(bounds(vcx, "trouble-settings").is_some());
}

#[gpui::test]
fn a_long_folder_wraps_inside_the_narrowest_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let mut picked: PathBuf = dir.path().to_path_buf();
    for part in [
        "とても長い名前のフォルダ",
        "image-desk-models-and-comfyui",
        "置き場",
    ] {
        picked.push(part);
    }
    std::fs::create_dir_all(&picked).unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    pick(vcx, Some(&picked));
    vcx.simulate_resize(size(px(360.), px(300.)));
    for (selector, settings) in [
        ("install-folder", true),
        ("button-change-folder", true),
        ("button-reset-folder", true),
        ("choice-ダーク", true),
        ("button-install", false),
        ("button-serve", false),
    ] {
        settings_view(vcx, settings);
        let at = bounds(vcx, selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(
            at.origin.x >= px(16.) && at.right() <= px(360. - 16.),
            "{selector} lies inside the margins: {at:?}"
        );
    }
}

/// What the machine tells the window now.
fn tell(fake: &Fake, vcx: &mut VisualTestContext, event: Event) {
    let tell = fake.tell.borrow().clone().expect("something was begun");
    tell(event);
    vcx.run_until_parked();
}

fn layout_of(folder: &Path) -> Layout {
    Layout::new(folder.to_path_buf(), System::this())
}

/// Leaves the marks of the first `done` stages of the install in `folder`, as an install that
/// got so far does.
fn installed(folder: &Path, done: usize) {
    let layout = layout_of(folder);
    let plan = plan(&layout);
    std::fs::create_dir_all(layout.marks()).unwrap();
    for (index, stage) in plan.stages.iter().enumerate().take(done) {
        std::fs::write(layout.marks().join(stage.id), plan.mark(index)).unwrap();
    }
}

fn whole() -> usize {
    plan(&layout_of(Path::new("/any"))).stages.len()
}

#[gpui::test]
fn comfyui_not_installed_can_be_installed_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(shows(vcx, "未導入") && shows(vcx, "導入"));
    assert!(bounds(vcx, "progress-comfyui").is_none());
    assert!(bounds(vcx, "log-comfyui").is_none(), "no empty log");
    assert!(
        bounds(vcx, "button-start").is_none() && bounds(vcx, "button-stop").is_none(),
        "unavailable actions are not shown"
    );
    assert!(fake.starts.borrow().is_empty(), "nothing to start");
    assert_eq!(fake.stops(), 0);

    click(vcx, "button-install");
    let installs = fake.installs.borrow();
    assert_eq!(installs.len(), 1);
    let (plan_asked, layout) = &installs[0];
    assert_eq!(layout.root(), places.default_folder);
    assert_eq!(
        *plan_asked,
        plan(layout),
        "the whole plan for the install folder"
    );
}

#[gpui::test]
fn an_install_shows_its_stage_progress_and_lines_and_ends_stopped(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-install");
    tell(
        &fake,
        vcx,
        Event::Stage {
            index: 1,
            total: 7,
            label: "ComfyUI v0.47.1 の取得".to_owned(),
        },
    );
    tell(
        &fake,
        vcx,
        Event::Fetched {
            done: 6_861_985,
            total: 13_723_970,
        },
    );
    assert!(shows(vcx, "導入中"));
    assert!(shows(vcx, "2/7 ComfyUI v0.47.1 の取得（6.9 / 13.7 MB）"));
    assert!(shows(vcx, "経過 0秒"));
    let bar = bounds(vcx, "progress-comfyui").expect("the bar of progress");
    assert!(bar.size.width > px(0.));
    tell(
        &fake,
        vcx,
        Event::Log("Resolved 30 packages in 1.2s".to_owned()),
    );
    assert!(bounds(vcx, "log-comfyui").is_some());
    assert!(shows(vcx, "Resolved 30 packages in 1.2s"));

    // nothing else is begun meanwhile, nor is the folder changed
    assert!(
        bounds(vcx, "button-install").is_none() && bounds(vcx, "button-start").is_none(),
        "only stop is offered while installing"
    );
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    settings_view(vcx, false);
    assert_eq!(fake.installs.borrow().len(), 1);
    assert!(fake.starts.borrow().is_empty());
    assert!(!vcx.did_prompt_for_paths());

    installed(&places.default_folder, whole());
    tell(&fake, vcx, Event::InstallEnded(Outcome::Done));
    assert!(shows(vcx, "停止中"));
    assert!(bounds(vcx, "progress-comfyui").is_none());
    assert!(shows(vcx, "Resolved 30 packages in 1.2s"), "the lines stay");
    click(vcx, "button-start");
    assert_eq!(fake.starts.borrow().len(), 1);
}

#[gpui::test]
fn an_install_that_failed_says_why_and_goes_on_where_it_stopped(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-install");
    installed(&places.default_folder, 3);
    tell(
        &fake,
        vcx,
        Event::InstallEnded(Outcome::Failed("つながりません".to_owned())),
    );
    assert!(shows(vcx, "未導入"));
    assert!(shows(vcx, "導入できませんでした: つながりません"));
    assert!(shows(vcx, "続きから導入"));
    click(vcx, "button-install");
    assert_eq!(fake.installs.borrow().len(), 2, "tried again");
    assert!(
        bounds(vcx, "trouble-comfyui").is_none(),
        "until it fails again"
    );
}

#[gpui::test]
fn an_install_can_be_stopped_and_goes_on_later(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-install");
    click(vcx, "button-stop");
    assert_eq!(fake.stops(), 1);
    assert!(shows(vcx, "停止しています"));
    assert!(
        bounds(vcx, "button-stop").is_none(),
        "stop is hidden while stopping"
    );
    assert_eq!(fake.stops(), 1, "once");
    installed(&places.default_folder, 2);
    tell(&fake, vcx, Event::InstallEnded(Outcome::Stopped));
    assert!(shows(vcx, "未導入") && shows(vcx, "続きから導入"));
    assert!(bounds(vcx, "trouble-comfyui").is_none(), "no failure");
}

#[gpui::test]
fn comfyui_installed_is_started_answers_and_is_stopped(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(shows(vcx, "停止中"));
    assert!(bounds(vcx, "button-install").is_none(), "installed already");

    click(vcx, "button-start");
    {
        let starts = fake.starts.borrow();
        assert_eq!(starts.len(), 1);
        assert_eq!(starts[0].url, "http://127.0.0.1:8188");
        assert_eq!(
            starts[0].run.program,
            layout_of(&places.default_folder).python()
        );
    }
    assert!(shows(vcx, "起動しています") && shows(vcx, "応答を待っています"));
    tell(&fake, vcx, Event::Log("Starting server".to_owned()));
    tell(&fake, vcx, Event::Answered);
    assert!(shows(vcx, "稼働中") && shows(vcx, "http://127.0.0.1:8188 で応答しています"));
    click(vcx, "button-toggle-comfy-log");
    assert!(shows(vcx, "Starting server"));
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    assert!(!vcx.did_prompt_for_paths(), "not while it runs");
    settings_view(vcx, false);

    click(vcx, "button-stop");
    assert_eq!(fake.stops(), 1);
    assert!(shows(vcx, "停止しています"));
    tell(&fake, vcx, Event::Exited("シグナル 15 で終了".to_owned()));
    assert!(shows(vcx, "停止中"));
    assert!(!shows(vcx, "異常終了"));
}

#[gpui::test]
fn comfyui_that_ends_on_its_own_is_shown_crashed_and_can_be_started_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-start");
    tell(&fake, vcx, Event::Answered);
    let earlier = fake.tell.borrow().clone().unwrap();
    tell(&fake, vcx, Event::Exited("シグナル 9 で終了".to_owned()));
    assert!(shows(vcx, "異常終了") && shows(vcx, "シグナル 9 で終了"));
    click(vcx, "button-start");
    assert_eq!(fake.starts.borrow().len(), 2);
    assert!(shows(vcx, "起動しています"));

    // what the run before tells late changes nothing
    earlier(Event::Exited("終了コード 1".to_owned()));
    vcx.run_until_parked();
    assert!(shows(vcx, "起動しています"));
}

#[gpui::test]
fn a_start_refused_says_why(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake {
        refuse: Some("python がありません".to_owned()),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-start");
    assert!(shows(vcx, "停止中"));
    assert!(shows(vcx, "起動できませんでした: python がありません"));
}

#[gpui::test]
fn comfyui_answers_on_the_port_kept_in_the_settings(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    std::fs::create_dir_all(places.settings.parent().unwrap()).unwrap();
    std::fs::write(&places.settings, "comfyui_port: 8190\n").unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-start");
    assert_eq!(fake.starts.borrow()[0].url, "http://127.0.0.1:8190");
    tell(&fake, vcx, Event::Answered);
    assert!(shows(vcx, "http://127.0.0.1:8190 で応答しています"));
}

#[gpui::test]
fn another_install_folder_shows_how_far_comfyui_is_installed_there(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let picked = dir.path().join("picked");
    std::fs::create_dir_all(&picked).unwrap();
    installed(&picked, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(shows(vcx, "未導入"));
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    pick(vcx, Some(&picked));
    settings_view(vcx, false);
    assert!(shows(vcx, "停止中"));
    settings_view(vcx, true);
    click(vcx, "button-reset-folder");
    settings_view(vcx, false);
    assert!(shows(vcx, "未導入"));
}

#[gpui::test]
fn comfyui_ends_with_the_launcher(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-start");
    cx.update(gpui::App::shutdown);
    assert_eq!(fake.kills.load(Ordering::Relaxed), 1);
}

#[gpui::test]
fn what_comfyui_is_and_takes_is_told_until_it_is_installed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(shows(vcx, super::COMFYUI_NOTE));
    click(vcx, "button-install");
    assert!(
        !shows(vcx, super::COMFYUI_NOTE),
        "not while it is installed"
    );
    installed(&places.default_folder, whole());
    tell(&fake, vcx, Event::InstallEnded(Outcome::Done));
    assert!(shows(vcx, "停止中"));
    assert!(!shows(vcx, super::COMFYUI_NOTE));
}

#[gpui::test]
fn comfyui_installed_with_other_pins_is_brought_up_to_date(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let layout = layout_of(&places.default_folder);
    std::fs::write(layout.marks().join("comfyui"), "comfyui: ComfyUI v0.1.0\n").unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(shows(vcx, "要更新") && shows(vcx, "更新"));
    assert!(
        bounds(vcx, "button-start").is_none(),
        "not before it is brought up to date"
    );
    click(vcx, "button-install");
    assert_eq!(fake.installs.borrow().len(), 1);
}

#[gpui::test]
fn an_uninstall_tells_what_goes_and_what_stays_before_it_removes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let layout = layout_of(&places.default_folder);
    for folder in [layout.comfyui(), layout.venv()] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-uninstall");
    assert!(bounds(vcx, "confirm-uninstall").is_some());
    for (name, path) in [
        ("ComfyUI", layout.comfyui()),
        ("Python の環境", layout.venv()),
        ("導入の記録", layout.marks()),
        ("モデル", layout.models()),
        ("ComfyUI の利用者データ", layout.data()),
        ("ログ", layout.logs()),
        ("ランチャーの設定", places.settings.clone()),
        (
            "サーバーのデータ（描いた画像と履歴）",
            places.server_state.clone(),
        ),
        ("サーバーの設定", places.server_settings.clone()),
    ] {
        assert!(shows(vcx, &format!("{name}: {}", path.display())), "{name}");
    }
    assert!(
        !shows(vcx, &format!("Python: {}", layout.pythons().display())),
        "what is not there is not named"
    );
    click(vcx, "button-uninstall-cancel");
    assert!(bounds(vcx, "confirm-uninstall").is_none());
    assert!(fake.uninstalls.borrow().is_empty(), "nothing removed");
    assert!(shows(vcx, "停止中"));

    click(vcx, "button-uninstall");
    click(vcx, "button-uninstall-go");
    assert_eq!(
        fake.uninstalls.borrow().as_slice(),
        std::slice::from_ref(&layout)
    );
    assert!(shows(vcx, "削除中"));
    assert!(bounds(vcx, "confirm-uninstall").is_none());
    assert!(
        bounds(vcx, "button-start").is_none(),
        "nothing starts meanwhile"
    );
    std::fs::remove_dir_all(layout.marks()).unwrap();
    tell(&fake, vcx, Event::Removed(Ok(())));
    assert!(shows(vcx, "未導入"));
}

#[gpui::test]
fn the_program_is_not_removed_while_comfyui_runs(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-uninstall");
    click(vcx, "button-start");
    assert!(
        bounds(vcx, "confirm-uninstall").is_none(),
        "the question is gone"
    );
    assert!(
        bounds(vcx, "button-uninstall").is_none(),
        "uninstall is hidden while running"
    );
    assert!(fake.uninstalls.borrow().is_empty());
}

#[gpui::test]
fn the_log_written_last_opens_after_the_window_opens_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let logs = layout_of(&places.default_folder).logs();
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("comfyui.log"), "== ended: 終了コード 1\n").unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-toggle-comfy-log");
    click(vcx, "button-open-log");
    assert_eq!(*fake.opened.borrow(), [logs.join("comfyui.log")]);
}

#[gpui::test]
fn every_part_of_the_window_is_reached_by_scrolling(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    vcx.simulate_resize(size(px(640.), px(400.)));
    settings_view(vcx, true);
    let height = px(400.);
    let below = bounds(vcx, "choice-ダーク").expect("drawn");
    assert!(
        below.bottom() > height,
        "below the window at first: {below:?}"
    );
    let top_bar = bounds(vcx, "top-bar").expect("drawn");
    assert_eq!(top_bar.top(), px(0.));
    let thumb = bounds(vcx, "page-thumb").expect("a thumb shows there is more");
    assert!(
        thumb.top() <= top_bar.bottom() + px(1.) && thumb.right() <= px(640.),
        "the bar of the page begins under the top: {thumb:?}"
    );
    // over the page, on a heading
    let page = bounds(vcx, "group-start").expect("drawn").origin + gpui::point(px(20.), px(10.));
    for _ in 0..20 {
        vcx.simulate_event(gpui::ScrollEvent {
            position: page,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-100.))),
            ..Default::default()
        });
    }
    let reached = bounds(vcx, "choice-ダーク").expect("drawn");
    assert!(
        reached.bottom() <= height && reached.top() >= top_bar.bottom(),
        "scrolled into the window: {reached:?}"
    );
    assert_eq!(
        bounds(vcx, "top-bar"),
        Some(top_bar),
        "the top stays where it was"
    );
    assert!(bounds(vcx, "tab-home").is_some_and(|at| at.bottom() <= top_bar.bottom()));
    let thumb = bounds(vcx, "page-thumb").expect("drawn");
    assert!(
        thumb.bottom() >= height - px(1.),
        "the thumb went down with it: {thumb:?}"
    );

    // the thumb dragged back to the top takes the page with it
    let held = thumb.center();
    let to = gpui::point(held.x, px(10.));
    vcx.simulate_mouse_down(held, gpui::MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(to, gpui::MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_up(to, gpui::MouseButton::Left, Modifiers::none());
    let top = bounds(vcx, "group-start").expect("drawn");
    assert!(
        top.top() >= top_bar.bottom() && top.top() <= top_bar.bottom() + px(20.),
        "back at the top: {top:?}"
    );
    assert!(bounds(vcx, "page-thumb").unwrap().top() <= top_bar.bottom() + px(1.));

    // a window made tall enough has no thumb left, from the next frame on (which the test
    // platform delivers when asked)
    vcx.simulate_resize(size(px(640.), px(TALL)));
    vcx.run_until_parked();
    vcx.update(gpui::Window::simulate_next_frame);
    vcx.run_until_parked();
    assert!(bounds(vcx, "page-thumb").is_none(), "the page fits now");
}

#[gpui::test]
fn a_page_that_fits_has_no_thumb(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    // the thumb follows the page as it was laid out the frame before
    vcx.update(gpui::Window::simulate_next_frame);
    vcx.run_until_parked();
    assert!(bounds(vcx, "page-thumb").is_none());
}

#[gpui::test]
fn what_is_said_of_comfyui_wraps_inside_the_narrowest_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let layout = layout_of(&places.default_folder);
    std::fs::write(layout.marks().join("comfyui"), "comfyui: ComfyUI v0.1.0\n").unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    // the narrowest, tall enough for the group to be under the top
    vcx.simulate_resize(size(px(360.), px(640.)));
    for selector in ["comfyui-detail", "button-uninstall"] {
        let at = bounds(vcx, selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(
            at.origin.x >= px(16.) && at.right() <= px(360. - 16.),
            "{selector} lies inside the margins: {at:?}"
        );
    }
    click(vcx, "button-uninstall");
    let at = bounds(vcx, "confirm-uninstall").expect("drawn");
    assert!(at.right() <= px(360. - 16.), "{at:?}");
}

const TURBO: &str = "anima-turbo-v1.2";
const AESTHETIC: &str = "anima-aesthetic-v1.1";

/// A test fixture catalog covering all seven families and two tools.
const SAMPLE_CATALOG_YAML: &str = "\
files:
  checkpoints/sample-sdxl.safetensors:
    url: https://example.com/sample-sdxl.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 6500000000
    role: model
  diffusion_models/anima-turbo-v1.2.safetensors:
    url: https://example.com/anima-turbo-v1.2.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 4184000000
    role: model
  diffusion_models/anima-aesthetic-v1.1.safetensors:
    url: https://example.com/anima-aesthetic-v1.1.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 4184000000
    role: model
  diffusion_models/krea2-turbo.safetensors:
    url: https://example.com/krea2-turbo.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 8000000000
    role: model
  diffusion_models/moss-image.safetensors:
    url: https://example.com/moss-image.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 8000000000
    role: model
  diffusion_models/minimax-h3.safetensors:
    url: https://example.com/minimax-h3.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 10000000000
    role: model
  diffusion_models/p-image-oss.safetensors:
    url: https://example.com/p-image-oss.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 6000000000
    role: model
  diffusion_models/qwen-image-2.1.safetensors:
    url: https://example.com/qwen-image-2.1.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 7000000000
    role: model
  text_encoders/qwen_3_06b_base.safetensors:
    url: https://example.com/qwen_3_06b_base.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 1230000000
    role: text_encoder
  text_encoders/minimax-te.safetensors:
    url: https://example.com/minimax-te.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 16000000000
    role: text_encoder
  vae/qwen_image_vae.safetensors:
    url: https://example.com/qwen_image_vae.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 250000000
    role: vae
  vae_approx/lighttaew2_1.safetensors:
    url: https://example.com/lighttaew2_1.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 10000000
    role: taesd
  diffusion_models/kandinsky-sr.safetensors:
    url: https://example.com/kandinsky-sr.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 2000000000
    role: model
  ben3/ben3.pth:
    url: https://example.com/ben3.pth
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 464500000
    role: model
models:
  - id: sample-sdxl
    family: sdxl
    name: Sample SDXL
    files:
      - path: checkpoints/sample-sdxl.safetensors
    recommended: {width: 1024, height: 1024, steps: 20, cfg: 5, sampler: euler, scheduler: normal}
    gacha: {cut: 0.3}
  - id: anima-turbo-v1.2
    family: anima
    name: Anima Turbo v1.2
    files:
      - path: diffusion_models/anima-turbo-v1.2.safetensors
      - path: text_encoders/qwen_3_06b_base.safetensors
      - path: vae/qwen_image_vae.safetensors
      - path: vae_approx/lighttaew2_1.safetensors
        optional: true
    recommended: {width: 1024, height: 1024, steps: 20, cfg: 4, sampler: er_sde, scheduler: simple}
    gacha: {cut: 0.4}
  - id: anima-aesthetic-v1.1
    family: anima
    name: Anima Aesthetic v1.1
    files:
      - path: diffusion_models/anima-aesthetic-v1.1.safetensors
      - path: text_encoders/qwen_3_06b_base.safetensors
      - path: vae/qwen_image_vae.safetensors
      - path: vae_approx/lighttaew2_1.safetensors
        optional: true
    recommended: {width: 1024, height: 1024, steps: 20, cfg: 4, sampler: er_sde, scheduler: simple}
    gacha: {cut: 0.4}
  - id: krea2-turbo
    family: krea2
    name: Krea 2 Turbo
    files:
      - path: diffusion_models/krea2-turbo.safetensors
      - path: text_encoders/qwen_3_06b_base.safetensors
      - path: vae/qwen_image_vae.safetensors
    recommended: {width: 1024, height: 1024, steps: 8, cfg: 1, sampler: euler, scheduler: simple}
    gacha: {cut: 0.5}
  - id: moss-image-sft
    family: moss-image
    name: MOSS-Image SFT
    files:
      - path: diffusion_models/moss-image.safetensors
      - path: text_encoders/qwen_3_06b_base.safetensors
      - path: vae/qwen_image_vae.safetensors
    recommended: {width: 1024, height: 1024, steps: 20, cfg: 4, sampler: euler, scheduler: simple}
    gacha: {cut: 0.4}
  - id: minimax-h3-image
    family: minimax-h3-image
    name: MiniMax H3-Image
    files:
      - path: diffusion_models/minimax-h3.safetensors
      - path: text_encoders/minimax-te.safetensors
      - path: vae/qwen_image_vae.safetensors
    recommended: {width: 1024, height: 1024, steps: 20, cfg: 4, sampler: euler, scheduler: simple}
  - id: p-image-oss
    family: p-h3-image
    name: P-Image-OSS
    files:
      - path: diffusion_models/p-image-oss.safetensors
      - path: text_encoders/qwen_3_06b_base.safetensors
      - path: vae/qwen_image_vae.safetensors
    recommended: {width: 1024, height: 1024, steps: 10, cfg: 1, sampler: euler, scheduler: simple}
    sigmas: [1.0, 0.5, 0.0]
  - id: qwen-image-2.1
    family: qwen-image-2.1
    name: Qwen-Image 2.1
    files:
      - path: diffusion_models/qwen-image-2.1.safetensors
      - path: text_encoders/qwen_3_06b_base.safetensors
      - path: vae/qwen_image_vae.safetensors
    recommended: {width: 1024, height: 1024, steps: 20, cfg: 4, sampler: euler, scheduler: simple}
tools:
  - id: kandinsky-imagesr-2.0
    kind: kandinsky-imagesr
    name: Kandinsky ImageSR 2.0
    files:
      - path: diffusion_models/kandinsky-sr.safetensors
      - path: vae/qwen_image_vae.safetensors
  - id: ben3
    kind: ben3
    name: BEN3
    files:
      - path: ben3/ben3.pth
";

fn built_in() -> image_desk_catalog::Catalog {
    image_desk_catalog::parse(SAMPLE_CATALOG_YAML).unwrap()
}

/// Writes `SAMPLE_CATALOG_YAML` to the local `catalog.yaml` beside `places.settings`.
fn seed_catalog(places: &Places) -> PathBuf {
    let path = crate::models::catalogs::local_path(places.settings.parent().unwrap());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, SAMPLE_CATALOG_YAML).unwrap();
    path
}

/// The models folder of the default install folder of `places`.
fn models_of(places: &Places) -> PathBuf {
    layout_of(&places.default_folder).models()
}

/// Puts the files of the built-in model `id` into `models` as a fetch leaves them: each in its
/// place (a few bytes stand for it), checked and marked; and keeps that it was asked for.
fn fetched_already(models: &Path, id: &str) {
    fetched_already_of(models, &built_in(), id);
}

/// Puts the files of the model `id` of `catalog` into `models`, as `fetched_already` does.
fn fetched_already_of(models: &Path, catalog: &image_desk_catalog::Catalog, id: &str) {
    for want in wants(catalog, catalog.entry(id).unwrap()) {
        let place = shelf::place(models, &want.path);
        std::fs::create_dir_all(place.parent().unwrap()).unwrap();
        std::fs::write(&place, want.path.as_bytes()).unwrap();
        shelf::mark(models, &want.path, &want.sha256).unwrap();
    }
    shelf::ask(models, id).unwrap();
}

/// What is said of the model of `id`: how it stands, and more.
fn said_of(vcx: &mut VisualTestContext, line: &str) -> bool {
    shows(vcx, line)
}

/// What the fetch going on tells the window now.
fn tell_fetch(fake: &Fake, vcx: &mut VisualTestContext, event: download::Event) {
    let tell = fake.fetch_tell.borrow().clone().expect("a fetch was begun");
    tell(event);
    vcx.run_until_parked();
}

#[gpui::test]
fn the_models_of_the_catalog_are_offered_by_family_with_their_sizes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    for heading in ["モデル", "SDXL", "Anima", "Krea 2", "MOSS-Image"] {
        assert!(shows(vcx, heading), "{heading}");
    }
    for model in built_in().models {
        assert!(shows(vcx, &model.name), "{}", model.name);
        assert!(bounds(vcx, &format!("button-fetch-{}", model.id)).is_some());
    }
    assert!(said_of(vcx, "未導入・5.67 GB"));
    assert!(shows(vcx, "空き容量 1099.51 GB"));
    // the families that draw come first, those that edit after, each said so
    let top = |vcx: &mut VisualTestContext, heading: &str| {
        bounds(vcx, &format!("text:{heading}"))
            .unwrap_or_else(|| panic!("{heading}"))
            .top()
    };
    let drawing = ["SDXL", "Anima", "Krea 2", "MOSS-Image"].map(|name| top(vcx, name));
    let editing = [
        "MiniMax H3-Image（加工）",
        "P-Image-OSS（加工）",
        "Qwen-Image 2.1（加工）",
    ]
    .map(|name| top(vcx, name));
    assert!(
        drawing.is_sorted() && editing.is_sorted() && drawing[3] < editing[0],
        "{drawing:?} {editing:?}"
    );
    // the Anima models come in the order of the catalog, under their family
    let (family, first, second) = (
        bounds(vcx, "text:Anima").unwrap(),
        bounds(vcx, &format!("model-{TURBO}")).unwrap(),
        bounds(vcx, &format!("model-{AESTHETIC}")).unwrap(),
    );
    assert!(family.bottom() <= first.top() && first.bottom() <= second.top());
}

#[gpui::test]
fn the_tools_of_the_catalog_are_offered_after_the_models_each_with_what_it_does(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    let heading = "道具（2 倍化・切り抜き・3D）";
    for name in [
        heading,
        "Kandinsky ImageSR 2.0（2 倍化）",
        "BEN3（背景の切り抜き）",
    ] {
        assert!(shows(vcx, name), "{name}");
    }
    for tool in built_in().tools {
        assert!(bounds(vcx, &format!("button-fetch-{}", tool.id)).is_some());
    }
    assert!(said_of(vcx, "未導入・464.5 MB"));
    let (last_family, tools) = (
        bounds(vcx, "text:Qwen-Image 2.1（加工）").unwrap(),
        bounds(vcx, &format!("text:{heading}")).unwrap(),
    );
    assert!(last_family.top() < tools.top(), "after the models");
}

#[gpui::test]
fn a_model_is_fetched_whole_with_comfyui_not_installed_and_tells_how_far_it_has_come(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(shows(vcx, "未導入"), "ComfyUI is not installed");
    models_view(vcx);
    click(vcx, &format!("button-fetch-{TURBO}"));
    {
        let fetches = fake.fetches.borrow();
        assert_eq!(fetches.len(), 1);
        assert_eq!(fetches[0].id, TURBO);
        assert_eq!(fetches[0].models, models_of(&places));
        let paths: Vec<_> = fetches[0]
            .wants
            .iter()
            .map(|want| want.path.as_str())
            .collect();
        assert_eq!(
            paths,
            [
                "diffusion_models/anima-turbo-v1.2.safetensors",
                "text_encoders/qwen_3_06b_base.safetensors",
                "vae/qwen_image_vae.safetensors",
                "vae_approx/lighttaew2_1.safetensors",
            ],
            "the tiny autoencoder it can do without as well"
        );
    }
    tell_fetch(&fake, vcx, download::Event::File(0));
    tell_fetch(&fake, vcx, download::Event::Fetched(1_000_000_000));
    assert!(said_of(vcx, "取得中・1/4 本体（1.00 / 4.18 GB）"));
    assert!(bounds(vcx, &format!("progress-model-{TURBO}")).is_some());
    assert!(
        !shows(vcx, super::models::MODELS_NOTE),
        "not once one is asked for"
    );
    // nothing else is done to it meanwhile, nor is the folder changed
    assert!(
        bounds(vcx, &format!("button-fetch-{TURBO}")).is_none()
            && bounds(vcx, &format!("button-remove-{TURBO}")).is_none(),
        "only stop is offered while fetching"
    );
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    models_view(vcx);
    assert_eq!(fake.fetches.borrow().len(), 1);
    assert!(bounds(vcx, "confirm-remove").is_none());
    assert!(!vcx.did_prompt_for_paths());

    fetched_already(&models_of(&places), TURBO);
    tell_fetch(&fake, vcx, download::Event::Placed);
    tell_fetch(&fake, vcx, download::Event::Ended(Outcome::Done));
    assert!(said_of(vcx, "導入済み・5.67 GB"));
    assert!(bounds(vcx, &format!("progress-model-{TURBO}")).is_none());
    // what the other Anima shares is there
    assert!(said_of(vcx, "未導入・合計 5.67 GB（追加 4.18 GB）"));
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    assert!(vcx.did_prompt_for_paths(), "the folder can change again");
}

#[gpui::test]
fn models_asked_for_meanwhile_wait_their_turn(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    click(vcx, &format!("button-fetch-{TURBO}"));
    click(vcx, &format!("button-fetch-{AESTHETIC}"));
    assert_eq!(fake.fetches.borrow().len(), 1, "one at a time");
    assert!(said_of(vcx, "取得待ち・前のモデルの取得が終わると始めます"));
    tell_fetch(&fake, vcx, download::Event::Ended(Outcome::Done));
    let fetches = fake.fetches.borrow();
    assert_eq!(fetches.len(), 2);
    assert_eq!(fetches[1].id, AESTHETIC, "its turn");
}

#[gpui::test]
fn a_fetch_stopped_goes_on_later_from_where_it_was(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    click(vcx, &format!("button-fetch-{TURBO}"));
    click(vcx, &format!("button-stop-{TURBO}"));
    assert_eq!(fake.stops(), 1);
    assert!(said_of(vcx, "停止しています・1/4 本体（0.00 / 4.18 GB）"));
    assert!(
        bounds(vcx, &format!("button-stop-{TURBO}")).is_none(),
        "stop is hidden while stopping"
    );
    assert_eq!(fake.stops(), 1, "once");
    // what came is in the part of the model file
    let part = crate::fetch::part(&shelf::place(
        &models_of(&places),
        "diffusion_models/anima-turbo-v1.2.safetensors",
    ));
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, vec![0; 1_000_000]).unwrap();
    tell_fetch(&fake, vcx, download::Event::Ended(Outcome::Stopped));
    let partly = "未導入・途中まで取得済み・残り 5.67 GB / 合計 5.67 GB";
    assert!(
        said_of(vcx, partly),
        "a megabyte less is no hundredth of a gigabyte"
    );
    assert!(shows(vcx, "続きから取得"));
    assert!(
        bounds(vcx, &format!("button-remove-{TURBO}")).is_some(),
        "partial download can also be removed"
    );
    assert!(
        bounds(vcx, &format!("trouble-model-{TURBO}")).is_none(),
        "no failure"
    );

    // as the window opens again
    let mut next = TestAppContext::single();
    let (_, again) = open(&mut next, &places);
    models_view(again);
    assert!(said_of(again, partly));
    assert!(shows(again, "続きから取得"));
}

#[gpui::test]
fn a_fetch_that_failed_says_why_until_it_is_asked_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    click(vcx, &format!("button-fetch-{TURBO}"));
    let why = "本体: 配布元が認証を求めています（HTTP 401）";
    tell_fetch(
        &fake,
        vcx,
        download::Event::Ended(Outcome::Failed(why.to_owned())),
    );
    assert!(shows(vcx, &format!("{why}（詳しくはログ）")));
    // the log has it in full
    assert_eq!(
        fake.fetches.borrow()[0].log,
        layout_of(&places.default_folder).logs().join("models.log")
    );
    click(vcx, &format!("button-model-log-{TURBO}"));
    assert_eq!(
        *fake.opened.borrow(),
        [fake.fetches.borrow()[0].log.clone()]
    );
    // nothing of it came: it is not asked for any more, and is fetched anew
    assert!(said_of(vcx, "未導入・5.67 GB"));
    assert_eq!(
        crate::models::shelf::Shelf::look(&models_of(&places), &built_in()).asked,
        std::collections::BTreeSet::new()
    );
    click(vcx, &format!("button-fetch-{TURBO}"));
    assert_eq!(fake.fetches.borrow().len(), 2);
    assert!(bounds(vcx, &format!("trouble-model-{TURBO}")).is_none());
}

#[gpui::test]
fn a_fetch_cut_off_says_when_it_goes_on_and_a_stop_stops_the_wait(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    click(vcx, &format!("button-fetch-{TURBO}"));
    tell_fetch(&fake, vcx, download::Event::File(0));
    tell_fetch(
        &fake,
        vcx,
        download::Event::Checking {
            done: 800_000_000,
            of: 1_600_000_000,
        },
    );
    assert!(said_of(
        vcx,
        "照合中・1/4 本体を照合しています（0.80 / 1.60 GB）"
    ));
    let bar = bounds(vcx, &format!("progress-model-{TURBO}")).expect("its bar");
    assert!(bar.size.width > px(0.));
    tell_fetch(&fake, vcx, download::Event::Fetched(1_700_000_000));
    tell_fetch(
        &fake,
        vcx,
        download::Event::Waiting {
            seconds: 8,
            attempt: 3,
        },
    );
    assert!(said_of(
        vcx,
        "取得中・回線が切れました。8 秒後に続きから取得します（3/5）"
    ));
    click(vcx, &format!("button-stop-{TURBO}"));
    assert_eq!(fake.stops(), 1, "the wait is stopped with it");
}

#[gpui::test]
fn a_model_with_no_room_for_it_is_not_fetched_and_says_so(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake {
        free: Some(5_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    assert!(shows(vcx, "空き容量 5.00 GB"));
    click(vcx, &format!("button-fetch-{TURBO}"));
    assert!(fake.fetches.borrow().is_empty(), "not begun");
    assert!(shows(
        vcx,
        &format!(
            "空き容量が足りません: 取得に 5.67 GB 要りますが、空きは 5.00 GB です（{}）",
            models_of(&places).display()
        )
    ));
    assert!(said_of(vcx, "未導入・5.67 GB"), "nothing changed");

    // the room a model takes counts what those before it still take, what they share once
    let fake = Rc::new(Fake {
        free: Some(9_000_000_000),
        ..Fake::default()
    });
    let mut next = TestAppContext::single();
    let (_, vcx) = open_with(&mut next, &places, Rc::clone(&fake));
    models_view(vcx);
    click(vcx, &format!("button-fetch-{TURBO}"));
    click(vcx, &format!("button-fetch-{AESTHETIC}"));
    assert_eq!(fake.fetches.borrow().len(), 1);
    assert!(shows(
        vcx,
        &format!(
            "空き容量が足りません: 取得に 9.86 GB 要りますが、空きは 9.00 GB です（{}）",
            models_of(&places).display()
        )
    ));
    assert!(!said_of(
        vcx,
        "取得待ち・前のモデルの取得が終わると始めます"
    ));
}

#[gpui::test]
fn removing_a_model_tells_what_goes_and_keeps_what_another_needs(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let models = models_of(&places);
    fetched_already(&models, TURBO);
    fetched_already(&models, AESTHETIC);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    assert!(said_of(vcx, "導入済み・5.67 GB"));
    click(vcx, &format!("button-remove-{TURBO}"));
    assert!(bounds(vcx, "confirm-remove").is_some());
    assert!(shows(vcx, "Anima Turbo v1.2 を削除しますか？"));
    let place = |path: &str| shelf::place(&models, path).display().to_string();
    assert!(shows(
        vcx,
        &format!(
            "本体: {}",
            place("diffusion_models/anima-turbo-v1.2.safetensors")
        )
    ));
    for (role, path) in [
        ("Text Encoder", "text_encoders/qwen_3_06b_base.safetensors"),
        ("VAE", "vae/qwen_image_vae.safetensors"),
        ("TAESD", "vae_approx/lighttaew2_1.safetensors"),
    ] {
        assert!(
            shows(
                vcx,
                &format!("{role}: {}（Anima Aesthetic v1.1 が使います）", place(path))
            ),
            "{role}"
        );
    }
    click(vcx, "button-remove-cancel");
    assert!(bounds(vcx, "confirm-remove").is_none());
    assert!(shelf::place(&models, "diffusion_models/anima-turbo-v1.2.safetensors").exists());

    click(vcx, &format!("button-remove-{TURBO}"));
    click(vcx, "button-remove-go");
    assert!(bounds(vcx, "confirm-remove").is_none());
    assert!(!shelf::place(&models, "diffusion_models/anima-turbo-v1.2.safetensors").exists());
    assert!(shelf::place(&models, "text_encoders/qwen_3_06b_base.safetensors").exists());
    assert!(said_of(vcx, "未導入・合計 5.67 GB（追加 4.18 GB）"));
    assert!(bounds(vcx, &format!("trouble-model-{TURBO}")).is_none());
}

/// Pastes `text` into the catalog field, as an address or a path is copied from elsewhere, and
/// presses Enter.
fn type_catalog(vcx: &mut VisualTestContext, text: &str) {
    click(vcx, "catalog-field");
    vcx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned())));
    keys(vcx, "ctrl-v enter");
}

/// A catalog of one made-up model, `id`, of the family SDXL.
fn extra(id: &str) -> String {
    format!(
        "\
files:
  checkpoints/{id}.safetensors:
    url: https://example.com/{id}.safetensors
    sha256: {}
    size: 2000000000
    role: model
models:
  - id: {id}
    family: sdxl
    name: Sample {id}
    files:
      - path: checkpoints/{id}.safetensors
    recommended: {{width: 1024, height: 1024, steps: 20, cfg: 5, sampler: euler, scheduler: normal}}
    gacha: {{cut: 0.3}}
",
        "0".repeat(64)
    )
}

#[gpui::test]
fn default_catalog_is_fetched_with_empty_field_and_editable_locally(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let catalog_path = crate::models::catalogs::local_path(places.settings.parent().unwrap());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);

    // Initially absent: shows default URL note, no models, server config has no catalogs.
    assert!(shows(
        vcx,
        &format!(
            "既定のカタログ: {}",
            crate::models::catalogs::DEFAULT_CATALOG_URL
        )
    ));
    assert!(bounds(vcx, "button-fetch-catalog").is_some());
    assert!(bounds(vcx, "button-open-catalog").is_none());
    assert_eq!(server_settings(&places).catalogs, Vec::<String>::new());

    // Clicking fetch with empty field requests DEFAULT_CATALOG_URL.
    click(vcx, "button-fetch-catalog");
    assert!(shows(vcx, "取得中…"));
    let (asked, reply) = fake.reads.borrow_mut().remove(0);
    assert_eq!(asked, crate::models::catalogs::DEFAULT_CATALOG_URL);
    reply(Ok(extra("from-hf")));
    vcx.run_until_parked();

    // Saved locally, loaded into UI, and written to server config.yaml.
    assert_eq!(
        std::fs::read_to_string(&catalog_path).unwrap(),
        extra("from-hf")
    );
    assert!(shows(vcx, "Sample from-hf"));
    assert!(shows(vcx, "カタログ取得済み（モデル 1 件）"));
    click(vcx, "button-toggle-catalog-url");
    assert!(shows(vcx, &catalog_path.display().to_string()));
    assert_eq!(
        server_settings(&places).catalogs,
        [catalog_path.display().to_string()]
    );

    // Open YAML button opens the local catalog.yaml.
    click(vcx, "button-open-catalog");
    assert_eq!(
        fake.opened.borrow().as_slice(),
        std::slice::from_ref(&catalog_path)
    );

    // Manual edit followed by reload reflects the edited catalog.
    std::fs::write(&catalog_path, extra("edited-by-user")).unwrap();
    click(vcx, "button-reload-catalog");
    assert!(shows(vcx, "Sample edited-by-user"));
    assert!(!shows(vcx, "Sample from-hf"));
}

#[gpui::test]
fn refetching_asks_overwrite_confirmation_and_errors_preserve_existing_yaml(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let catalog_path = crate::models::catalogs::local_path(places.settings.parent().unwrap());
    std::fs::create_dir_all(catalog_path.parent().unwrap()).unwrap();
    std::fs::write(&catalog_path, extra("local-original")).unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    assert!(shows(vcx, "Sample local-original"));
    click(vcx, "button-toggle-catalog-url");

    // Invalid URL is refused before confirmation, and typing clears the error.
    type_catalog(vcx, "http://example.com/not-https.yaml");
    assert!(bounds(vcx, "trouble-catalog").is_some());
    assert!(bounds(vcx, "confirm-catalog-overwrite").is_none());
    vcx.simulate_input("x");
    vcx.run_until_parked();
    assert!(bounds(vcx, "trouble-catalog").is_none());

    // Valid custom URL when local catalog exists asks overwrite confirmation.
    let custom = "https://example.com/custom.yaml";
    click(vcx, "catalog-field");
    keys(vcx, "ctrl-a backspace");
    type_catalog(vcx, custom);
    assert!(bounds(vcx, "confirm-catalog-overwrite").is_some());
    assert!(fake.reads.borrow().is_empty(), "not fetched yet");

    // Cancel keeps the existing file untouched.
    click(vcx, "button-catalog-overwrite-cancel");
    assert!(bounds(vcx, "confirm-catalog-overwrite").is_none());
    assert_eq!(
        std::fs::read_to_string(&catalog_path).unwrap(),
        extra("local-original")
    );

    // Confirm starts download; HTTP error keeps existing file and logs full error.
    click(vcx, "button-fetch-catalog");
    click(vcx, "button-catalog-overwrite-go");
    let (asked, reply) = fake.reads.borrow_mut().remove(0);
    assert_eq!(asked, custom);
    reply(Err(unread("配布元が HTTP 404 を返しました")));
    vcx.run_until_parked();
    assert!(shows(
        vcx,
        "カタログを取得できませんでした。配布元が HTTP 404 を返しました（詳しくはログ）"
    ));
    assert!(shows(vcx, "Sample local-original"));
    let log = layout_of(&places.default_folder).logs().join("models.log");
    assert!(
        std::fs::read_to_string(&log)
            .unwrap()
            .contains("配布元が HTTP 404 を返しました")
    );
    click(vcx, "button-catalog-log");
    assert_eq!(fake.opened.borrow().as_slice(), std::slice::from_ref(&log));

    // Confirm again with valid response overwrites local catalog.yaml.
    click(vcx, "button-fetch-catalog");
    click(vcx, "button-catalog-overwrite-go");
    let (_, reply) = fake.reads.borrow_mut().remove(0);
    reply(Ok(extra("from-custom")));
    vcx.run_until_parked();
    assert!(shows(vcx, "Sample from-custom"));
    assert!(!shows(vcx, "Sample local-original"));

    // Corrupting local YAML and reloading shows trouble + open/reload/log buttons, and fixing recovers.
    std::fs::write(&catalog_path, "models: [\n").unwrap();
    click(vcx, "button-reload-catalog");
    assert!(bounds(vcx, "trouble-catalog-local").is_some());
    assert!(bounds(vcx, "button-open-catalog").is_some());
    assert!(bounds(vcx, "button-reload-catalog").is_some());
    assert!(bounds(vcx, "button-catalog-local-log").is_some());
    assert_eq!(
        server_settings(&places).catalogs,
        Vec::<String>::new(),
        "broken catalog is not handed to server"
    );
    std::fs::write(&catalog_path, extra("recovered")).unwrap();
    click(vcx, "button-reload-catalog");
    assert!(bounds(vcx, "trouble-catalog-local").is_none());
    assert!(shows(vcx, "Sample recovered"));
    assert_eq!(
        server_settings(&places).catalogs,
        [catalog_path.display().to_string()]
    );
}

#[gpui::test]
fn a_fetch_ends_with_the_launcher(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    click(vcx, &format!("button-fetch-{TURBO}"));
    cx.update(gpui::App::shutdown);
    assert_eq!(fake.kills.load(Ordering::Relaxed), 1);
}

#[gpui::test]
fn the_models_lie_inside_the_narrowest_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    click(vcx, &format!("button-fetch-{TURBO}"));
    tell_fetch(&fake, vcx, download::Event::Fetched(2_000_000_000));
    click(vcx, "button-toggle-catalog-url");
    vcx.simulate_resize(size(px(360.), px(TALL)));
    for selector in [
        format!("model-{TURBO}"),
        format!("button-stop-{TURBO}"),
        format!("progress-model-{TURBO}"),
        "catalog-field".to_owned(),
        "button-fetch-catalog".to_owned(),
        "button-open-catalog".to_owned(),
        "button-reload-catalog".to_owned(),
        "models-free".to_owned(),
    ] {
        let at = bounds(vcx, &selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(
            at.origin.x >= px(16.) && at.right() <= px(360. - 16.),
            "{selector} lies inside the margins: {at:?}"
        );
    }
}

/// The settings file of the server as the window left it.
fn server_settings(places: &Places) -> image_desk_config::Config {
    image_desk_config::load(&places.server_settings, true).unwrap()
}

#[gpui::test]
fn the_server_is_told_the_comfyui_and_the_local_catalog(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert_eq!(
        server_settings(&places),
        image_desk_config::Config {
            comfyui_models: Some(models_of(&places).display().to_string()),
            ..image_desk_config::Config::default()
        },
        "the ComfyUI on its own port, no catalogs, the models of the install folder"
    );

    models_view(vcx);
    click(vcx, "button-fetch-catalog");
    let (_, reply) = fake.reads.borrow_mut().remove(0);
    reply(Ok(extra("from-hf")));
    vcx.run_until_parked();
    let local = crate::models::catalogs::local_path(places.settings.parent().unwrap());
    assert_eq!(
        server_settings(&places).catalogs,
        [local.display().to_string()]
    );
    assert!(bounds(vcx, "trouble-server-settings").is_none());
}

#[gpui::test]
fn the_other_settings_of_the_server_stay_and_its_comfyui_follows_the_port(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    std::fs::create_dir_all(places.settings.parent().unwrap()).unwrap();
    std::fs::write(&places.settings, "comfyui_port: 8196\n").unwrap();
    std::fs::write(
        &places.server_settings,
        "comfyui: http://127.0.0.1:8187\ncatalogs: [by-hand.yaml]\nmanage_models: false\n",
    )
    .unwrap();
    let (_, _vcx) = open(cx, &places);
    assert_eq!(
        server_settings(&places),
        image_desk_config::Config {
            comfyui: "http://127.0.0.1:8196".to_owned(),
            catalogs: Vec::new(),
            manage_models: false,
            comfyui_models: Some(models_of(&places).display().to_string()),
            ..image_desk_config::Config::default()
        }
    );
}

#[gpui::test]
fn a_server_settings_file_that_tells_them_already_is_left_as_it_is(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    std::fs::create_dir_all(places.settings.parent().unwrap()).unwrap();
    let mine = format!(
        "# mine\ncomfyui: http://127.0.0.1:8188\nmanage_models: true\ncomfyui_models: {}\n",
        models_of(&places).display()
    );
    std::fs::write(&places.server_settings, &mine).unwrap();
    let (_, _vcx) = open(cx, &places);
    assert_eq!(
        std::fs::read_to_string(&places.server_settings).unwrap(),
        mine
    );
}

#[gpui::test]
fn a_server_settings_file_it_cannot_read_is_left_alone_and_told_with_its_path(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    std::fs::create_dir_all(places.settings.parent().unwrap()).unwrap();
    std::fs::write(&places.server_settings, "comfyui: [\n").unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert_eq!(
        std::fs::read_to_string(&places.server_settings).unwrap(),
        "comfyui: [\n"
    );
    assert!(bounds(vcx, "trouble-server-settings").is_some());
    assert!(shows(
        vcx,
        &format!(
            "サーバーの設定ファイルを書き換えられませんでした。直すと次の変更のときに書き込みます: {}: {}",
            places.server_settings.display(),
            image_desk_config::parse("comfyui: [\n").unwrap_err()
        )
    ));

    // set right, it is written at the next change: of the install folder
    std::fs::write(&places.server_settings, "manage_models: false\n").unwrap();
    let picked = dir.path().join("picked");
    std::fs::create_dir_all(&picked).unwrap();
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    pick(vcx, Some(&picked));
    settings_view(vcx, false);
    assert!(bounds(vcx, "trouble-server-settings").is_none());
    let settings = server_settings(&places);
    assert_eq!(settings.comfyui, "http://127.0.0.1:8188");
    assert!(!settings.manage_models, "kept");
    // or of the catalog
    models_view(vcx);
    click(vcx, "button-fetch-catalog");
    let (_, reply) = fake.reads.borrow_mut().remove(0);
    reply(Ok(extra("extra-file")));
    vcx.run_until_parked();
    let local = crate::models::catalogs::local_path(places.settings.parent().unwrap());
    assert_eq!(
        server_settings(&places).catalogs,
        [local.display().to_string()]
    );
}

#[gpui::test]
fn a_catalog_that_could_not_be_saved_is_not_told_to_the_server(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    // a directory where catalog.yaml would be saved
    let blocked = crate::models::catalogs::local_path(places.settings.parent().unwrap());
    std::fs::create_dir_all(&blocked).unwrap();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    click(vcx, "button-fetch-catalog");
    click(vcx, "button-catalog-overwrite-go");
    let (_, reply) = fake.reads.borrow_mut().remove(0);
    reply(Ok(extra("extra-web")));
    vcx.run_until_parked();
    assert!(bounds(vcx, "trouble-catalog").is_some());
    assert_eq!(
        server_settings(&places).catalogs,
        Vec::<String>::new(),
        "unsaved catalog is not told to the server"
    );
}

/// What the server tells the window now.
fn tell_server(fake: &Fake, vcx: &mut VisualTestContext, event: child::Event) {
    let tell = fake
        .serve_tell
        .borrow()
        .clone()
        .expect("the server was started");
    tell(event);
    vcx.run_until_parked();
}

fn exit(how: &str, last: Option<&str>) -> child::Event {
    child::Event::Exited(child::Exit {
        how: how.to_owned(),
        last: last.map(str::to_owned),
    })
}

/// Makes `urls` the addresses that answer, and lets the window ask them again.
fn answering(fake: &Fake, vcx: &mut VisualTestContext, urls: &[&str]) {
    *fake.answering.borrow_mut() = urls.iter().map(|url| (*url).to_owned()).collect();
    vcx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    vcx.run_until_parked();
}

const COMFYUI_ASKED: &str = "http://127.0.0.1:8188/system_stats";
const SERVER_ASKED: &str = "http://127.0.0.1:5020/healthz";

/// Whether the server's group says it stands so, and says this of it.
fn server_says(vcx: &mut VisualTestContext, state: &str, detail: Option<&str>) -> bool {
    bounds(vcx, &format!("server-state:{state}")).is_some()
        && detail.is_none_or(|detail| bounds(vcx, &format!("server-detail:{detail}")).is_some())
}

#[gpui::test]
fn the_top_shows_both_lamps_and_what_stands_in_the_way(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(bounds(vcx, "lamp-comfyui").is_some() && bounds(vcx, "lamp-server").is_some());
    assert!(shows(vcx, "停止中"));
    assert!(shows(vcx, "ComfyUI が未導入です"));
    assert!(
        bounds(vcx, "button-start-all").is_none() && bounds(vcx, "button-open-desk").is_none(),
        "only the next primary action is shown in the hero card"
    );
    assert!(fake.starts.borrow().is_empty() && fake.serves.borrow().is_empty());
    assert!(fake.browsed.borrow().is_empty(), "nothing answers yet");
    assert!(
        fake.probes.borrow().contains(&COMFYUI_ASKED.to_owned())
            && fake.probes.borrow().contains(&SERVER_ASKED.to_owned()),
        "both are asked as the window opens: {:?}",
        fake.probes.borrow()
    );

    // a ComfyUI and a server started by another hand are reflected in the header summary
    answering(&fake, vcx, &[COMFYUI_ASKED, SERVER_ASKED]);
    assert!(shows(vcx, "稼働中"));
}

#[gpui::test]
fn one_click_starts_comfyui_and_the_server_and_the_desk_opens_once_both_answer(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(
        shows(vcx, "起動できます（モデル未取得）"),
        "it starts all the same"
    );
    click(vcx, "button-start-all");
    assert_eq!(fake.starts.borrow().len(), 1);
    {
        let serves = fake.serves.borrow();
        assert_eq!(serves.len(), 1);
        let layout = layout_of(&places.default_folder);
        assert_eq!(serves[0].run.program, places.server_program);
        assert_eq!(serves[0].run.dir, layout.root());
        assert!(serves[0].run.args.is_empty(), "its own settings and state");
        assert_eq!(serves[0].log, layout.logs().join("server.log"));
        assert_eq!(serves[0].url, "http://127.0.0.1:5020");
    }
    assert!(shows(vcx, "起動中"));
    assert!(server_says(
        vcx,
        "起動しています",
        Some("応答を待っています")
    ));

    tell(&fake, vcx, Event::Answered);
    tell_server(&fake, vcx, child::Event::Answered);
    assert!(shows(vcx, "稼働中"), "lit as they answer");
    answering(&fake, vcx, &[COMFYUI_ASKED]);
    assert!(shows(vcx, "要確認"));
    assert!(
        bounds(vcx, "button-open-desk").is_none(),
        "not until both answer"
    );
    answering(&fake, vcx, &[SERVER_ASKED]);
    assert!(shows(vcx, "要確認"));
    assert!(
        bounds(vcx, "button-open-desk").is_none(),
        "nor while ComfyUI does not"
    );

    answering(&fake, vcx, &[COMFYUI_ASKED, SERVER_ASKED]);
    assert!(shows(vcx, "稼働中"));
    assert!(server_says(
        vcx,
        "稼働中",
        Some("http://127.0.0.1:5020 で応答しています")
    ));
    click(vcx, "button-open-desk");
    assert_eq!(*fake.browsed.borrow(), ["http://127.0.0.1:5020"]);
    assert!(
        bounds(vcx, "button-start-all").is_none(),
        "both are started already"
    );
}

#[gpui::test]
fn the_one_click_starts_what_is_not_started_yet(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-start");
    click(vcx, "button-start-all");
    assert_eq!(
        (fake.starts.borrow().len(), fake.serves.borrow().len()),
        (1, 1)
    );
}

#[gpui::test]
fn the_server_is_started_and_stopped_alone_and_writes_its_log(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert!(server_says(vcx, "停止中", None));
    assert!(bounds(vcx, "button-stop-serving").is_none());
    click(vcx, "button-serve");
    assert_eq!(fake.serves.borrow().len(), 1, "without ComfyUI");
    assert!(server_says(
        vcx,
        "起動しています",
        Some("応答を待っています")
    ));
    // the machine begins its log as it starts it
    let log = fake.serves.borrow()[0].log.clone();
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, "== start\n").unwrap();
    tell_server(
        &fake,
        vcx,
        child::Event::Log("listening on 127.0.0.1:5020".to_owned()),
    );
    click(vcx, "button-toggle-server-log");
    assert!(shows(vcx, "listening on 127.0.0.1:5020"));
    tell_server(&fake, vcx, child::Event::Answered);
    assert!(server_says(
        vcx,
        "稼働中",
        Some("http://127.0.0.1:5020 で応答しています")
    ));

    click(vcx, "button-server-log");
    assert_eq!(*fake.opened.borrow(), [log]);

    click(vcx, "button-stop-serving");
    assert_eq!(fake.serve_stops.load(Ordering::Relaxed), 1);
    assert_eq!(fake.stops(), 0, "ComfyUI is not stopped");
    assert!(server_says(vcx, "停止しています", None));
    tell_server(&fake, vcx, exit("シグナル 15 で終了", None));
    assert!(server_says(vcx, "停止中", None));
    assert!(shows(vcx, "停止中"));
}

#[gpui::test]
fn a_server_that_ends_on_its_own_says_why_and_a_port_taken_is_named(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    let earlier = fake.serve_tell.borrow().clone().unwrap();
    tell_server(
        &fake,
        vcx,
        exit(
            "終了コード 1",
            Some("image-desk: 127.0.0.1:5020: Address already in use (os error 98)"),
        ),
    );
    assert!(server_says(
        vcx,
        "異常終了",
        Some(
            "ポート 5020 は別のプログラムが使っています（終了コード 1）。［設定］で別のポートにできます"
        )
    ));
    assert!(shows(vcx, "要確認"));

    click(vcx, "button-serve");
    assert_eq!(fake.serves.borrow().len(), 2);
    assert!(server_says(vcx, "起動しています", None));
    tell_server(&fake, vcx, child::Event::Answered);
    tell_server(&fake, vcx, exit("シグナル 9 で終了", None));
    assert!(server_says(vcx, "異常終了", Some("シグナル 9 で終了")));

    // what the run before tells late changes nothing
    click(vcx, "button-serve");
    earlier(exit("終了コード 1", None));
    vcx.run_until_parked();
    assert!(server_says(vcx, "起動しています", None));
}

#[gpui::test]
fn a_server_that_cannot_be_started_says_why(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake {
        serve_refuse: Some("サーバーの実行ファイルがありません: /opt/desk/image-desk".to_owned()),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    assert!(server_says(vcx, "停止中", None));
    assert!(shows(
        vcx,
        "起動できませんでした: サーバーの実行ファイルがありません: /opt/desk/image-desk"
    ));
    assert!(shows(vcx, "停止中"));
}

#[gpui::test]
fn the_server_answers_on_the_port_and_with_the_switches_kept_in_the_settings(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    std::fs::create_dir_all(places.settings.parent().unwrap()).unwrap();
    std::fs::write(
        &places.settings,
        "server_port: 5937\nrestricted_categories: false\nvideo_desk: true\nvideo_desk_url: http://192.0.2.1:5018\n",
    )
    .unwrap();
    let fake = Rc::new(Fake::default());
    // the address of video-desk an earlier launcher kept is passed over
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    let env: Vec<(String, String)> = fake.serves.borrow()[0]
        .run
        .env
        .iter()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();
    assert_eq!(
        env,
        [
            ("HOST", "127.0.0.1"),
            ("PORT", "5937"),
            ("IMAGE_DESK_RESTRICTED_CATEGORIES", "off"),
        ]
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
    );
    click(vcx, "button-start");
    answering(
        &fake,
        vcx,
        &[COMFYUI_ASKED, "http://127.0.0.1:5937/healthz"],
    );
    click(vcx, "button-open-desk");
    assert_eq!(*fake.browsed.borrow(), ["http://127.0.0.1:5937"]);
}

#[gpui::test]
fn the_server_ends_with_the_launcher(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    cx.update(gpui::App::shutdown);
    assert_eq!(fake.serve_kills.load(Ordering::Relaxed), 1);
}

#[gpui::test]
fn the_top_lies_inside_the_narrowest_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    vcx.simulate_resize(size(px(360.), px(300.)));
    let top = bounds(vcx, "top-bar").expect("drawn");
    assert!(
        top.top() == px(0.) && top.bottom() <= px(46.),
        "the fixed header stays on one 44px row: {top:?}"
    );
    assert!(
        bounds(vcx, "header-summary").is_none(),
        "narrow header hides summary text to keep a single row"
    );
    for selector in [
        "tab-home",
        "tab-models",
        "tab-settings",
        "lamp-comfyui",
        "lamp-server",
    ] {
        let at = bounds(vcx, selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(
            at.origin.x >= px(16.) && at.right() <= px(360. - 16.) && at.bottom() <= top.bottom(),
            "{selector} lies inside the header: {at:?}"
        );
    }
}

/// The lines of the server's box as they are on the screen: those inside it.
fn seen(vcx: &mut VisualTestContext, lines: std::ops::Range<usize>) -> Vec<usize> {
    let shown = bounds(vcx, "log-server").expect("drawn");
    lines
        .filter(|line| {
            bounds(vcx, &format!("text:line {line}"))
                .is_some_and(|at| at.top() >= shown.top() && at.bottom() <= shown.bottom())
        })
        .collect()
}

#[gpui::test]
fn a_log_follows_its_new_lines_unless_it_was_scrolled_up_to_read(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    for line in 0..40 {
        tell_server(&fake, vcx, child::Event::Log(format!("line {line}")));
    }
    click(vcx, "button-toggle-server-log");
    let at_end = seen(vcx, 0..40);
    assert!(at_end.contains(&39) && !at_end.contains(&0), "{at_end:?}");

    // scrolled up to read, the box stays where it is as lines come
    let shown = bounds(vcx, "log-server").unwrap();
    vcx.simulate_event(gpui::ScrollEvent {
        position: shown.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(100.))),
        ..Default::default()
    });
    vcx.run_until_parked();
    let read = seen(vcx, 0..40);
    assert!(!read.contains(&39), "scrolled up: {read:?}");
    // more than the box keeps: none let go while it is read
    let tell = fake.serve_tell.borrow().clone().unwrap();
    for line in 40..520 {
        tell(child::Event::Log(format!("line {line}")));
    }
    vcx.run_until_parked();
    assert_eq!(seen(vcx, 0..45), read, "what is read stays");

    // scrolled back to its end, it follows again
    vcx.simulate_event(gpui::ScrollEvent {
        position: shown.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-100_000.))),
        ..Default::default()
    });
    vcx.run_until_parked();
    tell_server(&fake, vcx, child::Event::Log("line 520".to_owned()));
    assert!(
        seen(vcx, 510..521).contains(&520),
        "{:?}",
        seen(vcx, 510..521)
    );

    // left scrolled up, the box of a server started anew follows its lines
    vcx.simulate_event(gpui::ScrollEvent {
        position: shown.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(100.))),
        ..Default::default()
    });
    click(vcx, "button-stop-serving");
    tell_server(&fake, vcx, exit("シグナル 15 で終了", None));
    click(vcx, "button-serve");
    for line in 0..40 {
        tell_server(&fake, vcx, child::Event::Log(format!("line {line}")));
    }
    assert!(seen(vcx, 0..40).contains(&39), "{:?}", seen(vcx, 0..40));
}

/// Turns of a mouse's wheel over `selector`, `down` notches down (up when negative), one after
/// another: a mouse's wheel is told in lines.
fn wheel(vcx: &mut VisualTestContext, selector: &str, down: i32) {
    let at = bounds(vcx, selector).expect("drawn").center();
    for _ in 0..down.abs() {
        vcx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(gpui::point(0., if down > 0 { -1. } else { 1. })),
            ..Default::default()
        });
        vcx.run_until_parked();
    }
}

#[gpui::test]
fn the_wheel_over_a_log_scrolls_it_and_the_page_only_once_it_is_at_its_end(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    vcx.simulate_resize(size(px(640.), px(640.)));
    click(vcx, "button-serve");
    for line in 0..40 {
        tell_server(&fake, vcx, child::Event::Log(format!("line {line}")));
    }
    click(vcx, "button-toggle-server-log");
    let page = bounds(vcx, "group-server").unwrap();
    let at_end = seen(vcx, 0..40);
    wheel(vcx, "log-server", -3);
    assert_eq!(bounds(vcx, "group-server"), Some(page), "the page stays");
    let read = seen(vcx, 0..40);
    assert_ne!(read, at_end, "the box went up");
    wheel(vcx, "log-server", 3);
    assert_eq!(seen(vcx, 0..40), at_end, "and down to its end");
    assert_eq!(bounds(vcx, "group-server"), Some(page));
    wheel(vcx, "log-server", 1);
    assert!(
        bounds(vcx, "group-server").unwrap().top() < page.top(),
        "at its end, the page takes the wheel"
    );
    assert_eq!(seen(vcx, 0..40), at_end);
}

#[gpui::test]
fn a_log_at_its_end_stays_there_as_the_window_narrows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    // lines that wrap once the window is narrow
    let line = |n: usize| format!("line {n} {}", "of some words ".repeat(4));
    for n in 0..30 {
        tell_server(&fake, vcx, child::Event::Log(line(n)));
    }
    click(vcx, "button-toggle-server-log");
    let last = |vcx: &mut VisualTestContext| {
        let shown = bounds(vcx, "log-server").expect("drawn");
        bounds(vcx, &format!("text:{}", line(29)))
            .is_some_and(|at| at.bottom() <= shown.bottom() + px(1.))
    };
    assert!(last(vcx), "at its end");
    vcx.simulate_resize(size(px(360.), px(TALL)));
    vcx.run_until_parked();
    assert!(last(vcx), "still at its end once its lines wrap");
}

/// The launcher's own version, and one newer.
fn own() -> semver::Version {
    super::update::own_version()
}

fn next() -> semver::Version {
    semver::Version::new(own().major, own().minor + 1, 0)
}

/// The version of the server beside the launcher, and one newer.
fn server_version() -> semver::Version {
    semver::Version::new(0, 1, 3)
}

fn next_server() -> semver::Version {
    semver::Version::new(0, 2, 0)
}

/// Answers the lookup of the latest release of `program` asked last.
fn answer_latest(
    fake: &Fake,
    vcx: &mut VisualTestContext,
    program: Program,
    latest: Result<Latest, String>,
) {
    let source = program.source("https://example.com");
    let done = {
        let mut lookups = fake.lookups.borrow_mut();
        let at = lookups
            .iter()
            .rposition(|(asked, _)| *asked == source)
            .unwrap_or_else(|| panic!("{source} was looked up"));
        lookups.remove(at).1
    };
    done(latest);
    vcx.run_until_parked();
}

/// Answers the ask of the server's version made last.
fn answer_installed(fake: &Fake, vcx: &mut VisualTestContext, installed: Installed) {
    let (_, done) = fake
        .versions_asked
        .borrow_mut()
        .pop()
        .expect("the server was asked");
    done(installed);
    vcx.run_until_parked();
}

/// Answers what the window asks as it opens: the server beside the launcher is `installed`, and
/// the latest releases are `launcher` and `server`.
fn looked_up(
    fake: &Fake,
    vcx: &mut VisualTestContext,
    installed: Installed,
    launcher: &semver::Version,
    server: &semver::Version,
) {
    answer_installed(fake, vcx, installed);
    answer_latest(
        fake,
        vcx,
        Program::Launcher,
        Ok(Latest::Release(launcher.clone())),
    );
    answer_latest(
        fake,
        vcx,
        Program::Server,
        Ok(Latest::Release(server.clone())),
    );
}

/// What the update's fetch tells the window now.
fn tell_update(fake: &Fake, vcx: &mut VisualTestContext, event: crate::update::updater::Event) {
    let tell = fake
        .update_tell
        .borrow()
        .clone()
        .expect("an update was taken");
    tell(event);
    vcx.run_until_parked();
}

#[gpui::test]
fn the_latest_releases_are_looked_up_as_the_window_opens_and_on_asking(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    let sources = |fake: &Fake| -> Vec<String> {
        fake.lookups
            .borrow()
            .iter()
            .map(|(source, _)| source.clone())
            .collect()
    };
    assert_eq!(
        sources(&fake),
        [
            "https://example.com/miyabisun/image-desk-launcher",
            "https://example.com/miyabi-sunny-side/image-desk"
        ]
    );
    assert_eq!(fake.versions_asked.borrow()[0].0, places.server_program);
    // Version/update details live in Settings when no update action is required.
    settings_view(vcx, true);
    assert!(shows(
        vcx,
        &format!("ランチャー v{}・最新のバージョンを確かめています", own())
    ));
    answer_installed(&fake, vcx, Installed::Version(server_version()));
    click(vcx, "button-check-update");
    assert_eq!(fake.lookups.borrow().len(), 2, "once at a time");
    answer_latest(&fake, vcx, Program::Launcher, Ok(Latest::Release(own())));
    answer_latest(
        &fake,
        vcx,
        Program::Server,
        Ok(Latest::Release(server_version())),
    );
    assert!(shows(
        vcx,
        &format!("ランチャー v{}・サーバー v0.1.3・最新です", own())
    ));
    assert!(
        bounds(vcx, "update-banner").is_none(),
        "no banner when up to date"
    );
    assert!(
        bounds(vcx, "button-settings-update").is_none(),
        "nothing newer"
    );

    click(vcx, "button-check-update");
    assert_eq!(
        fake.versions_asked.borrow().len(),
        1,
        "the server is asked again"
    );
    answer_installed(&fake, vcx, Installed::Version(server_version()));
    let offline = || Err("GitHub につながりません".to_owned());
    answer_latest(&fake, vcx, Program::Launcher, offline());
    answer_latest(&fake, vcx, Program::Server, offline());
    assert!(shows(
        vcx,
        &format!(
            "ランチャー v{}・サーバー v0.1.3・最新のバージョンを確かめられません（GitHub につながりません）",
            own()
        )
    ));
    assert!(bounds(vcx, "update-line").is_none(), "said once");
}

#[gpui::test]
fn newer_releases_are_fetched_each_from_its_own_repository(cx: &mut TestAppContext) {
    use crate::update::updater::Event as Update;

    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    looked_up(
        &fake,
        vcx,
        Installed::Version(server_version()),
        &next(),
        &next_server(),
    );
    assert!(shows(
        vcx,
        &format!(
            "ランチャー v{}（新しいバージョン v{}）・サーバー v0.1.3（新しいバージョン v0.2.0）",
            own(),
            next()
        )
    ));
    click(vcx, "button-update");
    {
        let jobs = fake.update_jobs.borrow();
        assert_eq!(jobs.len(), 1);
        let archives: Vec<_> = jobs[0]
            .parts
            .iter()
            .map(|part| (part.program, part.archive.clone()))
            .collect();
        assert_eq!(
            archives,
            [
                (
                    Program::Server,
                    "https://example.com/miyabi-sunny-side/image-desk/releases/download/v0.2.0/image-desk-windows-x86_64.zip".to_owned()
                ),
                (
                    Program::Launcher,
                    format!(
                        "https://example.com/miyabisun/image-desk-launcher/releases/download/v{}/image-desk-launcher-windows-x86_64.zip",
                        next()
                    )
                ),
            ]
        );
        assert_eq!(jobs[0].download, layout_of(&places.default_folder).update());
        assert_eq!(jobs[0].staged, places.swap().staged);
        assert_eq!(
            places.swap().staged,
            dir.path().join("program").join("image-desk-update")
        );
    }
    tell_update(
        &fake,
        vcx,
        Update::Progress(
            Program::Launcher,
            crate::fetch::Progress::Fetched {
                done: 12_300_000,
                of: 40_000_000,
            },
        ),
    );
    assert!(shows(
        vcx,
        &format!("ランチャー v{} を取得しています 12.3 / 40.0 MB", next())
    ));
    assert!(
        bounds(vcx, "button-stop-update").is_some(),
        "it can be stopped"
    );
    tell_update(&fake, vcx, Update::Unpacking(Program::Launcher));
    assert!(shows(
        vcx,
        &format!("ランチャー v{} を照合しています", next())
    ));
}

#[gpui::test]
fn newer_releases_take_the_place_of_the_launcher_and_the_server_and_start_them_anew(
    cx: &mut TestAppContext,
) {
    use crate::update::swap::Running;

    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-start-all");
    looked_up(
        &fake,
        vcx,
        Installed::Version(server_version()),
        &next(),
        &next_server(),
    );
    click(vcx, "button-update");
    tell_update(&fake, vcx, crate::update::updater::Event::Ready);
    assert_eq!(
        (fake.stops(), fake.serve_stops.load(Ordering::Relaxed)),
        (1, 1),
        "ComfyUI and the server are stopped"
    );
    assert!(shows(
        vcx,
        "入れ替えのため ComfyUI とサーバーを止めています"
    ));
    assert!(
        bounds(vcx, "button-start-all").is_none(),
        "nothing starts while swapping"
    );
    assert!(fake.swaps.borrow().is_empty(), "not until both have ended");
    tell(&fake, vcx, Event::Exited("シグナル 15 で終了".to_owned()));
    assert!(fake.swaps.borrow().is_empty());
    tell_server(&fake, vcx, exit("シグナル 15 で終了", None));
    let swaps = fake.swaps.borrow();
    assert_eq!(swaps.len(), 1);
    assert_eq!(
        swaps[0].0,
        layout_of(&places.default_folder).update_record()
    );
    assert_eq!(
        swaps[0].1,
        Record {
            from: own().to_string(),
            launcher: Some(next().to_string()),
            server: Some(NewServer {
                version: "0.2.0".to_owned(),
                replaces: true,
            }),
            running: Running {
                comfyui: true,
                server: true,
            },
            places: places.swap(),
            done: 0,
        }
    );
    assert_eq!(
        *fake.relaunched.borrow(),
        std::slice::from_ref(&places.launcher_program)
    );
    assert_eq!(
        (fake.starts.borrow().len(), fake.serves.borrow().len()),
        (1, 1),
        "nothing started meanwhile"
    );
}

#[gpui::test]
fn a_server_not_installed_is_installed_with_the_update_and_the_launcher_alone_on_linux(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = Places {
        os: Os::Linux,
        ..places(dir.path())
    };
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert_eq!(
        fake.lookups
            .borrow()
            .iter()
            .map(|(source, _)| source.clone())
            .collect::<Vec<_>>(),
        ["https://example.com/miyabi-sunny-side/image-desk"],
        "the launcher's releases have no archive for Linux"
    );
    answer_installed(&fake, vcx, Installed::Absent);
    answer_latest(
        &fake,
        vcx,
        Program::Server,
        Ok(Latest::Release(next_server())),
    );
    assert!(shows(vcx, "サーバーが未導入です"));
    assert!(
        bounds(vcx, "update-banner").is_none(),
        "no duplicate update banner on Home while hero owns server install"
    );
    assert!(
        bounds(vcx, "button-start-all").is_none(),
        "nothing starts without the server"
    );
    click(vcx, "button-hero-install-server");
    {
        let jobs = fake.update_jobs.borrow();
        let archives: Vec<_> = jobs[0]
            .parts
            .iter()
            .map(|part| part.archive.as_str())
            .collect();
        assert_eq!(
            archives,
            [
                "https://example.com/miyabi-sunny-side/image-desk/releases/download/v0.2.0/image-desk-linux-x86_64.tar.gz"
            ]
        );
    }
    tell_update(&fake, vcx, crate::update::updater::Event::Ready);
    let swaps = fake.swaps.borrow();
    assert_eq!(
        (&swaps[0].1.launcher, &swaps[0].1.server),
        (
            &None,
            &Some(NewServer {
                version: "0.2.0".to_owned(),
                replaces: false,
            })
        ),
        "nothing to put aside"
    );
    assert_eq!(
        *fake.relaunched.borrow(),
        std::slice::from_ref(&places.launcher_program),
        "the launcher starts again as after any update"
    );
}

#[gpui::test]
fn repositories_with_no_release_yet_are_told_without_a_failure(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    answer_installed(&fake, vcx, Installed::Absent);
    answer_latest(&fake, vcx, Program::Launcher, Ok(Latest::Unpublished));
    answer_latest(&fake, vcx, Program::Server, Ok(Latest::Unpublished));
    settings_view(vcx, true);
    assert!(shows(
        vcx,
        &format!(
            "ランチャー v{}・サーバー 未導入（公開されたバージョンはまだありません）",
            own()
        )
    ));
    assert!(bounds(vcx, "update-line").is_none(), "no failure is told");
    assert!(
        bounds(vcx, "button-settings-update").is_none(),
        "nothing to take"
    );
}

#[gpui::test]
fn an_update_whose_files_cannot_take_their_place_says_why_and_starts_again_what_ran(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake {
        swap_refuse: Some("image-desk.exe と image-desk.exe.old の両方があります".to_owned()),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    looked_up(
        &fake,
        vcx,
        Installed::Version(server_version()),
        &next(),
        &server_version(),
    );
    click(vcx, "button-update");
    tell_update(&fake, vcx, crate::update::updater::Event::Ready);
    tell_server(&fake, vcx, exit("シグナル 15 で終了", None));
    assert_eq!(fake.swaps.borrow().len(), 1);
    assert!(fake.relaunched.borrow().is_empty());
    assert!(shows(
        vcx,
        &format!("ランチャー v{} に更新できませんでした", next())
    ));
    assert!(shows(
        vcx,
        "image-desk.exe と image-desk.exe.old の両方があります"
    ));
    assert_eq!(fake.serves.borrow().len(), 2, "the server runs again");
    assert!(bounds(vcx, "button-update").is_some());
}

#[gpui::test]
fn a_fetch_of_an_update_can_be_stopped_and_one_that_failed_says_why(cx: &mut TestAppContext) {
    use crate::update::updater::Event as Update;

    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    looked_up(
        &fake,
        vcx,
        Installed::Version(server_version()),
        &own(),
        &next_server(),
    );
    click(vcx, "button-update");
    click(vcx, "button-stop-update");
    assert_eq!(fake.update_stops.load(Ordering::Relaxed), 1);
    tell_update(&fake, vcx, Update::Stopped);
    assert!(shows(
        vcx,
        &format!(
            "ランチャー v{}・サーバー v0.1.3（新しいバージョン v0.2.0）",
            own()
        )
    ));

    click(vcx, "button-update");
    assert_eq!(fake.update_jobs.borrow().len(), 2);
    tell_update(
        &fake,
        vcx,
        Update::Failed("サーバーのバージョンが合いません".to_owned()),
    );
    assert!(shows(vcx, "サーバー v0.2.0 に更新できませんでした"));
    assert!(shows(vcx, "サーバーのバージョンが合いません"));
    assert!(fake.swaps.borrow().is_empty());
}

#[gpui::test]
fn an_update_waits_while_comfyui_is_installed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    looked_up(
        &fake,
        vcx,
        Installed::Version(server_version()),
        &next(),
        &server_version(),
    );
    click(vcx, "button-install");
    click(vcx, "button-update");
    assert!(fake.update_jobs.borrow().is_empty());
    assert!(shows(
        vcx,
        "ComfyUI の導入・削除やモデルの取得が終わると更新できます"
    ));
}

#[gpui::test]
fn the_update_before_is_told_as_the_window_opens_and_what_ran_starts_again(
    cx: &mut TestAppContext,
) {
    use crate::update::swap::Running;

    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let record = |running| Record {
        from: "0.1.0".to_owned(),
        launcher: Some(own().to_string()),
        server: None,
        running,
        places: places.swap(),
        done: 2,
    };
    let fake = Rc::new(Fake::default());
    *fake.mended.borrow_mut() = Some(Mended::Finished(record(Running {
        comfyui: true,
        server: true,
    })));
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    assert_eq!(
        *fake.mend_asked.borrow(),
        [(
            layout_of(&places.default_folder).update_record(),
            places.swap()
        )]
    );
    assert!(shows(vcx, &format!("ランチャー v{} に更新しました", own())));
    assert_eq!(
        (fake.starts.borrow().len(), fake.serves.borrow().len()),
        (1, 1),
        "what ran starts again"
    );

    let mut again = TestAppContext::single();
    let fake = Rc::new(Fake::default());
    *fake.mended.borrow_mut() = Some(Mended::Undone(record(Running {
        comfyui: false,
        server: true,
    })));
    let (_, vcx) = open_with(&mut again, &places, Rc::clone(&fake));
    assert!(shows(
        vcx,
        &format!(
            "ランチャー v{} への更新は途中で止まったため、元に戻しました",
            own()
        )
    ));
    assert_eq!(
        (fake.starts.borrow().len(), fake.serves.borrow().len()),
        (0, 1)
    );
}

/// Types `text` over what the field `id` holds, as pasted.
fn type_into(vcx: &mut VisualTestContext, id: &str, text: &str) {
    click(vcx, &format!("{id}-field"));
    if text.is_empty() {
        keys(vcx, "ctrl-a backspace");
    } else {
        vcx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned())));
        keys(vcx, "ctrl-a ctrl-v");
    }
}

/// What the field `id` holds.
fn field_text(launcher: &Entity<Launcher>, vcx: &mut VisualTestContext, id: &str) -> String {
    launcher.read_with(vcx, |this, cx| {
        let field = match id {
            "server-port" => &this.form.server_port,
            "comfyui-port" => &this.form.comfyui_port,
            "llm-url" => &this.form.llm_url,
            "llm-model" => &this.form.llm_model,
            "llm-key" => &this.form.llm_key,
            other => panic!("no field {other}"),
        };
        field.read(cx).text().to_owned()
    })
}

#[gpui::test]
fn the_settings_of_the_server_are_shown_as_kept_and_kept_once_they_check(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let (launcher, vcx) = open(cx, &places);
    settings_view(vcx, true);
    assert_eq!(field_text(&launcher, vcx, "server-port"), "5020");
    assert_eq!(field_text(&launcher, vcx, "comfyui-port"), "8188");
    assert!(
        shows(vcx, "オン") && !shows(vcx, "オフ"),
        "the switch says how it stands"
    );
    assert!(
        bounds(vcx, "switch-video-desk").is_none(),
        "nothing is handed on to video-desk"
    );

    click(vcx, "switch-restricted");
    assert!(shows(vcx, "オフ"));
    type_into(vcx, "server-port", "5937");
    type_into(vcx, "comfyui-port", "8196");
    click(vcx, "choice-home");
    assert!(
        shows(vcx, super::settings::HOME_NOTE),
        "what opening to the home means"
    );
    click(vcx, "button-save-settings");
    let settings = kept(&places).0;
    assert_eq!(
        (
            settings.restricted_categories,
            settings.server_port,
            settings.comfyui_port,
            settings.open_to_lan,
        ),
        (false, 5937, 8196, true)
    );
    assert!(shows(vcx, super::settings::SAVED_NOTE));
    assert!(shows(
        vcx,
        "家の中の機器からは http://192.0.2.7:5937 で開きます。"
    ));
    assert_eq!(
        server_settings(&places).comfyui,
        "http://127.0.0.1:8196",
        "the server is told the ComfyUI of the port kept"
    );

    // what is typed and not kept goes back to what is kept
    type_into(vcx, "server-port", "6000");
    click(vcx, "button-revert-settings");
    assert_eq!(field_text(&launcher, vcx, "server-port"), "5937");
}

#[gpui::test]
fn settings_that_do_not_check_say_why_beside_their_field_and_nothing_is_kept(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    settings_view(vcx, true);
    type_into(vcx, "server-port", "70000");
    type_into(vcx, "llm-url", "192.0.2.1:8000");
    click(vcx, "button-save-settings");
    assert!(shows(vcx, "1 から 65535 までの数にしてください"));
    assert!(bounds(vcx, "trouble-server-port").is_some());
    assert!(shows(
        vcx,
        "http:// か https:// で始まる URL にしてください"
    ));
    let below = |vcx: &mut VisualTestContext, field: &str| {
        let (field_at, trouble) = (
            bounds(vcx, &format!("{field}-field")).unwrap(),
            bounds(vcx, &format!("trouble-{field}")).unwrap(),
        );
        trouble.top() >= field_at.bottom() && trouble.top() <= field_at.bottom() + px(12.)
    };
    assert!(
        below(vcx, "server-port") && below(vcx, "llm-url"),
        "beside their field"
    );
    assert!(!places.settings.exists(), "nothing was kept");

    // typed again, a field says nothing more until it is saved; Enter saves
    type_into(vcx, "server-port", "5020");
    assert!(bounds(vcx, "trouble-server-port").is_none());
    assert!(bounds(vcx, "trouble-llm-url").is_some(), "the other stays");
    type_into(vcx, "llm-url", "http://192.0.2.1:8000/v1");
    type_into(vcx, "comfyui-port", "5020");
    keys(vcx, "enter");
    assert!(shows(vcx, "サーバーと同じポートにはできません"));
    assert!(bounds(vcx, "trouble-comfyui-port").is_some());
    assert!(!places.settings.exists());
}

#[gpui::test]
fn what_runs_otherwise_than_the_settings_kept_is_told_and_restarted_as_they_say(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-start-all");
    tell(&fake, vcx, Event::Answered);
    tell_server(&fake, vcx, child::Event::Answered);
    settings_view(vcx, true);
    assert!(bounds(vcx, "button-restart-settings").is_none(), "as kept");
    click(vcx, "switch-restricted");
    assert!(
        bounds(vcx, "button-restart-settings").is_none(),
        "not until it is kept"
    );
    type_into(vcx, "server-port", "5937");
    type_into(vcx, "comfyui-port", "8196");
    click(vcx, "button-save-settings");
    assert!(shows(vcx, "保存した設定は、再起動すると反映されます。"));
    settings_view(vcx, false);
    assert!(bounds(vcx, "button-restart-server").is_some());
    assert!(bounds(vcx, "button-restart-comfyui").is_some());
    // until then, they are asked and opened where they run
    answering(&fake, vcx, &[COMFYUI_ASKED, SERVER_ASKED]);
    assert!(shows(vcx, "稼働中"));
    click(vcx, "button-open-desk");
    assert_eq!(*fake.browsed.borrow(), ["http://127.0.0.1:5020"]);

    // the server alone first
    click(vcx, "button-restart-server");
    assert_eq!(fake.serve_stops.load(Ordering::Relaxed), 1);
    assert_eq!(fake.stops(), 0, "ComfyUI goes on");
    tell_server(&fake, vcx, exit("シグナル 15 で終了", None));
    {
        let serves = fake.serves.borrow();
        assert_eq!(serves.len(), 2, "started again");
        let env: Vec<_> = serves[1]
            .run
            .env
            .iter()
            .map(|(key, value)| format!("{}={}", key.to_string_lossy(), value.to_string_lossy()))
            .collect();
        assert!(env.contains(&"PORT=5937".to_owned()), "{env:?}");
        assert!(
            env.contains(&"IMAGE_DESK_RESTRICTED_CATEGORIES=off".to_owned()),
            "{env:?}"
        );
    }
    tell_server(&fake, vcx, child::Event::Answered);
    assert!(bounds(vcx, "button-restart-server").is_none());
    assert!(bounds(vcx, "button-restart-comfyui").is_some());
    answering(
        &fake,
        vcx,
        &[COMFYUI_ASKED, "http://127.0.0.1:5937/healthz"],
    );
    assert!(shows(vcx, "稼働中"), "asked on its new port");

    click(vcx, "button-restart-comfyui");
    tell(&fake, vcx, Event::Exited("シグナル 15 で終了".to_owned()));
    assert_eq!(fake.starts.borrow().len(), 2);
    assert_eq!(fake.starts.borrow()[1].url, "http://127.0.0.1:8196");
    assert!(bounds(vcx, "button-restart-comfyui").is_none());
}

#[gpui::test]
fn the_server_is_told_the_models_of_the_install_folder_and_restarted_to_follow_it(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    let picked = dir.path().join("picked");
    std::fs::create_dir_all(&picked).unwrap();
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    pick(vcx, Some(&picked));
    assert_eq!(
        server_settings(&places).comfyui_models,
        Some(layout_of(&picked).models().display().to_string())
    );
    assert!(
        bounds(vcx, "button-restart-settings").is_some(),
        "the server reads it as it starts"
    );
    click(vcx, "button-restart-settings");
    tell_server(&fake, vcx, exit("シグナル 15 で終了", None));
    assert_eq!(fake.serves.borrow().len(), 2);
    assert!(bounds(vcx, "button-restart-settings").is_none());
}

#[gpui::test]
fn a_server_started_with_another_switch_than_kept_is_told_to_be_restarted(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    settings_view(vcx, true);
    let told = std::fs::read_to_string(&places.server_settings).unwrap();
    click(vcx, "switch-restricted");
    click(vcx, "button-save-settings");
    assert_eq!(
        std::fs::read_to_string(&places.server_settings).unwrap(),
        told,
        "its settings file says the same"
    );
    assert!(bounds(vcx, "button-restart-settings").is_some());
    // put back as it was started, nothing is to be restarted
    click(vcx, "switch-restricted");
    click(vcx, "button-save-settings");
    assert!(bounds(vcx, "button-restart-settings").is_none());
}

#[gpui::test]
fn a_model_of_a_text_encoder_of_some_sixteen_gigabytes_is_fetched_and_told_as_any(
    cx: &mut TestAppContext,
) {
    const H3: &str = "minimax-h3-image";
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let catalog = built_in();
    let h3 = catalog.models.iter().find(|model| model.id == H3).unwrap();
    let sizes: Vec<u64> = h3
        .files
        .iter()
        .map(|file| catalog.files[&file.path].size)
        .collect();
    let whole: u64 = sizes.iter().sum();
    let amount = crate::models::queue::amount;
    // too little room: it is not begun, and says how much more it takes
    let fake = Rc::new(Fake {
        free: Some(whole - 1_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);
    assert!(said_of(vcx, &format!("未導入・{}", amount(whole))));
    click(vcx, &format!("button-fetch-{H3}"));
    assert!(fake.fetches.borrow().is_empty(), "not begun");
    assert!(shows(
        vcx,
        &format!(
            "空き容量が足りません: 取得に {} 要りますが、空きは {} です（{}）",
            amount(whole),
            amount(whole - 1_000_000_000),
            models_of(&places).display()
        )
    ));

    // with room, its text encoder comes as any file does
    let fake = Rc::new(Fake::default());
    let mut next = TestAppContext::single();
    let (_, vcx) = open_with(&mut next, &places, Rc::clone(&fake));
    models_view(vcx);
    click(vcx, &format!("button-fetch-{H3}"));
    assert_eq!(fake.fetches.borrow().len(), 1);
    let encoder = h3
        .files
        .iter()
        .position(|file| file.path.starts_with("text_encoders/"))
        .unwrap();
    assert!(sizes[encoder] > 15_000_000_000, "{}", sizes[encoder]);
    tell_fetch(&fake, vcx, download::Event::File(encoder));
    tell_fetch(&fake, vcx, download::Event::Fetched(sizes[encoder] / 2));
    assert!(said_of(
        vcx,
        &format!(
            "取得中・{}/{} Text Encoder（{} / {}）",
            encoder + 1,
            sizes.len(),
            amount(sizes[encoder] / 2).trim_end_matches(" GB"),
            amount(sizes[encoder])
        )
    ));
    let at = bounds(vcx, &format!("model-{H3}")).unwrap();
    assert!(at.right() <= px(640. - 16.), "within the margins: {at:?}");
}

#[gpui::test]
fn an_llm_is_told_to_the_server_once_its_address_is_kept_and_taken_away_once_emptied(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (launcher, vcx) = open_with(cx, &places, Rc::clone(&fake));
    settings_view(vcx, true);
    assert!(shows(vcx, super::settings::LLM_NOTE));
    assert!(
        bounds(vcx, "llm-model-field").is_none() && bounds(vcx, "llm-key-field").is_none(),
        "not until its address is typed"
    );
    type_into(vcx, "llm-url", "llm.example/v1");
    assert!(bounds(vcx, "llm-model-field").is_some() && bounds(vcx, "llm-key-field").is_some());
    click(vcx, "button-save-settings");
    assert!(bounds(vcx, "trouble-llm-url").is_some());
    assert!(shows(
        vcx,
        "http:// か https:// で始まる URL にしてください"
    ));
    assert!(!places.settings.exists(), "nothing kept");

    type_into(vcx, "llm-url", "http://192.0.2.1:8000/v1");
    assert!(bounds(vcx, "trouble-llm-url").is_none());
    type_into(vcx, "llm-model", "sample");
    type_into(vcx, "llm-key", "secret");
    click(vcx, "button-save-settings");
    let llm = kept(&places).0.llm.expect("kept");
    assert_eq!(
        (
            llm.url.as_str(),
            llm.model.as_deref(),
            llm.api_key.as_deref()
        ),
        ("http://192.0.2.1:8000/v1", Some("sample"), Some("secret"))
    );
    assert_eq!(
        server_settings(&places).llm,
        Some(image_desk_config::Llm {
            url: "http://192.0.2.1:8000/v1".to_owned(),
            model: Some("sample".to_owned()),
            api_key: Some("secret".to_owned()),
            timeout: None,
        })
    );
    assert_eq!(
        field_text(&launcher, vcx, "llm-key"),
        "secret",
        "shown again, hidden"
    );

    // emptied, none is used, and the server is told none
    type_into(vcx, "llm-url", "");
    assert!(bounds(vcx, "llm-key-field").is_none());
    click(vcx, "button-save-settings");
    assert_eq!(kept(&places).0.llm, None);
    assert_eq!(server_settings(&places).llm, None);
    assert_eq!(
        field_text(&launcher, vcx, "llm-key"),
        "",
        "its key let go with it"
    );
}

#[gpui::test]
fn a_server_that_read_another_llm_than_kept_is_told_to_be_restarted(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    click(vcx, "button-serve");
    settings_view(vcx, true);
    type_into(vcx, "llm-url", "http://192.0.2.1:8000/v1");
    click(vcx, "button-save-settings");
    assert!(bounds(vcx, "button-restart-settings").is_some());
    click(vcx, "button-restart-settings");
    tell_server(&fake, vcx, exit("シグナル 15 で終了", None));
    assert_eq!(fake.serves.borrow().len(), 2);
    assert!(
        bounds(vcx, "button-restart-settings").is_none(),
        "it read it"
    );

    // kept again as it is, nothing is to be restarted; taken away, it is
    click(vcx, "button-save-settings");
    assert!(bounds(vcx, "button-restart-settings").is_none());
    type_into(vcx, "llm-url", "");
    click(vcx, "button-save-settings");
    assert!(bounds(vcx, "button-restart-settings").is_some());
    // put back as the server read it, nothing again
    type_into(vcx, "llm-url", "http://192.0.2.1:8000/v1");
    click(vcx, "button-save-settings");
    assert!(bounds(vcx, "button-restart-settings").is_none());
}

#[gpui::test]
fn model_filter_shows_matching_items_and_resets_from_empty_state(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    seed_catalog(&places);
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);

    // Nothing is installed yet: "導入済み" shows empty state with reset button.
    click(vcx, "filter-installed");
    assert!(bounds(vcx, "models-empty").is_some());
    assert!(bounds(vcx, &format!("model-{TURBO}")).is_none());
    click(vcx, "button-reset-filter");
    assert!(bounds(vcx, "models-empty").is_none());
    assert!(bounds(vcx, &format!("model-{TURBO}")).is_some());

    // After installing one model, "導入済み" shows only that model and "未導入" excludes it.
    fetched_already(&models_of(&places), TURBO);
    click(vcx, "button-reload-catalog");
    click(vcx, "filter-installed");
    assert!(bounds(vcx, &format!("model-{TURBO}")).is_some());
    assert!(bounds(vcx, &format!("model-{AESTHETIC}")).is_none());
    click(vcx, "filter-not-installed");
    assert!(bounds(vcx, &format!("model-{TURBO}")).is_none());
    assert!(bounds(vcx, &format!("model-{AESTHETIC}")).is_some());
}

const BUNDLE_CATALOG_YAML: &str = r"
files:
  controlnet/union.safetensors:
    url: https://example.com/union.safetensors
    sha256: 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
    size: 2500000000
    role: controlnet
  controlnet/openpose.safetensors:
    url: https://example.com/openpose.safetensors
    sha256: 1123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
    size: 1500000000
    role: controlnet
  controlnet/depth.safetensors:
    url: https://example.com/depth.safetensors
    sha256: 3123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
    size: 1000000000
    role: controlnet
  sam3d_body/sam_3d_body.safetensors:
    url: https://example.com/sam_3d_body.safetensors
    sha256: 2123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
    size: 2800000000
    role: model
controlnets:
  - id: sdxl-union
    family: sdxl
    name: SDXL Union ProMax
    kind:
      type: union
      types: [openpose, depth]
    files:
      - path: controlnet/union.safetensors
  - id: noobai-openpose
    family: sdxl
    name: NoobAI OpenPose
    kind:
      type: single
      mode: openpose
    files:
      - path: controlnet/openpose.safetensors
  - id: noobai-depth
    family: sdxl
    name: NoobAI Depth
    kind:
      type: single
      mode: depth
    files:
      - path: controlnet/depth.safetensors
tools:
  - id: sam-3d-body
    kind: sam-3d-body
    name: SAM 3D Body
    files:
      - path: sam3d_body/sam_3d_body.safetensors
bundles:
  - id: illustrious-pose
    name: Illustrious ポーズ制御セット
    summary: SDXL 向け ControlNet 一式
    entries: [sdxl-union, noobai-openpose, noobai-depth]
  - id: pose-extract-3d
    name: 3D ポーズ抽出セット
    summary: 1 枚絵から 3D 骨格を抽出
    entries: [sam-3d-body]
    nodes: [ComfyUI-SAM3DBody]
";

fn write_bundle_catalog(places: &Places) {
    let path = places.settings.parent().unwrap().join("catalog.yaml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, BUNDLE_CATALOG_YAML).unwrap();
}

#[gpui::test]
fn bundles_card_shows_states_breakdown_and_narrow_layout(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    write_bundle_catalog(&places);
    let fake = Rc::new(Fake {
        free: Some(20_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);

    // Catalog header includes ControlNet, tools, and bundle counts.
    assert!(
        shows(
            vcx,
            "カタログ取得済み（ControlNet 3 件・道具 1 件・機能セット 2 件）"
        ),
        "catalog header includes controlnets and bundles"
    );

    // Bundles card sits below catalog card and shows absent state.
    let catalog_box = bounds(vcx, "catalog-card").unwrap();
    let bundles_box = bounds(vcx, "card-bundles").unwrap();
    assert!(
        catalog_box.bottom() <= bundles_box.top(),
        "bundles card below catalog card"
    );
    assert!(shows(vcx, "機能セット"), "bundles heading");
    assert!(shows(vcx, "Illustrious ポーズ制御セット"), "pose bundle");
    assert!(
        said_of(vcx, "未導入・合計 5.00 GB"),
        "absent bundle size without duplication"
    );
    assert!(
        bounds(vcx, "button-bundle-install-illustrious-pose").is_some(),
        "install button shown"
    );

    // Toggle breakdown panel.
    assert!(bounds(vcx, "bundle-breakdown-illustrious-pose").is_none());
    click(vcx, "button-bundle-toggle-illustrious-pose");
    assert!(bounds(vcx, "bundle-breakdown-illustrious-pose").is_some());
    assert!(shows(vcx, "SDXL 向け ControlNet 一式"));
    click(vcx, "button-bundle-toggle-illustrious-pose");
    assert!(bounds(vcx, "bundle-breakdown-illustrious-pose").is_none());

    // Partial install: one entry checked -> button becomes 残りを導入 and status shows (1/3).
    let cat = image_desk_catalog::parse(BUNDLE_CATALOG_YAML).unwrap();
    fetched_already_of(&models_of(&places), &cat, "sdxl-union");
    click(vcx, "button-reload-catalog");
    assert!(
        said_of(vcx, "一部導入 (1/3)・合計 5.00 GB（残り 2.50 GB）"),
        "partly installed bundle status"
    );
    assert!(shows(vcx, "残りを導入"));

    // Fully installed: remaining entries checked -> no install button, shows 導入済み.
    fetched_already_of(&models_of(&places), &cat, "noobai-openpose");
    fetched_already_of(&models_of(&places), &cat, "noobai-depth");
    click(vcx, "button-reload-catalog");
    assert!(
        said_of(vcx, "導入済み・合計 5.00 GB"),
        "fully installed bundle status"
    );
    assert!(
        bounds(vcx, "button-bundle-install-illustrious-pose").is_none(),
        "no install button when installed"
    );

    // Narrowest window (360x300): bundle card and controls stay within 16px margins.
    vcx.simulate_resize(size(px(360.), px(300.)));
    vcx.run_until_parked();
    let card_at = bounds(vcx, "card-bundles").unwrap();
    assert!(
        card_at.origin.x >= px(16.) && card_at.right() <= px(360. - 16.),
        "bundles card fits 360px width: {card_at:?}"
    );
}

#[gpui::test]
fn bundle_install_downloads_all_three_entries_sequentially_from_idle(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    write_bundle_catalog(&places);
    let cat = image_desk_catalog::parse(BUNDLE_CATALOG_YAML).unwrap();
    let fake = Rc::new(Fake {
        free: Some(20_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);

    // Starting a 3-entry bundle from idle starts entry 1 and queues entries 2 and 3.
    click(vcx, "button-bundle-install-illustrious-pose");
    assert_eq!(fake.fetches.borrow().len(), 1);
    assert_eq!(fake.fetches.borrow()[0].id, "sdxl-union");
    let bar = bounds(vcx, "progress-bundle-illustrious-pose").expect("8px bundle progress bar");
    assert_eq!(bar.size.height, px(8.));
    assert!(bounds(vcx, "button-bundle-stop-illustrious-pose").is_some());

    // Finish entry 1 -> entry 2 starts automatically.
    fetched_already_of(&models_of(&places), &cat, "sdxl-union");
    tell_fetch(&fake, vcx, download::Event::Ended(Outcome::Done));
    assert_eq!(fake.fetches.borrow().len(), 2, "entry 2 dequeued");
    assert_eq!(fake.fetches.borrow()[1].id, "noobai-openpose");

    // Finish entry 2 -> entry 3 starts automatically.
    fetched_already_of(&models_of(&places), &cat, "noobai-openpose");
    tell_fetch(&fake, vcx, download::Event::Ended(Outcome::Done));
    assert_eq!(fake.fetches.borrow().len(), 3, "entry 3 dequeued");
    assert_eq!(fake.fetches.borrow()[2].id, "noobai-depth");

    // Finish entry 3 -> all done, progress bar clears, bundle is installed.
    fetched_already_of(&models_of(&places), &cat, "noobai-depth");
    tell_fetch(&fake, vcx, download::Event::Ended(Outcome::Done));
    assert_eq!(fake.fetches.borrow().len(), 3);
    assert!(bounds(vcx, "progress-bundle-illustrious-pose").is_none());
    assert!(bounds(vcx, "button-bundle-install-illustrious-pose").is_none());
    assert!(said_of(vcx, "導入済み・合計 5.00 GB"));
}

#[gpui::test]
fn bundle_install_refuses_when_free_space_is_insufficient(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    write_bundle_catalog(&places);
    let fake = Rc::new(Fake {
        free: Some(1_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);

    click(vcx, "button-bundle-install-illustrious-pose");
    assert!(
        bounds(vcx, "trouble-bundle-illustrious-pose").is_some(),
        "low disk trouble shown"
    );
    assert!(
        fake.fetches.borrow().is_empty(),
        "nothing queued when disk is full"
    );
}

#[gpui::test]
fn bundle_install_runs_optional_nodes_first_with_progress_and_log_then_queues_models(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    write_bundle_catalog(&places);
    let fake = Rc::new(Fake {
        free: Some(20_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);

    // Clicking install on a bundle with missing optional node runs machine.install first.
    click(vcx, "button-bundle-install-pose-extract-3d");
    assert_eq!(
        fake.installs.borrow().len(),
        1,
        "optional node plan started"
    );
    assert!(
        fake.fetches.borrow().is_empty(),
        "model fetch waits for node install"
    );
    assert!(
        bounds(vcx, "button-bundle-stop-pose-extract-3d").is_some(),
        "stop button shown while installing nodes"
    );

    // Stage, Fetched, and Log events update the progress bar, detail text, and latest log line.
    tell(
        &fake,
        vcx,
        Event::Stage {
            index: 0,
            total: 2,
            label: "ComfyUI-SAM3DBody の取得".to_owned(),
        },
    );
    tell(
        &fake,
        vcx,
        Event::Fetched {
            done: 7_124_028,
            total: 14_248_057,
        },
    );
    tell(
        &fake,
        vcx,
        Event::Log("Resolved 12 packages in 0.4s".to_owned()),
    );
    let bar = bounds(vcx, "progress-bundle-pose-extract-3d").expect("8px node progress bar");
    assert_eq!(bar.size.height, px(8.));
    assert!(shows(
        vcx,
        "ノード導入中 1/2 ComfyUI-SAM3DBody の取得（7.1 / 14.2 MB）"
    ));
    assert!(bounds(vcx, "bundle-log-pose-extract-3d").is_some());
    assert!(shows(vcx, "Resolved 12 packages in 0.4s"));

    // Once optional node install finishes, model entry is queued automatically.
    tell(&fake, vcx, Event::InstallEnded(Outcome::Done));
    assert_eq!(fake.fetches.borrow().len(), 1, "model queued after nodes");
    assert_eq!(fake.fetches.borrow()[0].id, "sam-3d-body");
}

#[gpui::test]
fn bundle_install_skips_nodes_when_comfyui_is_absent_and_guides_when_only_nodes_remain(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    write_bundle_catalog(&places);
    let cat = image_desk_catalog::parse(BUNDLE_CATALOG_YAML).unwrap();
    let fake = Rc::new(Fake {
        free: Some(20_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);

    // ComfyUI is absent: node install is skipped (no uv.exe failure), models still download.
    click(vcx, "button-bundle-install-pose-extract-3d");
    assert!(
        fake.installs.borrow().is_empty(),
        "optional node install skipped without ComfyUI"
    );
    assert!(
        bounds(vcx, "bundle-notice-pose-extract-3d").is_some(),
        "guidance notice shown"
    );
    assert_eq!(
        fake.fetches.borrow().len(),
        1,
        "model download still starts"
    );
    assert_eq!(fake.fetches.borrow()[0].id, "sam-3d-body");

    // Finish model download: now only the optional node is missing.
    fetched_already_of(&models_of(&places), &cat, "sam-3d-body");
    tell_fetch(&fake, vcx, download::Event::Ended(Outcome::Done));
    assert!(said_of(vcx, "一部導入（ノード未導入 1 件）・合計 2.80 GB"));

    // Clicking install again with only nodes missing guides user to install ComfyUI first.
    click(vcx, "button-bundle-install-pose-extract-3d");
    assert!(fake.installs.borrow().is_empty());
    assert!(bounds(vcx, "trouble-bundle-pose-extract-3d").is_some());
    assert!(shows(
        vcx,
        "カスタムノードを導入するには、先に［ホーム］タブで ComfyUI を導入してください。"
    ));
}

#[gpui::test]
fn optional_node_install_is_mutually_exclusive_with_comfyui_and_folder_changes(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let custom_folder = dir.path().join("custom-desk");
    std::fs::create_dir_all(&custom_folder).unwrap();
    installed(&custom_folder, whole());
    let places = places(dir.path());
    write_bundle_catalog(&places);
    Settings {
        install_folder: Some(custom_folder),
        ..Settings::default()
    }
    .save(&places.settings)
    .unwrap();
    let fake = Rc::new(Fake {
        free: Some(20_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));

    // Direction 1: ComfyUI running blocks optional node installation.
    click(vcx, "button-start");
    tell(&fake, vcx, Event::Answered);
    models_view(vcx);
    click(vcx, "button-bundle-install-pose-extract-3d");
    assert!(
        fake.installs.borrow().is_empty(),
        "cannot install optional nodes while ComfyUI runs"
    );
    assert!(bounds(vcx, "trouble-bundle-pose-extract-3d").is_some());

    // Stop ComfyUI -> optional node install can now start.
    settings_view(vcx, false);
    click(vcx, "button-stop");
    tell(&fake, vcx, Event::Exited("シグナル 15 で終了".to_owned()));
    models_view(vcx);
    click(vcx, "button-bundle-install-pose-extract-3d");
    assert_eq!(fake.installs.borrow().len(), 1);

    // Direction 2: while optional node install runs, ComfyUI start/uninstall & folder changes are blocked.
    settings_view(vcx, false);
    assert!(bounds(vcx, "button-start").is_none());
    assert!(bounds(vcx, "button-uninstall").is_none());
    assert!(bounds(vcx, "button-start-all").is_none());
    assert!(shows(vcx, "機能セットのカスタムノードを導入中です。"));

    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    assert!(!vcx.did_prompt_for_paths(), "folder picker blocked");
    click(vcx, "button-reset-folder");
    assert!(
        !shown_folder(vcx, &places.default_folder),
        "folder reset blocked"
    );

    // Stopping disables the stop button as 中止中… and sends stop once.
    models_view(vcx);
    click(vcx, "button-bundle-stop-pose-extract-3d");
    let stops_after_first = fake.stops();
    assert!(shows(vcx, "中止中…"));
    assert!(shows(vcx, "ノード導入を中止しています"));
    click(vcx, "button-bundle-stop-pose-extract-3d");
    assert_eq!(fake.stops(), stops_after_first, "disabled while cancelling");

    // Once stopped, ComfyUI controls and folder changes are available again.
    tell(&fake, vcx, Event::InstallEnded(Outcome::Stopped));
    settings_view(vcx, false);
    assert!(bounds(vcx, "button-start").is_some());
    assert!(bounds(vcx, "button-uninstall").is_some());
    settings_view(vcx, true);
    click(vcx, "button-change-folder");
    assert!(vcx.did_prompt_for_paths(), "folder picker re-enabled");
    pick(vcx, None);
}

#[gpui::test]
fn optional_node_install_is_blocked_while_comfyui_is_installing_or_uninstalling(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    write_bundle_catalog(&places);
    let fake = Rc::new(Fake {
        free: Some(20_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));

    // Start ComfyUI install.
    click(vcx, "button-install");
    assert_eq!(fake.installs.borrow().len(), 1);
    models_view(vcx);
    click(vcx, "button-bundle-install-pose-extract-3d");
    assert_eq!(
        fake.installs.borrow().len(),
        1,
        "optional node install blocked during ComfyUI install"
    );
    assert!(bounds(vcx, "trouble-bundle-pose-extract-3d").is_some());

    // Finish ComfyUI install, then start uninstall.
    installed(&places.default_folder, whole());
    tell(&fake, vcx, Event::InstallEnded(Outcome::Done));
    settings_view(vcx, false);
    click(vcx, "button-uninstall");
    click(vcx, "button-uninstall-go");
    models_view(vcx);
    click(vcx, "button-bundle-install-pose-extract-3d");
    assert_eq!(
        fake.installs.borrow().len(),
        1,
        "optional node install blocked during ComfyUI uninstall"
    );
    assert!(bounds(vcx, "trouble-bundle-pose-extract-3d").is_some());
}

#[gpui::test]
fn bundle_card_shows_node_failure_with_install_log_and_model_failure_with_models_log(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    installed(&places.default_folder, whole());
    write_bundle_catalog(&places);
    let fake = Rc::new(Fake {
        free: Some(20_000_000_000),
        ..Fake::default()
    });
    let (_, vcx) = open_with(cx, &places, Rc::clone(&fake));
    models_view(vcx);

    // Optional node install fails -> shows trouble and install.log link.
    click(vcx, "button-bundle-install-pose-extract-3d");
    tell(
        &fake,
        vcx,
        Event::InstallEnded(Outcome::Failed("uv が失敗しました".to_owned())),
    );
    assert!(bounds(vcx, "trouble-bundle-pose-extract-3d").is_some());
    assert!(shows(vcx, "install.log を開く"));
    click(vcx, "button-bundle-log-pose-extract-3d");
    let install_log = layout_of(&places.default_folder).logs().join("install.log");
    assert!(
        fake.opened.borrow().contains(&install_log),
        "opens install.log: {:?}",
        fake.opened.borrow()
    );

    // Model download fails inside a multi-entry bundle -> bundle card shows failure + models.log link,
    // while the remaining queued entries continue downloading.
    click(vcx, "button-bundle-install-illustrious-pose");
    assert_eq!(fake.fetches.borrow()[0].id, "sdxl-union");
    tell_fetch(
        &fake,
        vcx,
        download::Event::Ended(Outcome::Failed("HTTP 401".to_owned())),
    );
    assert_eq!(
        fake.fetches.borrow().len(),
        2,
        "next entry still proceeds after entry 1 failure"
    );
    assert_eq!(fake.fetches.borrow()[1].id, "noobai-openpose");
    assert!(bounds(vcx, "trouble-bundle-illustrious-pose").is_some());
    assert!(shows(vcx, "SDXL Union ProMax: HTTP 401（詳しくはログ）"));
    assert!(shows(vcx, "models.log を開く"));
    click(vcx, "button-bundle-log-illustrious-pose");
    let models_log = layout_of(&places.default_folder).logs().join("models.log");
    assert!(
        fake.opened.borrow().contains(&models_log),
        "opens models.log: {:?}",
        fake.opened.borrow()
    );
}
