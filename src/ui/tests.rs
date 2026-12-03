//! The window as a user drives it: what it shows, what the folder picker and the choices change,
//! and what is kept in the settings file for the next start.

use std::path::{Path, PathBuf};

use gpui::{
    Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, WindowAppearance, px,
    size,
};

use super::{Launcher, Places, bind_keys};
use crate::settings::{Settings, ThemeChoice};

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
    let (settings, trouble) = Settings::load(&places.settings);
    cx.update(bind_keys);
    let places = places.clone();
    let (launcher, vcx) =
        cx.add_window_view(move |window, cx| Launcher::new(places, settings, trouble, window, cx));
    vcx.simulate_resize(size(px(600.), px(400.)));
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
fn the_keyboard_reaches_the_folder_picker(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let (_, vcx) = open(cx, &places);
    keys(vcx, "tab enter");
    assert!(vcx.did_prompt_for_paths(), "Tab then Enter opens it");
}

#[gpui::test]
fn the_theme_chosen_is_kept_and_auto_follows_the_system(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let places = places(dir.path());
    let (launcher, vcx) = open(cx, &places);
    let theme = |vcx: &mut VisualTestContext, appearance| {
        let choice = launcher.read_with(vcx, |launcher, _| launcher.settings.theme);
        super::Theme::chosen(choice, appearance)
    };
    for (name, choice) in ThemeChoice::ALL
        .map(|(choice, name)| (name, choice))
        .into_iter()
        .rev()
    {
        click(vcx, &format!("choice-{name}"));
        assert_eq!(kept(&places).0.theme, choice, "{name}");
    }
    assert_eq!(theme(vcx, WindowAppearance::Dark), super::Theme::sumi());
    assert_eq!(theme(vcx, WindowAppearance::Light), super::Theme::kinari());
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
    ] {
        let at = bounds(vcx, selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(
            at.origin.x >= px(16.) && at.right() <= px(360. - 16.),
            "{selector} lies inside the margins: {at:?}"
        );
    }
}
