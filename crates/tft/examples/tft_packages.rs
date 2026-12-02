//! Print the packages, feeders and pivots generated from tftflow's comps:
//! `cargo run -p tft --example tft_packages -- [DATASET_JSON]` (downloads
//! when no saved dataset is given).

fn main() {
    let data: tft::Dataset = match std::env::args().nth(1) {
        Some(f) => serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap(),
        None => tft::fetch::download().unwrap(),
    };
    let a = tft::packages::analyze(&data, &Default::default());
    let names = |units: &[String]| units.iter().map(|u| data.unit_name(u).to_string()).collect::<Vec<_>>().join(", ");
    let comp = |id: &u64| data.comps.iter().find(|c| c.id == *id).map(|c| c.name.clone()).unwrap_or_default();
    println!("{} packages", a.packages.len());
    for p in &a.packages {
        println!("  w{} {:<28} [{}]  in {} comp(s): {}", p.width, p.name, names(&p.units), p.comps.len(), p.comps.iter().map(comp).collect::<Vec<_>>().join(", "));
    }
    println!("\n{} feeders", a.feeders.len());
    for f in &a.feeders {
        println!("  {:?} w{} {:<26} [{}] -> {}", f.source, f.width, f.name, names(&f.units), f.leads_to.iter().map(comp).collect::<Vec<_>>().join(", "));
    }
    println!("\npivots");
    for c in &data.comps {
        let p: Vec<String> = a.pivots[&c.id].iter().take(4).map(|p| format!("{} ({})", comp(&p.comp), p.packages.len())).collect();
        println!("  {:<28} {} packages -> {}", c.name, a.comp_packages[&c.id].len(), p.join(", "));
    }
}
