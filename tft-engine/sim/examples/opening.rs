//! Play TFT openings on real set data and show the 2-1 decision.
//!
//! `cargo run -p tft-sim --example opening -- dataset.json [seed] [component ...]`
//! dataset.json: the `tft` crate's dataset (Riftclip's `tftflow` folder, or
//! `cargo run -p tft --example tft_lines`).
use tft_sim::rollout::{Model, Plan};
use tft_sim::search::Kit;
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
    // The 1-2 shop as a decision.
    {
        use tft_sim::search::{decide_shop, Stage1Ctx};
        let mut pool = d.pool.clone();
        let mut p = tft_sim::Player::new(&rules);
        pool.take(carousel);
        p.units.push(tft_sim::Owned { unit: carousel, stars: 1 });
        p.gold = Stage1Rules::default().start_gold;
        p.add_xp(&rules, rules.xp_per_round);
        let shop = pool.shop(&rules, p.level, &mut Rng::new(seed ^ 0xA5));
        let ctx = Stage1Ctx { rules: &rules, s1: &Stage1Rules::default(), model: &model, ev: &d.eval, line: &d.line, policy: &Policy::default(), components: components.len() as u32 };
        let t = std::time::Instant::now();
        let c = decide_shop(&ctx, &pool, &p, &shop, 0, 60, seed);
        println!("1-2 shop ({} gold): {}", p.gold, shop.iter().flatten().map(|&u| name(u)).collect::<Vec<_>>().join(", "));
        for x in c.iter().take(5) {
            let b = if x.buy.is_empty() { "buy nothing".to_string() } else { format!("buy {}", x.buy.iter().map(|&u| name(u)).collect::<Vec<_>>().join(" + ")) };
            println!("  {:<40} {:.2} ({:+.2})", b, x.placement, x.behind);
        }
        println!("  ({} options in {} ms)\n", c.len(), t.elapsed().as_millis());
    }
    let mut pool = d.pool.clone();
    let p = play_stage1(&rules, &Stage1Rules::default(), &mut pool, carousel, &d.power, &d.line, &Policy::default(), &mut Rng::new(seed));
    println!("Stage 1 (seed {seed}, carousel {}): level {} · {} gold · units: {}", name(carousel), p.level, p.gold,
        p.units.iter().map(|o| format!("{}{}", name(o.unit), "★".repeat(o.stars as usize))).collect::<Vec<_>>().join(", "));
    println!("Board strength at 2-1: {:.2} (typical 1.00)\n", board_strength(&p, &d.eval));

    let kit = Kit { hp: 100, components: components.len() as u32, slam_strength: 0.3 };
    let mut slams = data::slam_options(&set, &d, &components, &p);
    // Item effects from tactics.tools' stats, when Riftclip has them
    // (TACTICS=path/to/tftflow/tactics.json).
    if let Some(stats) = std::env::var("TACTICS").ok().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str::<tft::tactics::Stats>(&t).ok()) {
        let report = tft::tactics::report(&stats, &set);
        data::weigh_slams(&mut slams, &data::item_effects(&report));
        println!("Item effects from tactics.tools ({} boards)", stats.boards);
    }
    let item_name = |api: &str| set.items.get(api).map_or(api.to_string(), |i| i.name.clone());
    let choices = tft_sim::search::decide_with(&rules, &model, &pool, &p, kit, &slams, &d.eval, 600, seed);
    for sl in &slams {
        println!("  can make {} on {}{}", item_name(&sl.item), name(sl.holder), if sl.keeps_value { " (your lines want it)" } else { "" });
    }
    println!();
    println!("{:<12} {:>4} {:<30} {:<26} {:>6} {:>9} {:>7}", "Plan", "XP", "Slam", "Sold", "Gold", "Placement", "Behind");
    for c in choices.iter().take(10) {
        let plan = match c.plan { Plan::WinStreak => "Win streak", Plan::LoseStreak => "Lose streak", Plan::Flexible => "Flexible", Plan::PermaSack => "Perma sack" };
        let sold = if c.sold.is_empty() { "-".to_string() } else { c.sold.iter().map(|&u| name(u)).collect::<Vec<_>>().join(", ") + if c.sack { " (sack)" } else { "" } };
        let slam = if c.items.is_empty() { "hold".to_string() } else { c.items.iter().map(|i| item_name(i)).collect::<Vec<_>>().join(" + ") };
        println!("{:<12} {:>4} {:<30} {:<26} {:>6} {:>9.2} {:>+7.2}", plan, if c.buy_xp { "yes" } else { "-" }, slam, sold, c.gold, c.placement, c.behind);
    }
}
