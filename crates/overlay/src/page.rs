//! The in-game page: a full view of both teams (rank, mastery and live
//! scores), opened and closed with its hotkey. Unlike the panels it takes the
//! mouse while it is open: cards open to show items, and it has a Close button.

use crate::format::*;
use crate::panels::{emblem as emblem_in, strong, Emblems};
use crate::State;
use eframe::egui::{self, Color32, RichText};
use proto::{LivePlayer, RankRow};

/// One player as the page shows them: rank data, live data, or both.
struct Card<'a> {
    rank: Option<&'a RankRow>,
    live: Option<&'a LivePlayer>,
}

impl Card<'_> {
    fn champion(&self) -> &str {
        self.live
            .map(|l| l.champion.as_str())
            .filter(|c| !c.is_empty())
            .or(self.rank.map(|r| r.champion.as_str()))
            .unwrap_or("")
    }
    fn name(&self) -> &str {
        self.rank
            .map(|r| r.name.as_str())
            .filter(|n| !n.is_empty())
            .or(self.live.map(|l| l.name.as_str()))
            .unwrap_or("")
    }
    fn is_me(&self) -> bool {
        self.live.is_some_and(|l| l.is_me) || self.rank.is_some_and(|r| r.is_me)
    }
    fn key(&self) -> String {
        format!("{}|{}", self.champion(), self.name())
    }
}

fn position_order(p: &str) -> usize {
    ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"]
        .iter()
        .position(|x| *x == p)
        .unwrap_or(5)
}

/// Pair each live player with their rank row (by champion, else by name), and
/// keep rank rows with no live player (the loading screen).
fn cards<'a>(state: &'a State, ally: bool) -> Vec<Card<'a>> {
    let ranks: Vec<&RankRow> = state.rows.iter().filter(|r| r.ally == ally).collect();
    let mut used = vec![false; ranks.len()];
    let mut out: Vec<Card> = Vec::new();
    let mut live: Vec<&LivePlayer> = state
        .live
        .players
        .iter()
        .filter(|p| p.ally == ally)
        .collect();
    live.sort_by_key(|p| position_order(&p.position));
    for p in live {
        let found = ranks
            .iter()
            .enumerate()
            .position(|(i, r)| !used[i] && !r.champion.is_empty() && r.champion == p.champion)
            .or_else(|| {
                ranks
                    .iter()
                    .enumerate()
                    .position(|(i, r)| !used[i] && !r.name.is_empty() && r.name == p.name)
            });
        if let Some(i) = found {
            used[i] = true;
        }
        out.push(Card {
            rank: found.map(|i| ranks[i]),
            live: Some(p),
        });
    }
    for (i, r) in ranks.iter().enumerate() {
        if !used[i] {
            out.push(Card {
                rank: Some(r),
                live: None,
            });
        }
    }
    out
}

fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn gold_k(g: u32) -> String {
    if g >= 1000 {
        format!("{}.{}k", g / 1000, g % 1000 / 100)
    } else {
        g.to_string()
    }
}

/// What the page asks of the caller after a frame.
#[derive(Default)]
pub struct Outcome {
    pub close: bool,
    /// Where the page's top-left corner is now (it can be dragged).
    pub pos: Option<egui::Pos2>,
    /// An op.gg page to open in the browser.
    pub open_url: Option<String>,
}

/// Open an op.gg link in the default browser; anything else is refused.
pub fn open_url(url: &str) {
    if !url.starts_with("https://www.op.gg/") || url.chars().any(|c| c.is_whitespace() || c == '"') {
        return;
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// A champion's square portrait with rounded corners, or its first letter.
fn champ_icon(ui: &mut egui::Ui, emblems: &Emblems, champion: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let radius = (size * 0.22) as u8;
    match emblems.get(&format!("CHAMP:{champion}")) {
        Some(tex) => {
            egui::Image::new((tex.id(), rect.size())).corner_radius(radius).paint_at(ui, rect);
        }
        None => {
            ui.painter().rect_filled(rect, radius, Color32::from_rgb(44, 56, 68));
            let letter: String = champion.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, letter, egui::FontId::new(size * 0.42, crate::panels::semibold()), DIM);
        }
    }
}

/// Where the page opens when it was never dragged: centred near the top.
pub fn centred_pos(ctx: &egui::Context) -> egui::Pos2 {
    let screen = ctx.viewport_rect();
    let width = (screen.width() * 0.9).min(1900.0);
    egui::pos2(screen.center().x - width / 2.0, screen.height() * 0.07)
}

/// Draw the page. `saved_pos` is where it was dragged to before, if anywhere.
pub fn draw(
    ctx: &egui::Context,
    state: &State,
    emblems: &Emblems,
    open_cards: &mut std::collections::HashSet<String>,
    saved_pos: Option<egui::Pos2>,
) -> Outcome {
    let mut outcome = Outcome::default();
    // Nothing is drawn around the page: with the colour-key see-through
    // mode a dimmed backdrop would turn the whole screen black, and the
    // game outside the page stays clickable.
    let screen = ctx.viewport_rect();

    let width = (screen.width() * 0.9).min(1900.0);
    let centred = centred_pos(ctx);
    // Dragging the page's background moves it (buttons and names keep their
    // clicks); it stays on screen.
    let id = egui::Id::unique("riftclip-page");
    egui::Area::new(id)
        .default_pos(saved_pos.unwrap_or(centred))
        .movable(true)
        .constrain(true)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_width(width);
            crate::panels::panel_frame()
                .inner_margin(egui::Margin::same(22))
                .show(ui, |ui| {
                    ui.set_width(width - 46.0);
                    header(ui, state, &mut outcome);
                    ui.add_space(14.0);
                    let col = (width - 46.0 - 20.0) / 2.0;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 20.0;
                        for ally in [true, false] {
                            ui.vertical(|ui| {
                                ui.set_width(col);
                                team(ui, state, ally, emblems, open_cards, &mut outcome);
                            });
                        }
                    });
                });
        });
    outcome.pos = ctx.memory(|m| m.area_rect(id)).map(|r| r.min);
    outcome
}

fn header(ui: &mut egui::Ui, state: &State, outcome: &mut Outcome) {
    ui.horizontal(|ui| {
        ui.label(strong("In game").size(26.0).color(INK));
        if state.live.game_time > 0.0 {
            ui.add_space(8.0);
            ui.label(
                RichText::new(clock(state.live.game_time))
                    .size(18.0)
                    .color(DIM),
            );
        }
        let kills = |ally: bool| {
            state
                .live
                .players
                .iter()
                .filter(|p| p.ally == ally)
                .map(|p| p.kills)
                .sum::<u32>()
        };
        if !state.live.players.is_empty() {
            ui.add_space(20.0);
            ui.label(RichText::new("Kills").size(16.0).color(DIM));
            ui.label(
                strong(format!("{} – {}", kills(true), kills(false)))
                    .size(18.0)
                    .color(INK),
            );
        }
        if !state.gold.lanes.is_empty() || state.gold.team_diff != 0 {
            ui.add_space(16.0);
            ui.label(RichText::new("Team gold").size(16.0).color(DIM));
            ui.label(
                strong(gold_diff(state.gold.team_diff))
                    .size(18.0)
                    .color(diff_color(state.gold.team_diff)),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = egui::Button::new(RichText::new("Close").size(16.0).color(INK))
                .fill(Color32::from_rgb(44, 56, 68))
                .stroke(egui::Stroke::NONE)
                .min_size(egui::vec2(96.0, 38.0))
                .corner_radius(19.0);
            if ui.add(close).clicked() {
                outcome.close = true;
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("Click a player for their items, or their name for op.gg")
                    .size(14.0)
                    .color(DIM),
            );
        });
    });
}

fn team(
    ui: &mut egui::Ui,
    state: &State,
    ally: bool,
    emblems: &Emblems,
    open_cards: &mut std::collections::HashSet<String>,
    outcome: &mut Outcome,
) {
    let list = cards(state, ally);
    let gold: u32 = list
        .iter()
        .filter_map(|c| c.live)
        .map(|l| l.item_gold)
        .sum();
    ui.horizontal(|ui| {
        ui.label(
            strong(if ally { "Your team" } else { "Enemy team" })
                .size(17.0)
                .color(DIM),
        );
        if gold > 0 {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} gold in items", gold_k(gold)))
                        .size(14.0)
                        .color(DIM),
                );
            });
        }
    });
    ui.add_space(6.0);
    if list.is_empty() {
        ui.label(
            RichText::new("Waiting for the game …")
                .size(14.0)
                .color(DIM),
        );
    }
    for c in &list {
        card(ui, c, emblems, open_cards, outcome);
        ui.add_space(10.0);
    }
}

fn card(
    ui: &mut egui::Ui,
    c: &Card,
    emblems: &Emblems,
    open_cards: &mut std::collections::HashSet<String>,
    outcome: &mut Outcome,
) {
    let key = c.key();
    let opgg = c.rank.map(|r| r.opgg.as_str()).unwrap_or("");
    let mut name_rect = egui::Rect::NOTHING;
    let open = open_cards.contains(&key);
    let me = c.is_me();
    let width = ui.available_width();
    let id = egui::Id::unique(("card", &key));
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let fill = if hovered {
        Color32::from_rgba_unmultiplied(44, 56, 68, 220)
    } else {
        Color32::from_rgba_unmultiplied(30, 41, 53, 200)
    };
    let stroke = if me {
        egui::Stroke::new(1.0, FROST.gamma_multiply(0.7))
    } else if hovered {
        egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 40))
    } else {
        egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18))
    };
    let inner = egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(16.0)
        .inner_margin(egui::Margin::symmetric(18, 14))
        .show(ui, |ui| {
            ui.set_width(width - 38.0);
            ui.horizontal(|ui| {
                champ_icon(ui, emblems, c.champion(), 56.0);
                ui.add_space(4.0);
                // Who
                ui.vertical(|ui| {
                    ui.set_width(200.0);
                    ui.horizontal(|ui| {
                        let champ = if c.champion().is_empty() {
                            "Unknown"
                        } else {
                            c.champion()
                        };
                        ui.label(strong(champ).size(21.0).color(if me { FROST } else { INK }));
                        if c.live.is_some_and(|l| l.dead) {
                            ui.label(RichText::new("Dead").size(15.0).color(BAD));
                        }
                    });
                    let name = if c.name().is_empty() {
                        "Hidden"
                    } else {
                        c.name()
                    };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if let Some(tex) = c.rank.filter(|r| r.profile_icon > 0).and_then(|r| emblems.get(&format!("ICON:{}", r.profile_icon))) {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                            egui::Image::new((tex.id(), rect.size())).corner_radius(14).paint_at(ui, rect);
                        }
                        let resp = ui.label(RichText::new(name).size(16.0).color(DIM));
                        if !opgg.is_empty() {
                            name_rect = resp.rect;
                            // Underlined while the pointer is on it: a link.
                            if ui.rect_contains_pointer(name_rect) {
                                let y = name_rect.bottom() - 1.0;
                                ui.painter().hline(name_rect.x_range(), y, egui::Stroke::new(1.0, FROST));
                            }
                        }
                        // The account's level (the champion's is next to the champion).
                        if let Some(level) = c.rank.map(|r| r.account_level).filter(|l| *l > 0) {
                            ui.label(RichText::new(format!("· Level {level}")).size(14.0).color(DIM.gamma_multiply(0.85)));
                        }
                    });
                });
                // Rank
                ui.horizontal(|ui| {
                    ui.set_width(260.0);
                    let tier = c.rank.map(|r| r.tier.as_str()).unwrap_or("");
                    emblem_in(ui, emblems, tier, egui::vec2(64.0, 50.0));
                    ui.vertical(|ui| {
                        let rank = c
                            .rank
                            .map(|r| r.rank.as_str())
                            .filter(|r| !r.is_empty())
                            .unwrap_or("—");
                        ui.label(strong(rank).size(19.0).color(tier_color(tier)));
                        if let Some(r) = c.rank {
                            let wr = win_rate(r.win_rate, r.games, r.wins);
                            if !wr.is_empty() {
                                ui.label(
                                    RichText::new(wr)
                                        .size(15.0)
                                        .color(win_rate_color(r.win_rate)),
                                );
                            }
                        }
                    });
                });
                // Mastery
                ui.horizontal(|ui| {
                    ui.set_width(160.0);
                    let (level, points) = c
                        .rank
                        .map_or((0, 0), |r| (r.mastery_level, r.mastery_points));
                    emblem_in(
                        ui,
                        emblems,
                        &format!("MASTERY{}", level.clamp(0, 10)),
                        egui::vec2(52.0, 44.0),
                    );
                    let text = mastery(level, points);
                    ui.label(
                        RichText::new(if text.is_empty() { "—".into() } else { text })
                            .size(16.0)
                            .color(if level >= 7 { INK } else { DIM }),
                    );
                });
                // Live numbers
                if let Some(l) = c.live {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                                // K/D/A and levels are on the game's own scoreboard;
                                // item gold is not.
                                ui.label(strong(format!("{} gold", gold_k(l.item_gold))).size(20.0).color(INK));
                                ui.label(RichText::new(format!("{} CS", l.cs)).size(15.0).color(DIM));
                            });
                        });
                    });
                }
            });
            if open {
                ui.add_space(8.0);
                let items = c
                    .live
                    .map(|l| l.items.join("  ·  "))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "No items yet".into());
                ui.label(RichText::new(items).size(15.0).color(NEUTRAL));
            }
        });
    let resp = ui.interact(inner.response.rect, id, egui::Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let on_name = resp.interact_pointer_pos().is_some_and(|p| name_rect.contains(p));
    if resp.clicked() && on_name {
        outcome.open_url = Some(opgg.to_string());
    } else if resp.clicked() {
        if open {
            open_cards.remove(&key);
        } else {
            open_cards.insert(key);
        }
    }
}

/// Sample live numbers for `--demo-page`, matching the demo rank rows.
pub fn demo_live() -> proto::Live {
    let p = |ally: bool,
             me: bool,
             name: &str,
             champ: &str,
             pos: &str,
             lv: u32,
             k: u32,
             d: u32,
             a: u32,
             cs: u32,
             gold: u32,
             items: &[&str]| LivePlayer {
        ally,
        is_me: me,
        name: name.into(),
        champion: champ.into(),
        position: pos.into(),
        level: lv,
        kills: k,
        deaths: d,
        assists: a,
        cs,
        item_gold: gold,
        dead: false,
        items: items.iter().map(|s| s.to_string()).collect(),
    };
    let mut players = vec![
        p(
            true,
            false,
            "TopAlly",
            "Garen",
            "TOP",
            11,
            2,
            1,
            3,
            142,
            5200,
            &["Stridebreaker", "Plated Steelcaps", "Phage"],
        ),
        p(
            true,
            false,
            "JungleAlly",
            "Vi",
            "JUNGLE",
            10,
            3,
            2,
            6,
            98,
            4600,
            &["Eclipse", "Mercury's Treads"],
        ),
        p(
            true,
            true,
            "You",
            "Ahri",
            "MIDDLE",
            12,
            5,
            1,
            3,
            160,
            6400,
            &[
                "Luden's Companion",
                "Sorcerer's Shoes",
                "Lost Chapter",
                "Amplifying Tome",
            ],
        ),
        p(
            true,
            false,
            "AdcAlly",
            "Jinx",
            "BOTTOM",
            10,
            4,
            3,
            2,
            151,
            5900,
            &["Kraken Slayer", "Berserker's Greaves"],
        ),
        p(
            true,
            false,
            "SupAlly",
            "Lulu",
            "UTILITY",
            8,
            0,
            2,
            9,
            22,
            2900,
            &["Moonstone Renewer", "Ionian Boots of Lucidity"],
        ),
        p(
            false,
            false,
            "TopFoe",
            "Darius",
            "TOP",
            11,
            3,
            2,
            1,
            150,
            5400,
            &["Trinity Force", "Plated Steelcaps"],
        ),
        p(
            false,
            false,
            "JungleFoe",
            "Lee Sin",
            "JUNGLE",
            10,
            2,
            4,
            3,
            90,
            4100,
            &["Profane Hydra", "Ionian Boots of Lucidity"],
        ),
        p(
            false,
            false,
            "MidFoe",
            "Zed",
            "MIDDLE",
            10,
            1,
            4,
            2,
            133,
            4500,
            &["Youmuu's Ghostblade", "Serrated Dirk"],
        ),
        p(
            false,
            false,
            "",
            "Caitlyn",
            "BOTTOM",
            9,
            2,
            2,
            1,
            139,
            4800,
            &["Infinity Edge", "Berserker's Greaves"],
        ),
        p(
            false,
            false,
            "SupFoe",
            "Thresh",
            "UTILITY",
            8,
            0,
            2,
            4,
            25,
            2600,
            &["Celestial Opposition", "Mobility Boots"],
        ),
    ];
    players[8].dead = true;
    proto::Live {
        game_time: 1134.0,
        players,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_players_pair_with_their_rank_rows() {
        let mut state = State::default();
        for m in crate::panels::demo_messages() {
            state.apply(m);
        }
        state.live = demo_live();
        let allies = cards(&state, true);
        assert_eq!(allies.len(), 5);
        assert!(allies.iter().all(|c| c.rank.is_some() && c.live.is_some()));
        assert_eq!(allies[2].champion(), "Ahri");
        assert!(allies[2].is_me());
        // Without live numbers (loading screen) the rank rows still show.
        state.live = Default::default();
        assert_eq!(cards(&state, false).len(), 5);
    }

    #[test]
    fn page_lays_out_and_closes() {
        let ctx = egui::Context::default();
        crate::panels::install_fonts(&ctx);
        let mut state = State::default();
        for m in crate::panels::demo_messages() {
            state.apply(m);
        }
        state.live = demo_live();
        let mut open = std::collections::HashSet::new();
        open.insert("Ahri|You".to_string());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(2560.0, 1440.0),
            )),
            ..Default::default()
        };
        let mut pos = None;
        let mut out = ctx.run_ui(input.clone(), |ui| {
            let ctx = ui.ctx().clone();
            let o = draw(&ctx, &state, &Default::default(), &mut open, None);
            assert!(!o.close);
            pos = o.pos;
        });
        out.textures_delta.clear();
        let r = ctx
            .memory(|m| m.area_rect(egui::Id::unique("riftclip-page")))
            .expect("page drawn");
        assert!(
            r.width() <= 1901.0 && r.height() > 500.0 && r.height() < 1300.0,
            "page {r:?}"
        );
        assert_eq!(pos, Some(r.min), "the page reports where it is");

        // A page dragged in an earlier game opens where it was left.
        let ctx = egui::Context::default();
        crate::panels::install_fonts(&ctx);
        let mut pos = None;
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            pos = draw(&ctx, &state, &Default::default(), &mut open, Some(egui::pos2(40.0, 300.0))).pos;
        });
        out.textures_delta.clear();
        assert_eq!(pos, Some(egui::pos2(40.0, 300.0)));
    }

    #[test]
    fn page_moves_when_its_background_is_dragged() {
        let ctx = egui::Context::default();
        crate::panels::install_fonts(&ctx);
        ctx.all_styles_mut(|s| s.interaction.selectable_labels = false);
        let mut state = State::default();
        for m in crate::panels::demo_messages() {
            state.apply(m);
        }
        state.live = demo_live();
        let mut open = std::collections::HashSet::new();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2560.0, 1440.0));
        let start = egui::pos2(200.0, 200.0);
        let mut pos = None;
        let mut frame = |events: Vec<egui::Event>, pos: &mut Option<egui::Pos2>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                *pos = draw(&ctx, &state, &Default::default(), &mut open, Some(start)).pos;
            });
            out.textures_delta.clear();
        };
        let press = |p: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        // Grab the page by the margin inside its frame, drag 300 px right and 100 down.
        let grab = start + egui::vec2(8.0, 8.0);
        frame(vec![], &mut pos);
        frame(vec![egui::Event::PointerMoved(grab)], &mut pos);
        frame(vec![press(grab, true)], &mut pos);
        for step in 1..=10 {
            let p = grab + egui::vec2(30.0, 10.0) * step as f32;
            frame(vec![egui::Event::PointerMoved(p)], &mut pos);
        }
        let end = grab + egui::vec2(300.0, 100.0);
        frame(vec![press(end, false)], &mut pos);
        frame(vec![], &mut pos);
        let moved = pos.expect("page drawn") - start;
        assert!((moved - egui::vec2(300.0, 100.0)).length() < 2.0, "moved {moved:?}");
    }

}