//! Pictures of the launcher's window as GPUI draws it, with no display: the platform's real text
//! system lays the window out and its real renderer (wgpu on Linux) draws the frame into an
//! image. The window shows the folders a Windows user would see.
//!
//!   cargo run -p image-desk-launcher --example screenshot -- DIR
//!
//! writes into DIR, at a scale of 2 (as a display of 200%): `launcher-dark.png` (Sumi, the default folder),
//! `launcher-light.png` (Kinari, a folder chosen on another drive), `launcher-narrow.png`
//! (Sumi at the smallest size, with a long folder and a settings file that could not be read)
//! and the whole page with the models, `launcher-whole.png` (Kinari) and
//! `launcher-whole-narrow.png` (Sumi, at the smallest width).

use std::{path::PathBuf, process::ExitCode, rc::Rc, sync::Arc};

use gpui::{AppContext as _, HeadlessAppContext, px, size};
use image_desk_launcher::{
    child,
    comfyui::plan::{Launch, Layout, Plan},
    fetch::Why,
    machine::{Machine, Stop, Tell},
    models::download::{self, Job},
    settings::{Settings, ThemeChoice},
    ui::{Launcher, Places},
    update,
};

/// Nothing is installed or started in the pictures.
struct Idle;

impl Stop for Idle {
    fn stop(&self) {}
    fn kill(&self) {}
}

impl Machine for Idle {
    fn install(&self, _: Plan, _: Layout, _: Tell) -> Box<dyn Stop> {
        Box::new(Idle)
    }

    fn start(&self, _: Launch, _: Tell) -> Result<Box<dyn Stop>, String> {
        Err("not in a picture".to_owned())
    }

    fn uninstall(&self, _: Layout, _: Tell) {}

    fn open(&self, _: &std::path::Path, _: &gpui::App) {}

    fn fetch(&self, _: Job, _: download::Tell) -> Box<dyn Stop> {
        Box::new(Idle)
    }

    fn free(&self, _: &std::path::Path) -> Result<u64, String> {
        Ok(812_340_000_000)
    }

    fn read(&self, _: String, done: Box<dyn FnOnce(Result<String, Why>) + Send>) {
        done(Err(Why {
            short: "not in a picture".to_owned(),
            full: "not in a picture".to_owned(),
        }));
    }

    fn serve(&self, _: Launch, _: child::Tell) -> Result<Box<dyn Stop>, String> {
        Err("not in a picture".to_owned())
    }

    fn probe(&self, _: String, done: Box<dyn FnOnce(bool) + Send>) {
        done(false);
    }

    fn open_url(&self, _: &str, _: &gpui::App) {}

    fn latest(&self, _: String, done: Box<dyn FnOnce(Result<semver::Version, String>) + Send>) {
        // the pictures show a launcher of the latest version
        done(Ok(
            semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("the package has a version")
        ));
    }

    fn fetch_update(&self, _: update::fetch::Job, _: update::Tell) -> Box<dyn Stop> {
        Box::new(Idle)
    }

    fn swap(&self, _: &std::path::Path, _: &mut update::swap::Record) -> Result<(), String> {
        Err("not in a picture".to_owned())
    }

    fn relaunch(&self, _: &std::path::Path, _: &mut gpui::App) -> Result<(), String> {
        Err("not in a picture".to_owned())
    }

    fn home_address(&self) -> Option<std::net::IpAddr> {
        Some(std::net::IpAddr::from([192, 168, 1, 10]))
    }

    fn mend(&self, _: &std::path::Path, _: &update::swap::Places) -> Option<update::swap::Mended> {
        None
    }
}

struct Shot {
    file: &'static str,
    width: f32,
    height: f32,
    theme: ThemeChoice,
    install_folder: Option<&'static str>,
    settings_trouble: Option<&'static str>,
}

const SHOTS: [Shot; 5] = [
    Shot {
        file: "launcher-dark.png",
        width: 600.,
        height: 400.,
        theme: ThemeChoice::Dark,
        install_folder: None,
        settings_trouble: None,
    },
    Shot {
        file: "launcher-light.png",
        width: 600.,
        height: 400.,
        theme: ThemeChoice::Light,
        install_folder: Some(r"D:\image-desk"),
        settings_trouble: None,
    },
    Shot {
        file: "launcher-narrow.png",
        width: 360.,
        height: 300.,
        theme: ThemeChoice::Dark,
        install_folder: Some(r"E:\とても長い名前のフォルダ\image-desk-models-and-comfyui\置き場"),
        settings_trouble: Some(
            r"C:\Users\you\AppData\Roaming\image-desk\launcher.yaml: did not find expected ',' or ']'",
        ),
    },
    Shot {
        file: "launcher-whole.png",
        width: 640.,
        height: 1400.,
        theme: ThemeChoice::Light,
        install_folder: None,
        settings_trouble: None,
    },
    Shot {
        file: "launcher-whole-narrow.png",
        width: 360.,
        height: 2000.,
        theme: ThemeChoice::Dark,
        install_folder: None,
        settings_trouble: None,
    },
];

fn main() -> ExitCode {
    let Some(out) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: screenshot DIR");
        return ExitCode::from(2);
    };
    match shoot(&out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("screenshot: {error}");
            ExitCode::FAILURE
        }
    }
}

fn shoot(out: &std::path::Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::fs::create_dir_all(out)?;
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    // the settings of the server the window writes go to a folder let go of at the end
    let server = tempfile::tempdir()?;
    let places = Places {
        // never written: nothing is chosen in the pictures
        settings: std::env::temp_dir().join("image-desk-launcher-screenshot.yaml"),
        default_folder: PathBuf::from(r"C:\Users\you\AppData\Local\image-desk"),
        server_settings: server.path().join("config.yaml"),
        server_program: PathBuf::from(r"C:\Program Files\image-desk\image-desk.exe"),
        server_state: PathBuf::from(r"C:\Users\you\AppData\Local\image-desk"),
        launcher_program: PathBuf::from(r"C:\Program Files\image-desk\image-desk-launcher.exe"),
        update_source: update::release::REPOSITORY.to_owned(),
    };
    for shot in &SHOTS {
        let settings = Settings {
            theme: shot.theme,
            install_folder: shot.install_folder.map(PathBuf::from),
            ..Settings::default()
        };
        let places = places.clone();
        let window = cx.open_window(size(px(shot.width), px(shot.height)), |window, cx| {
            cx.new(|cx| {
                Launcher::new(
                    places,
                    settings,
                    shot.settings_trouble.map(str::to_owned),
                    Rc::new(Idle),
                    window,
                    cx,
                )
            })
        })?;
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, _| window.refresh())?;
        cx.run_until_parked();
        let image = cx.capture_screenshot(window.into())?;
        let path = out.join(shot.file);
        image.save(&path)?;
        println!("{}", path.display());
    }
    Ok(())
}
