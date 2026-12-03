//! The launcher of image-desk: a window that will install ComfyUI, the models and the server
//! and start them. It keeps where the desk is installed and how the window looks.

pub mod folder;
pub mod settings;
pub mod ui;

/// Opens the window, with the settings kept in this user's places.
pub fn run() {
    ui::run(ui::Places::of_this_user());
}
