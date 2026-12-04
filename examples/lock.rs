//! Locks the packages ComfyUI is installed with, for every system and with the hashes of their
//! files, from the pins (`src/comfyui/pins.rs`): writes `locks/torch.txt` and
//! `locks/packages.txt` of the launcher's crate, which the launcher installs from.
//!
//!   cargo run -p image-desk-launcher --example lock
//!
//! Run it whenever ComfyUI, a custom node or PyTorch is pinned anew. It needs `uv` on the PATH,
//! and fetches the pinned ComfyUI and custom nodes for their requirements (a node the launcher
//! carries is read from it). What is locked already is kept, and only what is new or changed is
//! resolved: uv prefers the versions of the locks there.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::atomic::AtomicBool,
};

use image_desk_launcher::{
    comfyui::{
        pins::{Archive, Origin, PINS, Pins},
        plan::Pick,
        unpack::unpack,
    },
    fetch::Fetcher,
    machine::Halt,
};

fn main() -> ExitCode {
    match lock() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lock: {error}");
            ExitCode::FAILURE
        }
    }
}

fn lock() -> Result<(), String> {
    let work = tempfile::tempdir().map_err(|error| error.to_string())?;
    let work = work.path();
    let locks = Path::new(env!("CARGO_MANIFEST_DIR")).join("locks");
    // the requirements of ComfyUI and of each custom node, named as uv will write them down
    let mut requirements = Vec::new();
    let sources = std::iter::once(("ComfyUI", Origin::Fetched(PINS.comfyui))).chain(
        PINS.nodes
            .iter()
            .filter(|node| node.requirements)
            .map(|node| (node.name, node.origin)),
    );
    for (name, origin) in sources {
        match origin {
            Origin::Fetched(archive) => fetched(&archive, work, name)?,
            Origin::Carried(files) => {
                for file in files {
                    write(&work.join(name).join(file.name), file.text)?;
                }
            }
        }
        requirements.push(PathBuf::from(name).join("requirements.txt"));
    }
    // the versions locked now, which uv keeps unless they no longer do
    for name in ["torch", "packages"] {
        let locked = locks.join(format!("{name}.txt"));
        if locked.is_file() {
            write(&work.join(format!("{name}.out")), &read(&locked)?)?;
        }
    }
    // the minor version: the lock is for that and the ones after it
    let python = PINS
        .python
        .rsplit_once('.')
        .map_or(PINS.python, |(minor, _)| minor);
    let compile = [
        "pip",
        "compile",
        "--no-config",
        "--universal",
        "--generate-hashes",
        "--no-header",
    ];

    write(&work.join("torch.in"), &PINS.torch.join("\n"))?;
    uv(
        work,
        compile.iter().copied().chain(PINS.index_args()).chain([
            "--python-version",
            python,
            "torch.in",
            "-o",
            "torch.out",
        ]),
    )?;
    let torch = format!(
        "{}{}",
        PINS.torch_lock_header(),
        read(&work.join("torch.out"))?
    );
    write(&locks.join("torch.txt"), &torch)?;
    write(&work.join("torch.txt"), &torch)?;

    // PyTorch is left out, and what it shares with the packages is taken as it is locked there
    let names: Vec<_> = PINS.torch_names().collect();
    write(&work.join("excludes.txt"), &names.join("\n"))?;
    let mut args: Vec<&OsStr> = compile.iter().map(OsStr::new).collect();
    for arg in [
        "--python-version",
        python,
        "--excludes",
        "excludes.txt",
        "-c",
        "torch.txt",
        "-o",
        "packages.out",
    ] {
        args.push(OsStr::new(arg));
    }
    args.extend(requirements.iter().map(|path| path.as_os_str()));
    uv(work, args)?;
    let pins = Pins {
        torch_lock: Box::leak(torch.into_boxed_str()),
        ..PINS
    };
    let packages = format!(
        "{}{}",
        pins.packages_lock_header(),
        read(&work.join("packages.out"))?
    );
    write(&locks.join("packages.txt"), &packages)?;
    println!("{}", locks.display());
    Ok(())
}

/// Fetches `archive` and unpacks it into `work/name`.
fn fetched(archive: &Archive, work: &Path, name: &str) -> Result<(), String> {
    let file = work.join(archive.file_name());
    Fetcher::new()?
        .fetch(&archive.pin(), &file, &AtomicBool::new(false), &mut |_| {})
        .map_err(|miss| match Halt::from(miss) {
            Halt::Stopped => "stopped".to_owned(),
            Halt::Failed(why) => why,
        })?;
    unpack(&file, archive.kind, Pick::Tree, &work.join(name))
}

fn uv<I, S>(dir: &Path, args: I) -> Result<(), String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let status = Command::new("uv")
        .args(args)
        .current_dir(dir)
        .status()
        .map_err(|error| format!("uv: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("uv: {status}"))
    }
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}
