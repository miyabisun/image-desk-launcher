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
    comfyui::{
        Machine, Stop, Tell,
        phase::{Event, Outcome},
        plan::{Launch, Layout, Plan, plan},
    },
    settings::{Settings, ThemeChoice},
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
}

/// The places of a window in `dir`, apart from every other test's.
fn places(dir: &Path) -> Places {
    Places {
        settings: dir.join("config").join("image-desk").join("launcher.yaml"),
        default_folder: dir.join("data").join("image-desk"),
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
    vcx.simulate_resize(size(px(640.), px(1000.)));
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

fn kept(places: &Places) -> (Settings, Option<String>) {
    Settings::load(&places.settings)
}

#[gpui::test]
fn with_nothing_kept_it_shows_the_default_folder_and_writes_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let (_, vcx) = open(cx, &places);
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
    let (_, vcx) = open(cx, &places);
    click(vcx, "button-change-folder");
    pick(vcx, Some(&picked));
    assert!(shown_folder(vcx, &picked));
    assert!(!shown_folder(vcx, &places.default_folder));
    assert_eq!(kept(&places).0.install_folder, Some(picked.clone()));

    // the next start opens on it
    let mut next = TestAppContext::single();
    let (_, again) = open(&mut next, &places);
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
    let (_, vcx) = open(cx, &places);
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
    let (_, vcx) = open(cx, &places);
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
    let (_, vcx) = open(cx, &places);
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
    // the buttons that cannot be used now are passed over
    keys(vcx, "tab tab enter");
    assert!(vcx.did_prompt_for_paths(), "Tab, Tab then Enter opens it");
    pick(vcx, None);
    assert!(fake.installs.borrow().is_empty());

    let mut again = TestAppContext::single();
    let fake = Rc::new(Fake::default());
    let (_, vcx) = open_with(&mut again, &places, Rc::clone(&fake));
    keys(vcx, "tab enter");
    assert_eq!(fake.installs.borrow().len(), 1, "Tab then Enter installs");
}

#[gpui::test]
fn each_theme_chosen_is_kept(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let (_, vcx) = open(cx, &places);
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
    let (_, vcx) = open(cx, &places);
    let trouble = bounds(vcx, "trouble-settings").expect("the trouble is told");
    assert!(trouble.size.width > px(0.));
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
    let (_, vcx) = open(cx, &places);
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
    let (_, vcx) = open(cx, &places);
    click(vcx, "button-change-folder");
    pick(vcx, Some(&picked));
    vcx.simulate_resize(size(px(360.), px(300.)));
    for selector in [
        "install-folder",
        "button-change-folder",
        "button-reset-folder",
        "choice-ダーク",
        "button-install",
        "button-start",
        "button-stop",
        "button-open-log",
    ] {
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
    click(vcx, "button-start");
    click(vcx, "button-stop");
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
    click(vcx, "button-install");
    click(vcx, "button-start");
    click(vcx, "button-change-folder");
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
    click(vcx, "button-stop");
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
    click(vcx, "button-install");
    assert!(fake.installs.borrow().is_empty(), "installed already");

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
    assert!(shows(vcx, "起動中") && shows(vcx, "応答を待っています"));
    tell(&fake, vcx, Event::Log("Starting server".to_owned()));
    tell(&fake, vcx, Event::Answered);
    assert!(shows(vcx, "http://127.0.0.1:8188 で応答しています"));
    assert!(shows(vcx, "Starting server"));
    click(vcx, "button-change-folder");
    assert!(!vcx.did_prompt_for_paths(), "not while it runs");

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
    assert!(shows(vcx, "起動中"));

    // what the run before tells late changes nothing
    earlier(Event::Exited("終了コード 1".to_owned()));
    vcx.run_until_parked();
    assert!(shows(vcx, "起動中"));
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
    let (_, vcx) = open(cx, &places);
    assert!(shows(vcx, "未導入"));
    click(vcx, "button-change-folder");
    pick(vcx, Some(&picked));
    assert!(shows(vcx, "停止中"));
    click(vcx, "button-reset-folder");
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
    click(vcx, "button-start");
    assert!(
        fake.starts.borrow().is_empty(),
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
    click(vcx, "button-start");
    assert!(fake.starts.borrow().is_empty(), "nothing starts meanwhile");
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
    click(vcx, "button-uninstall");
    assert!(bounds(vcx, "confirm-uninstall").is_none());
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
    click(vcx, "button-install");
    for line in 0..40 {
        tell(&fake, vcx, Event::Log(format!("line {line}")));
    }
    let height = px(400.);
    let below = bounds(vcx, "choice-ダーク").expect("drawn");
    assert!(
        below.bottom() > height,
        "below the window at first: {below:?}"
    );
    let thumb = bounds(vcx, "page-thumb").expect("a thumb shows there is more");
    assert!(thumb.top() <= px(1.) && thumb.right() <= px(640.));
    // over the page, above the log
    let page = bounds(vcx, "group-comfyui").expect("drawn").origin + gpui::point(px(20.), px(10.));
    for _ in 0..20 {
        vcx.simulate_event(gpui::ScrollEvent {
            position: page,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-100.))),
            ..Default::default()
        });
    }
    let reached = bounds(vcx, "choice-ダーク").expect("drawn");
    assert!(
        reached.bottom() <= height && reached.top() >= px(0.),
        "scrolled into the window: {reached:?}"
    );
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
    assert!(shows(vcx, "未導入") || shows(vcx, "導入中"));
    let top = bounds(vcx, "group-comfyui").expect("drawn");
    assert!(top.top() >= px(0.), "back at the top: {top:?}");
    assert!(bounds(vcx, "page-thumb").unwrap().top() <= px(1.));

    // a window made tall enough has no thumb left, from the next frame on (which the test
    // platform delivers when asked)
    vcx.simulate_resize(size(px(640.), px(1400.)));
    vcx.run_until_parked();
    vcx.update(gpui::Window::simulate_next_frame);
    vcx.run_until_parked();
    assert!(bounds(vcx, "page-thumb").is_none(), "the page fits now");
}

#[gpui::test]
fn a_page_that_fits_has_no_thumb(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let (_, vcx) = open(cx, &places);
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
    vcx.simulate_resize(size(px(360.), px(300.)));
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
