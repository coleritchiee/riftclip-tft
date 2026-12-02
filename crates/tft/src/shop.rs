//! Shop tags: the units to highlight in the shop, from any number of comps
//! and single units, with named saves the player can switch between.

use crate::model::Dataset;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One set of tags: comps (by tftflow id) and single units.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TagSet {
    #[serde(default)]
    pub comps: Vec<u64>,
    #[serde(default)]
    pub units: Vec<String>,
    /// Tag every unit a comp uses on the way, not only its final board.
    #[serde(default)]
    pub all_comp_units: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TagSave {
    pub name: String,
    #[serde(flatten)]
    pub tags: TagSet,
}

/// What is tagged now, and the player's saves.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ShopTags {
    #[serde(default, flatten)]
    pub current: TagSet,
    #[serde(default)]
    pub saves: Vec<TagSave>,
}

/// Why a unit is tagged: the comps that use it, and whether it was added on its own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tagged {
    pub comps: Vec<u64>,
    pub single: bool,
}

/// Every unit to highlight, with why.
pub fn tagged_units(data: &Dataset, tags: &TagSet) -> BTreeMap<String, Tagged> {
    let mut out: BTreeMap<String, Tagged> = BTreeMap::new();
    for id in &tags.comps {
        let Some(c) = data.comps.iter().find(|c| c.id == *id) else { continue };
        let mut units: Vec<&String> = c.board.iter().chain(c.board_slots.iter().map(|s| &s.unit)).collect();
        if tags.all_comp_units {
            units.extend(c.units.iter());
        }
        for u in units {
            // Board objects (summons and the like) are not in the shop.
            if !data.units.is_empty() && data.units.get(u).is_none_or(|x| x.cost == 0) {
                continue;
            }
            let t = out.entry(u.clone()).or_default();
            if !t.comps.contains(id) {
                t.comps.push(*id);
            }
        }
    }
    for u in &tags.units {
        out.entry(u.clone()).or_default().single = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Comp;

    #[test]
    fn units_from_comps_and_singles() {
        let data = Dataset {
            comps: vec![
                Comp { id: 1, board: vec!["A".into(), "B".into()], units: vec!["A".into(), "B".into(), "E".into()], ..Default::default() },
                Comp { id: 2, board: vec!["B".into(), "C".into()], ..Default::default() },
            ],
            ..Default::default()
        };
        let mut tags = TagSet { comps: vec![1, 2, 99], units: vec!["D".into(), "A".into()], all_comp_units: false };
        let t = tagged_units(&data, &tags);
        assert_eq!(t.keys().collect::<Vec<_>>(), vec!["A", "B", "C", "D"]);
        assert_eq!(t["B"].comps, vec![1, 2]);
        assert!(t["A"].single && t["D"].single && !t["C"].single);
        tags.all_comp_units = true;
        assert!(tagged_units(&data, &tags).contains_key("E"));
    }

    #[test]
    fn saves_round_trip_as_json() {
        let tags = ShopTags {
            current: TagSet { comps: vec![3], units: vec!["X".into()], all_comp_units: false },
            saves: vec![TagSave { name: "Reroll pool".into(), tags: TagSet { comps: vec![1, 2], units: vec![], all_comp_units: true } }],
        };
        let json = serde_json::to_string(&tags).unwrap();
        assert!(json.contains("\"name\":\"Reroll pool\""));
        assert_eq!(serde_json::from_str::<ShopTags>(&json).unwrap(), tags);
        assert_eq!(serde_json::from_str::<ShopTags>("{}").unwrap(), ShopTags::default());
    }
}
