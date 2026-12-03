//! The launcher of image-desk: a window that installs ComfyUI and starts it, and will install the
//! models and the server. It keeps where the desk is installed and how the window looks.

pub mod comfyui;
pub mod folder;
pub mod logging;
pub mod settings;
pub mod ui;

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
    ui::run(ui::Places::of_this_user(), std::rc::Rc::new(comfyui::Real));
    tracing::info!("the window closed");
}
