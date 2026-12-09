//! Feasibility experiment: egui as the first host of the native editor view.
//! The core adapter lives in `core-bridge`, which no toolkit touches.

pub mod app;
pub use core_bridge::doc;
