//! Teamfight Tactics lines: comps from tftflow.com, and ranking them against
//! what the player says they have (components, items, units, augments),
//! entered by hand. Nothing here reads the game.
//!
//! Everything outside the `client` feature is pure and platform-neutral so it
//! can be unit tested anywhere.

pub mod explorer;
pub mod history;
pub mod meta;
pub mod model;
pub mod packages;
pub mod plan;
pub mod rank;
pub mod review;
pub mod shop;
pub mod streamers;
pub mod tactics;
pub mod tftflow;
pub mod traits;
pub mod units;
pub mod vod;

#[cfg(feature = "client")]
pub mod fetch;
#[cfg(feature = "client")]
pub mod riot;
#[cfg(feature = "client")]
pub mod twitch;

pub use model::{
    Augment, BoardSlot, Build, Carry, Comp, ComponentRow, Condition, ConditionEntry, ConditionGroup,
    ConditionKind, Dataset, Item, ItemLabel, Opener, OpenerSlot, Tier, Trait, Unit, UnitStats, Ability, Unlock,
};
pub use rank::{rank, Inventory, LineScore, Reason};
