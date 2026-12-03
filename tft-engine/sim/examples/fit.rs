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
    let power = |api: &str| d.pool.index(api).map_or(1.0, |i| d.power[i]);

    let games: Vec<&tft::streamers::VodGame> = store.vods.iter().flat_map(|r| r.games.iter()).collect();
    let mut obs = Vec::new();
    for g in &games {
        if g.opener_units.is_empty() {
            continue;
        }
        // Stars aren't read from the trait panel: 1★, best units up to 4.
        let mut p: Vec<f64> = g.opener_units.iter().map(|u| power(u)).collect();
        p.sort_by(|x, y| y.total_cmp(x));
        let strength = p.iter().take(4).sum::<f64>() / d.typical;
        for &(stage, _, won) in g.rounds.iter().filter(|r| r.0 == 2) {
            let _ = stage;
            obs.push(RoundObs { strength, won });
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
    let model = model.calibrated(&rules);

    let placed: Vec<(Option<&str>, u32)> = games.iter().filter_map(|g| Some((g.streak.as_deref(), g.placement?))).collect();
    let real = placements_by_streak(&placed);
    let typical = Start { gold: 10, hp: 100, level: 3, strength: 1.0, components: 2 };
    let f = |p| evaluate(&rules, &model, typical, p, 2000, 1);
    println!("\nPlacement by early streak    real (games)      forecast, typical opening");
    println!("  win streak                {:>5.2} ({:>3})       {:.2}", real.win.1, real.win.0, f(Plan::WinStreak));
    println!("  loss streak               {:>5.2} ({:>3})       {:.2}", real.loss.1, real.loss.0, f(Plan::LoseStreak));
    println!("  mixed                     {:>5.2} ({:>3})       {:.2}", real.mixed.1, real.mixed.0, f(Plan::Flexible));
    println!("\n(Pros' games: they convert positions better than most, so real placements run better than a typical player's.)");
}
