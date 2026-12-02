//! The data a line ranking works on, independent of where it came from.
//! Units, items and augments are identified by Riot's API names
//! (e.g. `DA_Vayne19`, `DA_GuinsoosRageblade`), as tftflow uses them.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// tftflow's tiers, weakest first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Tier {
    D,
    #[default]
    C,
    B,
    A,
    S,
    #[serde(rename = "S+")]
    SPlus,
    #[serde(rename = "OP")]
    Op,
}

impl Tier {
    const ALL: [Tier; 7] = [
        Tier::D,
        Tier::C,
        Tier::B,
        Tier::A,
        Tier::S,
        Tier::SPlus,
        Tier::Op,
    ];

    pub fn parse(s: &str) -> Option<Tier> {
        match s.trim().to_ascii_uppercase().as_str() {
            "D" => Some(Tier::D),
            "C" => Some(Tier::C),
            "B" => Some(Tier::B),
            "A" => Some(Tier::A),
            "S" => Some(Tier::S),
            "S+" => Some(Tier::SPlus),
            "OP" => Some(Tier::Op),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tier::D => "D",
            Tier::C => "C",
            Tier::B => "B",
            Tier::A => "A",
            Tier::S => "S",
            Tier::SPlus => "S+",
            Tier::Op => "OP",
        }
    }

    /// 0 for D up to 6 for OP.
    pub fn rank(self) -> i32 {
        self as i32
    }

    /// This tier raised by `steps`, but never above `cap`.
    pub fn raised(self, steps: i32, cap: Tier) -> Tier {
        let i = (self.rank() + steps.max(0)).min(cap.rank().max(self.rank()));
        Tier::ALL[i as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConditionKind {
    Augment,
    Item,
    /// A tftflow-specific condition (e.g. a unit unlocked); shown, never matched.
    Custom,
}

/// Something that makes a comp stronger (a strong condition, raising its tier
/// by `modifier`) or that it needs (its required condition).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    pub kind: ConditionKind,
    /// API name of the augment or item; for custom ones, a description.
    pub api: String,
    pub modifier: i32,
}

/// How a component-matrix result is labelled on the comp page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ItemLabel {
    /// Listed, without a label: acceptable.
    Ok,
    Good,
    Core,
}

/// One component and the items it builds into for this comp, best first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentRow {
    pub component: String,
    pub results: Vec<(String, ItemLabel)>,
}

/// An item build for a carry: up to three slots, each one item or a choice of
/// items (tftflow's "flex" slots).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Build {
    pub label: String,
    pub slots: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Carry {
    pub unit: String,
    /// The comp's main carry.
    pub primary: bool,
    /// Best-in-slot first.
    pub builds: Vec<Build>,
}

/// A unit on the comp's final board. Hexes are numbered 0..27, seven to a
/// row; row 0 is the front row on tftflow's board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardSlot {
    pub hex: u8,
    pub unit: String,
    pub items: Vec<String>,
}

/// One slot of an opener's formula: one of these units, or any unit of a trait.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenerSlot {
    pub units: Vec<String>,
    #[serde(default)]
    pub trait_api: Option<String>,
}

/// An early board tftflow suggests for a comp.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Opener {
    pub name: String,
    pub formula: Vec<OpenerSlot>,
    pub example: Vec<String>,
}

/// One thing that raises a comp's tier, as its page lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionEntry {
    pub kind: ConditionKind,
    /// Augment or item API name; for custom conditions `custom:<id>:<unit>`.
    pub key: String,
    pub name: String,
    pub icon: String,
    /// The unit it is for, e.g. the carry that holds an artifact.
    #[serde(default)]
    pub source: Option<String>,
}

/// Conditions that each raise the comp by `modifier` tiers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionGroup {
    pub modifier: i32,
    pub entries: Vec<ConditionEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Comp {
    /// tftflow's post id.
    pub id: u64,
    pub name: String,
    /// Full URL of the comp's page.
    pub url: String,
    pub tier: Tier,
    pub max_tier: Tier,
    /// "AD" or "AP".
    pub damage: String,
    /// E.g. "Fast 8", "3-Cost Reroll".
    pub econ: String,
    pub representative: String,
    pub required: Option<Condition>,
    pub strong: Vec<Condition>,
    /// The final board.
    pub board: Vec<String>,
    /// Every unit the comp uses, including early ones and swaps.
    pub units: Vec<String>,
    /// Every item the comp uses.
    pub items: Vec<String>,
    pub augments: Vec<String>,
    // ---- from the comp's page
    pub description: String,
    pub carries: Vec<Carry>,
    pub core_items: Vec<String>,
    pub good_items: Vec<String>,
    /// Higher priority first.
    pub components: Vec<ComponentRow>,
    #[serde(default)]
    pub board_slots: Vec<BoardSlot>,
    /// Kinds of augments to take, e.g. ["Econ", "Combat", "Combat"].
    #[serde(default)]
    pub augment_setup: Vec<String>,
    #[serde(default)]
    pub openers: Vec<Opener>,
    #[serde(default)]
    pub conditions: Vec<ConditionGroup>,
    /// tftflow's variations of the comp: (name, econ strategy).
    #[serde(default)]
    pub variations: Vec<(String, String)>,
    /// Traits active on the final board: (trait API name, units in it).
    #[serde(default)]
    pub traits: Vec<(String, u32)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    pub api: String,
    pub name: String,
    pub cost: u8,
    pub icon: String,
    /// Trait API names.
    pub traits: Vec<String>,
    /// Readable role, e.g. "Attack Marksman".
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub stats: UnitStats,
    #[serde(default)]
    pub ability: Option<Ability>,
    /// How to unlock it, for units that must be unlocked.
    #[serde(default)]
    pub unlock: Option<Unlock>,
    /// What kind of unit it is (see `units`).
    #[serde(default)]
    pub profile: Option<crate::units::Profile>,
    /// Strength per 90 mana, tier and utility (see `units::rank_units`).
    #[serde(default)]
    pub power: Option<crate::units::Power>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UnitStats {
    pub hp: f64,
    pub mana: f64,
    pub initial_mana: f64,
    pub damage: f64,
    pub attack_speed: f64,
    pub range: f64,
    pub armor: f64,
    pub magic_resist: f64,
    pub crit_chance: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ability {
    pub name: String,
    /// Plain text, with stat icons written as their short names (AD, AP, ...).
    pub text: String,
    pub icon: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Unlock {
    /// Player level needed, if any.
    pub level: Option<u32>,
    /// The conditions, as plain text.
    pub text: Vec<String>,
    /// Units (and star level), items and traits the conditions name.
    pub units: Vec<(String, u32)>,
    pub items: Vec<String>,
    pub traits: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Trait {
    pub api: String,
    pub name: String,
    pub icon: String,
    /// Unit counts at which it becomes active, lowest first.
    pub breakpoints: Vec<u32>,
    /// The look of each breakpoint, lower case: "bronze", "silver", "gold",
    /// "prismatic" or "unique".
    #[serde(default)]
    pub styles: Vec<String>,
    /// What it does, as plain text.
    #[serde(default)]
    pub desc: String,
    /// The effect at each breakpoint: (units, text).
    #[serde(default)]
    pub effects: Vec<(u32, String)>,
    /// Who it helps and how (see `traits`).
    #[serde(default)]
    pub tags: Option<crate::traits::TraitTags>,
}

impl Trait {
    /// A trait of one unit only (always active, no synergy).
    pub fn is_unique(&self) -> bool {
        self.breakpoints.first().is_none_or(|&b| b <= 1)
    }

    /// How many breakpoints `n` units reach.
    pub fn reached(&self, n: u32) -> usize {
        self.breakpoints.iter().filter(|&&b| n >= b).count()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub api: String,
    pub name: String,
    pub icon: String,
    /// The two components it is made from; empty for components, artifacts,
    /// emblems that cannot be crafted and the like.
    pub recipe: Vec<String>,
}

impl Item {
    pub fn is_component(&self) -> bool {
        self.api.contains("_Component_")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Augment {
    pub api: String,
    pub name: String,
    pub icon: String,
}

/// Everything for one set, as downloaded.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Dataset {
    /// tftflow's name for the set, e.g. "TFTSet19".
    pub set: String,
    /// Unix seconds.
    pub fetched_at: i64,
    pub comps: Vec<Comp>,
    pub units: BTreeMap<String, Unit>,
    pub items: BTreeMap<String, Item>,
    pub augments: BTreeMap<String, Augment>,
    #[serde(default)]
    pub traits: BTreeMap<String, Trait>,
}

impl Dataset {
    /// The completed item two components make, if any.
    pub fn combine(&self, a: &str, b: &str) -> Option<&Item> {
        self.items.values().find(|i| {
            i.recipe.len() == 2
                && ((i.recipe[0] == a && i.recipe[1] == b)
                    || (i.recipe[0] == b && i.recipe[1] == a))
        })
    }

    pub fn components(&self) -> impl Iterator<Item = &Item> {
        self.items.values().filter(|i| i.is_component())
    }

    pub fn item_name<'a>(&'a self, api: &'a str) -> &'a str {
        self.items.get(api).map(|i| i.name.as_str()).unwrap_or(api)
    }

    pub fn unit_name<'a>(&'a self, api: &'a str) -> &'a str {
        self.units.get(api).map(|u| u.name.as_str()).unwrap_or(api)
    }

    pub fn augment_name<'a>(&'a self, api: &'a str) -> &'a str {
        self.augments
            .get(api)
            .map(|a| a.name.as_str())
            .unwrap_or(api)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_raise_up_to_the_cap() {
        assert_eq!(Tier::B.raised(1, Tier::S), Tier::A);
        assert_eq!(Tier::B.raised(5, Tier::S), Tier::S);
        assert_eq!(Tier::B.raised(0, Tier::S), Tier::B);
        // A cap below the base tier never lowers it.
        assert_eq!(Tier::A.raised(2, Tier::B), Tier::A);
        assert_eq!(Tier::parse("s+"), Some(Tier::SPlus));
        assert_eq!(Tier::parse("OP").map(Tier::label), Some("OP"));
        assert!(Tier::C < Tier::B);
    }
}
