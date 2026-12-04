//! The server as the launcher starts it: the executable beside the launcher, answering on this
//! machine alone (so that Windows asks nothing of its firewall) unless the settings open it to
//! the other machines of the home, with the switches the launcher's
//! settings keep, its output kept in `logs/server.log` of the install folder. It is given no
//! settings file nor state directory: it reads its own default ones, which the launcher writes
//! its settings into, so that the pictures and their history stay where they are when the
//! install folder changes.

use std::path::Path;

use image_desk_config::env;

use crate::{
    child::{Exit, Launch, Run},
    settings::Settings,
};

/// The address the server the launcher starts listens on: this machine alone, and where it is
/// asked and opened.
pub const HOST: &str = "127.0.0.1";

/// The address a server open to the other machines of the home listens on: every interface.
pub const EVERYWHERE: &str = "0.0.0.0";

/// The address the server answers on at `port`.
#[must_use]
pub fn url(port: u16) -> String {
    format!("http://{HOST}:{port}")
}

/// The server at `program`, started in the install folder `root` whose logs are in `logs`, as
/// `settings` say.
#[must_use]
pub fn launch(program: &Path, root: &Path, logs: &Path, settings: &Settings) -> Launch {
    let switch = |on: bool| if on { "on" } else { "off" };
    let url = url(settings.server_port);
    Launch {
        run: Run {
            program: program.to_path_buf(),
            args: Vec::new(),
            dir: root.to_path_buf(),
            env: [
                (
                    env::HOST,
                    if settings.open_to_lan {
                        EVERYWHERE
                    } else {
                        HOST
                    }
                    .to_owned(),
                ),
                (env::PORT, settings.server_port.to_string()),
                (
                    env::RESTRICTED_CATEGORIES,
                    switch(settings.restricted_categories).to_owned(),
                ),
            ]
            .into_iter()
            // the server hands pictures on to video-desk at the address it is given, and is
            // given none while video-desk is off
            .chain(
                settings
                    .video_desk_url
                    .clone()
                    .filter(|_| settings.video_desk)
                    .map(|address| (env::VIDEO_DESK, address)),
            )
            .map(|(key, value)| (key.into(), value.into()))
            .collect(),
        },
        probe: format!("{url}/healthz"),
        url,
        log: logs.join("server.log"),
        folders: Vec::new(),
        files: Vec::new(),
    }
}

/// What is said of how the server on `port` ended: why, when it says, in words for the user.
#[must_use]
pub fn ended(exit: &Exit, port: u16) -> String {
    // the address is taken: EADDRINUSE on Linux (98) and macOS (48), WSAEADDRINUSE on Windows
    let taken = exit.last.as_deref().is_some_and(|last| {
        last.contains(&format!(":{port}:"))
            && ["(os error 98)", "(os error 48)", "(os error 10048)"]
                .iter()
                .any(|code| last.contains(code))
    });
    match &exit.last {
        // the way out: another port, chosen in the settings
        _ if taken => format!(
            "ポート {port} は別のプログラムが使っています（{}）。［設定］で別のポートにできます",
            exit.how
        ),
        Some(last) => format!("{}: {last}", exit.how),
        None => exit.how.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, path::PathBuf};

    use super::*;

    fn env_of(launch: &Launch) -> Vec<(String, String)> {
        launch
            .run
            .env
            .iter()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn the_server_answers_on_this_machine_alone_with_the_switches_of_the_settings() {
        let (program, root) = (
            PathBuf::from("/opt/desk/image-desk"),
            PathBuf::from("/data/desk"),
        );
        let launch = launch(&program, &root, &root.join("logs"), &Settings::default());
        assert_eq!(launch.run.program, program);
        assert_eq!(
            launch.run.args,
            Vec::<OsString>::new(),
            "its own settings and state"
        );
        assert_eq!(launch.run.dir, root);
        assert_eq!(
            env_of(&launch),
            [
                ("HOST", "127.0.0.1"),
                ("PORT", "5020"),
                ("IMAGE_DESK_RESTRICTED_CATEGORIES", "on"),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
        );
        assert_eq!(launch.url, "http://127.0.0.1:5020");
        assert_eq!(launch.probe, "http://127.0.0.1:5020/healthz");
        assert_eq!(launch.log, root.join("logs").join("server.log"));
        assert!(launch.folders.is_empty() && launch.files.is_empty());

        let other = Settings {
            server_port: 5937,
            restricted_categories: false,
            video_desk: true,
            video_desk_url: Some("http://192.0.2.1:5018".to_owned()),
            ..Settings::default()
        };
        let launch = super::launch(&program, &root, &root.join("logs"), &other);
        assert_eq!(
            env_of(&launch)[1..],
            [
                ("PORT", "5937"),
                ("IMAGE_DESK_RESTRICTED_CATEGORIES", "off"),
                ("IMAGE_DESK_VIDEO_DESK", "http://192.0.2.1:5018"),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
        );
        assert_eq!(launch.url, "http://127.0.0.1:5937");
        // its address is kept while it is off, and not handed to the server
        let off = Settings {
            video_desk: false,
            ..other
        };
        let launch = super::launch(&program, &root, &root.join("logs"), &off);
        assert!(
            env_of(&launch)
                .iter()
                .all(|(key, _)| key != "IMAGE_DESK_VIDEO_DESK"),
            "{:?}",
            env_of(&launch)
        );
    }

    #[test]
    fn a_server_open_to_the_home_listens_on_every_interface_and_is_asked_on_this_machine() {
        let (program, root) = (
            PathBuf::from("/opt/desk/image-desk"),
            PathBuf::from("/data/desk"),
        );
        let open = Settings {
            open_to_lan: true,
            ..Settings::default()
        };
        let launch = launch(&program, &root, &root.join("logs"), &open);
        assert_eq!(
            env_of(&launch)[0],
            ("HOST".to_owned(), "0.0.0.0".to_owned())
        );
        assert_eq!(
            launch.url, "http://127.0.0.1:5020",
            "opened on this machine"
        );
        assert_eq!(launch.probe, "http://127.0.0.1:5020/healthz");
    }

    fn exit(how: &str, last: Option<&str>) -> Exit {
        Exit {
            how: how.to_owned(),
            last: last.map(str::to_owned),
        }
    }

    #[test]
    fn a_port_taken_by_another_program_is_said_so() {
        for last in [
            "image-desk: 127.0.0.1:5020: Address already in use (os error 98)",
            "image-desk: 127.0.0.1:5020: 通常、各ソケット アドレスに対してプロトコル、ネットワーク アドレス、またはポートのどれか 1 つのみを使用できます。 (os error 10048)",
        ] {
            assert_eq!(
                ended(&exit("終了コード 1", Some(last)), 5020),
                "ポート 5020 は別のプログラムが使っています（終了コード 1）。［設定］で別のポートにできます"
            );
        }
    }

    #[test]
    fn another_end_is_said_with_what_the_server_wrote_last() {
        assert_eq!(
            ended(
                &exit(
                    "終了コード 1",
                    Some("image-desk: /data/config.yaml: unknown field `x`")
                ),
                5020
            ),
            "終了コード 1: image-desk: /data/config.yaml: unknown field `x`"
        );
        assert_eq!(
            ended(&exit("シグナル 9 で終了", None), 5020),
            "シグナル 9 で終了"
        );
    }
}
