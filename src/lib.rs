//! Map triggers for Warcraft II: Remastered (the spec is w2r-sdk `docs/map-triggers.md`).
//!
//! - [`doc`]: the trigger document, parsed and checked.
//! - [`engine`]: the runtime that runs it, against a [`engine::Game`] so it is tested without the game.
//! - `plugin` (32-bit Windows only, like the game): the W2R Mod Loader plugin that feeds the engine
//!   the map's `TRIG` section and the game's steps.

pub mod doc;
pub mod engine;

#[cfg(all(windows, target_arch = "x86"))]
mod plugin;
