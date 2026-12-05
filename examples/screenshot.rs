//! Pictures of the launcher's window as GPUI draws it, with no display: the platform's real text
//! system lays the window out and its real renderer (wgpu on Linux) draws the frame into an
//! image. Covers both themes (Sumi / Kinari), normal and minimum width (360x300), all three tabs
//! (Home / Models / Settings), and representative states.
//!
//!   cargo run -p image-desk-launcher --example screenshot -- DIR

use std::{path::PathBuf, process::ExitCode, rc::Rc, sync::Arc};

use gpui::{AppContext as _, HeadlessAppContext, px, size};
use image_desk_launcher::{
    child,
    comfyui::plan::{Launch, Layout, Plan},
    fetch::Why,
    machine::{Machine, Stop, Tell},
    models::download::{self, Job},
    settings::{Settings, ThemeChoice},
    ui::{Launcher, Places, Tab},
    update::{
        self,
        release::{Latest, Os, Program},
        updater::Installed,
    },
};

struct Idle;

#[derive(Clone, Copy)]
enum Releases {
    Latest,
    NoServer,
    Newer,
    Refused,
}

struct Still {
    releases: Releases,
}

impl Stop for Idle {
    fn stop(&self) {}
    fn kill(&self) {}
}

impl Machine for Still {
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

    fn latest(&self, source: String, done: Box<dyn FnOnce(Result<Latest, String>) + Send>) {
        if let Releases::Refused = self.releases {
            return done(Err(update::fetch::refusal(429)));
        }
        let own =
            semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("the package has a version");
        let latest = if source.ends_with(Program::Launcher.repository()) {
            match self.releases {
                Releases::Newer => semver::Version::new(own.major, own.minor + 1, 0),
                Releases::Latest | Releases::NoServer | Releases::Refused => own,
            }
        } else {
            semver::Version::new(0, 2, 0)
        };
        done(Ok(Latest::Release(latest)));
    }

    fn installed(&self, _: PathBuf, done: Box<dyn FnOnce(Installed) + Send>) {
        done(match self.releases {
            Releases::Latest | Releases::Refused => {
                Installed::Version(semver::Version::new(0, 2, 0))
            }
            Releases::NoServer => Installed::Absent,
            Releases::Newer => Installed::Version(semver::Version::new(0, 1, 3)),
        });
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

const SAMPLE_CATALOG: &str = "\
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
  text_encoders/qwen_3_06b_base.safetensors:
    url: https://example.com/qwen_3_06b_base.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 1230000000
    role: text_encoder
  vae/qwen_image_vae.safetensors:
    url: https://example.com/qwen_image_vae.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 250000000
    role: vae
  ben3/ben3.pth:
    url: https://example.com/ben3.pth
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 464500000
    role: model
  controlnet/xinsir-union-promax.safetensors:
    url: https://example.com/xinsir-union-promax.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 2513342408
    role: controlnet
  sam3d_body/sam_3d_body_dinov3_bf16.safetensors:
    url: https://example.com/sam_3d_body_dinov3_bf16.safetensors
    sha256: 0000000000000000000000000000000000000000000000000000000000000000
    size: 2830737652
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
    recommended: {width: 1024, height: 1024, steps: 20, cfg: 4, sampler: er_sde, scheduler: simple}
    gacha: {cut: 0.4}
tools:
  - id: ben3
    kind: ben3
    name: BEN3
    files:
      - path: ben3/ben3.pth
  - id: sam-3d-body
    kind: sam-3d-body
    name: SAM 3D Body
    files:
      - path: sam3d_body/sam_3d_body_dinov3_bf16.safetensors
controlnets:
  - id: sdxl-union-promax
    family: sdxl
    name: SDXL Union ProMax
    kind: {type: union, types: [openpose, depth]}
    files:
      - path: controlnet/xinsir-union-promax.safetensors
bundles:
  - id: illustrious-pose
    name: Illustrious ポーズ制御セット
    summary: SDXL / Illustrious 向けの ControlNet 一式
    entries: [sdxl-union-promax]
  - id: pose-extract-3d
    name: 3D ポーズ抽出セット
    summary: 1 枚絵から 3D 人体骨格を抽出
    entries: [sam-3d-body]
    nodes: [ComfyUI-SAM3DBody]
";

struct Shot {
    file: &'static str,
    width: f32,
    height: f32,
    tab: Tab,
    theme: ThemeChoice,
    seed_catalog: bool,
    install_folder: Option<&'static str>,
    settings_trouble: Option<&'static str>,
    releases: Releases,
}

const SHOTS: [Shot; 10] = [
    Shot {
        file: "home-dark.png",
        width: 640.,
        height: 640.,
        tab: Tab::Home,
        theme: ThemeChoice::Dark,
        seed_catalog: false,
        install_folder: None,
        settings_trouble: None,
        releases: Releases::Latest,
    },
    Shot {
        file: "home-light.png",
        width: 640.,
        height: 640.,
        tab: Tab::Home,
        theme: ThemeChoice::Light,
        seed_catalog: false,
        install_folder: Some(r"D:\image-desk"),
        settings_trouble: None,
        releases: Releases::NoServer,
    },
    Shot {
        file: "home-narrow-dark.png",
        width: 360.,
        height: 300.,
        tab: Tab::Home,
        theme: ThemeChoice::Dark,
        seed_catalog: false,
        install_folder: Some(r"E:\とても長い名前のフォルダ\image-desk-models-and-comfyui\置き場"),
        settings_trouble: Some(
            r"C:\Users\you\AppData\Roaming\image-desk\launcher.yaml: did not find expected ',' or ']'",
        ),
        releases: Releases::Newer,
    },
    Shot {
        file: "home-narrow-light.png",
        width: 360.,
        height: 300.,
        tab: Tab::Home,
        theme: ThemeChoice::Light,
        seed_catalog: false,
        install_folder: None,
        settings_trouble: None,
        releases: Releases::NoServer,
    },
    Shot {
        file: "models-dark.png",
        width: 640.,
        height: 760.,
        tab: Tab::Models,
        theme: ThemeChoice::Dark,
        seed_catalog: true,
        install_folder: None,
        settings_trouble: None,
        releases: Releases::Latest,
    },
    Shot {
        file: "models-light-empty.png",
        width: 640.,
        height: 560.,
        tab: Tab::Models,
        theme: ThemeChoice::Light,
        seed_catalog: false,
        install_folder: None,
        settings_trouble: None,
        releases: Releases::Latest,
    },
    Shot {
        file: "models-narrow-dark.png",
        width: 360.,
        height: 760.,
        tab: Tab::Models,
        theme: ThemeChoice::Dark,
        seed_catalog: true,
        install_folder: None,
        settings_trouble: None,
        releases: Releases::Latest,
    },
    Shot {
        file: "settings-dark.png",
        width: 640.,
        height: 1120.,
        tab: Tab::Settings,
        theme: ThemeChoice::Dark,
        seed_catalog: false,
        install_folder: None,
        settings_trouble: None,
        releases: Releases::Refused,
    },
    Shot {
        file: "settings-light.png",
        width: 640.,
        height: 920.,
        tab: Tab::Settings,
        theme: ThemeChoice::Light,
        seed_catalog: false,
        install_folder: Some(r"E:\とても長い名前のフォルダ\image-desk-models-and-comfyui\置き場"),
        settings_trouble: None,
        releases: Releases::Latest,
    },
    Shot {
        file: "settings-narrow-light.png",
        width: 360.,
        height: 980.,
        tab: Tab::Settings,
        theme: ThemeChoice::Light,
        seed_catalog: false,
        install_folder: Some(r"E:\とても長い名前のフォルダ\image-desk-models-and-comfyui\置き場"),
        settings_trouble: None,
        releases: Releases::Refused,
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
    for shot in &SHOTS {
        let dir = tempfile::tempdir()?;
        let settings_path = dir.path().join("launcher.yaml");
        if shot.seed_catalog {
            std::fs::write(dir.path().join("catalog.yaml"), SAMPLE_CATALOG)?;
        }
        let places = Places {
            settings: settings_path,
            default_folder: PathBuf::from(r"C:\Users\you\AppData\Local\image-desk"),
            server_settings: dir.path().join("config.yaml"),
            server_program: PathBuf::from(r"C:\Program Files\image-desk\image-desk.exe"),
            server_state: PathBuf::from(r"C:\Users\you\AppData\Local\image-desk"),
            launcher_program: PathBuf::from(r"C:\Program Files\image-desk\image-desk-launcher.exe"),
            update_host: update::release::GITHUB.to_owned(),
            os: Os::Windows,
        };
        let settings = Settings {
            theme: shot.theme,
            install_folder: shot.install_folder.map(PathBuf::from),
            ..Settings::default()
        };
        let tab = shot.tab;
        let window = cx.open_window(size(px(shot.width), px(shot.height)), |window, cx| {
            cx.new(|cx| {
                let mut view = Launcher::new(
                    places,
                    settings,
                    shot.settings_trouble.map(str::to_owned),
                    Rc::new(Still {
                        releases: shot.releases,
                    }),
                    window,
                    cx,
                );
                view.select_tab(tab, cx);
                view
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
