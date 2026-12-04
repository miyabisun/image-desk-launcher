//! The launcher of image-desk: a window that installs ComfyUI and starts it, fetches the models of
//! the catalogs, starts the server, and updates itself and the server from the releases. It keeps
//! where the desk is installed, the catalogs added and how the window looks.

pub mod child;
pub mod comfyui;
pub mod disk;
pub mod fetch;
pub mod folder;
pub mod logging;
pub mod machine;
pub mod models;
pub mod server;
pub mod settings;
#[cfg(test)]
mod testing;
pub mod ui;
pub mod update;

/// Opens the window, with the settings kept in this user's places, logging what it does and
/// every panic to this user's log.
pub fn run() {
    let log = logging::of_this_user();
    if let Err(why) = logging::init(&log) {
        eprintln!("image-desk-launcher: the log cannot be written: {why}");
    }
    tracing::info!(
        "{} {} starts",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION")
    );
    ui::run(ui::Places::of_this_user(), std::rc::Rc::new(machine::Real));
    tracing::info!("the window closed");
}
