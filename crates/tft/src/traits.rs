//! Who a trait helps and how, read from its description:
//!
//! - **Teamwide**: it buffs the whole team, units without the trait too
//!   ("your team gains …");
//! - **Selfish**: only the units with the trait;
//! - **Other**: no buff to units (economy, loot, a summon, …).
//!
//! and whether its numbers are **Flat** (e.g. 22 Armor) or **%** (e.g. 25% AP).
//! Teamwide flat buffs matter most early; percentages on the trait's own
//! units grow with the units you care about late. All of it can be changed.

use crate::model::{Dataset, Trait};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Teamwide,
    Selfish,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    Flat,
    Percent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraitTags {
    pub scope: Scope,
    /// `None` when it has no numbers to speak of.
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub edited: bool,
}

/// The player's change to a trait's tags.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraitEdit {
    #[serde(default)]
    pub scope: Option<Scope>,
    #[serde(default)]
    pub value: Option<Value>,
}

const TEAM: [&str; 12] = ["your team", "your units", "your champions", "all allies", "allies gain", "team gains", "your other", "your board", "adjacent allies", "other allies", "the ally", "allies who"];
const STATS: [&str; 18] = [
    "damage", "health", "armor", "magic resist", " mr", "attack speed", "ability power", " ap", " ad", "attack damage", "durability", "mana", "shield", "heal", "omnivamp", "crit", "damage amp", "resist",
];
const ECON: [&str; 12] = ["gold", "loot", "orb", " xp", "experience", "item", "augment", "reroll", "fame", "prize", "reward", "shop"];

fn hits(text: &str, words: &[&str]) -> usize {
    words.iter().filter(|w| text.contains(*w)).count()
}

/// Read a trait's tags from its description and effects.
pub fn classify(t: &Trait) -> TraitTags {
    let effects: String = t.effects.iter().map(|(_, e)| e.as_str()).collect::<Vec<_>>().join(" / ");
    let all = format!(" {} / {} ", t.desc, effects).to_lowercase();
    let (team, stats, econ) = (hits(&all, &TEAM), hits(&all, &STATS), hits(&all, &ECON));
    let scope = if stats == 0 || (econ > 0 && econ >= stats * 2 && team == 0) {
        Scope::Other
    } else if team > 0 {
        Scope::Teamwide
    } else {
        Scope::Selfish
    };
    // Numbers in the effects: percentages against plain numbers (counts of
    // seconds, hexes, enemies and the like left out).
    let (mut pct, mut flat) = (0, 0);
    let words: Vec<&str> = effects.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        let core = w.trim_matches(|c: char| !(c.is_ascii_digit() || c == '.' || c == '%'));
        if core.is_empty() || !core.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        if core.ends_with('%') {
            pct += 1;
            continue;
        }
        let next = words.get(i + 1).map(|n| n.to_lowercase()).unwrap_or_default();
        let counts = ["second", "hex", "enem", "unit", "champion", "time", "stack", "ricochet", "richochet", "gold", "loot", "orb", "attack", "cast", "round", "star"];
        if !counts.iter().any(|c| next.starts_with(c)) {
            flat += 1;
        }
    }
    let value = match (pct, flat) {
        (0, 0) => None,
        (p, f) if p >= f => Some(Value::Percent),
        _ => Some(Value::Flat),
    };
    TraitTags { scope, value, edited: false }
}

/// Every trait's tags: read, then the player's changes on top.
pub fn apply_edits(data: &mut Dataset, edits: &BTreeMap<String, TraitEdit>) {
    for t in data.traits.values_mut() {
        let mut tags = classify(t);
        if let Some(e) = edits.get(&t.api) {
            if let Some(s) = e.scope {
                tags.scope = s;
            }
            if e.value.is_some() {
                tags.value = e.value;
            }
            tags.edited = true;
        }
        t.tags = Some(tags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(desc: &str, effects: &[(u32, &str)]) -> Trait {
        Trait { api: "T".into(), name: "T".into(), desc: desc.into(), effects: effects.iter().map(|(n, e)| (*n, e.to_string())).collect(), ..Default::default() }
    }

    #[test]
    fn real_traits_are_tagged() {
        let bodyguard = tr("While at least one Bodyguard is alive, your team gains 15 Armor and Magic Resist. Bodyguards gain more.", &[(2, "22 Armor & MR"), (4, "55 Armor & MR"), (6, "105 Armor & MR")]);
        assert_eq!(classify(&bodyguard), TraitTags { scope: Scope::Teamwide, value: Some(Value::Flat), edited: false });
        let jugg = tr("Juggernauts gain Durability, increasing based on their missing Health.", &[(2, "18% Durability to 25% Durability"), (4, "28% Durability to 35% Durability")]);
        assert_eq!((classify(&jugg).scope, classify(&jugg).value), (Scope::Selfish, Some(Value::Percent)));
        let arcanist = tr("Your team gains Ability Power, Arcanists gain more.", &[(2, "12% AP, 25% AP for Arcanists"), (4, "18% AP, 50% AP for Arcanists")]);
        assert_eq!((classify(&arcanist).scope, classify(&arcanist).value), (Scope::Teamwide, Some(Value::Percent)));
        let trick = tr("Trickshots' attacks and Abilities ricochet. Each ricochet deals a percentage of the previous bounce's damage.", &[(2, "1 richochet; 22% of previous damage"), (3, "1 richochet; 30% of previous damage")]);
        assert_eq!((classify(&trick).scope, classify(&trick).value), (Scope::Selfish, Some(Value::Percent)));
        let econ = tr("After each player combat, gain loot. Win streaks give more gold and orbs.", &[(3, "Gain 2 gold"), (5, "Gain 4 gold and an orb")]);
        assert_eq!(classify(&econ).scope, Scope::Other);
    }

    #[test]
    fn edits_replace_the_reading() {
        let mut d = Dataset::default();
        d.traits.insert("T".into(), tr("Your team gains 10 Armor.", &[(2, "10 Armor")]));
        let mut e = BTreeMap::new();
        e.insert("T".to_string(), TraitEdit { scope: Some(Scope::Selfish), value: None });
        apply_edits(&mut d, &e);
        let t = d.traits["T"].tags.clone().unwrap();
        assert_eq!((t.scope, t.value, t.edited), (Scope::Selfish, Some(Value::Flat), true));
        apply_edits(&mut d, &BTreeMap::new());
        assert_eq!(d.traits["T"].tags.clone().unwrap().scope, Scope::Teamwide);
    }
}
