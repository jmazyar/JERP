//! Generic list + form screens, driven by `jerp_core::schema`.
//!
//! Every entity gets: search, status filter chips, sortable columns,
//! paging, CSV export and a slide-in editor with workflow actions.

mod cells;
mod documents;
mod drawer;
mod form;
mod history;
mod list;
mod related;

pub use cells::{cell, vid, vnum, vstr, Sums};
pub use drawer::RecordDrawer;
pub use list::{focus_effect, EntityPage};
pub use related::activity_icon;
