//! Liminal Xiu's window logic, kept apart from any window so it can be tested without one:
//! where the window opens the first time ([`geometry`]), whether a kept place is still on a
//! monitor ([`geometry::restorable`]), where the place is kept per OS account ([`state`]),
//! which renderers are tried and in what order ([`backend`]), the window's title ([`title`]),
//! and what follows a frame that was not presented ([`frame`]).
//!
//! Every size and position here is in physical pixels, as the OS gives them to a
//! per-monitor-DPI-aware (v2) process; a monitor's scale factor is carried beside them.

pub mod backend;
pub mod frame;
pub mod geometry;
pub mod state;
pub mod title;

pub use backend::RenderBackend;
pub use frame::{FrameOutcome, Retry};
pub use geometry::{Frame, Observed, PlaceTracker, Rect, RevealPlan, WindowPlace, WorkArea};
pub use state::{PlaceStore, StateLocation};
