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

// ---------------------------------------------------------------- reading the shop

/// Where TFT's shop is on screen, as fractions of the screen: the left edge
/// and top of the first of the five cards, the distance from one card to the
/// next, and a card's size. The defaults fit a 16:9 screen; Settings can
/// adjust them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShopLayout {
    pub x: f32,
    pub y: f32,
    pub step: f32,
    pub width: f32,
    pub height: f32,
}

impl Default for ShopLayout {
    fn default() -> Self {
        // 1920x1080: cards at x 481 + 201.75 n, 194 wide; y 927 to 1072.
        ShopLayout { x: 0.2505, y: 0.858, step: 0.1051, width: 0.101, height: 0.134 }
    }
}

/// A rectangle as fractions of the screen: x, y, width, height.
pub type Rect = (f32, f32, f32, f32);

/// The five shop cards.
pub fn slot_rects(l: &ShopLayout) -> [Rect; 5] {
    std::array::from_fn(|i| (l.x + l.step * i as f32, l.y, l.width, l.height))
}

/// Where a card shows the unit's name: its bottom strip, left three quarters
/// (the cost is on the right).
pub fn name_rect(card: Rect) -> Rect {
    let (x, y, w, h) = card;
    (x + w * 0.04, y + h * 0.78, w * 0.72, h * 0.18)
}

fn letters(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push((prev[j] + usize::from(ca != *cb)).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The unit whose name recognised text reads as: the same letters, or (for
/// names of 5 letters or more) one or two letters off. `None` for an empty
/// card or text that is not a unit.
pub fn match_name<'a>(text: &str, units: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<&'a str> {
    let t = letters(text);
    if t.len() < 2 {
        return None;
    }
    let mut best: Option<(usize, &str)> = None;
    for (api, name) in units {
        let n = letters(name);
        if n.is_empty() {
            continue;
        }
        let d = if t == n { 0 } else { edit_distance(&t, &n) };
        let allowed = match n.len() {
            0..=3 => 0,
            4 => 1,
            5..=7 => 1,
            _ => 2,
        };
        if d <= allowed && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, api));
        }
    }
    best.map(|(_, api)| api)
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
    fn shop_geometry() {
        let r = slot_rects(&ShopLayout::default());
        assert!((r[0].0 * 1920.0 - 481.0).abs() < 1.0);
        assert!((r[4].0 * 1920.0 - 1288.0).abs() < 2.0);
        let (x, y, w, h) = name_rect(r[0]);
        assert!(x > r[0].0 && y > r[0].1 && x + w < r[0].0 + r[0].2 && y + h <= r[0].1 + r[0].3 + 1e-6);
    }

    #[test]
    fn recognised_names_match_units() {
        let units = [("DA_Vayne19", "Vayne"), ("DA_Zac19", "Zac"), ("DA_Nunu19", "Nunu & Willump"), ("DA_KSante19", "K'Sante"), ("DA_TwistedFate19", "Twisted Fate"), ("DA_Kayn19", "Kayn"), ("DA_Kayle19", "Kayle")];
        let m = |t: &str| match_name(t, units.iter().copied());
        assert_eq!(m("Vayne"), Some("DA_Vayne19"));
        assert_eq!(m(" vayne\n"), Some("DA_Vayne19"));
        assert_eq!(m("Vavne"), Some("DA_Vayne19"), "one letter misread");
        assert_eq!(m("Nunu & Willump"), Some("DA_Nunu19"));
        assert_eq!(m("Nunu&Wilump"), Some("DA_Nunu19"));
        assert_eq!(m("KSante"), Some("DA_KSante19"));
        assert_eq!(m("TwistedFate"), Some("DA_TwistedFate19"));
        assert_eq!(m("Zac"), Some("DA_Zac19"));
        assert_eq!(m("Zak"), None, "short names must match exactly");
        assert_eq!(m("Kayn"), Some("DA_Kayn19"));
        assert_eq!(m("Kayle"), Some("DA_Kayle19"), "not Kayn");
        assert_eq!(m(""), None);
        assert_eq!(m("Refresh"), None);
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
