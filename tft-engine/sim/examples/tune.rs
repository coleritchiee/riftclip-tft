//! Tune the stage 1 buying rule on real set data.
//! `cargo run --release -p tft-sim --example tune -- dataset.json [component ...]`
use tft_sim::rollout::Model;
use tft_sim::stage1::{Policy, Stage1Rules};
use tft_sim::tune::{score_policy, tune_policy};
use tft_sim::{data, Rules};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let set: tft::Dataset = serde_json::from_str(&std::fs::read_to_string(&a[0]).expect("dataset.json")).expect("dataset");
    let components: Vec<String> = a.iter().skip(1).cloned().collect();
    let rules = Rules::set19();
    let d = data::from_dataset(&rules, &set, &tft::Inventory { components: components.clone(), ..Default::default() });
    let model = Model::default().calibrated(&rules);
    let s1 = Stage1Rules::default();
    // Carousels: every unlocked 1-cost in turn.
    let carousels: Vec<usize> = (0..d.pool.units.len()).filter(|&i| d.pool.units[i].cost == 1 && d.pool.units[i].unlocked).collect();
    let n = 300;
    let base = score_policy(&rules, &s1, &model, &d.pool, &carousels, &d.eval, &d.line, &Policy::default(), components.len() as u32, n, 1);
    let t = std::time::Instant::now();
    let ranked = tune_policy(&rules, &s1, &model, &d.pool, &carousels, &d.eval, &d.line, components.len() as u32, n, 1);
    println!("Current rule: {base:.3}  ({n} openings per setting, {} settings in {} ms)", ranked.len(), t.elapsed().as_millis());
    for (p, v) in ranked.iter().take(6) {
        println!("  buy at {:.1}, keep {:>2} gold, line weight {:.1}: {v:.3} ({:+.3})", p.buy_at, p.keep, p.line_weight, v - base);
    }
    let worst = ranked.last().unwrap();
    println!("  … worst: buy at {:.1}, keep {}, line weight {:.1}: {:.3}", worst.0.buy_at, worst.0.keep, worst.0.line_weight, worst.1);
}
