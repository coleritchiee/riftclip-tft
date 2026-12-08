# TFT Opening Engine: carousel through 2-1

Lives in `tft-engine/` in the Riftclip repository. It's a separate tool, not part of the app, but it reuses the `tft` crate (rules data from tftflow and Community Dragon, tier-list unit power, line ranking, ladder stats) and the VOD reader's data.

A low-depth decision engine that plays the opening for expected value, not raw strength: stage 1 buys and sells, the first carousel, 2-1 item slams, leveling, rolling, the board to field, and the stage 2 plan. Sacking stage 2 or banking for interest has to win when it's correct.

Status: research phase. Values marked **[verify]** are being checked in [research/set19-rules.md](research/set19-rules.md): shop odds, pool and XP are confirmed for 19.1; streak gold, player damage and stage 1 income are still open.

---

## 0. Summary

- **Decisions** are made by a small search over the moves available now. Each move is scored by simulating many sampled futures through the end of stage 2.
- **Rules** (shop odds, pool, income, damage) are coded exactly. They're public and stable.
- **Two learned parts** supply the judgement:
  - **P(win | board, round):** the chance a board wins a stage 2 round.
  - **V(state at 3-2):** expected final placement from the state at 3-2.
- **Training data** comes from reading pro VODs (and your own recordings): stage 1–2 boards, gold, HP, streaks and placements.
- **Plans compared at 2-1:** win streak, lose streak (sack) and flexible. All three run through the same model, so the economy and HP trade-off decides.
- **HP is valued by survival, not linearly.** A coarse forecast beyond 3-2 estimates the chance of dying early, and the gold it will take to stabilise. A model where a permanent sack wins is treated as broken (section 4.1).

---

## 1. Scope

| In scope | Out of scope |
|---|---|
| 1-1 carousel pick (component vs unit) | Anything after 3-2 except as the value estimate |
| 1-2, 1-3, 1-4 shops: buy, sell, hold pairs, bench limit | Positioning (assumed reasonable) |
| Items from PvE drops | Full combat simulation |
| 2-1: slam items (which, on whom) or hold | Late-game augments |
| 2-1: level to 4 or not, roll or not | |
| 2-1: which units to field | |
| 2-1: stage 2 plan (win, lose or flexible streak) | |
| 2-1 augment choice (optional, offline only) | |

The **objective** is selectable:
- **Expected placement** (default)
- **Expected LP:** weights top 4 more, which matches ranked better
- **Top-4 chance:** for "safe" play

---

## 2. Research agenda

Each item has a question, why it matters, and where the answer comes from.

### 2.1 Rules and economy [verify each for Set 19]

| Item | Best known value | Source to verify |
|---|---|---|
| Round structure | 1-1 carousel; 1-2, 1-3, 1-4 PvE; 2-1, 2-2, 2-3 PvP; 2-4 carousel; 2-5, 2-6 PvP; 2-7 PvE; 3-1 PvP; 3-2 PvP | Patch notes, Riot TFT docs, Community Dragon |
| Interest | +1 per 10 gold held, up to +5 | Riot game guide |
| Base income per round | 5 from stage 2 on; stage 1 differs (PvE drops) | Patch notes, VOD check |
| Streak gold | 2: +0? 3–4: +1, 5: +2, 6+: +3 (same for win and loss) [verify: changed across sets] | Patch notes |
| PvP win gold | +1 per PvP win | Riot guide |
| XP cost and natural XP | Buy 4 XP for 4 gold; +2 XP per round from stage 2. Thresholds: 2→3: 2, 3→4: 6, 4→5: 10, 5→6: 20 [verify] | Community Dragon / game data |
| Level at 2-1 | Usually level 3 with partial XP [verify exact XP] | VOD check |
| Shop odds by level | L3: 75/25/0; L4: 55/30/15; L5: 45/33/20/2 [verify] | Community Dragon / patch notes |
| Pool sizes | 1-cost 30 (or 29), 2-cost 25, 3-cost 18, 4-cost 10, 5-cost 9 [verify, changes by set] | Patch notes |
| Units per cost | Count per cost for Set 19, including unlockables (which are **not** in the shop until unlocked) | tftflow dataset (already loaded), Community Dragon |
| Player damage | Stage base (stage 2: 2 [verify]) + per surviving enemy unit (by stars/cost) | Riot guide / patch notes |
| Bench and board size | 9 bench; board = level | |
| Stage 1 drops | Expected components and gold from 1-2 to 1-4 orbs (distribution, not a fixed number) | Measure from VODs (2.3) |
| Carousel | 1-1 everyone picks at once; 2-4 lowest HP picks first | Riot guide |
| Set 19 mechanics | Unlockables (conditions), any stage-2 system (portals, encounters) | tftflow (already parsed), patch notes |

**Deliverable:** a `rules.toml` per set, with every number cited and tested against a few observed games.

### 2.2 Combat proxy research

How do you score a board's strength in stage 2 without simulating fights?

- **Features:**
  - sum of unit power at its stars (the per-90 numbers already in the tier lists, plus HP and armour for tanks)
  - frontline and backline balance
  - traits reached and their tags (teamwide flat effects matter most early)
  - items on the right holders (damage items on carries, defensive items on tanks)
  - 2★ count
  - unit count against the level
- **Questions to answer:**
  - How much of P(win) do these features explain? (Measure with log loss and AUC on VOD rounds.)
  - Is a 2★ 1-cost worth more than a 1★ 2-cost at 2-1?
  - How much is one completed item worth, in wins per stage 2?
  - Does the "teamwide flat early" intuition show in the data?
- **Literature to read:** TFT community analyses of "board strength" (tactics.tools and MetaTFT write-ups), Elo and Bradley-Terry models, and logistic win models from Hearthstone and Auto Chess research.

### 2.3 Data research

- **Riot match API:** final boards, placements and augments only, with **no early boards**. Useful only for V's final-outcome label and for line popularity.
- **VODs (pro streamers) via the reader already built,** extended to read each round:
  - stage (already read)
  - level (already read)
  - trait panel, giving units (already read)
  - streak (already read)
  - **gold** (new: the number at the bottom centre)
  - **HP** (new: from the player list on the right; find your own row by its highlight or name)
  - **bench units** (hard: icons, not text; optional, phase 3)
  - **round result:** inferred from HP and streak changes
- **Your own recordings:** same reader; better quality, plus your own decisions.
- **Volume needed:**
  - **P(win):** about 2,000–5,000 stage 2 rounds, i.e. 400–1,000 games
  - **V:** about 1,000+ games with gold and HP at 3-2 and a final placement
  - With 7 streamers at about 6–10 games per stream-day, that's roughly 1–3 weeks.
- **Bias:** pros' data overstates how well any position converts, because they play well. Fine for ranking options; note it in the output.

### 2.4 Decision-theory research

- **Monte Carlo search (one decision deep, simulated futures)** against full tree search. At this depth, a fixed follow-up policy with sampling is standard and cheap. Read up on expectimax for chance-heavy games and its card-game uses.
- **Handling uncertainty:** report the 90% range of each option's value. If two options' ranges overlap heavily, say "close."
- **Placement vs LP:** take the ranked LP gains per placement from the game client [verify] for the LP objective.

### 2.5 Policy research

- **Riot's third-party policy for TFT:** what's allowed for in-game advice, especially augments. Until confirmed, keep it to offline, review or practice use.
- **Twitch terms** on reading VODs: the reader never downloads a VOD in full; it reads frames on demand. Credit the streamers in any output.

---

## 3. Architecture

```
               ┌───────────── rules.toml (per set) ─────────────┐
               │ odds, pool, income, streaks, XP, damage, rounds │
               └──────────────────────┬─────────────────────────┘
                                      │
 state ──► Move generator ──► for each move: N sampled futures
             (legal + sane)            │
                                       ▼
                    ┌──────── Simulator (stage 1 → 3-2) ────────┐
                    │ shops: sampled from odds + pool            │
                    │ follow-up policy: plan-specific rules      │
                    │ round results: Bernoulli(P_win(board, r))  │
                    │ income, interest, streak, XP, HP loss      │
                    └───────────────────────┬────────────────────┘
                                            ▼
                         V(state at 3-2) → expected placement
                                            ▼
                     average over futures → value ± range per move
                                            ▼
                           ranked moves + reasons (diffs)
```

### 3.1 State

```
round, gold, level, xp, hp, streak(+/-), 
board[(unit, stars, items)], bench[(unit, stars)], 
components[], items[], augments[], 
shop[5] (if known), pool_taken{unit: n} (held + scouted), 
plan (win | lose | flex), set_id
```

### 3.2 Moves

- **Shop:** buy slot i, sell unit u, roll (2g), buy XP (4g), lock.
- **Items:**
  - combine A+B and put it on unit u
  - hold
  - place a component on a unit, which counts as a slam for planning
- **Board:** which units to field, up to the level. It doesn't need exact positions; strength comes from the units.
- **At 2-1:** choose a plan (win, lose or flex) and optionally an augment.

**Pruning:** never buy units off every line *unless* it makes a pair or buys strength now; never go below an interest step without a reason. Moves that make a pair are always considered.

### 3.3 Follow-up policies (inside each simulated future)

- **Win streak:** field the strongest board; slam items onto the best holders as soon as they're made; level to 4 at 2-1 if it adds a unit worth +x win chance; roll down only if HP falls below a threshold.
- **Lose streak:** field the smallest board that keeps HP above the safe line; hold components; sell spare units at interest steps; no XP; pivot at 3-2 using carousel priority and the banked gold.
- **Flexible:** slam only when the item is fully flexible across the top lines, or the win-chance gain is large; keep interest steps.
- The policies are parameterised, so the parameters can be tuned (section 6).

### 3.4 The two learned parts

**P(win | board, round):** logistic regression on the board-strength features (2.2), the round, and the lobby's typical strength at that round.

- **Lobby typical strength:** learned per round from the VOD boards. Pros' boards are a slightly strong lobby, which can be adjusted.
- **Checks:** reliability curve (predicted vs actual win rate), log loss, and how often it predicts the right streak.

**V(state at 3-2) → expected placement:** gradient-boosted trees or ordinal regression on:
- gold, HP, level, XP
- streak
- 2★ count, board strength
- completed items and components
- line fit (from the existing line ranking: tier × item fit × ladder results)
- contested risk (the ladder's contested costs)

Checks: mean absolute error in placement, and calibration by bucket.

### 3.5 Search

- About 200–500 futures per move. Use common random numbers: the same sampled shops and fights for every move, which shrinks the noise in comparisons.
- Report each move's average value and its 90% range, plus how far it is from the best move.
- **Time budget:** under 300 ms in Rust (all integer and small-array work).

---

## 4. Scoring a 2-1 plan: why sacking can win

**Lose-streak value:**
- **Gains:** streak gold (≈ +1, +1, +2… [verify]), interest from banked gold, and carousel priority at 2-4 and 3-4.
- **Costs:** HP lost (stage damage + surviving units × 5 rounds), and weaker momentum into stage 3.

V captures how much HP and gold are worth at 3-2. Note that HP matters much less at 80 than at 40.

**Win streak** pays out the same streak gold plus +1 per win and keeps HP high, but needs board strength now (slams, maybe leveling).

**Flexible** loses streak gold on both sides. It's often the worst choice, and the model should show that clearly rather than assume it.

The engine compares all three through the same simulator, so the economy and HP trade-off comes out of the numbers.

### 4.1 Valuing HP: why a permanent sack must never win

If "sack everything" ever comes out ahead, the model is wrong, not the strategy: a player who never stabilises dies early and places 8th. Stopping the forecast at 3-2 hides this. The gold banked by sacking is visible at 3-2, but the deaths it leads to come later. So:

1. **Forecast past 3-2, coarsely.** After 3-2 the simulation keeps going to about 4-5 on a cheap path: each round the player spends gold to reach a target board strength (roll or level, using a gold → strength conversion learned from data), then fights with P(win) as before, losing HP on losses with stage 3 and 4 damage [verify]. HP reaching 0 means elimination; the placement comes from how many others are still alive (a lobby survival curve fitted from data).
2. **Price the cost of stabilising.** Lost HP means gold must be spent sooner to stop the bleeding, at worse shop odds and with fewer good augments and items. The value at 3-2 therefore includes the gold needed to reach a "stable" strength for the coming rounds, given HP. Low HP raises the target and how soon it must be reached.
3. **HP is non-linear.** The value includes P(eliminated before stage 5) and P(top 4) as explicit parts, not just "HP as a feature". 20 HP at 3-2 is worth far less than half of 40.
4. **Planned sacks are finite.** The lose-streak plan is "lose stage 2, then stabilise at 3-2 or 3-5", with the roll-down timing part of the plan. There is no "keep losing" plan; a policy that never stabilises is only used as a sanity test.

### 4.2 First findings from the simulator (placeholder curves)

Running the forecast with placeholder curves (`sim/src/rollout.rs`, calibrated so a typical opening places about 4.5):

| Opening | Win streak | Lose streak | Flexible | Permanent sack |
|---|---|---|---|---|
| Typical (strength 1.0) | 4.47 | 5.42 | 4.47 | 6.69 |
| Strong (1.5) | 3.76 | 5.16 | 3.76 | 6.63 |
| Weak (0.65) | 5.38 | 5.61 | 5.38 | 6.71 |

- **A permanent sack is clearly worst everywhere,** as it should be.
- **Two things were needed before sacking could compete at all:**
  - *Winning costs money:* a win-streaker levels and rolls and keeps back only `streak_keep` gold.
  - *Carousel priority:* each stage 2 loss adds a little strength at 2-4.

  Without these, a lose streak was the win streak minus the win gold, so it could never be right.
- **An opening's edge has to fade:** it halves each stage (`carry`). Otherwise a weak stage 2 board was doomed for the whole game.
- **The deciding unknown is how much strength banked gold buys at 3-2** (`per_gold`, stages 3 and 4), against the HP the sack costs. With the placeholders, the sack is competitive for weak openings but not yet best. The VOD data has to measure that conversion and the real carousel value before the engine can say when sacking is correct.
- **Flexible equals the win streak at 10 gold;** the plans only split at higher gold. Plan definitions need refining once there's data.
- **Tuning the stage 1 buying rule** (`sim/src/tune.rs`, `examples/tune.rs`; 45 settings × 300 openings on real Set 19 data in about 0.3 s) prefers *not* selling down for interest before 2-1 ("keep 0 gold") and a lower line weight. That's about 0.2 places better than the hand-set default under the placeholder curves: board strength at 2-1 beats one interest gold there. The defaults are left as they are until the curves are fitted on VODs; then re-run `tune`.

### 4.3 What to measure first (sensitivity)

`examples/sensitivity.rs` plays 40 openings on real Set 19 data. It then moves each uncertain number down and up by half and counts how often the recommended 2-1 plan changes. Placeholder curves, so the order matters more than the exact shares:

| Number | Plans changed | How the VOD data measures it |
|---|---|---|
| Strength gold buys after 3-2 (`per_gold`) | 32% | gold read at 3-2 and later; boards (units from the trait panel) in stage 3; round results in stage 3 |
| Value of held components later (`item_later`) | 29% | games that held against games that slammed at 2-1 (needs items read: a reader addition), compared by stage 3 results |
| Opening edge carried into later stages (`carry`) | 28% | stage 2 board strength against stage 3 round results |
| Win-chance steepness | 21% | the stage 2 win curve (`fit`) |
| Player damage ❌ / streak gold ❌ | 14% / 12% | Riot's 19.1 notes, or HP and gold changes in VODs |
| Win-streaker's kept gold | 12% | gold at 2-1 to 2-6 in win-streak games |
| Carousel value | 4% | low priority |
| Sacked board's share | 0% | moot while the lose streak is never best (the baseline picked it in 0 of 40) |

The engine against the buying rule (`examples/bench.rs`, 120 openings on real data): its stage 1 decisions place 0.37 better than the default rule and 0.15 better than the tuned one, under its own model. That's a consistency check, not evidence about real games.

**Sanity checks** (part of the test suite; the model fails them → don't use it):
- A permanent-sack policy must score worse than every normal plan in at least 95% of sampled starting states.
- Lose-streak value must drop sharply as HP at 2-1 falls (for example after a bad stage 1 or an augment that costs HP).
- Predicted elimination timing for lose-streakers must match the VOD data: how often stage 2 lose-streakers die before stage 5, by HP at 3-2.
- Expected placement of lose-streak openings must match what pros' lose-streak games actually placed. The VOD reader's streak and placement data checks this directly.

---

## 5. Output

```
2-1 · Level 3 · 12g · 100 HP · Bow, Rod, Belt · bench: Annie★2, Lux, Kayn, Sett
Best: LOSE STREAK            exp. place 3.92  (±0.10)
  Win streak                 4.05  (±0.11)   +0.13 worse
  Flexible                   4.11  (±0.10)   +0.19 worse
Moves now:
  · Hold Bow + Rod (Rageblade/Shojin both fit 6 of the top 10 lines)
  · Field Annie★2, Sett (2 units)
  · Sell Kayn (+1g → 13g; interest step at 20 by 2-3)
  · No XP, no roll
Why: 1 two-star, 2 flexible components (high option value), 100 HP;
     3-2 value favours +9g over +14 HP here.
```

---

## 6. Build phases

| Phase | Work | Done when |
|---|---|---|
| **R** Research | Section 2: rules.toml for Set 19 with sources; policy check | Every [verify] confirmed or corrected |
| **1** Rules simulator | Shops, pool, income, XP, streaks, damage; a coarse path past 3-2 (stabilise, fight, take damage, die) | Matches 20 hand-checked VOD openings in gold, level and XP; the permanent-sack sanity test runs |
| **2** Hand-made models | Board strength from tier lists, traits and items; V from line fit, gold and HP | Advice looks sensible to you on 30 openings |
| **3** Data | VOD reader adds gold, HP and round results; per-round logs | 400+ games, under 5% misreads on a hand-checked sample |
| **4** Fitting | Fit P(win), V, the gold → strength conversion and the lobby survival curve; tune the follow-up policy parameters inside the simulator | P(win) reliable within ±5%; V error better than a baseline; all section 4.1 sanity checks pass |
| **5** Engine | Search, move pruning, ranges, explanations; CLI first | Under 300 ms; stable recommendations under re-sampling |
| **6** Evaluation | Replay pro openings: how often is their choice the engine's top 2? Do engine-preferred choices place better? | Agrees with top-4 pros above chance; preferred plans place better |
| **7** Upkeep | Per-set rules.toml; re-fit after about 1 week of new VODs | Process documented |

---

## 7. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| Board-strength proxy misses positioning and matchups | P(win) noisy, biased toward "strong" plans | Report ranges; favour plans robust under ±10% P(win) |
| Value model overrates banked gold (permanent sack wins) | Engine advises losing every round | The forecast past 3-2, non-linear HP, and the section 4.1 sanity tests as a hard gate |
| VOD misreads (gold, HP, traits) | Garbage labels | Check consistency (gold can't jump; HP only drops), hand-audit a sample |
| Pro bias | Overly optimistic V | Note it; optionally fit on your own games too |
| Set changes | Models go stale | Rules separate from fitted parts; fast re-fit |
| Unlockables and set mechanics | Unmodelled power spikes | Model the common ones; flag the rest |
| Riot policy | Can't use it live in game | Offline, review and practice use only, until confirmed |

---

## 8. First steps

1. Confirm every [verify] value for Set 19 (one focused research pass).
2. Write rules.toml and the rules simulator, with tests.
3. Add gold and HP reading to the VOD reader; check it on 10 VODs.
4. Ship the hand-made engine as a CLI for "what should I have done at 2-1" reviews, then fit the two models as data comes in.
