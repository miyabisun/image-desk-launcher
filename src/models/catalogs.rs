//! The single local model catalog of the launcher (`catalog.yaml` beside `launcher.yaml`).
//! The user fetches it from the default Hugging Face URL (by leaving the URL field empty) or from
//! a custom URL, and can edit the saved YAML file directly and reload it.

use std::path::{Path, PathBuf};

use image_desk_catalog::Catalog;

use crate::fetch::Why;

/// The default catalog URL used when the user clicks fetch with an empty URL field.
pub const DEFAULT_CATALOG_URL: &str =
    "https://huggingface.co/datasets/miyabisun/image-desk-catalog/resolve/main/catalog.yaml";

/// The local catalog file kept beside `launcher.yaml` in `settings_folder`.
#[must_use]
pub fn local_path(settings_folder: &Path) -> PathBuf {
    settings_folder.join("catalog.yaml")
}

/// Resolves the URL to fetch from the text typed in the field: an empty field means
/// [`DEFAULT_CATALOG_URL`]; otherwise it must be an https URL (or http on this machine alone).
///
/// # Errors
///
/// Tells why the typed text cannot be fetched.
pub fn resolve_url(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_CATALOG_URL.to_owned());
    }
    if image_desk_catalog::web_checked(trimmed).is_err() {
        return Err(
            "https:// で始まる URL を入れてください（http はこの PC の 127.0.0.1・localhost だけ）"
                .to_owned(),
        );
    }
    Ok(trimmed.to_owned())
}

/// How the local `catalog.yaml` stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalState {
    /// No local `catalog.yaml` exists yet.
    Absent,
    /// The local `catalog.yaml` was read and parsed.
    Loaded,
    /// The local `catalog.yaml` exists but could not be read or parsed, with why.
    Failed(Why),
}

/// Reads and parses the local catalog file at `path`.
#[must_use]
pub fn load_local(path: &Path) -> (Catalog, LocalState) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (Catalog::default(), LocalState::Absent);
        }
        Err(error) => {
            return (
                Catalog::default(),
                LocalState::Failed(Why {
                    short: "カタログファイルを読めませんでした".to_owned(),
                    full: format!("{}: {error}", path.display()),
                }),
            );
        }
    };
    match image_desk_catalog::parse(&text) {
        Ok(catalog) => (catalog, LocalState::Loaded),
        Err(why) => (
            Catalog::default(),
            LocalState::Failed(Why {
                short: "カタログの形式に合いません".to_owned(),
                full: format!("{}: {why}", path.display()),
            }),
        ),
    }
}

/// Validates downloaded catalog text before saving it over the local file.
///
/// # Errors
///
/// Tells why `text` is not a valid catalog.
pub fn parse_downloaded(text: &str) -> Result<Catalog, Why> {
    image_desk_catalog::parse(text).map_err(|why| Why {
        short: "取得したファイルがカタログの形式に合いません".to_owned(),
        full: why,
    })
}

/// Writes `text` atomically to `path`, creating parent directories as needed.
///
/// # Errors
///
/// Tells, with the path, why the file could not be written.
pub fn save_local(path: &Path, text: &str) -> Result<(), Why> {
    let fail = |error: std::io::Error| Why {
        short: "カタログを保存できませんでした".to_owned(),
        full: format!("{}: {error}", path.display()),
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(fail)?;
    }
    let new = crate::fetch::part(path);
    std::fs::write(&new, text).map_err(fail)?;
    std::fs::rename(&new, path).map_err(|error| {
        let _ = std::fs::remove_file(&new);
        fail(error)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn sample_yaml(id: &str) -> String {
        format!(
            "\
files:
  checkpoints/{id}.safetensors:
    url: https://example.com/{id}.safetensors
    sha256: {SUM}
    size: 100
    role: model
models:
  - id: {id}
    family: sdxl
    name: Sample {id}
    files:
      - path: checkpoints/{id}.safetensors
    recommended: {{width: 1024, height: 1024, steps: 20, cfg: 5, sampler: euler, scheduler: normal}}
    gacha: {{cut: 0.3}}
"
        )
    }

    #[test]
    fn empty_input_resolves_to_the_default_catalog_url() {
        assert_eq!(resolve_url(""), Ok(DEFAULT_CATALOG_URL.to_owned()));
        assert_eq!(resolve_url("   \n\t "), Ok(DEFAULT_CATALOG_URL.to_owned()));
        assert_eq!(
            resolve_url("  https://example.com/custom.yaml  "),
            Ok("https://example.com/custom.yaml".to_owned())
        );
        assert_eq!(
            resolve_url("http://127.0.0.1:8080/catalog.yaml"),
            Ok("http://127.0.0.1:8080/catalog.yaml".to_owned())
        );
        for bad in [
            "http://example.com/catalog.yaml",
            "ftp://example.com/catalog.yaml",
            "/local/path/catalog.yaml",
            "catalog.yaml",
        ] {
            let err = resolve_url(bad).unwrap_err();
            assert!(err.contains("https://"), "{bad:?}: {err}");
        }
    }

    #[test]
    fn local_catalog_is_absent_loaded_or_failed_with_reason() {
        let dir = tempfile::tempdir().unwrap();
        let path = local_path(dir.path());
        assert_eq!(path, dir.path().join("catalog.yaml"));

        let (catalog, state) = load_local(&path);
        assert!(catalog.models.is_empty());
        assert_eq!(state, LocalState::Absent);

        let yaml = sample_yaml("sample-xl");
        save_local(&path, &yaml).unwrap();
        let (catalog, state) = load_local(&path);
        assert_eq!(state, LocalState::Loaded);
        assert_eq!(catalog.models.len(), 1);
        assert_eq!(catalog.models[0].id, "sample-xl");

        std::fs::write(&path, "models: [\n").unwrap();
        let (catalog, state) = load_local(&path);
        assert!(catalog.models.is_empty());
        let LocalState::Failed(why) = state else {
            panic!("expected Failed, got {state:?}");
        };
        assert_eq!(why.short, "カタログの形式に合いません");
        assert!(
            why.full.contains(&path.display().to_string()),
            "{}",
            why.full
        );
    }

    #[test]
    fn downloaded_text_is_validated_before_saving() {
        let catalog = parse_downloaded(&sample_yaml("ok-model")).unwrap();
        assert_eq!(catalog.models[0].id, "ok-model");
        let why = parse_downloaded("<html>404</html>").unwrap_err();
        assert!(why.short.contains("形式"), "{}", why.short);
        assert!(!why.full.is_empty(), "full reason is recorded");
    }
}
