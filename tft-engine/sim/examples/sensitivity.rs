//! Which unknowns change the 2-1 decision? Each uncertain number is moved
//! down and up by half; the share of 2-1 positions whose recommended plan
//! changes says which numbers the VOD data should measure first.
//! `cargo run --release -p tft-sim --example sensitivity -- dataset.json [component ...]`
use tft_sim::rollout::{Model, Plan};
use tft_sim::search::{decide_with, Kit};
use tft_sim::stage1::{play_stage1, Policy, Stage1Rules};
use tft_sim::{data, Rng, Rules};

type Tweak = Box<dyn Fn(&mut Model, &mut Rules, f64)>;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let set: tft::Dataset = serde_json::from_str(&std::fs::read_to_string(&a[0]).expect("dataset.json")).expect("dataset");
    let components: Vec<String> = a.iter().skip(1).cloned().collect();
    let base_rules = Rules::set19();
    let d = data::from_dataset(&base_rules, &set, &tft::Inventory { components: components.clone(), ..Default::default() });
    let carousels: Vec<usize> = (0..d.pool.units.len()).filter(|&i| d.pool.units[i].cost == 1 && d.pool.units[i].unlocked).collect();
    // 2-1 positions from the buying rule on real data.
    let positions: Vec<(tft_sim::Pool, tft_sim::Player)> = (0..40u64)
        .map(|i| {
            let mut pool = d.pool.clone();
            let p = play_stage1(&base_rules, &Stage1Rules::default(), &mut pool, carousels[i as usize % carousels.len()], &d.power, &d.line, &Policy::default(), &mut Rng::new(i * 977));
            (pool, p)
        })
        .collect();
    let kit = Kit { hp: 100, components: components.len() as u32, slam_strength: 0.3 };
    let decide = |model: &Model, rules: &Rules| -> Vec<(Plan, u32, bool)> {
        positions.iter().enumerate().map(|(i, (pool, p))| {
            let c = &decide_with(rules, model, pool, p, kit, &[], &d.eval, 150, i as u64)[0];
            (c.plan, c.slams, c.buy_xp)
        }).collect()
    };
    let base_model = Model::default().calibrated(&base_rules);
    let base = decide(&base_model, &base_rules);
    let count = |plan| base.iter().filter(|x| x.0 == plan).count();
    println!("Baseline over {} positions: win streak {}, lose streak {}, flexible {}", base.len(), count(Plan::WinStreak), count(Plan::LoseStreak), count(Plan::Flexible));

    let tweaks: Vec<(&str, Tweak)> = vec![
        ("gold → strength after 3-2 (per_gold)", Box::new(|m, _, f| { m.per_gold[1] *= f; m.per_gold[2] *= f; m.per_gold[3] *= f; })),
        ("carousel priority value", Box::new(|m, _, f| m.carousel *= f)),
        ("sacked board's share (sack_share)", Box::new(|m, _, f| m.sack_share = (m.sack_share * f).min(1.0))),
        ("win-chance steepness", Box::new(|m, _, f| m.steepness *= f)),
        ("opening edge carried per stage (carry)", Box::new(|m, _, f| m.carry = (m.carry * f).min(1.0))),
        ("held components' later value (item_later)", Box::new(|m, _, f| m.item_later *= f)),
        ("win-streaker's kept gold (streak_keep)", Box::new(|m, _, f| m.streak_keep = ((m.streak_keep as f64) * f).round() as u32)),
        ("streak gold [unconfirmed]", Box::new(|_, r, f| for g in &mut r.streak_gold { *g = ((*g as f64) * f).round() as u32; })),
        ("player damage [unconfirmed]", Box::new(|_, r, f| { for g in &mut r.stage_damage { *g = ((*g as f64) * f).round() as u32; } r.damage_per_unit = ((r.damage_per_unit as f64) * f).round().max(1.0) as u32; })),
    ];
    let mut rows = Vec::new();
    for (name, tweak) in &tweaks {
        let mut flips = 0;
        for f in [0.5, 1.5] {
            let (mut m, mut r) = (Model::default(), base_rules.clone());
            tweak(&mut m, &mut r, f);
            let m = m.calibrated(&r);
            flips += decide(&m, &r).iter().zip(&base).filter(|(a, b)| a.0 != b.0).count();
        }
        rows.push((flips as f64 / (2.0 * base.len() as f64), name));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("\nShare of 2-1 plans that change when the number is halved or raised by half:");
    for (share, name) in rows {
        println!("  {:>4.0}%  {name}", share * 100.0);
    }
}
