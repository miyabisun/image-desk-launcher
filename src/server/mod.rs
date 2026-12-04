//! The image-desk server as the launcher keeps it: the settings it writes for it (`settings`),
//! how it is started beside the launcher (`launch`), where it stands as the window shows it
//! (`phase`), and the lamps and the first actions at the top of the window (`board`).

pub mod board;
pub mod launch;
pub mod options;
pub mod phase;
pub mod settings;
