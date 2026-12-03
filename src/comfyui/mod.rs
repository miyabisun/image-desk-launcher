//! ComfyUI in the install folder: installed from pinned archives and locks by uv, started and
//! stopped, watched while it runs, and removed. The window asks for these of a `Machine`
//! (`crate::machine`), whose threads tell it what happens through `Event`s.

pub mod install;
pub mod lines;
pub mod phase;
pub mod pins;
pub mod plan;
pub mod process;
pub mod run;
pub mod unpack;
