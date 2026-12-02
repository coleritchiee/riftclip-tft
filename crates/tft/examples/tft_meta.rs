//! Print the ladder report (and one comp's data) for a saved dataset and pool:
//! `cargo run -p tft --example tft_meta -- dataset.json explorer.json [comp id]`
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let data: tft::Dataset = serde_json::from_str(&std::fs::read_to_string(&a[0]).unwrap()).unwrap();
    let mut pool: Vec<tft::history::TftGame> = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    pool.iter_mut().for_each(|g| tft::history::resolve(g, &data));
    let r = tft::meta::report(&pool, &data, Some("all"));
    let comp = a.get(2).and_then(|c| c.parse().ok()).or_else(|| r.comps.iter().max_by_key(|c| c.est.n).map(|c| c.comp));
    let cd = comp.and_then(|c| tft::meta::comp_data(&pool, &data, c, Some("all")));
    println!("{}", serde_json::json!({ "report": r, "comp": cd }));
}
