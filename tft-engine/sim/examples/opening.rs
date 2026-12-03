//! Play TFT openings on real set data and show the 2-1 decision.
//!
//! `cargo run -p tft-sim --example opening -- dataset.json [seed] [component ...]`
//! dataset.json: the `tft` crate's dataset (Riftclip's `tftflow` folder, or
//! `cargo run -p tft --example tft_lines`).
use tft_sim::rollout::{Model, Plan};
use tft_sim::search::{decide, Kit};
use tft_sim::stage1::{board_strength, play_stage1, Policy, Stage1Rules};
use tft_sim::{data, Rng, Rules};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let set: tft::Dataset = serde_json::from_str(&std::fs::read_to_string(&args[0]).expect("dataset.json")).expect("a tft dataset");
    let seed: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let components: Vec<String> = args.iter().skip(2).cloned().collect();
    let rules = Rules::set19();
    let inv = tft::Inventory { components: components.clone(), ..Default::default() };
    let d = data::from_dataset(&rules, &set, &inv);
    let model = Model::default().calibrated(&rules);
    let name = |i: usize| set.units.get(&d.pool.units[i].name).map_or(d.pool.units[i].name.clone(), |u| u.name.clone());

    // The carousel: the unlocked 1-cost the lines want most.
    let carousel = (0..d.pool.units.len()).filter(|&i| d.pool.units[i].cost == 1 && d.pool.units[i].unlocked).max_by(|&a, &b| d.line[a].total_cmp(&d.line[b])).unwrap();
    let mut pool = d.pool.clone();
    let p = play_stage1(&rules, &Stage1Rules::default(), &mut pool, carousel, &d.power, &d.line, &Policy::default(), &mut Rng::new(seed));
    println!("Stage 1 (seed {seed}, carousel {}): level {} · {} gold · units: {}", name(carousel), p.level, p.gold,
        p.units.iter().map(|o| format!("{}{}", name(o.unit), "★".repeat(o.stars as usize))).collect::<Vec<_>>().join(", "));
    println!("Board strength at 2-1: {:.2} (typical 1.00)\n", board_strength(&p, &d.power, d.typical));

    let kit = Kit { hp: 100, components: components.len() as u32, slam_strength: 0.3 };
    let choices = decide(&rules, &model, &pool, &p, kit, &d.power, d.typical, 600, seed);
    println!("{:<12} {:>4} {:>6} {:<26} {:>6} {:>9} {:>7}", "Plan", "XP", "Slams", "Sold", "Gold", "Placement", "Behind");
    for c in choices.iter().take(10) {
        let plan = match c.plan { Plan::WinStreak => "Win streak", Plan::LoseStreak => "Lose streak", Plan::Flexible => "Flexible", Plan::PermaSack => "Perma sack" };
        let sold = if c.sold.is_empty() { "-".to_string() } else { c.sold.iter().map(|&u| name(u)).collect::<Vec<_>>().join(", ") + if c.sack { " (sack)" } else { "" } };
        println!("{:<12} {:>4} {:>6} {:<26} {:>6} {:>9.2} {:>+7.2}", plan, if c.buy_xp { "yes" } else { "-" }, c.slams, sold, c.gold, c.placement, c.behind);
    }
}
