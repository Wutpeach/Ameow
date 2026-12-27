//! Presentation only. Coordinates are relative to the resting 200px Full surface.
pub(crate) mod art;
mod state;

pub use art::{CatArt, cat_element, tool_element};
pub use state::{CAT_SIZE, CatPose, CornerPresentation, Target};
