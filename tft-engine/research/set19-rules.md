# Set 19 (Prismatic Tour) rules: research log

Patch 19.1, live 2026-12-02. Each value is marked:
- **✅ confirmed:** read from a Set 19 source
- **🟡 likely:** consistent across sources but not from a Set 19 page
- **❌ unconfirmed:** still needs Riot's 19.1 notes or an in-game check

## Shop odds by level ✅

Source: [tftflow, Set 19 table (patch 19.1)](https://tftflow.com/tables/set19/shop-odds-pool-size-xp-table), read directly 2026-12-03. Matches [esportstales](https://www.esportstales.com/teamfight-tactics/champion-pool-size-and-draw-chances).

| Level | 1-cost | 2-cost | 3-cost | 4-cost | 5-cost |
|---|---|---|---|---|---|
| 1 | 100% | – | – | – | – |
| 2 | 100% | – | – | – | – |
| 3 | 75% | 25% | – | – | – |
| 4 | 55% | 30% | 15% | – | – |
| 5 | 45% | 33% | 20% | 2% | – |
| 6 | 30% | 40% | 25% | 5% | – |
| 7 | 16% | 30% | 43% | 10% | 1% |
| 8 | 15% | 20% | 32% | 30% | 3% |
| 9 | 10% | 17% | 25% | 33% | 15% |
| 10 | 5% | 10% | 20% | 40% | 25% |
| 11 | 1% | 2% | 12% | 50% | 35% |

Opening scope: level 2 is all 1-costs; level 3 is 75/25; level 4 is 55/30/15.

## Pool ✅

Same source.

| Cost | Copies of each unit | Unique units | Total in pool |
|---|---|---|---|
| 1 | 30 | 15 | 450 |
| 2 | 25 | 18 | 450 |
| 3 | 18 | 16 | 288 |
| 4 | 10 | 22 | 220 |
| 5 | 9 | 19 | 171 |
| 7 | 9 | 4 | 36 |

Note: [MetaTFT's table](https://www.metatft.com/tables/shop-odds) listed 23 five-costs, but its page looked out of date; tftflow's figures are used.

### Unlockable units (affects the pool model) 🟡

32 of 94 units are locked until their condition is met. Once unlocked:
- the unit appears in the rightmost slot of the next shop
- it shares its cost tier's pool
- if ignored, its appearance rate falls to as low as 20% of normal

Sources: [esportstales](https://www.esportstales.com/teamfight-tactics/champion-pool-size-and-draw-chances), [senseos Set 19 unlocks](https://senseos.gg/guides/tft/set-19-unlocks/).

Engine impact: during the opening, locked units are excluded from shops, so the "unique units" count per cost for shop draws is the number *unlocked*, not the total. **TODO:** take the locked units per cost from the tftflow dataset (`unlock` is already parsed in the `tft` crate).

## XP per level ✅

Source: tftflow Set 19 table.

| Level | XP to next level |
|---|---|
| 1 → 2 | 2 |
| 2 → 3 | 2 |
| 3 → 4 | 6 |
| 4 → 5 | 10 |
| 5 → 6 | 20 |
| 6 → 7 | 36 |
| 7 → 8 | 60 |
| 8 → 9 | 68 |
| 9 → 10 | 68 |

Buying XP: 4 XP for 4 gold 🟡 (consistent across guides; not from a Set 19 page). Natural XP per round: ❌ (assumed 2 per round from 1-2; check in game or VOD).

## Economy

| Item | Value | Status | Source |
|---|---|---|---|
| Interest | +1 per 10 gold held at round end, up to +5 at 50 | 🟡 | [League wiki: TFT Gold](https://wiki.leagueoflegends.com/en-us/TFT:Gold); [metabot economy guide](https://metabot.gg/en/TFT/guides/tft-economy-gold-interest-streaks-explained) |
| Streak gold | Sources disagree: "3–4 streak +1, 5 +2" (Set 16 guide) vs "1–3 gold" (general). 6+ → +3 likely | ❌ | [mobalytics](https://mobalytics.gg/blog/how-to-manage-your-economy-in-teamfight-tactics-three-strategies/); needs 19.1 notes |
| PvP win gold | +1 | 🟡 | wiki |
| Base income | 5 per round from stage 2 | 🟡 | wiki |
| Stage 1 income and drops | PvE orbs; a distribution, not fixed | ❌ | measure from VODs |

## Player damage ❌

- **Base damage per stage changes between sets.** Latest found: a late-2025 change set stage 3 to 6 and stage 4 to 7 ([esports-news](https://esports-news.co.uk/?p=170787)). Older (Set 11, patch 14.8): stage 2 = 2, 3 = 5, 4 = 8, 5 = 10, 6 = 12, 7 = 17, plus 1 per surviving unit ([Tacter](https://www.tacter.com/tft/guides/new-player-damage-system-tft-set-11-patch-148-de50e615)).
- **Per surviving unit:** recent systems use a table by unit tier and stars, not a flat +1 ([Dot Esports](https://dotesports.com/league-of-legends/news/how-to-calculate-player-damage-teamfight-tactics)).
- **Needed for Set 19:** the stage 2–5 base damage and the per-unit table. This matters most for the HP model (PLAN §4.1). Get it from Riot's 19.1 notes, or measure it from VODs (HP change against enemy units left).

## Round structure 🟡

1-1 carousel; 1-2, 1-3, 1-4 PvE; 2-1, 2-2, 2-3 PvP; 2-4 carousel; 2-5, 2-6 PvP; 2-7 PvE; 3-1, 3-2 PvP. Set 19 may add a stage 2 system: check [Riot's 19.1 notes](https://teamfighttactics.leagueoflegends.com/en-us/news/game-updates/teamfight-tactics-patch-19-1/), [riftdaily summary](https://riftdaily.com/tft-patch-19-1/). ❌ for Set 19 specifics.

## Still to do

1. Read Riot's 19.1 patch notes (not reachable from the cloud session; read them locally): streak gold, damage, stage 2 systems, any economy changes.
2. Measure from 10+ Set 19 VODs (once the reader adds gold and HP): stage 1 gold and drops, natural XP, damage per loss.
3. Locked units per cost from the tftflow dataset, for the shop model.
4. Then write `rules.toml` (PLAN phase R → 1).
