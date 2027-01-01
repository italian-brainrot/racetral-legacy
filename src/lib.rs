//! Reusable Racetral systems.
//!
//! The game and the standalone physics-scenario runner share these modules.
//! Keeping the scenario runner in its own binary prevents benchmark worlds from
//! becoming part of normal free-roam content or menu state.

pub mod camera;
pub mod content;
pub mod control;
pub mod fast_forward;
pub mod graphics;
pub mod input;
pub mod menu;
pub mod model;
pub mod previews;
pub mod screenshot;
pub mod softbody;
pub mod stress;
pub mod suspension;
pub mod terrain;
pub mod ui;
pub mod vehicle;

pub mod scenarios;
