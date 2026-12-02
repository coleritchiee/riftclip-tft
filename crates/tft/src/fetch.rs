//! Downloading the current set's comps from tftflow.com, cached a day.
//!
//! About 40 requests: the team-builder page, the scripts it loads until the
//! four data globals are found, the set's id and the comp pages (100 per
//! request). At most once a day unless asked, a short pause between requests.

use crate::model::Dataset;
use crate::tftflow::{self, AUGMENTS_GLOBAL, COMPS_GLOBAL, ITEMS_GLOBAL, SITE, UNITS_GLOBAL};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CACHE_FILE: &str = "tftflow.json";
const MAX_AGE: Duration = Duration::from_secs(24 * 3600);
const PAUSE: Duration = Duration::from_millis(250);

struct Http(reqwest::blocking::Client);

impl Http {
    fn new() -> Result<Self, String> {
        reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent("riftclip (personal TFT line finder)")
            .build()
            .map(Http)
            .map_err(|e| e.to_string())
    }

    fn text(&self, url: &str) -> Result<String, String> {
        std::thread::sleep(PAUSE);
        let r = self.0.get(url).send().map_err(|e| format!("{url}: {e}"))?;
        if !r.status().is_success() {
            return Err(format!("{url}: HTTP {}", r.status()));
        }
        r.text().map_err(|e| format!("{url}: {e}"))
    }
}

/// Download everything for the current set.
pub fn download() -> Result<Dataset, String> {
    let http = Http::new()?;
    let page = http.text(tftflow::BUILDER_URL)?;
    let mut scripts = tftflow::script_urls(&page);
    // The data scripts are in the page cache; look there first.
    scripts.sort_by_key(|u| !u.contains("/autoptimize/"));

    let wanted = [COMPS_GLOBAL, UNITS_GLOBAL, ITEMS_GLOBAL, AUGMENTS_GLOBAL];
    let mut found: HashMap<&str, Value> = HashMap::new();
    for url in scripts {
        if found.len() == wanted.len() {
            break;
        }
        let Ok(js) = http.text(&url) else { continue };
        for name in wanted {
            if !found.contains_key(name) {
                if let Some(v) = tftflow::extract_global(&js, name) {
                    found.insert(name, v);
                }
            }
        }
    }
    let comps_global = found
        .get(COMPS_GLOBAL)
        .ok_or("tftflow's comp data was not found on its team builder page")?;
    let mut comps = tftflow::parse_comps(comps_global);
    if comps.is_empty() {
        return Err("tftflow's comp data had no comps".into());
    }
    let mut data = Dataset {
        comps: Vec::new(),
        units: found
            .get(UNITS_GLOBAL)
            .map(tftflow::parse_units)
            .unwrap_or_default(),
        items: found
            .get(ITEMS_GLOBAL)
            .map(tftflow::parse_items)
            .unwrap_or_default(),
        augments: found
            .get(AUGMENTS_GLOBAL)
            .map(tftflow::parse_augments)
            .unwrap_or_default(),
        set: String::new(),
        fetched_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0),
    };

    // The comp pages, for builds and "When to Play". Without them the comps
    // still rank on tier, units and the items they use.
    if let Some(slug) = comps
        .iter()
        .find_map(|c| tftflow::set_slug(&c.url))
        .map(String::from)
    {
        let sets: Value =
            serde_json::from_str(&http.text(&format!("{SITE}/wp-json/wp/v2/tft_set?slug={slug}"))?)
                .map_err(|e| e.to_string())?;
        let set = sets
            .as_array()
            .and_then(|a| a.first())
            .cloned()
            .unwrap_or(Value::Null);
        data.set = set
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(&slug)
            .to_string();
        if let Some(id) = set.get("id").and_then(Value::as_u64) {
            let mut pages: HashMap<u64, String> = HashMap::new();
            for n in 1..=10 {
                let url = format!("{SITE}/wp-json/wp/v2/composition?tft_set={id}&per_page=100&page={n}&_fields=id,content");
                let Ok(text) = http.text(&url) else { break };
                let list: Vec<Value> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
                let count = list.len();
                for p in list {
                    if let (Some(id), Some(html)) = (
                        p.get("id").and_then(Value::as_u64),
                        p.pointer("/content/rendered").and_then(Value::as_str),
                    ) {
                        pages.insert(id, html.to_string());
                    }
                }
                if count < 100 {
                    break;
                }
            }
            for c in &mut comps {
                if let Some(html) = pages.get(&c.id) {
                    c.apply_page(tftflow::parse_comp_page(html));
                }
            }
        }
    }
    data.comps = comps;
    Ok(data)
}

fn read_cache(file: &Path) -> Option<Dataset> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// The dataset: from `cache_dir/tftflow.json` if fetched within a day (and
/// `refresh` is false), else downloaded again, else whatever is cached.
pub fn load(cache_dir: &Path, refresh: bool) -> Result<Dataset, String> {
    let file = cache_dir.join(CACHE_FILE);
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < MAX_AGE);
    if fresh && !refresh {
        if let Some(d) = read_cache(&file) {
            return Ok(d);
        }
    }
    match download() {
        Ok(data) => {
            let _ = std::fs::create_dir_all(cache_dir);
            if let Ok(text) = serde_json::to_string(&data) {
                let tmp = file.with_extension("part");
                if std::fs::write(&tmp, text).is_ok() {
                    let _ = std::fs::rename(&tmp, &file);
                }
            }
            Ok(data)
        }
        Err(e) => read_cache(&file).ok_or(e),
    }
}

#[cfg(test)]
mod tests {
    /// Downloads from tftflow.com: `cargo test -p tft -- --ignored live`.
    #[test]
    #[ignore]
    fn live() {
        let d = super::download().unwrap();
        println!(
            "{}: {} comps, {} units, {} items, {} augments",
            d.set,
            d.comps.len(),
            d.units.len(),
            d.items.len(),
            d.augments.len()
        );
        assert!(!d.comps.is_empty() && !d.units.is_empty() && !d.items.is_empty());
        let with_pages = d
            .comps
            .iter()
            .filter(|c| !c.carries.is_empty() && !c.components.is_empty())
            .count();
        println!("{with_pages} comps with builds and component rows");
        assert!(
            with_pages * 2 > d.comps.len(),
            "most comp pages should read"
        );
        for c in d.comps.iter().take(3) {
            println!(
                "{} {} ({}): carries {:?}, core {:?}",
                c.tier.label(),
                c.name,
                c.econ,
                c.carries.iter().map(|c| &c.unit).collect::<Vec<_>>(),
                c.core_items
            );
        }
        let empty = crate::Inventory {
            components: vec![
                "DA_Component_RecurveBow".into(),
                "DA_Component_NeedlesslyLargeRod".into(),
            ],
            ..Default::default()
        };
        for s in crate::rank(&d, &empty).iter().take(5) {
            println!("{:>6.2} {} {}", s.score, s.tier.label(), s.name);
        }
    }
}
