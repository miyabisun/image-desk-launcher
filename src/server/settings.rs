//! The settings of the image-desk server that the launcher keeps: the ComfyUI it manages, the
//! catalogs it adds and the models folder of that ComfyUI (which the server puts the LoRAs it
//! fetches into), written into the server's settings file (`image_desk_config`) so that the
//! server, started by the launcher or by hand, has the same setup. The other settings of the file
//! stay as they are, and a file that cannot be read is left alone. A catalog of the web is told
//! by the copy the launcher keeps of it, so that the server starts with the same models without
//! the web; one never read yet is not told.

use std::path::Path;

use image_desk_catalog::is_web;
use image_desk_config::{Llm, parse, text};

/// What tells a reader of the settings file who writes into it.
const HEADER: &str = "# image-desk-launcher keeps `comfyui`, `catalogs`, `comfyui_models` and `llm` as its settings say; the other settings stay as written.\n";

/// What the server is told of the added catalog `entry` of the launcher's settings, whose models
/// are `listed` or not: a file by the entry itself, a catalog of the web by its `copy` (none
/// while no copy is kept); nothing while its models are not listed.
#[must_use]
pub fn told(entry: &str, listed: bool, copy: Option<&Path>) -> Option<String> {
    if !listed {
        return None;
    }
    if is_web(entry) {
        copy.map(|copy| copy.display().to_string())
    } else {
        Some(entry.to_owned())
    }
}

/// What the launcher tells the server in its settings file: the ComfyUI it manages, the catalogs
/// it lists, the models folder of that ComfyUI, and the LLM it converts prompts with, if any.
#[derive(Clone, PartialEq, Eq)]
pub struct Told {
    pub comfyui: String,
    pub catalogs: Vec<String>,
    pub models: String,
    pub llm: Option<Llm>,
}

impl std::fmt::Debug for Told {
    /// What is told, but the key of the LLM, which is told to the server alone.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Told")
            .field("comfyui", &self.comfyui)
            .field("catalogs", &self.catalogs)
            .field("models", &self.models)
            .field("llm", &self.llm.as_ref().map(|llm| (&llm.url, &llm.model)))
            .finish_non_exhaustive()
    }
}

/// The text of the settings file once it tells the server what `told` says, the other settings
/// of the file as it is (`existing`, none when there is no file) kept: none when the file tells
/// it already. The launcher's LLM takes the place of one written by hand, and none takes it away.
///
/// # Errors
///
/// Why the file is no settings file of the server: it is then left as it is.
pub fn rewrite(existing: Option<&str>, told: &Told) -> Result<Option<String>, String> {
    let before = existing.map(parse).transpose()?;
    let mut config = before.clone().unwrap_or_default();
    told.comfyui.clone_into(&mut config.comfyui);
    config.catalogs.clone_from(&told.catalogs);
    config.comfyui_models = Some(told.models.clone());
    config.llm.clone_from(&told.llm);
    if before.as_ref() == Some(&config) {
        return Ok(None);
    }
    Ok(Some(format!("{HEADER}{}", text(&config))))
}

/// Writes what `told` says into the settings file at `path`, if it does not tell it already:
/// whether it was written.
///
/// # Errors
///
/// Tells, with the path, why the file could not be read, is no settings file of the server, or
/// could not be written.
pub fn write(path: &Path, told: &Told) -> Result<bool, String> {
    let at = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(at(&error)),
    };
    let Some(text) = rewrite(existing.as_deref(), told).map_err(|why| at(&why))? else {
        return Ok(false);
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|error| at(&error))?;
    }
    let new = crate::fetch::part(path);
    std::fs::write(&new, text)
        .and_then(|()| std::fs::rename(&new, path))
        .map_err(|error| at(&error))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use image_desk_config::Config;

    use super::*;

    const COMFYUI: &str = "http://127.0.0.1:8196";
    const MODELS: &str = "/data/image-desk/models";

    /// What the launcher tells: its ComfyUI, these catalogs, its models and no LLM.
    fn told_of(catalogs: &[String], models: &str) -> Told {
        Told {
            comfyui: COMFYUI.to_owned(),
            catalogs: catalogs.to_vec(),
            models: models.to_owned(),
            llm: None,
        }
    }

    fn catalogs(entries: &[&str]) -> Vec<String> {
        entries.iter().map(|entry| (*entry).to_owned()).collect()
    }

    #[test]
    fn a_file_is_told_by_its_entry_and_a_catalog_of_the_web_by_its_copy() {
        let copy = PathBuf::from("/home/you/.config/image-desk/catalogs/0123456789abcdef.yaml");
        assert_eq!(
            told("/srv/models.yaml", true, None),
            Some("/srv/models.yaml".to_owned())
        );
        assert_eq!(
            told("more.yaml", true, None),
            Some("more.yaml".to_owned()),
            "relative to the folder both files are in"
        );
        assert_eq!(
            told("https://example.com/models.yaml", true, Some(&copy)),
            Some(copy.display().to_string())
        );
        assert_eq!(
            told("https://example.com/models.yaml", true, None),
            None,
            "never read: the server could not start with it"
        );
        assert_eq!(told("/srv/broken.yaml", false, None), None, "not listed");
        assert_eq!(
            told("https://example.com/models.yaml", false, Some(&copy)),
            None
        );
    }

    #[test]
    fn with_no_file_one_with_the_defaults_and_the_launcher_s_settings_is_written() {
        let text = rewrite(None, &told_of(&catalogs(&["/srv/models.yaml"]), MODELS))
            .unwrap()
            .expect("written");
        assert!(text.starts_with("# image-desk-launcher "), "{text}");
        assert_eq!(
            parse(&text),
            Ok(Config {
                comfyui: COMFYUI.to_owned(),
                catalogs: catalogs(&["/srv/models.yaml"]),
                comfyui_models: Some(MODELS.to_owned()),
                ..Config::default()
            })
        );
    }

    #[test]
    fn the_other_settings_of_the_file_stay_and_the_launcher_s_take_their_place() {
        let existing = "comfyui: http://127.0.0.1:8187\ncatalogs: [by-hand.yaml]\nmanage_models: false\ntag_sources: mirror/tags.yaml\ncomfyui_models: /elsewhere/models\nhosts: [desk.example.ts.net]\n";
        let text = rewrite(Some(existing), &told_of(&[], MODELS))
            .unwrap()
            .expect("written");
        assert_eq!(
            parse(&text),
            Ok(Config {
                comfyui: COMFYUI.to_owned(),
                catalogs: Vec::new(),
                manage_models: false,
                tag_sources: Some("mirror/tags.yaml".to_owned()),
                comfyui_models: Some(MODELS.to_owned()),
                llm: None,
                hosts: vec!["desk.example.ts.net".to_owned()],
            })
        );
    }

    #[test]
    fn a_file_that_tells_them_already_is_not_written_again() {
        let first = rewrite(None, &told_of(&catalogs(&["a.yaml"]), MODELS))
            .unwrap()
            .unwrap();
        assert_eq!(
            rewrite(Some(&first), &told_of(&catalogs(&["a.yaml"]), MODELS)),
            Ok(None)
        );
        // the same settings written otherwise, with comments of the user's
        let by_hand = format!(
            "# mine\ncatalogs:\n  - a.yaml\ncomfyui_models: {MODELS}\ncomfyui: {COMFYUI}\n"
        );
        assert_eq!(
            rewrite(Some(&by_hand), &told_of(&catalogs(&["a.yaml"]), MODELS)),
            Ok(None)
        );
        assert!(
            rewrite(
                Some(&first),
                &told_of(&catalogs(&["a.yaml", "b.yaml"]), MODELS)
            )
            .unwrap()
            .is_some()
        );
        assert!(
            rewrite(
                Some(&first),
                &told_of(&catalogs(&["a.yaml"]), "/elsewhere/models")
            )
            .unwrap()
            .is_some(),
            "the models of another install folder"
        );
    }

    #[test]
    fn the_llm_the_launcher_keeps_takes_the_place_of_any_and_none_takes_it_away() {
        let llm = image_desk_config::Llm {
            url: "http://192.0.2.1:8000/v1".to_owned(),
            model: Some("sample".to_owned()),
            api_key: Some("secret".to_owned()),
            timeout: None,
        };
        let with = Told {
            llm: Some(llm.clone()),
            ..told_of(&[], MODELS)
        };
        let by_hand = "llm: {url: 'http://198.51.100.1/v1', timeout: 30}\nmanage_models: false\n";
        let text = rewrite(Some(by_hand), &with).unwrap().expect("written");
        let config = parse(&text).unwrap();
        assert_eq!(config.llm, Some(llm), "the launcher's, whole");
        assert!(!config.manage_models, "the others stay");
        assert_eq!(rewrite(Some(&text), &with), Ok(None), "as it is");

        let without = rewrite(Some(&text), &told_of(&[], MODELS))
            .unwrap()
            .expect("written");
        let config = parse(&without).unwrap();
        assert_eq!(config.llm, None);
        assert!(
            !without.lines().any(|line| line.starts_with("llm")),
            "{without}"
        );
        assert!(!config.manage_models);
    }

    #[test]
    fn a_file_that_is_no_settings_file_of_the_server_is_left_alone_with_why() {
        for (existing, told) in [
            ("comfyui: [\n", ""),
            ("unknown_setting: 1\n", "unknown_setting"),
            ("comfyui: ftp://example.com\n", "comfyui"),
        ] {
            let why = rewrite(Some(existing), &told_of(&[], MODELS)).expect_err(existing);
            assert!(why.contains(told), "{existing:?}: {why}");
        }
    }

    #[test]
    fn the_file_is_written_whole_into_its_folder_and_left_when_it_tells_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image-desk").join("config.yaml");
        assert_eq!(write(&path, &told_of(&[], MODELS)), Ok(true));
        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(parse(&written).unwrap().comfyui, COMFYUI);
        assert_eq!(write(&path, &told_of(&[], MODELS)), Ok(false), "as it is");
        let left: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["config.yaml"], "nothing beside it");

        std::fs::write(&path, "comfyui: [\n").unwrap();
        let why = write(&path, &told_of(&[], MODELS)).unwrap_err();
        assert!(why.starts_with(&path.display().to_string()), "{why}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "comfyui: [\n",
            "left as it was"
        );
    }
}
