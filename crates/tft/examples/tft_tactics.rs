//! Read saved tactics.tools pages into a ladder report:
//! `cargo run -p tft --example tft_tactics -- dataset.json pages-dir [tactics.json to write]`
//! (the directory holds team-compositions.html, units.html, trends.html).
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let data: tft::Dataset = serde_json::from_str(&std::fs::read_to_string(&a[0]).unwrap()).unwrap();
    let pages = tft::tactics::PAGES.iter().filter_map(|p| Some((p.to_string(), std::fs::read_to_string(format!("{}/{p}.html", a[1])).ok()?))).collect();
    let s = tft::tactics::parse(&pages, 0).unwrap();
    // Optionally save the stats (as Riftclip's tftflow/tactics.json).
    if let Some(out) = a.get(2) {
        std::fs::write(out, serde_json::to_string(&s).unwrap()).unwrap();
    }
    let r = tft::tactics::report(&s, &data);
    let name = |id: u64| data.comps.iter().find(|c| c.id == id).map_or(String::new(), |c| c.name.clone());
    println!("patch {:?} boards {} matched {:.2} baseline {:.2} comps-sets {}", r.patch, r.boards, r.matched, r.baseline, s.comps.len());
    for c in r.comps.iter().filter(|c| c.est.n > 0) {
        println!("{:>28} n={:>5} avg={:.2} shrunk={:.2} ladder={:?} flow={:?}", name(c.comp), c.est.n, c.est.avg, c.est.shrunk, c.data_tier, c.flow_tier);
    }
    println!("units {} 3-stars {} items {}", r.units.len(), r.three_stars.len(), r.items.len());
    for x in r.three_stars.iter().take(3) { println!("  3* {} {:+.2} n={}", x.key, x.delta, x.est.n); }
    for x in r.items.iter().take(3) { println!("  item {} {:+.2} n={}", x.key, x.delta, x.est.n); }
}
