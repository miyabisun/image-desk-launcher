//! Locks the packages ComfyUI (and its installable optional custom nodes) are installed with,
//! for every system and with the hashes of their files, from the pins (`src/comfyui/pins.rs`):
//! writes `locks/torch.txt`, `locks/packages.txt`, and `locks/optional/<node>.txt` of the
//! launcher's crate, which the launcher installs from.
//!
//!   cargo run -p image-desk-launcher --example lock
//!   cargo run -p image-desk-launcher --example lock -- --optional-only
//!
//! Run it whenever ComfyUI, a custom node or PyTorch is pinned anew. It needs `uv` on the PATH,
//! and fetches the pinned ComfyUI and custom nodes for their requirements (a node the launcher
//! carries is read from it). What is locked already is kept, and only what is new or changed is
//! resolved: uv prefers the versions of the locks there.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::atomic::AtomicBool,
};

use image_desk_launcher::{
    comfyui::{
        pins::{Archive, OPTIONAL_NODES, Origin, PINS, Pins, optional_packages_lock_header_of},
        plan::Pick,
        unpack::unpack,
    },
    fetch::Fetcher,
    machine::Halt,
};

fn main() -> ExitCode {
    let optional_only = std::env::args().any(|arg| arg == "--optional-only");
    match lock(optional_only) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lock: {error}");
            ExitCode::FAILURE
        }
    }
}

const COMPILE_ARGS: [&str; 6] = [
    "pip",
    "compile",
    "--no-config",
    "--universal",
    "--generate-hashes",
    "--no-header",
];

fn lock(optional_only: bool) -> Result<(), String> {
    let work = tempfile::tempdir().map_err(|error| error.to_string())?;
    let work = work.path();
    let locks = Path::new(env!("CARGO_MANIFEST_DIR")).join("locks");
    // the minor version: the lock is for that and the ones after it
    let python = PINS
        .python
        .rsplit_once('.')
        .map_or(PINS.python, |(minor, _)| minor);

    let (torch, packages) = if optional_only {
        let torch = read(&locks.join("torch.txt"))?;
        let packages = read(&locks.join("packages.txt"))?;
        write(&work.join("torch.txt"), &torch)?;
        write(&work.join("packages.txt"), &packages)?;
        (torch, packages)
    } else {
        lock_base(work, &locks, python)?
    };
    lock_optional(work, &locks, python, torch, packages)?;

    println!("{}", locks.display());
    Ok(())
}

fn lock_base(work: &Path, locks: &Path, python: &str) -> Result<(String, String), String> {
    // the requirements of ComfyUI and of each custom node, named as uv will write them down
    let mut requirements = Vec::new();
    let sources = std::iter::once(("ComfyUI", Origin::Fetched(PINS.comfyui))).chain(
        PINS.nodes
            .iter()
            .filter(|node| node.requirements)
            .map(|node| (node.name, node.origin)),
    );
    for (name, origin) in sources {
        unpack_origin(origin, work, name)?;
        requirements.push(PathBuf::from(name).join("requirements.txt"));
    }
    // the versions locked now, which uv keeps unless they no longer do
    for name in ["torch", "packages"] {
        let locked = locks.join(format!("{name}.txt"));
        if locked.is_file() {
            write(&work.join(format!("{name}.out")), &read(&locked)?)?;
        }
    }

    write(&work.join("torch.in"), &PINS.torch.join("\n"))?;
    uv(
        work,
        COMPILE_ARGS
            .iter()
            .copied()
            .chain(PINS.index_args())
            .chain(["--python-version", python, "torch.in", "-o", "torch.out"]),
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
    let mut args: Vec<&OsStr> = COMPILE_ARGS.iter().map(OsStr::new).collect();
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
        torch_lock: Box::leak(torch.clone().into_boxed_str()),
        ..PINS
    };
    let packages = format!(
        "{}{}",
        pins.packages_lock_header(),
        read(&work.join("packages.out"))?
    );
    write(&locks.join("packages.txt"), &packages)?;
    write(&work.join("packages.txt"), &packages)?;
    Ok((torch, packages))
}

fn lock_optional(
    work: &Path,
    locks: &Path,
    python: &str,
    torch: String,
    packages: String,
) -> Result<(), String> {
    // Lock each installable optional custom node constrained by both torch.txt and packages.txt,
    // excluding every package already locked in the base environment so optional locks stay small
    // and can never downgrade or duplicate base packages.
    let base_names: Vec<String> = locked_package_names(&torch)
        .union(&locked_package_names(&packages))
        .cloned()
        .collect();
    write(&work.join("optional-excludes.txt"), &base_names.join("\n"))?;
    let updated_pins = Pins {
        torch_lock: Box::leak(torch.into_boxed_str()),
        packages_lock: Box::leak(packages.into_boxed_str()),
        ..PINS
    };
    let optional_dir = locks.join("optional");
    for opt in &OPTIONAL_NODES {
        if opt.unavailable.is_some() || !opt.node.requirements {
            continue;
        }
        unpack_origin(opt.node.origin, work, opt.node.name)?;
        let req = PathBuf::from(opt.node.name).join("requirements.txt");
        let out_name = format!("optional-{}.out", opt.node.name);
        let target = optional_dir.join(format!("{}.txt", opt.node.name));
        if target.is_file() {
            write(&work.join(&out_name), &read(&target)?)?;
        }
        let mut args: Vec<&OsStr> = COMPILE_ARGS.iter().map(OsStr::new).collect();
        for arg in [
            "--python-version",
            python,
            "--excludes",
            "optional-excludes.txt",
            "-c",
            "torch.txt",
            "-c",
            "packages.txt",
            "-o",
            &out_name,
        ] {
            args.push(OsStr::new(arg));
        }
        args.push(req.as_os_str());
        uv(work, args)?;
        let locked = format!(
            "{}{}",
            optional_packages_lock_header_of(&updated_pins, opt),
            read(&work.join(&out_name))?
        );
        write(&target, &locked)?;
    }
    Ok(())
}

/// Unpacks `origin` (fetched archive or carried files) into `work/name`.
fn unpack_origin(origin: Origin, work: &Path, name: &str) -> Result<(), String> {
    match origin {
        Origin::Fetched(archive) => fetched(&archive, work, name),
        Origin::Carried(files) => {
            for file in files {
                write(&work.join(name).join(file.name), file.text)?;
            }
            Ok(())
        }
    }
}

/// Extracts every locked package name (`name==...`) from a `uv pip compile` lockfile.
fn locked_package_names(lock: &str) -> BTreeSet<String> {
    lock.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with('#')
                || !trimmed.starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                return None;
            }
            trimmed
                .split_once("==")
                .map(|(name, _)| name.trim().to_owned())
        })
        .collect()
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
