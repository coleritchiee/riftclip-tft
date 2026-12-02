//! The data a line ranking works on, independent of where it came from.
//! Units, items and augments are identified by Riot's API names
//! (e.g. `DA_Vayne19`, `DA_GuinsoosRageblade`), as tftflow uses them.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// tftflow's tiers, weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Tier {
    D,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    pub api: String,
    pub name: String,
    pub cost: u8,
    pub icon: String,
    pub traits: Vec<String>,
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
