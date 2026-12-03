//! The models of the catalogs in the install folder: what each needs and what the models folder
//! holds of it (`shelf`, `plan`), its files fetched from their publishers, resumed and checked
//! (`download`), those fetched one after another as the window asks (`queue`), and the catalogs
//! added to the built-in one (`catalogs`).

pub mod catalogs;
pub mod download;
pub mod plan;
pub mod queue;
pub mod shelf;
