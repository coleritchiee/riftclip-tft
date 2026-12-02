//! Teamfight Tactics lines: comps from tftflow.com, and ranking them against
//! what the player says they have (components, items, units, augments),
//! entered by hand. Nothing here reads the game.
//!
//! Everything outside the `client` feature is pure and platform-neutral so it
//! can be unit tested anywhere.

pub mod model;
pub mod rank;
pub mod tftflow;

#[cfg(feature = "client")]
pub mod fetch;

pub use model::{
    Augment, Build, Carry, Comp, ComponentRow, Condition, ConditionKind, Dataset, Item, ItemLabel,
    Tier, Unit,
};
pub use rank::{rank, Inventory, LineScore, Reason};
