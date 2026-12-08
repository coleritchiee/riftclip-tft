//! The engine's stage 1 against the buying rule, on the same openings.
//! `cargo run --release -p tft-sim --example bench -- dataset.json [component ...]`
use tft_sim::rollout::Model;
use tft_sim::search::Stage1Ctx;
use tft_sim::stage1::{Policy, Stage1Rules};
use tft_sim::{data, Rules};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let set: tft::Dataset = serde_json::from_str(&std::fs::read_to_string(&a[0]).expect("dataset.json")).expect("dataset");
    let components: Vec<String> = a.iter().skip(1).cloned().collect();
    let rules = Rules::set19();
    let d = data::from_dataset(&rules, &set, &tft::Inventory { components: components.clone(), ..Default::default() });
    let model = Model::default().calibrated(&rules);
    let s1 = Stage1Rules::default();
    let carousels: Vec<usize> = (0..d.pool.units.len()).filter(|&i| d.pool.units[i].cost == 1 && d.pool.units[i].unlocked).collect();
    for (name, policy) in [("default rule", Policy::default()), ("tuned rule", Policy { buy_at: 1.5, keep: 0, line_weight: 0.5, ..Policy::default() })] {
        let ctx = Stage1Ctx { rules: &rules, s1: &s1, model: &model, ev: &d.eval, line: &d.line, policy: &policy, components: components.len() as u32 };
        let t = std::time::Instant::now();
        let (rule, engine) = tft_sim::tune::bench_engine(&ctx, &d.pool, &carousels, 120, 30, 7);
        println!("{name}: rule {rule:.3}, engine {engine:.3} ({:+.3}) over 120 openings, {} ms", engine - rule, t.elapsed().as_millis());
    }
}
