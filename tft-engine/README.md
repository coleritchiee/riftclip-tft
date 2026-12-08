# tft-engine

A research project: a low-depth decision engine for Teamfight Tactics' opening (carousel through 2-1): stage 1 buys and sells, item slams, leveling, the board to field, and whether to win-streak, lose-streak or stay flexible in stage 2, chosen by expected placement rather than raw board strength.

It is separate from the Riftclip app. It reuses the `tft` crate (`crates/tft`) for set data, unit power, line ranking and ladder stats, and the VOD reader's data for fitting.

See [PLAN.md](PLAN.md) for the full plan: research agenda, architecture, the two learned parts, how HP is valued (and why a permanent sack must never come out ahead), build phases and risks.

Status: phase 1 (rules simulator) in progress.

- `sim/` (crate `tft-sim`):
  - `lib.rs`: the rules. Set 19 shop odds, pool and XP (confirmed); shops drawn from the shared pool (locked units excluded); buying, combining to 2★/3★, selling; income, interest, streak gold, XP and levels, player damage. Seeded random numbers, so runs reproduce.
  - `rollout.rs`: the coarse forecast from 2-1 into stage 4 for the win-streak, lose-streak and flexible plans, with knockouts placed by the lobby's elimination curve. Board strength, win chances, gold-to-strength and the end value are placeholder curves until fitted on VOD data. Includes the PLAN §4.1 test: a permanent sack must lose to every real plan in at least 95% of starts (it passes).
  - `stage1.rs`: stage 1 from the carousel through three shops, and board scoring (`Eval`): unit power × stars plus active trait levels, weighted by the trait tags (teamwide flat most, selfish less, economy little). A tunable buy rule (unit power + line value + pair bonus, mind the interest target), selling down to an interest step, and a board-strength score.
  - `search.rs`: the decisions. `decide_shop`: every set of buys from a stage 1 shop, scored by playing the rest of stage 1 and then the best stage 2 plan (about 15 ms on real data). `decide` / `decide_with`: the 2-1 decision, with the specific items your components make (`data::slam_options`: each on its best fielded holder, damage items on a carry of the matching damage type and tank items on a frontliner, plus whether your lines want it, which keeps its value later). Every combination of plan × buy XP × slam or hold × sell down to an interest step, scored by expected placement over the same sampled futures, best first with how far behind each alternative is.
  - `data.rs`: real set data in. The pool, unlocked units and each unit's opening power (cost × tier-list tier) come from the `tft` crate's dataset, and line value from its stage 1 hold plan.
  - `tune.rs`: grid search over the stage 1 buying rule's settings, by the expected placement its openings lead to (`examples/tune.rs`); the engine's own stage 1 against the rule (`examples/bench.rs`).
- `examples/sensitivity.rs`: which unknown numbers change the 2-1 decision most, which is the order to measure them from VODs (PLAN §4.3).
  - `fit.rs`: fitting on VOD data (the stage 2 win curve; how much of the opening carries into stage 3, from the stage 3 rounds; and strength per gold in stage 3, from stage 2 and 3 boards and the gold spent between them), plus an HP estimate from round results and the damage rules (until HP is read from the screen). A logistic stage 2 win curve (board strength against round results read from the streak) goes into the model, plus real placements by early streak to check the forecasts.
- Tools:
  - `cargo run -p tft-sim --example opening -- dataset.json [seed] [component ...]` plays a stage 1 on real Set 19 data and prints the ranked 2-1 options.
  - `cargo run -p tft-sim --example fit -- dataset.json streamers.json` fits on read VODs (both files from Riftclip's `tftflow` folder) and compares forecasts with real placements.
- Run the tests: `cargo test -p tft-sim` (26 tests).
- The VOD reader (crates/tft) now also reads gold, and each stage 2-3 round's result from the streak badge (`VodGame.rounds`, `VodGame.gold`): the training data. See PLAN §4.2 for what the placeholder model shows so far.
- Item slams are weighed by each item's effect on placement from tactics.tools' stats (`data::weigh_slams`; in the CLI, `TACTICS=path/to/tftflow/tactics.json`). Per-comp item effects from your own ladder collection would sharpen this further.
- Next: run the VOD reader on real Set 19 VODs (on a Windows PC), then `fit`. Still to fit once there's data: how much strength gold buys after 3-2, the carousel value, and the end-of-forecast value (needs HP: reading it is the next reader addition).
