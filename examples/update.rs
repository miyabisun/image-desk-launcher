//! Takes an update from Forgejo Releases (`https://git.sis.jp`) with the calls the launcher's 更新 makes: the latest
//! releases looked up, the archive of what is newer (and of the server when none is installed)
//! fetched and checked against the SHA-256 published beside it, its executable unpacked and asked
//! its version, and the files put in place step by step with the record of the update kept. It
//! tries an update against the real releases, which the tests do not reach.
//!
//!   cargo run -p image-desk-launcher --example update -- FOLDER [VERSION]
//!
//! FOLDER is the folder of a launcher, which the server is installed beside (`image-desk.exe`, or
//! `image-desk` on Linux); an empty or missing one is a first install. VERSION is the version of
//! that launcher, this build's when not given: on Windows, given one older than the launcher's
//! latest release, the update takes the launcher as well, putting the one in FOLDER aside as
//! `image-desk-launcher.exe.old`, as it is while it runs (the launcher's releases have no archive
//! for Linux).
//!
//! As the launcher does, it fetches the archives into `update/` of this user's default install
//! folder (`%LOCALAPPDATA%\image-desk`, `$XDG_DATA_HOME/image-desk` on Linux) and leaves the record
//! of the update there, which the launcher mends as it starts next. Point that variable at an
//! empty folder to keep it apart from an install. It fails unless the server in FOLDER then tells
//! the version of the server's latest release.

use std::{path::PathBuf, process::ExitCode, sync::atomic::AtomicBool};

use image_desk_launcher::{
    comfyui::plan::Layout,
    update::{
        fetch::{self, Job},
        release::{self, Latest, Os, Program},
        swap::{self, Running},
        updater::{Event, Installed, Updater},
    },
};
use image_desk_paths::{System, install, server_program};
use semver::Version;

const USAGE: &str = "usage: update FOLDER [VERSION]";

fn main() -> ExitCode {
    // the library's own words on what failed, with addresses and causes
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();
    match update() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("update: {why}");
            ExitCode::FAILURE
        }
    }
}

fn update() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let (Some(folder), version, None) = (args.next(), args.next(), args.next()) else {
        return Err(USAGE.to_owned());
    };
    let folder = PathBuf::from(folder);
    let current = match version {
        Some(version) => {
            let version = version.to_string_lossy();
            Version::parse(&version).map_err(|error| format!("{version}: {error}"))?
        }
        None => Version::parse(env!("CARGO_PKG_VERSION")).map_err(|error| error.to_string())?,
    };
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let system = System::this();
    let var = |key: &str| std::env::var_os(key);
    let layout = Layout::new(
        install(system, var).ok_or("the environment names no install folder")?,
        system,
    );
    let places = swap::Places {
        server: server_program(&folder, system),
        launcher: folder.join(format!(
            "image-desk-launcher{}",
            std::env::consts::EXE_SUFFIX
        )),
        staged: folder.join(swap::STAGED),
    };
    let host = release::host(var);
    let os = Os::this();

    let mut updater = Updater::new(current, os);
    updater.found(fetch::installed(&places.server));
    let mut latest_server = None;
    for program in updater
        .begin_check()
        .ok_or("the latest releases cannot be looked up now")?
    {
        let source = program.source(&host);
        let latest = fetch::latest(&source);
        println!("{source}/releases/latest: {latest:?}");
        if let (Program::Server, Ok(Latest::Release(version))) = (program, &latest) {
            latest_server = Some(version.clone());
        }
        updater.checked(program, latest);
    }
    println!("{}", updater.said());
    let latest_server = latest_server.ok_or("the server has no release to take")?;

    if let Some(taking) = updater.begin_update(false) {
        let job = Job {
            parts: fetch::parts(&taking, os, &host),
            download: layout.update(),
            staged: places.staged.clone(),
        };
        for part in &job.parts {
            println!("takes {}", part.archive);
        }
        let staged = fetch::stage(
            &job,
            &AtomicBool::new(false),
            &|event| match event {
                Event::Progress(..) => {}
                event => println!("{event:?}"),
            },
            &mut |wait| {
                std::thread::sleep(wait);
                true
            },
        );
        if let Err(halt) = staged {
            return Err(format!("{halt:?}"));
        }
        updater.heard(&Event::Ready);
        // nothing runs from FOLDER that the launcher would stop
        updater.stopping();
        updater.swapping();
        println!("{}", updater.said());
        let mut record = updater
            .record(Running::default(), places.clone())
            .ok_or("the update begun has no record")?;
        let path = layout.update_record();
        swap::swap(&path, &mut record, &mut |done| println!("step {done} done"))?;
        println!("the record of the update is left at {}", path.display());
        if taking.launcher.is_some() {
            println!(
                "the launcher before is put aside at {}",
                swap::aside(&places.launcher).display()
            );
        }
    }

    match fetch::installed(&places.server) {
        Installed::Version(version) if version == latest_server => {
            println!("{}: image-desk {version}", places.server.display());
            Ok(())
        }
        installed => Err(format!(
            "{}: {installed:?}, not the latest release v{latest_server}",
            places.server.display()
        )),
    }
}
