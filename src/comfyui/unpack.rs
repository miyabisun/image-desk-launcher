//! Unpacking an archive fetched: the whole tree in its one top folder, or one file of it. Files
//! already in the folder are written over, and those the archive does not have are left: the
//! models put into ComfyUI stay when it is unpacked again. Nothing is written outside the
//! folder, and links are not unpacked.

use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};

use super::{pins::Kind, plan::Pick};

/// Unpacks what `pick` names of the archive at `file` into the folder `into`.
///
/// # Errors
///
/// When the archive cannot be read, holds a path outside its folder, does not have the file
/// picked, or what it holds cannot be written.
pub fn unpack(file: &Path, kind: Kind, pick: Pick, into: &Path) -> Result<(), String> {
    let at = |error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
    let archive = File::open(file).map_err(|error| at(&error))?;
    std::fs::create_dir_all(into).map_err(|error| format!("{}: {error}", into.display()))?;
    let mut found = false;
    let mut take = |path: &Path, is_dir: bool, mode: Option<u32>, content: &mut dyn Read| {
        let Some(target) = target(path, pick, into) else {
            return Ok(());
        };
        found = true;
        if is_dir {
            return std::fs::create_dir_all(&target)
                .map_err(|error| format!("{}: {error}", target.display()));
        }
        write(&target, mode, content)
    };
    match kind {
        Kind::Zip => {
            let mut zip = zip::ZipArchive::new(archive).map_err(|error| at(&error))?;
            for index in 0..zip.len() {
                let mut entry = zip.by_index(index).map_err(|error| at(&error))?;
                if entry.is_symlink() {
                    continue;
                }
                let path = entry
                    .enclosed_name()
                    .ok_or_else(|| outside(Path::new(&*entry.name().unwrap_or_default())))?;
                let (is_dir, mode) = (entry.is_dir(), entry.unix_mode());
                take(&path, is_dir, mode, &mut entry)?;
            }
        }
        Kind::TarGz => {
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
            for entry in tar.entries().map_err(|error| at(&error))? {
                let mut entry = entry.map_err(|error| at(&error))?;
                let kind = entry.header().entry_type();
                if !(kind.is_file() || kind.is_dir()) {
                    continue;
                }
                let path = entry.path().map_err(|error| at(&error))?.into_owned();
                if !path
                    .components()
                    .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
                {
                    return Err(outside(&path));
                }
                let mode = entry.header().mode().ok();
                take(&path, kind.is_dir(), mode, &mut entry)?;
            }
        }
    }
    match pick {
        Pick::File(entry) if !found => Err(format!("{}: {entry} がありません", file.display())),
        _ => Ok(()),
    }
}

/// Where the entry at `path` goes in `into`, if `pick` takes it.
fn target(path: &Path, pick: Pick, into: &Path) -> Option<PathBuf> {
    let normal: PathBuf = path
        .components()
        .filter(|part| !matches!(part, Component::CurDir))
        .collect();
    match pick {
        Pick::Tree => {
            // out of its top folder; the top folder itself is `into`
            let inside: PathBuf = normal.components().skip(1).collect();
            (!inside.as_os_str().is_empty()).then(|| into.join(inside))
        }
        Pick::File(entry) => (normal == Path::new(entry))
            .then(|| normal.file_name().map(|name| into.join(name)))
            .flatten(),
    }
}

fn write(target: &Path, mode: Option<u32>, content: &mut dyn Read) -> Result<(), String> {
    let at = |error: std::io::Error| format!("{}: {error}", target.display());
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder).map_err(at)?;
    }
    let mut file = File::create(target).map_err(at)?;
    std::io::copy(content, &mut file).map_err(at)?;
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))
            .map_err(at)?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

fn outside(path: &Path) -> String {
    format!("{}: 展開先の外を指しています", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comfyui::testing::{tar_gz, zip};

    fn unpacked(archive: &[u8], kind: Kind, pick: Pick, into: &Path) -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("archive");
        std::fs::write(&file, archive).unwrap();
        unpack(&file, kind, pick, into)
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut folders = vec![dir.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let relative = path.strip_prefix(dir).unwrap();
                    found.push(relative.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_tree_is_unpacked_out_of_its_top_folder_over_what_is_there() {
        let archive = zip(&[
            ("ComfyUI-0.47.1/", b""),
            ("ComfyUI-0.47.1/main.py", b"new main"),
            ("ComfyUI-0.47.1/models/", b""),
            (
                "ComfyUI-0.47.1/models/checkpoints/put_checkpoints_here",
                b"",
            ),
            ("ComfyUI-0.47.1/custom_nodes/example.py", b"example"),
        ]);
        let into = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(into.path().join("models/checkpoints")).unwrap();
        std::fs::write(
            into.path().join("models/checkpoints/model.safetensors"),
            "kept",
        )
        .unwrap();
        std::fs::write(into.path().join("main.py"), "old main").unwrap();
        assert_eq!(
            unpacked(&archive, Kind::Zip, Pick::Tree, into.path()),
            Ok(())
        );
        assert_eq!(
            files(into.path()),
            [
                "custom_nodes/example.py",
                "main.py",
                "models/checkpoints/model.safetensors",
                "models/checkpoints/put_checkpoints_here",
            ]
        );
        assert_eq!(
            std::fs::read_to_string(into.path().join("main.py")).unwrap(),
            "new main"
        );
        assert_eq!(
            std::fs::read_to_string(into.path().join("models/checkpoints/model.safetensors"))
                .unwrap(),
            "kept"
        );
    }

    #[test]
    fn a_tree_is_unpacked_into_a_folder_made_for_it() {
        let archive = tar_gz(&[("node-abc/__init__.py", b"init", 0o644)]);
        let dir = tempfile::tempdir().unwrap();
        let into = dir.path().join("custom_nodes").join("node");
        assert_eq!(unpacked(&archive, Kind::TarGz, Pick::Tree, &into), Ok(()));
        assert_eq!(files(&into), ["__init__.py"]);
    }

    #[test]
    fn one_file_is_picked_into_the_folder_under_its_own_name() {
        let archive = zip(&[("uv.exe", b"uv"), ("uvx.exe", b"uvx")]);
        let into = tempfile::tempdir().unwrap();
        assert_eq!(
            unpacked(&archive, Kind::Zip, Pick::File("uv.exe"), into.path()),
            Ok(())
        );
        assert_eq!(files(into.path()), ["uv.exe"]);

        let archive = tar_gz(&[
            ("uv-x86_64-unknown-linux-gnu/uvx", b"uvx", 0o755),
            ("uv-x86_64-unknown-linux-gnu/uv", b"uv", 0o755),
        ]);
        let into = tempfile::tempdir().unwrap();
        let pick = Pick::File("uv-x86_64-unknown-linux-gnu/uv");
        assert_eq!(unpacked(&archive, Kind::TarGz, pick, into.path()), Ok(()));
        assert_eq!(files(into.path()), ["uv"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(into.path().join("uv"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755, "it can be run");
        }
    }

    #[test]
    fn a_file_the_archive_does_not_have_is_told() {
        let archive = zip(&[("uvx.exe", b"uvx")]);
        let into = tempfile::tempdir().unwrap();
        let error = unpacked(&archive, Kind::Zip, Pick::File("uv.exe"), into.path()).unwrap_err();
        assert!(error.contains("uv.exe"), "{error}");
    }

    #[test]
    fn a_path_outside_the_folder_is_refused() {
        // a tar that names ../escaped, which tar::Builder would not write
        let mut header = tar::Header::new_gnu();
        let name = b"top/../../escaped";
        header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name);
        header.set_size(1);
        header.set_mode(0o644);
        header.set_cksum();
        let mut builder = tar::Builder::new(Vec::new());
        builder.append(&header, &b"x"[..]).unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &builder.into_inner().unwrap()).unwrap();
        let archive = gz.finish().unwrap();

        let dir = tempfile::tempdir().unwrap();
        let into = dir.path().join("into");
        let error = unpacked(&archive, Kind::TarGz, Pick::Tree, &into).unwrap_err();
        assert!(error.contains("escaped"), "{error}");
        assert!(!dir.path().join("escaped").exists());
    }

    #[test]
    fn what_is_no_archive_is_told() {
        let into = tempfile::tempdir().unwrap();
        for kind in [Kind::Zip, Kind::TarGz] {
            let error = unpacked(b"not an archive", kind, Pick::Tree, into.path()).unwrap_err();
            assert!(!error.is_empty(), "{kind:?}");
        }
    }
}
