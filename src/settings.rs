//! What the user chose in the launcher, kept for the next start in its settings file
//! (`image_desk_paths::launcher`): the theme, the folder the desk is installed into, the port
//! ComfyUI answers on, the catalogs added to the built-in one, and how the server is started
//! (its port, whether other machines of the home reach it, the restricted categories,
//! video-desk, the LLM it converts prompts with). The launcher alone writes the file; a file
//! that is missing means the defaults.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The theme: the system's (自動, the default), light or dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    Auto,
    Light,
    Dark,
}

impl ThemeChoice {
    /// The choices, in the order they are offered, with their names.
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Auto, "自動"),
        (Self::Light, "ライト"),
        (Self::Dark, "ダーク"),
    ];
}

/// The port ComfyUI answers on unless another is set: its own default.
pub const COMFYUI_PORT: u16 = 8188;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    /// The folder the user chose to install the desk into; none for the default one
    /// (`image_desk_paths::install`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_folder: Option<PathBuf>,
    /// The port ComfyUI answers on, on this machine alone.
    #[serde(skip_serializing_if = "is_default_port")]
    pub comfyui_port: u16,
    /// The catalogs added to the built-in one, in their order: each an address on the web or a
    /// file, as the server's settings name them (`image_desk_catalog::Source`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub catalogs: Vec<String>,
    /// The port the server the launcher starts answers on, on this machine alone.
    #[serde(skip_serializing_if = "is_default_server_port")]
    pub server_port: u16,
    /// Whether the server offers the restricted category dictionary.
    #[serde(skip_serializing_if = "is_true")]
    pub restricted_categories: bool,
    /// Whether the server hands finished pictures on to video-desk.
    #[serde(skip_serializing_if = "is_false")]
    pub video_desk: bool,
    /// Where video-desk answers, for the server to hand pictures on to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_desk_url: Option<String>,
    /// Whether the server answers the other machines of the home too, not this one alone.
    #[serde(skip_serializing_if = "is_false")]
    pub open_to_lan: bool,
    /// The LLM the server converts prompts with, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub llm: Option<Llm>,
}

/// An LLM of an API like `OpenAI`'s, as the launcher keeps it for the server: where it is, the
/// model it is asked for and the key it is asked with, both if it needs them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Llm {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

impl std::fmt::Debug for Llm {
    /// Where it is and its model, but not its key, which is told to the server alone.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Llm")
            .field("url", &self.url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "…"))
            .finish()
    }
}

impl Llm {
    /// The LLM as the server's settings name it: waiting for it as long as the server does unless
    /// told otherwise.
    #[must_use]
    pub fn told(&self) -> image_desk_config::Llm {
        image_desk_config::Llm {
            url: self.url.clone(),
            model: self.model.clone(),
            api_key: self.api_key.clone(),
            timeout: None,
        }
    }
}

/// The port the server answers on unless another is set: its own default.
pub const SERVER_PORT: u16 = 5020;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes the field by reference"
)]
fn is_default_server_port(port: &u16) -> bool {
    *port == SERVER_PORT
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes the field by reference"
)]
fn is_true(on: &bool) -> bool {
    *on
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes the field by reference"
)]
fn is_false(on: &bool) -> bool {
    !*on
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            install_folder: None,
            comfyui_port: COMFYUI_PORT,
            catalogs: Vec::new(),
            server_port: SERVER_PORT,
            restricted_categories: true,
            video_desk: false,
            video_desk_url: None,
            open_to_lan: false,
            llm: None,
        }
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes the field by reference"
)]
fn is_default_port(port: &u16) -> bool {
    *port == COMFYUI_PORT
}

impl Settings {
    /// The settings `text` holds.
    ///
    /// # Errors
    ///
    /// Tells what in `text` is not a mapping of settings, or which setting cannot be used.
    pub fn parse(text: &str) -> Result<Self, String> {
        // a document with nothing in it is no value at all
        let settings = serde_norway::from_str::<Option<Self>>(text)
            .map(Option::unwrap_or_default)
            .map_err(|error| error.to_string())?;
        if let Some(folder) = &settings.install_folder
            && !folder.is_absolute()
        {
            return Err(format!(
                "install_folder: {} is not an absolute path",
                folder.display()
            ));
        }
        if settings.comfyui_port == 0 {
            return Err("comfyui_port: 0 is no port to answer on".to_owned());
        }
        if settings.server_port == 0 {
            return Err("server_port: 0 is no port to answer on".to_owned());
        }
        Ok(settings)
    }

    /// The settings kept at `path`: the defaults when there are none, and also when they
    /// cannot be read, with why not.
    #[must_use]
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let read = match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (Self::default(), None);
            }
            Err(error) => Err(error.to_string()),
        };
        match read {
            Ok(settings) => (settings, None),
            Err(error) => (
                Self::default(),
                Some(format!("{}: {error}", path.display())),
            ),
        }
    }

    /// Keeps the settings at `path` for the next start, making its folder if need be. The file
    /// is written whole beside it first, so that a failure leaves the one before.
    ///
    /// # Errors
    ///
    /// Tells, with the path, why the file could not be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let at = |error: std::io::Error| format!("{}: {error}", path.display());
        let text = serde_norway::to_string(self).map_err(|error| error.to_string())?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(at)?;
        }
        let mut new = path.as_os_str().to_owned();
        new.push(".new");
        let new = PathBuf::from(new);
        std::fs::write(&new, text).map_err(at)?;
        std::fs::rename(&new, path).map_err(|error| {
            let _ = std::fs::remove_file(&new);
            at(error)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_file_or_one_of_comments_means_the_defaults() {
        for text in ["", "# nothing chosen yet\n", "{}"] {
            assert_eq!(Settings::parse(text), Ok(Settings::default()), "{text:?}");
        }
        assert_eq!(
            Settings::default().theme,
            ThemeChoice::Auto,
            "the system's theme"
        );
        assert_eq!(
            Settings::default().install_folder,
            None,
            "the default folder"
        );
    }

    #[test]
    fn the_choices_written_come_back() {
        let folder = std::env::temp_dir().join("image desk").join("フォルダ");
        let chosen = Settings {
            theme: ThemeChoice::Dark,
            install_folder: Some(folder),
            comfyui_port: 8190,
            catalogs: vec!["https://example.com/models.yaml".to_owned()],
            ..Settings::default()
        };
        let text = serde_norway::to_string(&chosen).unwrap();
        assert_eq!(Settings::parse(&text), Ok(chosen), "{text}");
        assert_eq!(
            Settings::parse("theme: light\n").map(|s| s.theme),
            Ok(ThemeChoice::Light)
        );
    }

    #[test]
    fn the_port_of_comfyui_is_its_own_unless_another_is_set() {
        assert_eq!(Settings::default().comfyui_port, 8188);
        assert_eq!(
            Settings::parse("comfyui_port: 8190\n").map(|s| s.comfyui_port),
            Ok(8190)
        );
        for port in ["0", "70000", "http"] {
            let error = Settings::parse(&format!("comfyui_port: {port}\n")).unwrap_err();
            assert!(error.contains("comfyui_port"), "{port}: {error}");
        }
        let text = serde_norway::to_string(&Settings::default()).unwrap();
        assert!(
            !text.contains("comfyui_port"),
            "the default is not written: {text}"
        );
    }

    #[test]
    fn the_server_is_started_on_its_port_with_the_restricted_categories_and_no_video_desk() {
        let settings = Settings::default();
        assert_eq!(settings.server_port, 5020);
        assert!(settings.restricted_categories);
        assert!(!settings.video_desk);
        let text = serde_norway::to_string(&settings).unwrap();
        for name in ["server_port", "restricted_categories", "video_desk"] {
            assert!(!text.contains(name), "the default is not written: {text}");
        }
        let chosen =
            Settings::parse("server_port: 5937\nrestricted_categories: false\nvideo_desk: true\n")
                .unwrap();
        assert_eq!(
            (
                chosen.server_port,
                chosen.restricted_categories,
                chosen.video_desk
            ),
            (5937, false, true)
        );
        let error = Settings::parse("server_port: 0\n").unwrap_err();
        assert!(error.contains("server_port"), "{error}");
    }

    #[test]
    fn no_llm_is_kept_unless_set_and_its_key_is_not_told_in_the_log() {
        assert_eq!(Settings::default().llm, None);
        let text = serde_norway::to_string(&Settings::default()).unwrap();
        assert!(!text.contains("llm"), "{text}");
        let kept = Settings::parse(
            "llm:\n  url: http://192.0.2.1:8000/v1\n  model: sample\n  api_key: secret\n",
        )
        .unwrap();
        let llm = kept.llm.clone().unwrap();
        assert_eq!(
            (
                llm.url.as_str(),
                llm.model.as_deref(),
                llm.api_key.as_deref()
            ),
            ("http://192.0.2.1:8000/v1", Some("sample"), Some("secret"))
        );
        assert!(!format!("{kept:?}").contains("secret"), "{kept:?}");
        assert_eq!(llm.told().timeout, None, "as long as the server waits");
        let only = Settings::parse("llm: {url: http://192.0.2.1:8000/v1}\n").unwrap();
        assert_eq!(only.llm.unwrap().api_key, None);
    }

    #[test]
    fn the_server_answers_on_this_machine_alone_and_hands_on_to_no_video_desk_unless_set() {
        let settings = Settings::default();
        assert!(!settings.open_to_lan);
        assert_eq!(settings.video_desk_url, None);
        let text = serde_norway::to_string(&settings).unwrap();
        for name in ["open_to_lan", "video_desk_url"] {
            assert!(!text.contains(name), "the default is not written: {text}");
        }
        let chosen =
            Settings::parse("open_to_lan: true\nvideo_desk_url: http://192.0.2.1:5018\n").unwrap();
        assert!(chosen.open_to_lan);
        assert_eq!(
            chosen.video_desk_url.as_deref(),
            Some("http://192.0.2.1:5018")
        );
    }

    #[test]
    fn the_catalogs_added_are_kept_in_their_order_and_none_are_not_written() {
        let text = "catalogs:\n  - https://example.com/models.yaml\n  - /srv/more.yaml\n";
        assert_eq!(
            Settings::parse(text).map(|s| s.catalogs),
            Ok(vec![
                "https://example.com/models.yaml".to_owned(),
                "/srv/more.yaml".to_owned()
            ])
        );
        assert_eq!(Settings::default().catalogs, Vec::<String>::new());
        let text = serde_norway::to_string(&Settings::default()).unwrap();
        assert!(!text.contains("catalogs"), "{text}");
    }

    #[test]
    fn the_default_folder_is_not_written() {
        let text = serde_norway::to_string(&Settings::default()).unwrap();
        assert!(!text.contains("install_folder"), "{text}");
    }

    #[test]
    fn a_theme_it_does_not_know_or_a_relative_folder_is_refused() {
        let theme = Settings::parse("theme: sepia\n").unwrap_err();
        assert!(theme.contains("sepia"), "{theme}");
        for folder in ["models", "''"] {
            let error = Settings::parse(&format!("install_folder: {folder}\n")).unwrap_err();
            assert!(error.contains("install_folder"), "{folder}: {error}");
        }
        let error = Settings::parse("- a list\n").unwrap_err();
        assert!(!error.is_empty(), "a list is not a mapping");
    }

    #[test]
    fn no_file_means_the_defaults_and_no_trouble() {
        let dir = tempfile::tempdir().unwrap();
        let (settings, trouble) = Settings::load(&dir.path().join("launcher.yaml"));
        assert_eq!(settings, Settings::default());
        assert_eq!(trouble, None);
    }

    #[test]
    fn a_file_it_cannot_read_means_the_defaults_and_says_which_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("launcher.yaml");
        std::fs::write(&path, "theme: [dark\n").unwrap();
        let (settings, trouble) = Settings::load(&path);
        assert_eq!(settings, Settings::default());
        let trouble = trouble.expect("the trouble is told");
        assert!(
            trouble.starts_with(&path.display().to_string()),
            "{trouble}"
        );

        let (settings, trouble) = Settings::load(dir.path());
        assert_eq!(settings, Settings::default(), "a folder is no file");
        assert!(trouble.is_some(), "a folder is no file");
    }

    #[test]
    fn what_is_saved_is_loaded_again_and_its_folder_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image-desk").join("launcher.yaml");
        let chosen = Settings {
            theme: ThemeChoice::Light,
            install_folder: Some(dir.path().join("desk")),
            ..Settings::default()
        };
        chosen.save(&path).unwrap();
        assert_eq!(Settings::load(&path), (chosen.clone(), None));

        let again = Settings {
            install_folder: None,
            ..chosen
        };
        again.save(&path).unwrap();
        assert_eq!(Settings::load(&path), (again, None), "saved over");
        let left: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["launcher.yaml"], "nothing is left beside it");
    }

    #[test]
    fn a_file_it_cannot_write_is_told_with_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("a file");
        std::fs::write(&blocked, "").unwrap();
        let path = blocked.join("launcher.yaml");
        let error = Settings::default().save(&path).unwrap_err();
        assert!(error.starts_with(&path.display().to_string()), "{error}");
    }
}
