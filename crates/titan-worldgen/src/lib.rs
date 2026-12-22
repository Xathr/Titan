//! Minecraft's world generation, reimplemented.
//!
//! Everything here is checked against the game itself: the tests hold values
//! produced by the real generator for the same inputs, and a result that
//! differs in the last bit is a bug. See `docs/VANILLA_TERRAIN.md`.

pub mod aquifer;
pub mod biome;
pub mod carver;
pub mod density;
pub mod endcity;
pub mod feature;
pub mod fortress;
pub mod jigsaw;
pub mod legacy_noise;
pub mod mansion;
pub mod mineshaft;
pub mod monument;
pub mod nether;
pub mod noise;
pub mod overworld;
pub mod packs;
pub mod random;
pub mod reach;
pub mod stronghold;
pub mod structure;
pub mod surface;
pub mod templates;
pub mod zoom;
