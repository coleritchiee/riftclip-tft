//! Ladder stats without a Riot API key, from tactics.tools' public pages
//! (robots.txt allows them; their terms set no limit on automated reading).
//! Each page carries its data as Next.js page props: comps (unit sets with
//! their games, average placement, top 4s and wins), units (with 3-star
//! results and top items), items (with the units they do best on) and
//! traits. These become a `meta::Report`, so the Comps view, the ladder
//! tiers and the line ranking work without a key. Augment stats are not in
//! the pages, so they stay empty here.
//!
//! The pages are read a few times a day at most, with Riftclip's own user
//! agent, and the source is shown wherever the numbers are.

use crate::meta::{tier_of, Est, Report, Row, PLACEMENT_SD, PRIOR_GAMES};
use crate::model::Dataset;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The pages read, by name.
pub const PAGES: [&str; 3] = ["team-compositions", "units", "trends"];
pub const BASE: &str = "https://tactics.tools/";

/// A unit's results as tactics.tools lists them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UnitStat {
    pub count: u32,
    pub place: f64,
    pub top4: f64,
    pub won: f64,
    #[serde(default, rename = "topItems")]
    pub top_items: Vec<String>,
    #[serde(default, rename = "starCount")]
    pub star_count: u32,
    #[serde(default, rename = "starPlace")]
    pub star_place: f64,
}

/// One comp (a set of units) and its results.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CompStat {
    pub units: Vec<String>,
    pub count: u32,
    pub place: f64,
    /// Counts of top 4s and wins (not shares).
    pub top4: f64,
    pub win: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemStat {
    pub item: String,
    pub count: u32,
    pub place: f64,
    pub top4: f64,
    /// Units it does best on: (unit, change in placement).
    pub top_users: Vec<(String, f64)>,
}

/// What was read from tactics.tools.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    /// "16.24" style.
    pub patch: String,
    pub previous: String,
    pub boards: u32,
    pub read_at: i64,
    pub comps: Vec<CompStat>,
    pub units: BTreeMap<String, UnitStat>,
    pub items: Vec<ItemStat>,
    /// Units on the patch before (from the trends page).
    pub units_before: BTreeMap<String, UnitStat>,
    /// Traits by level reached ("Trait__n": n is the style, 1 bronze up).
    #[serde(default)]
    pub traits: BTreeMap<String, UnitStat>,
}

/// Download the pages (a second apart), with Riftclip's user agent.
#[cfg(feature = "client")]
pub fn fetch_pages() -> Result<BTreeMap<String, String>, String> {
    let http = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("riftclip (personal TFT helper)")
        .build()
        .map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for (i, p) in PAGES.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        let r = http.get(format!("{BASE}{p}")).send().map_err(|e| format!("tactics.tools: {e}"))?;
        if !r.status().is_success() {
            return Err(format!("tactics.tools: HTTP {} for {p}", r.status()));
        }
        out.insert(p.to_string(), r.text().map_err(|e| format!("tactics.tools: {e}"))?);
    }
    Ok(out)
}

/// The Next.js page props in a page's HTML.
pub fn page_props(html: &str) -> Option<Value> {
    let start = html.find("<script id=\"__NEXT_DATA__\"")?;
    let body = &html[start..];
    let open = body.find('>')? + 1;
    let close = body[open..].find("</script>")?;
    let v: Value = serde_json::from_str(&body[open..open + close]).ok()?;
    v.pointer("/props/pageProps").cloned()
}

/// "16240" (as the pages give a patch) as "16.24".
pub fn patch_name(n: i64) -> String {
    if n >= 1000 {
        format!("{}.{}", n / 1000, (n % 1000) / 10)
    } else {
        n.to_string()
    }
}

fn units_of(v: Option<&Value>) -> BTreeMap<String, UnitStat> {
    v.and_then(|u| serde_json::from_value(u.clone()).ok()).unwrap_or_default()
}

fn comps_of(v: &Value, out: &mut Vec<CompStat>) {
    // Groups, each with its full list of unit sets and child groups.
    let Some(groups) = v.pointer("/initialData/groups").and_then(Value::as_array) else { return };
    fn take(v: &Value, out: &mut Vec<CompStat>) {
        for c in v.get("comps").and_then(Value::as_array).into_iter().flatten() {
            if let Ok(s) = serde_json::from_value::<CompStat>(c.clone()) {
                if s.count > 0 && !out.iter().any(|x| x.units == s.units) {
                    out.push(s);
                }
            }
        }
    }
    for g in groups {
        if let Some(full) = g.get("full") {
            take(full, out);
        }
        for ch in g.get("children").and_then(Value::as_array).into_iter().flatten() {
            take(ch, out);
        }
    }
}

/// Read the pages (name -> HTML) into stats.
pub fn parse(pages: &BTreeMap<String, String>, now: i64) -> Result<Stats, String> {
    let mut s = Stats { read_at: now, ..Default::default() };
    let props = |name: &str| pages.get(name).and_then(|h| page_props(h));
    if let Some(p) = props("team-compositions") {
        if let Some(n) = p.pointer("/aperture/patch/_0").and_then(Value::as_i64) {
            s.patch = patch_name(n);
        }
        comps_of(&p, &mut s.comps);
        s.boards = p.pointer("/initialData/count").and_then(Value::as_u64).unwrap_or(0) as u32;
    }
    if let Some(p) = props("units") {
        let d = p.get("statsData");
        s.units = units_of(d.and_then(|d| d.get("units")));
        s.traits = units_of(d.and_then(|d| d.get("traits")));
        s.boards = s.boards.max(d.and_then(|d| d.get("totalEntries")).and_then(Value::as_u64).unwrap_or(0) as u32);
        for it in d.and_then(|d| d.get("items")).and_then(Value::as_array).into_iter().flatten() {
            s.items.push(ItemStat {
                item: it.get("itemId").and_then(Value::as_str).unwrap_or_default().to_string(),
                count: it.get("count").and_then(Value::as_u64).unwrap_or(0) as u32,
                place: it.get("place").and_then(Value::as_f64).unwrap_or(4.5),
                top4: it.get("top4").and_then(Value::as_f64).unwrap_or(0.0),
                top_users: it
                    .get("topUsers")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|x| Some((x.get(0)?.as_str()?.to_string(), x.get(1)?.as_f64()?))).collect())
                    .unwrap_or_default(),
            });
        }
        if s.patch.is_empty() {
            if let Some(n) = p.pointer("/aperture/patch/_0").and_then(Value::as_i64) {
                s.patch = patch_name(n);
            }
        }
    }
    if let Some(p) = props("trends") {
        s.units_before = units_of(p.pointer("/pastStats/units"));
        if let Some(n) = p.get("prevPatch").and_then(Value::as_i64) {
            s.previous = patch_name(n);
        }
    }
    if s.units.is_empty() && s.comps.is_empty() {
        return Err("tactics.tools' pages had no stats in them (the site may have changed).".into());
    }
    Ok(s)
}

fn row(key: String, n: u32, avg: f64, top4: f64, win: f64, base: f64, total: u32) -> Row {
    let e = Est::from_summary(n, avg, top4, win, base);
    let se = PLACEMENT_SD / (n as f64 + PRIOR_GAMES).sqrt();
    let delta = e.shrunk - base;
    Row { key, est: e, freq: n as f64 / total.max(1) as f64, delta, z: delta / se, adj: None, adj_z: None }
}

/// The tftflow comp a unit set is closest to (as for ladder boards).
fn comp_for(units: &[String], data: &Dataset) -> Option<u64> {
    data.comps
        .iter()
        .map(|c| {
            let board: Vec<&String> = if c.board_slots.is_empty() { c.board.iter().collect() } else { c.board_slots.iter().map(|s| &s.unit).collect() };
            let hit = board.iter().filter(|u| units.contains(u)).count();
            (hit, board.len(), c.id)
        })
        .filter(|(hit, len, _)| *hit >= 4 && *hit * 2 >= *len)
        .max_by_key(|(hit, len, _)| (*hit * 100 / (*len).max(1), *hit))
        .map(|(_, _, id)| id)
}

/// The stats as a ladder report (comps, units, 3-stars, items).
pub fn report(s: &Stats, data: &Dataset) -> Report {
    // Comps: each unit set to its tftflow comp, results pooled by games.
    let mut by: BTreeMap<u64, (u32, f64, f64, f64)> = BTreeMap::new();
    for c in &s.comps {
        if let Some(id) = comp_for(&c.units, data) {
            let e = by.entry(id).or_default();
            e.0 += c.count;
            e.1 += c.place * c.count as f64;
            e.2 += c.top4;
            e.3 += c.win;
        }
    }
    let matched: u32 = by.values().map(|v| v.0).sum();
    let baseline = if matched > 0 { by.values().map(|v| v.1).sum::<f64>() / matched as f64 } else { 4.5 };
    let offset = baseline - 4.5;
    let total = s.boards.max(matched);
    let mut comps: Vec<crate::meta::CompMeta> = data
        .comps
        .iter()
        .map(|c| {
            let (n, sum, t4, w) = by.get(&c.id).copied().unwrap_or_default();
            let avg = if n > 0 { sum / n as f64 } else { baseline };
            let est = Est::from_summary(n, avg, if n > 0 { t4 / n as f64 } else { 0.0 }, if n > 0 { w / n as f64 } else { 0.0 }, baseline);
            let data_tier = tier_of(est.shrunk - offset);
            crate::meta::CompMeta {
                comp: c.id,
                est,
                play_rate: n as f64 / total.max(1) as f64,
                data_tier,
                flow_tier: c.tier,
                gap: crate::meta::tier_gap(data_tier, c.tier),
                blended: crate::meta::blend(c.tier, data_tier, &est),
                confidence: est.confidence().into(),
                ..Default::default()
            }
        })
        .collect();
    comps.sort_by(|a, b| a.est.shrunk.total_cmp(&b.est.shrunk));

    let pct = |x: f64| x / 100.0;
    let mut units: Vec<Row> = s.units.iter().filter(|(_, u)| u.count >= crate::meta::MIN_GAMES).map(|(k, u)| row(k.clone(), u.count, u.place, pct(u.top4), pct(u.won), 4.5, s.boards)).collect();
    units.sort_by(|a, b| a.delta.total_cmp(&b.delta));
    // 3-stars against the unit at any star level.
    let mut three_stars: Vec<Row> = s
        .units
        .iter()
        .filter(|(_, u)| u.star_count >= crate::meta::MIN_GAMES)
        .map(|(k, u)| row(k.clone(), u.star_count, u.star_place, 0.0, 0.0, u.place, u.count))
        .collect();
    three_stars.sort_by(|a, b| a.delta.total_cmp(&b.delta));
    let mut items: Vec<Row> = s.items.iter().filter(|i| i.count >= crate::meta::MIN_GAMES && !i.item.is_empty()).map(|i| row(i.item.clone(), i.count, i.place, pct(i.top4), 0.0, 4.5, s.boards)).collect();
    items.sort_by(|a, b| a.delta.total_cmp(&b.delta));
    let mut traits: Vec<Row> = s.traits.iter().filter(|(_, t)| t.count >= crate::meta::MIN_GAMES).map(|(k, t)| row(k.replace("__", ":"), t.count, t.place, pct(t.top4), pct(t.won), 4.5, s.boards)).collect();
    traits.sort_by(|a, b| a.delta.total_cmp(&b.delta));

    Report {
        patch: Some(s.patch.clone()).filter(|p| !p.is_empty()),
        previous: Some(s.previous.clone()).filter(|p| !p.is_empty() && *p != s.patch),
        boards: s.boards,
        matched: matched as f64 / s.boards.max(1) as f64,
        baseline,
        comps,
        augments: Vec::new(),
        units,
        three_stars,
        items,
        traits,
        source: "tactics.tools".into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Comp, Tier};

    fn page(props: serde_json::Value) -> String {
        format!("<html><head></head><body><script id=\"__NEXT_DATA__\" type=\"application/json\">{}</script></body></html>", serde_json::json!({ "props": { "pageProps": props } }))
    }

    fn pages() -> BTreeMap<String, String> {
        let comp = |units: &[&str], count: u32, place: f64| serde_json::json!({ "units": units, "spatItems": [], "extraTraits": [], "count": count, "place": place, "top4": count as f64 * 0.6, "win": count as f64 * 0.2 });
        let mut m = BTreeMap::new();
        m.insert(
            "team-compositions".into(),
            page(serde_json::json!({
                "aperture": { "patch": { "_0": 16240 }, "rankGroup": 1 },
                "initialData": { "count": 1000, "place": 4.5, "groups": [
                    { "full": { "comps": [comp(&["A", "B", "C", "D", "X"], 300, 3.6), comp(&["A", "B", "C", "D", "Y"], 100, 3.9)] }, "children": [{ "comps": [comp(&["A", "B", "C", "D", "Z"], 20, 3.0)] }] },
                    { "full": { "comps": [comp(&["E", "F", "G", "H"], 200, 5.2)] }, "children": [] }
                ] }
            })),
        );
        m.insert(
            "units".into(),
            page(serde_json::json!({ "statsData": { "totalEntries": 1000, "units": {
                "A": { "count": 420, "place": 3.7, "top4": 61.0, "won": 20.0, "topItems": ["IE"], "starCount": 40, "starPlace": 2.9 },
                "E": { "count": 200, "place": 5.2, "top4": 35.0, "won": 5.0, "topItems": [], "starCount": 0, "starPlace": 0 }
            }, "items": [{ "itemId": "IE", "count": 300, "place": 4.0, "top4": 58.0, "won": 14.0, "adjDelta": 0, "topUsers": [["A", -0.3]] }] } })),
        );
        m.insert("trends".into(), page(serde_json::json!({ "prevPatch": 16230, "currPatch": 16240, "pastStats": { "units": { "A": { "count": 100, "place": 4.4, "top4": 50.0, "won": 12.0 } } } })));
        m
    }

    #[test]
    fn pages_become_a_ladder_report() {
        assert_eq!(patch_name(16240), "16.24");
        assert!(page_props("<html>nothing</html>").is_none());
        let s = parse(&pages(), 7).unwrap();
        assert_eq!((s.patch.as_str(), s.previous.as_str(), s.boards, s.comps.len()), ("16.24", "16.23", 1000, 4));
        assert_eq!(s.units["A"].star_count, 40);
        assert_eq!(s.items[0].top_users[0].0, "A");
        assert_eq!(s.units_before["A"].count, 100);

        let comp = |id: u64, board: &[&str], tier: Tier| Comp { id, name: format!("c{id}"), tier, max_tier: tier, board: board.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let data = Dataset { comps: vec![comp(1, &["A", "B", "C", "D"], Tier::B), comp(2, &["E", "F", "G", "H"], Tier::S)], ..Default::default() };
        let r = report(&s, &data);
        assert_eq!(r.source, "tactics.tools");
        assert_eq!(r.comps[0].comp, 1);
        assert_eq!(r.comps[0].est.n, 420, "three unit sets pooled");
        assert!((r.comps[0].est.avg - (300.0 * 3.6 + 100.0 * 3.9 + 20.0 * 3.0) / 420.0).abs() < 1e-9);
        assert!(r.comps[0].gap > 0 && r.comps[1].gap < 0);
        assert!((r.comps[0].est.top4 - 0.6).abs() < 1e-9);
        assert_eq!(r.units[0].key, "A");
        assert_eq!(r.three_stars[0].key, "A");
        assert!(r.three_stars[0].delta < 0.0);
        assert_eq!(r.items[0].key, "IE");
        assert!(parse(&BTreeMap::new(), 0).is_err());
    }
}
