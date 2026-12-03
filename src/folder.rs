//! Whether a folder can take the desk: ComfyUI, the models and the server are written into the
//! install folder, so a folder chosen for it has to be one the launcher can write in.

use std::{
    fs::OpenOptions,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Whether the launcher can install into `folder`. It writes a file there and removes it again.
///
/// # Errors
///
/// Tells why not: it is no folder, or nothing can be written in it.
pub fn check(folder: &Path) -> Result<(), String> {
    if !folder.is_absolute() {
        return Err("絶対パスではありません".to_owned());
    }
    if !folder.is_dir() {
        return Err("フォルダではありません".to_owned());
    }
    let probe = probe(folder);
    match OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(file) => {
            drop(file);
            std::fs::remove_file(&probe).map_err(|error| format!("書き込めません: {error}"))
        }
        // another launcher is checking it at the same moment: it can be written in
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(format!("書き込めません: {error}")),
    }
}

/// The file written to check `folder`, named so it is not taken for anything of the desk.
fn probe(folder: &Path) -> PathBuf {
    folder.join(format!(".image-desk-launcher-check-{}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_it_can_write_in_passes_and_is_left_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("kept.txt"), "kept").unwrap();
        assert_eq!(check(dir.path()), Ok(()));
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["kept.txt"], "nothing is left behind");
    }

    #[test]
    fn what_is_no_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a file");
        std::fs::write(&file, "").unwrap();
        for path in [file, dir.path().join("missing")] {
            assert_eq!(
                check(&path),
                Err("フォルダではありません".to_owned()),
                "{}",
                path.display()
            );
        }
        assert_eq!(
            check(Path::new("relative")),
            Err("絶対パスではありません".to_owned())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_it_cannot_write_in_is_refused() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let checked = check(&locked);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = checked.unwrap_err();
        assert!(error.starts_with("書き込めません: "), "{error}");
    }
}
