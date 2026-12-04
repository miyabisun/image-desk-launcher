//! How the server and ComfyUI are started, as the settings of the window change it: what is typed
//! (`Draft`), checked before it is kept (ports from 1 to 65535 and not the same, an address of
//! video-desk that is one), and whether what runs was started otherwise than the settings now say,
//! so that it is started again to follow them.

use crate::settings::Settings;

/// The settings of how the server is started, as the window shows them before they are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub restricted_categories: bool,
    pub video_desk: bool,
    pub video_desk_url: String,
    pub server_port: String,
    pub comfyui_port: String,
    pub open_to_lan: bool,
}

impl Draft {
    /// What `settings` say.
    #[must_use]
    pub fn of(settings: &Settings) -> Self {
        Self {
            restricted_categories: settings.restricted_categories,
            video_desk: settings.video_desk,
            video_desk_url: settings.video_desk_url.clone().unwrap_or_default(),
            server_port: settings.server_port.to_string(),
            comfyui_port: settings.comfyui_port.to_string(),
            open_to_lan: settings.open_to_lan,
        }
    }
}

/// A field of the settings that can be wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    ServerPort,
    ComfyuiPort,
    VideoDeskUrl,
}

/// The settings once `draft` is kept in `settings`, or what is wrong with it, by field.
///
/// # Errors
///
/// Each field that is wrong, with why.
pub fn keep(draft: &Draft, settings: &Settings) -> Result<Settings, Vec<(Field, String)>> {
    let mut wrong = Vec::new();
    let server_port = port(&draft.server_port).map_err(|why| wrong.push((Field::ServerPort, why)));
    let comfyui_port = port(&draft.comfyui_port)
        .and_then(|comfyui| match server_port {
            Ok(server) if server == comfyui => Err("サーバーと同じポートにはできません".to_owned()),
            _ => Ok(comfyui),
        })
        .map_err(|why| wrong.push((Field::ComfyuiPort, why)));
    let url = draft.video_desk_url.trim();
    let video_desk_url = if url.is_empty() {
        if draft.video_desk {
            wrong.push((
                Field::VideoDeskUrl,
                "video-desk の URL を入れてください".to_owned(),
            ));
        }
        None
    } else if web(url) {
        Some(url.to_owned())
    } else {
        wrong.push((
            Field::VideoDeskUrl,
            "http:// か https:// で始まる URL にしてください".to_owned(),
        ));
        None
    };
    match (server_port, comfyui_port) {
        (Ok(server_port), Ok(comfyui_port)) if wrong.is_empty() => Ok(Settings {
            restricted_categories: draft.restricted_categories,
            video_desk: draft.video_desk,
            video_desk_url,
            server_port,
            comfyui_port,
            open_to_lan: draft.open_to_lan,
            ..settings.clone()
        }),
        _ => Err(wrong),
    }
}

/// The port `text` names.
fn port(text: &str) -> Result<u16, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("ポートの番号を入れてください".to_owned());
    }
    text.parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| "1 から 65535 までの数にしてください".to_owned())
}

/// Whether `text` is an address on the web: http or https, with a host.
fn web(text: &str) -> bool {
    reqwest::Url::parse(text).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some_and(|host| !host.is_empty())
    })
}

/// How the server was started, of what the settings say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub port: u16,
    pub open_to_lan: bool,
    pub restricted_categories: bool,
    pub video_desk: bool,
}

impl Started {
    /// How the server is started as `settings` say.
    #[must_use]
    pub fn of(settings: &Settings) -> Self {
        Self {
            port: settings.server_port,
            open_to_lan: settings.open_to_lan,
            restricted_categories: settings.restricted_categories,
            video_desk: settings.video_desk,
        }
    }
}

/// The address the other machines of the home open the server at, on this machine of `address`.
#[must_use]
pub fn home_url(address: std::net::IpAddr, port: u16) -> String {
    format!("http://{}", std::net::SocketAddr::new(address, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        Draft::of(&Settings::default())
    }

    fn wrong(draft: &Draft) -> Vec<(Field, String)> {
        keep(draft, &Settings::default()).unwrap_err()
    }

    #[test]
    fn the_settings_are_shown_as_they_are_kept() {
        assert_eq!(
            draft(),
            Draft {
                restricted_categories: true,
                video_desk: false,
                video_desk_url: String::new(),
                server_port: "5020".to_owned(),
                comfyui_port: "8188".to_owned(),
                open_to_lan: false,
            }
        );
        assert_eq!(
            keep(&draft(), &Settings::default()),
            Ok(Settings::default())
        );
    }

    #[test]
    fn what_is_typed_is_kept_and_the_other_settings_stay() {
        let before = Settings {
            catalogs: vec!["more.yaml".to_owned()],
            ..Settings::default()
        };
        let typed = Draft {
            restricted_categories: false,
            video_desk: true,
            video_desk_url: " http://192.0.2.1:5018 ".to_owned(),
            server_port: " 5937 ".to_owned(),
            comfyui_port: "8196".to_owned(),
            open_to_lan: true,
        };
        assert_eq!(
            keep(&typed, &before),
            Ok(Settings {
                restricted_categories: false,
                video_desk: true,
                video_desk_url: Some("http://192.0.2.1:5018".to_owned()),
                server_port: 5937,
                comfyui_port: 8196,
                open_to_lan: true,
                ..before
            })
        );
    }

    #[test]
    fn a_port_is_a_number_from_1_to_65535_and_the_two_are_not_the_same() {
        for (port, why) in [
            ("", "ポートの番号を入れてください"),
            ("0", "1 から 65535 までの数にしてください"),
            ("65536", "1 から 65535 までの数にしてください"),
            ("80a", "1 から 65535 までの数にしてください"),
            ("-1", "1 から 65535 までの数にしてください"),
        ] {
            let typed = Draft {
                server_port: port.to_owned(),
                ..draft()
            };
            assert_eq!(
                wrong(&typed),
                [(Field::ServerPort, why.to_owned())],
                "{port:?}"
            );
        }
        let same = Draft {
            comfyui_port: "5020".to_owned(),
            ..draft()
        };
        assert_eq!(
            wrong(&same),
            [(
                Field::ComfyuiPort,
                "サーバーと同じポートにはできません".to_owned()
            )]
        );
        let both = Draft {
            server_port: "x".to_owned(),
            comfyui_port: String::new(),
            ..draft()
        };
        assert_eq!(
            wrong(&both)
                .iter()
                .map(|(field, _)| *field)
                .collect::<Vec<_>>(),
            [Field::ServerPort, Field::ComfyuiPort],
            "each field says its own"
        );
    }

    #[test]
    fn video_desk_takes_an_address_on_the_web() {
        let on = |url: &str| Draft {
            video_desk: true,
            video_desk_url: url.to_owned(),
            ..draft()
        };
        assert_eq!(
            wrong(&on("")),
            [(
                Field::VideoDeskUrl,
                "video-desk の URL を入れてください".to_owned()
            )]
        );
        for url in [
            "192.0.2.1:5018",
            "ftp://192.0.2.1",
            "http://",
            "http:// x",
            "http//a",
        ] {
            assert_eq!(
                wrong(&on(url)),
                [(
                    Field::VideoDeskUrl,
                    "http:// か https:// で始まる URL にしてください".to_owned()
                )],
                "{url}"
            );
        }
        assert!(keep(&on("https://video.example:5018/"), &Settings::default()).is_ok());
        // off, an address typed is still checked, and none is kept when there is none
        let off = Draft {
            video_desk_url: "nonsense".to_owned(),
            ..draft()
        };
        assert_eq!(wrong(&off)[0].0, Field::VideoDeskUrl);
        assert_eq!(
            keep(&draft(), &Settings::default()).unwrap().video_desk_url,
            None
        );
    }

    #[test]
    fn a_server_is_started_as_its_settings_say() {
        let settings = Settings {
            server_port: 5937,
            open_to_lan: true,
            restricted_categories: false,
            video_desk: true,
            comfyui_port: 8196,
            ..Settings::default()
        };
        assert_eq!(
            Started::of(&settings),
            Started {
                port: 5937,
                open_to_lan: true,
                restricted_categories: false,
                video_desk: true,
            }
        );
    }

    #[test]
    fn the_home_opens_the_server_at_this_machine_s_address() {
        assert_eq!(
            home_url("192.0.2.7".parse().unwrap(), 5020),
            "http://192.0.2.7:5020"
        );
        assert_eq!(
            home_url("2001:db8::7".parse().unwrap(), 5020),
            "http://[2001:db8::7]:5020"
        );
    }
}
