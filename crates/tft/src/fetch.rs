//! Downloading the current set's comps from tftflow.com, cached a day.
//!
//! About 40 requests: the team-builder page, the scripts it loads until the
//! four data globals are found, the set's id and the comp pages (100 per
//! request). At most once a day unless asked, a short pause between requests.

use crate::model::Dataset;
use crate::tftflow::{self, AUGMENTS_GLOBAL, COMPS_GLOBAL, ITEMS_GLOBAL, SITE, TRAITS_GLOBAL, UNITS_GLOBAL};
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

    let wanted = [COMPS_GLOBAL, UNITS_GLOBAL, ITEMS_GLOBAL, AUGMENTS_GLOBAL, TRAITS_GLOBAL];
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
        traits: found.get(TRAITS_GLOBAL).map(tftflow::parse_traits).unwrap_or_default(),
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

// ---------------------------------------------------------------- images

/// Folder under the cache folder where icons are kept.
pub const IMAGE_DIR: &str = "img";

/// The file an icon is kept in: its path on tftflow.com, flattened.
pub fn image_file(cache_dir: &Path, url: &str) -> Option<std::path::PathBuf> {
    let path = url.strip_prefix(SITE)?.split('?').next()?;
    let name: String = path.trim_start_matches('/').trim_start_matches("wp-content/uploads/").replace('/', "_");
    let ok = !name.is_empty() && name.len() < 200 && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) && !name.starts_with('.');
    ok.then(|| cache_dir.join(IMAGE_DIR).join(name))
}

/// Every icon URL the dataset uses, the ones the comps show first.
fn icon_urls(data: &Dataset) -> Vec<String> {
    let mut used_items: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    let mut used_augments: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    let mut first: Vec<String> = Vec::new();
    for c in &data.comps {
        used_items.extend(c.items.iter().map(String::as_str));
        used_items.extend(c.core_items.iter().chain(c.good_items.iter()).map(String::as_str));
        used_augments.extend(c.augments.iter().map(String::as_str));
        for g in &c.conditions {
            first.extend(g.entries.iter().map(|e| e.icon.clone()));
        }
    }
    first.extend(data.units.values().map(|u| u.icon.clone()));
    first.extend(data.items.values().filter(|i| i.is_component() || used_items.contains(i.api.as_str())).map(|i| i.icon.clone()));
    first.extend(data.traits.values().map(|t| t.icon.clone()));
    first.extend(data.augments.values().filter(|a| used_augments.contains(a.api.as_str())).map(|a| a.icon.clone()));
    first.extend(data.items.values().map(|i| i.icon.clone()));
    let mut seen = std::collections::HashSet::new();
    first.into_iter().filter(|u| u.starts_with(SITE) && seen.insert(u.clone())).collect()
}

/// Icons not cached yet.
pub fn missing_images(data: &Dataset, cache_dir: &Path) -> Vec<String> {
    icon_urls(data).into_iter().filter(|u| image_file(cache_dir, u).is_some_and(|f| !f.exists())).collect()
}

/// Download the icons not cached yet, a few at a time. Returns how many were
/// saved. Already cached icons are never downloaded again.
pub fn cache_images(data: &Dataset, cache_dir: &Path) -> usize {
    let missing = missing_images(data, cache_dir);
    if missing.is_empty() {
        return 0;
    }
    let _ = std::fs::create_dir_all(cache_dir.join(IMAGE_DIR));
    let Ok(http) = Http::new() else { return 0 };
    let queue = std::sync::Mutex::new(missing.into_iter());
    let saved = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let Some(url) = queue.lock().unwrap().next() else { break };
                let Some(file) = image_file(cache_dir, &url) else { continue };
                std::thread::sleep(Duration::from_millis(100));
                let bytes = http.0.get(&url).send().ok().filter(|r| r.status().is_success()).and_then(|r| r.bytes().ok());
                if let Some(b) = bytes.filter(|b| !b.is_empty()) {
                    let tmp = file.with_extension("part");
                    if std::fs::write(&tmp, &b).is_ok() && std::fs::rename(&tmp, &file).is_ok() {
                        saved.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        }
    });
    saved.into_inner()
}

/// Point every icon that is cached at its file instead of tftflow.com.
pub fn localize(data: &mut Dataset, cache_dir: &Path) {
    let local = |url: &mut String| {
        if let Some(f) = image_file(cache_dir, url).filter(|f| f.exists()) {
            *url = f.to_string_lossy().into_owned();
        }
    };
    data.units.values_mut().for_each(|u| local(&mut u.icon));
    data.items.values_mut().for_each(|i| local(&mut i.icon));
    data.augments.values_mut().for_each(|a| local(&mut a.icon));
    data.traits.values_mut().for_each(|t| local(&mut t.icon));
    for c in &mut data.comps {
        for g in &mut c.conditions {
            g.entries.iter_mut().for_each(|e| local(&mut e.icon));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn image_files_are_flat_and_safe() {
        let dir = std::path::Path::new("/c");
        assert_eq!(
            super::image_file(dir, "https://tftflow.com/wp-content/uploads/tftImages/items/icon/t_deathblade.png?x=1"),
            Some(dir.join("img").join("tftImages_items_icon_t_deathblade.png"))
        );
        assert_eq!(super::image_file(dir, "https://elsewhere.com/a.png"), None);
        assert_eq!(super::image_file(dir, "https://tftflow.com/wp-content/uploads/../../x.png"), None);
        assert_eq!(super::image_file(dir, "https://tftflow.com/a b.png"), None);
    }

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
