//! Download tftflow's comps and rank them for an inventory, from the command
//! line: `cargo run -p tft --example tft_lines -- [OUT_DIR] [API_NAME ...]`.
//! Writes `dataset.json`, `ranked.json`, `inventory.json` and `analysis.json` to OUT_DIR when given, and prints
//! the top lines. Names starting `DA_Component_` are components; units,
//! augments and other items are told apart by the dataset.

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next();
    let mut data = tft::fetch::download().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    tft::units::apply_edits(&mut data, &Default::default());
    tft::units::rank_units(&mut data, &Default::default());
    tft::traits::apply_edits(&mut data, &Default::default());
    let mut inv = tft::Inventory::default();
    for a in args {
        if data.units.contains_key(&a) {
            inv.units.push(a);
        } else if data.augments.contains_key(&a) {
            inv.augments.push(a);
        } else if data.items.get(&a).is_some_and(|i| i.is_component()) {
            inv.components.push(a);
        } else {
            inv.items.push(a);
        }
    }
    let ranked = tft::rank(&data, &inv);
    for s in ranked.iter().take(8) {
        println!("{:>6.2}  {:>5}  {}", s.score, s.tier.label(), s.name);
    }
    if let Some(dir) = out {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("dataset.json"), serde_json::to_string(&data).unwrap()).unwrap();
        std::fs::write(dir.join("ranked.json"), serde_json::to_string(&ranked).unwrap()).unwrap();
        std::fs::write(dir.join("inventory.json"), serde_json::to_string(&inv).unwrap()).unwrap();
        let analysis = tft::packages::analyze(&data, &Default::default());
        std::fs::write(dir.join("analysis.json"), serde_json::to_string(&analysis).unwrap()).unwrap();
    }
}
