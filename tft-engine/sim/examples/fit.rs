//! Fit the forecast on read VODs and check it against real placements.
//!
//! `cargo run -p tft-sim --example fit -- dataset.json streamers.json`
//! (both from Riftclip's `tftflow` folder once VODs have been read).
use tft_sim::fit::{fit_win_curve, placements_by_streak, RoundObs};
use tft_sim::rollout::{evaluate, Model, Plan, Start};
use tft_sim::{data, Rules};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let set: tft::Dataset = serde_json::from_str(&std::fs::read_to_string(&a[0]).expect("dataset.json")).expect("dataset");
    let store: tft::streamers::Store = serde_json::from_str(&std::fs::read_to_string(&a[1]).expect("streamers.json")).expect("streamers store");
    let rules = Rules::set19();
    let d = data::from_dataset(&rules, &set, &Default::default());

    let games: Vec<&tft::streamers::VodGame> = store.vods.iter().flat_map(|r| r.games.iter()).collect();
    let mut obs = Vec::new();
    let mut obs3 = Vec::new();
    for g in &games {
        if g.opener_units.is_empty() {
            continue;
        }
        // Stars aren't read from the trait panel: 1★, best units for level 4.
        let mut p = tft_sim::Player::new(&rules);
        p.level = 4;
        p.units = g.opener_units.iter().filter_map(|u| d.pool.index(u)).map(|unit| tft_sim::Owned { unit, stars: 1 }).collect();
        let strength = tft_sim::stage1::board_strength(&p, &d.eval);
        for &(stage, _, won) in &g.rounds {
            match stage {
                2 => obs.push(RoundObs { strength, won }),
                3 => obs3.push(RoundObs { strength, won }),
                _ => {}
            }
        }
    }
    println!("{} games read, {} stage 2 rounds with a board and a result", games.len(), obs.len());
    let mut model = Model::default();
    match fit_win_curve(&obs) {
        Some(c) => {
            println!("Stage 2 win curve: midpoint {:.2} (typical board 1.00), slope {:.2}, log loss {:.3} over {} rounds", c.mid, c.slope, c.log_loss, c.n);
            model = c.apply(model);
        }
        None => println!("Not enough stage 2 rounds to fit a win curve yet (need 20+, both wins and losses); using the placeholder."),
    }
    match tft_sim::fit::fit_carry(&obs, &obs3) {
        Some(c) => {
            println!("Opening edge carried into stage 3: {c:.2} (from {} stage 3 rounds)", obs3.len());
            model.carry = c;
        }
        None => println!("Not enough stage 3 rounds to fit how much of the opening carries yet; using the placeholder ({:.2}).", model.carry),
    }
    let model = model.calibrated(&rules);

    let placed: Vec<(Option<&str>, u32)> = games.iter().filter_map(|g| Some((g.streak.as_deref(), g.placement?))).collect();
    let real = placements_by_streak(&placed);
    let typical = Start { gold: 10, hp: 100, level: 3, strength: 1.0, components: 2 };
    let f = |p| evaluate(&rules, &model, typical, p, 2000, 1);
    println!("\nPlacement by early streak    real (games)      forecast, typical opening");
    println!("  win streak                {:>5.2} ({:>3})       {:.2}", real.win.1, real.win.0, f(Plan::WinStreak));
    println!("  loss streak               {:>5.2} ({:>3})       {:.2}", real.loss.1, real.loss.0, f(Plan::LoseStreak));
    println!("  mixed                     {:>5.2} ({:>3})       {:.2}", real.mixed.1, real.mixed.0, f(Plan::Flexible));
    // HP at 3-2 by early streak (estimated from round results and the damage rules).
    let hp = |k: &str| {
        let v: Vec<i32> = games.iter().filter(|g| g.streak.as_deref() == Some(k) && !g.rounds.is_empty()).map(|g| tft_sim::fit::estimate_hp(&rules, &g.rounds)).collect();
        if v.is_empty() { "-".to_string() } else { format!("{:.0}", v.iter().sum::<i32>() as f64 / v.len() as f64) }
    };
    println!("\nEstimated HP after stage 3-2: win streak {}, loss streak {}, mixed {}", hp("win"), hp("loss"), hp("mixed"));
    println!("\n(Pros' games: they convert positions better than most, so real placements run better than a typical player's.)");
}
