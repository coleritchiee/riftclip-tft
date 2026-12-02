//! The Explorer, like tactics.tools': a pool of boards (every player of the
//! matches collected from Riot's API), filtered by what they have or do not
//! have, and broken down by unit, item, trait or augment, each with its
//! average placement and its **delta**: how much better (negative) or worse
//! (positive) the boards with it placed than all the filtered boards.

use crate::history::TftGame;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Something a board has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cond {
    /// A unit, at least `stars` stars (0: any), holding `item` if given.
    Unit {
        api: String,
        #[serde(default)]
        stars: u8,
        #[serde(default)]
        item: Option<String>,
    },
    /// An item on any unit.
    Item { api: String },
    /// A trait with at least `units` units in it (0: active at all).
    Trait {
        api: String,
        #[serde(default)]
        units: u32,
    },
    Augment { api: String },
    /// At least this level.
    Level { min: u32 },
}

/// How the filtered boards are broken down.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Group {
    Units,
    /// Units at a star level ("api@stars").
    UnitStars,
    Items,
    /// Traits at the number of units in them ("api@units").
    Traits,
    Augments,
    /// The items on one unit.
    ItemsOn { unit: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Query {
    #[serde(default)]
    pub include: Vec<Cond>,
    #[serde(default)]
    pub exclude: Vec<Cond>,
    /// Only boards from this patch.
    #[serde(default)]
    pub patch: Option<String>,
    /// Rows with fewer boards are left out.
    #[serde(default)]
    pub min_count: u32,
    pub group: Group,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stat {
    pub count: u32,
    pub avg: f64,
    pub top4: f64,
    pub win: f64,
}

impl Stat {
    fn of(places: &[u32]) -> Stat {
        if places.is_empty() {
            return Stat::default();
        }
        let n = places.len() as f64;
        Stat {
            count: places.len() as u32,
            avg: places.iter().sum::<u32>() as f64 / n,
            top4: places.iter().filter(|&&p| p <= 4).count() as f64 / n,
            win: places.iter().filter(|&&p| p == 1).count() as f64 / n,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub key: String,
    #[serde(flatten)]
    pub stat: Stat,
    /// Share of the filtered boards that have it (0..1).
    pub frequency: f64,
    /// Its average placement minus the filtered boards' (negative is better).
    pub delta: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// Boards in the pool (for the patch, if one is chosen).
    pub pool: u32,
    /// The filtered boards.
    pub baseline: Stat,
    pub rows: Vec<Row>,
    /// Patches in the pool, newest first.
    pub patches: Vec<String>,
}

fn unit_key(u: &crate::history::GameUnit) -> &str {
    u.api.as_deref().unwrap_or(&u.id)
}

fn trait_key(t: &crate::history::GameTrait) -> &str {
    t.api.as_deref().unwrap_or(&t.id)
}

/// Whether a board has it.
pub fn has(g: &TftGame, c: &Cond) -> bool {
    match c {
        Cond::Unit { api, stars, item } => g.units.iter().any(|u| unit_key(u) == api && u.stars >= *stars && item.as_ref().is_none_or(|i| u.items.contains(i))),
        Cond::Item { api } => g.units.iter().any(|u| u.items.contains(api)),
        Cond::Trait { api, units } => g.traits.iter().any(|t| trait_key(t) == api && t.style > 0 && t.units >= *units),
        Cond::Augment { api } => g.augments.contains(api),
        Cond::Level { min } => g.level >= *min,
    }
}

/// The keys a board counts for in a breakdown (each once).
fn keys(g: &TftGame, group: &Group) -> BTreeSet<String> {
    match group {
        Group::Units => g.units.iter().map(|u| unit_key(u).to_string()).collect(),
        Group::UnitStars => g.units.iter().map(|u| format!("{}@{}", unit_key(u), u.stars)).collect(),
        Group::Items => g.units.iter().flat_map(|u| u.items.iter().cloned()).collect(),
        Group::Traits => g.traits.iter().filter(|t| t.style > 0).map(|t| format!("{}@{}", trait_key(t), t.units)).collect(),
        Group::Augments => g.augments.iter().cloned().collect(),
        Group::ItemsOn { unit } => g.units.iter().filter(|u| unit_key(u) == unit).flat_map(|u| u.items.iter().cloned()).collect(),
    }
}

/// Patches, newest first ("16.10" after "16.9").
pub fn patches(pool: &[TftGame]) -> Vec<String> {
    let mut p: Vec<String> = pool.iter().map(|g| g.patch.clone()).filter(|p| !p.is_empty()).collect::<BTreeSet<_>>().into_iter().collect();
    let num = |s: &str| s.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    p.sort_by_key(|b| std::cmp::Reverse(num(b)));
    p
}

/// Filter the pool and break it down.
pub fn explore(pool: &[TftGame], q: &Query) -> Answer {
    let in_patch: Vec<&TftGame> = pool.iter().filter(|g| g.placement > 0 && q.patch.as_ref().is_none_or(|p| &g.patch == p)).collect();
    let filtered: Vec<&TftGame> = in_patch.iter().copied().filter(|g| q.include.iter().all(|c| has(g, c)) && !q.exclude.iter().any(|c| has(g, c))).collect();
    let baseline = Stat::of(&filtered.iter().map(|g| g.placement).collect::<Vec<_>>());
    let mut by: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for g in &filtered {
        for k in keys(g, &q.group) {
            by.entry(k).or_default().push(g.placement);
        }
    }
    let mut rows: Vec<Row> = by
        .into_iter()
        .filter(|(_, p)| p.len() as u32 >= q.min_count.max(1))
        .map(|(key, places)| {
            let stat = Stat::of(&places);
            Row { key, frequency: if baseline.count > 0 { stat.count as f64 / baseline.count as f64 } else { 0.0 }, delta: stat.avg - baseline.avg, stat }
        })
        .collect();
    rows.sort_by(|a, b| b.stat.count.cmp(&a.stat.count).then_with(|| a.delta.total_cmp(&b.delta)));
    Answer { pool: in_patch.len() as u32, baseline, rows, patches: patches(pool) }
}

/// Add boards whose match is not in the pool yet; returns how many matches were new.
pub fn add_matches(pool: &mut Vec<TftGame>, boards: Vec<TftGame>) -> usize {
    let known: BTreeSet<String> = pool.iter().map(|g| g.id.clone()).collect();
    let new: Vec<TftGame> = boards.into_iter().filter(|g| !known.contains(&g.id)).collect();
    let matches = new.iter().map(|g| g.id.clone()).collect::<BTreeSet<_>>().len();
    pool.extend(new);
    matches
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{GameTrait, GameUnit};

    fn board(id: &str, place: u32, units: &[(&str, u8, &[&str])], traits: &[(&str, u32)], augments: &[&str], patch: &str) -> TftGame {
        TftGame {
            id: id.into(),
            placement: place,
            level: 8,
            patch: patch.into(),
            units: units.iter().map(|(u, s, i)| GameUnit { id: u.to_string(), api: Some(u.to_string()), stars: *s, items: i.iter().map(|x| x.to_string()).collect() }).collect(),
            traits: traits.iter().map(|(t, n)| GameTrait { id: t.to_string(), api: Some(t.to_string()), units: *n, style: 1 }).collect(),
            augments: augments.iter().map(|x| x.to_string()).collect(),
            ..Default::default()
        }
    }

    /// Vayne boards with Guinsoo place better than without.
    fn pool() -> Vec<TftGame> {
        vec![
            board("m1", 1, &[("Vayne", 2, &["Guinsoo", "IE"]), ("Zac", 2, &[])], &[("Trickshot", 4)], &["Slammin"], "16.3"),
            board("m1", 3, &[("Vayne", 2, &["Guinsoo"]), ("Olaf", 1, &[])], &[("Trickshot", 2)], &[], "16.3"),
            board("m1", 6, &[("Vayne", 1, &["IE"])], &[("Trickshot", 2)], &["Slammin"], "16.3"),
            board("m1", 8, &[("Zac", 3, &["Warmog"])], &[], &[], "16.3"),
            board("m2", 2, &[("Vayne", 3, &["Guinsoo"])], &[("Trickshot", 4)], &[], "16.2"),
        ]
    }

    fn q(include: Vec<Cond>, group: Group) -> Query {
        Query { include, exclude: vec![], patch: Some("16.3".into()), min_count: 1, group }
    }

    #[test]
    fn breakdown_and_delta() {
        let p = pool();
        let a = explore(&p, &q(vec![], Group::Units));
        assert_eq!((a.pool, a.baseline.count, a.baseline.avg), (4, 4, 4.5));
        let vayne = a.rows.iter().find(|r| r.key == "Vayne").unwrap();
        assert_eq!(vayne.stat.count, 3);
        assert!((vayne.frequency - 0.75).abs() < 1e-9);
        assert!((vayne.delta - (10.0 / 3.0 - 4.5)).abs() < 1e-9, "better than the baseline: negative");
        assert_eq!(a.patches, vec!["16.3", "16.2"]);
    }

    #[test]
    fn delta_of_an_item_on_a_unit() {
        // Of the Vayne boards (avg 3.33), Guinsoo on her places 2.0: delta -1.33.
        let a = explore(&pool(), &q(vec![Cond::Unit { api: "Vayne".into(), stars: 0, item: None }], Group::ItemsOn { unit: "Vayne".into() }));
        assert_eq!(a.baseline.count, 3);
        let g = a.rows.iter().find(|r| r.key == "Guinsoo").unwrap();
        assert_eq!((g.stat.count, g.stat.avg), (2, 2.0));
        assert!((g.delta + 4.0 / 3.0).abs() < 1e-9);
        assert!((g.stat.top4 - 1.0).abs() < 1e-9 && (g.stat.win - 0.5).abs() < 1e-9);
    }

    #[test]
    fn include_exclude_and_conditions() {
        let p = pool();
        let mut query = q(vec![Cond::Unit { api: "Vayne".into(), stars: 2, item: Some("Guinsoo".into()) }], Group::Augments);
        assert_eq!(explore(&p, &query).baseline.count, 2);
        query.exclude = vec![Cond::Augment { api: "Slammin".into() }];
        assert_eq!(explore(&p, &query).baseline.count, 1);
        query.include = vec![Cond::Trait { api: "Trickshot".into(), units: 4 }];
        query.exclude = vec![];
        assert_eq!(explore(&p, &query).baseline.count, 1);
        query.patch = None;
        assert_eq!(explore(&p, &query).baseline.count, 2, "all patches");
        assert!(has(&p[0], &Cond::Level { min: 8 }) && !has(&p[0], &Cond::Level { min: 9 }));
        let traits = explore(&p, &q(vec![], Group::Traits));
        assert!(traits.rows.iter().any(|r| r.key == "Trickshot@4"));
        let stars = explore(&p, &q(vec![], Group::UnitStars));
        assert!(stars.rows.iter().any(|r| r.key == "Zac@3"));
        let min = Query { min_count: 3, ..q(vec![], Group::Units) };
        assert!(explore(&p, &min).rows.iter().all(|r| r.stat.count >= 3));
    }

    #[test]
    fn matches_are_added_once() {
        let mut p = Vec::new();
        assert_eq!(add_matches(&mut p, pool()), 2);
        assert_eq!(add_matches(&mut p, pool()), 0);
        assert_eq!(p.len(), 5);
    }

    #[test]
    fn queries_from_the_window_parse() {
        let json = r#"{"include":[{"kind":"unit","api":"Vayne","item":"Guinsoo"}],"exclude":[{"kind":"augment","api":"Slammin"}],"group":{"kind":"items_on","unit":"Vayne"}}"#;
        let q: Query = serde_json::from_str(json).unwrap();
        assert_eq!(q.include[0], Cond::Unit { api: "Vayne".into(), stars: 0, item: Some("Guinsoo".into()) });
        assert_eq!(q.group, Group::ItemsOn { unit: "Vayne".into() });
    }
}
