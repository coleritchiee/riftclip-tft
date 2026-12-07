//! Draws the two panels.

use crate::format::*;
use crate::State;
use eframe::egui::{self, Color32, FontFamily, RichText};
use proto::{Gold, GoldLane, Message, RankRow};

/// Inter, regular (the default) and semibold.
const INTER: &[u8] = include_bytes!("../fonts/Inter-Regular.otf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../fonts/Inter-SemiBold.otf");

/// Use Inter like the library window. egui's own fonts stay behind it for
/// characters Inter's subset lacks (names in other scripts).
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), std::sync::Arc::new(egui::FontData::from_static(INTER)));
    fonts.font_data.insert("inter-semibold".into(), std::sync::Arc::new(egui::FontData::from_static(INTER_SEMIBOLD)));
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    fonts.families.insert(semibold(), std::iter::once("inter-semibold".to_string()).chain(fallback).collect());
    ctx.set_fonts(fonts);
}

pub(crate) fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Text in Inter SemiBold.
pub(crate) fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).family(semibold())
}

/// A Frost Glass panel: dark glass, a hairline edge, soft depth.
pub(crate) fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(18, 26, 34, 232))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22)))
        .corner_radius(18.0)
        .inner_margin(egui::Margin::symmetric(18, 14))
        .shadow(egui::Shadow { offset: [0, 14], blur: 36, spread: 0, color: Color32::from_black_alpha(110) })
}

pub type Emblems = std::collections::HashMap<String, egui::TextureHandle>;

/// Size of the slot rank emblems and mastery crests are drawn in. Every row
/// gets the slot, image or not, so the columns line up.
const EMBLEM_SLOT: egui::Vec2 = egui::vec2(32.0, 22.0);
const CREST_SLOT: egui::Vec2 = egui::vec2(28.0, 22.0);
const ROW_H: f32 = 26.0;

/// An image (a rank emblem or mastery crest) fitted inside a fixed slot, or
/// the empty slot.
pub(crate) fn emblem(ui: &mut egui::Ui, emblems: &Emblems, key: &str, slot: egui::Vec2) {
    let (rect, _) = ui.allocate_exact_size(slot, egui::Sense::hover());
    if let Some(tex) = emblems.get(key) {
        let [w, h] = tex.size();
        let scale = (slot.x / w.max(1) as f32).min(slot.y / h.max(1) as f32);
        let size = egui::vec2(w as f32 * scale, h as f32 * scale);
        egui::Image::new((tex.id(), size)).paint_at(ui, egui::Rect::from_center_size(rect.center(), size));
    }
}

/// A grid cell with its contents centred vertically in a full-height row.
fn cell(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(egui::vec2(0.0, ROW_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_height(ROW_H);
        add(ui);
    });
}

/// One player's cells: name, emblem, rank, wins, crest, mastery.
fn rank_cells(ui: &mut egui::Ui, row: Option<&RankRow>, emblems: &Emblems) {
    let Some(row) = row else {
        for _ in 0..6 {
            cell(ui, |_| {});
        }
        return;
    };
    let who = match (row.champion.is_empty(), row.name.is_empty()) {
        (false, false) => format!("{}  ·  {}", row.champion, row.name),
        (false, true) => row.champion.clone(),
        (true, false) => row.name.clone(),
        (true, true) => "Hidden".to_string(),
    };
    // You are the one thing in frost.
    let who_text = if row.is_me { strong(who).size(14.0).color(FROST) } else { RichText::new(who).size(14.0).color(INK) };
    cell(ui, |ui| {
        ui.label(who_text);
    });
    cell(ui, |ui| emblem(ui, emblems, &row.tier, EMBLEM_SLOT));
    let rank = if row.rank.is_empty() { "—" } else { row.rank.as_str() };
    cell(ui, |ui| {
        ui.label(RichText::new(rank).size(14.0).color(tier_color(&row.tier)));
    });
    cell(ui, |ui| {
        ui.label(RichText::new(win_rate(row.win_rate, row.games, row.wins)).size(13.0).color(win_rate_color(row.win_rate)));
    });
    let crest = format!("MASTERY{}", row.mastery_level.clamp(0, 10));
    cell(ui, |ui| emblem(ui, emblems, &crest, CREST_SLOT));
    cell(ui, |ui| {
        let color = if row.mastery_level >= 7 { NEUTRAL } else { DIM };
        let text = mastery(row.mastery_level, row.mastery_points);
        ui.label(RichText::new(if text.is_empty() { "—".into() } else { text }).size(13.0).color(color));
    });
}

/// Both teams in one table, allies on the left, enemies on the right, so
/// every column and row lines up.
fn ranks_panel(ui: &mut egui::Ui, rows: &[RankRow], emblems: &Emblems) {
    let allies: Vec<&RankRow> = rows.iter().filter(|r| r.ally).collect();
    let enemies: Vec<&RankRow> = rows.iter().filter(|r| !r.ally).collect();
    let n = allies.len().max(enemies.len());
    let both = !enemies.is_empty();
    egui::Grid::new("ranks").num_columns(if both { 13 } else { 6 }).spacing([14.0, 0.0]).show(ui, |ui| {
        let head = |ui: &mut egui::Ui, title: &str| {
            cell(ui, |ui| {
                ui.label(strong(title).size(13.0).color(DIM));
            });
            for _ in 0..5 {
                cell(ui, |_| {});
            }
        };
        head(ui, "Your team");
        if both {
            cell(ui, |ui| ui.add_space(18.0)); // gap between the teams
            head(ui, "Enemy team");
        }
        ui.end_row();
        for i in 0..n {
            rank_cells(ui, allies.get(i).copied(), emblems);
            if both {
                cell(ui, |ui| ui.add_space(18.0));
                rank_cells(ui, enemies.get(i).copied(), emblems);
            }
            ui.end_row();
        }
    });
}

/// One small number centred at `at`.
fn gold_tag(ctx: &egui::Context, id: &str, at: egui::Pos2, label: Option<&str>, diff: i64) {
    gold_tag_par(ctx, id, at, label, diff, None);
}

/// A gold number, with my lane's par and win chance under it when given.
fn gold_tag_par(ctx: &egui::Context, id: &str, at: egui::Pos2, label: Option<&str>, diff: i64, par: Option<&proto::LanePar>) {
    egui::Area::new(egui::Id::unique(id)).fixed_pos(at).pivot(egui::Align2::CENTER_CENTER).interactable(false).show(ctx, |ui| {
        // Never wrap: the box keeps last frame's width, and a number that
        // grew (0 -> +1,250) would otherwise wrap into a vertical column.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(11, 18, 24, 236))
            .stroke(egui::Stroke::new(1.0, diff_color(diff).gamma_multiply(0.45)))
            .corner_radius(if par.is_some() { 12.0 } else { 14.0 })
            .inner_margin(egui::Margin::symmetric(10, 3))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let number = strong(gold_diff(diff)).size(14.0).color(diff_color(diff));
                    match label {
                        Some(l) => {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(l).size(12.0).color(DIM));
                                ui.label(number);
                            });
                        }
                        None => {
                            ui.label(number);
                        }
                    }
                    if let Some(p) = par {
                        // Above par is a better than even lane.
                        let color = if p.win_pct >= 50.0 { diff_color(1) } else { diff_color(-1) };
                        ui.label(RichText::new(format!("par {} · {:.0}%", gold_diff(p.par), p.win_pct)).size(11.5).color(color));
                    }
                });
            });
    });
}

/// Gold differences between each pair of lane opponents on the Tab
/// scoreboard, plus the team total above the rows.
fn gold_on_scoreboard(ctx: &egui::Context, state: &State, screen: egui::Rect) {
    let sb = state.scoreboard;
    let point = |fy: f32| egui::pos2(screen.width() * sb.x.clamp(0.0, 1.0), screen.height() * fy.clamp(0.0, 1.0));
    for lane in &state.gold.lanes {
        let id = format!("gold-row-{}", lane.row);
        let par = state.gold.par.as_ref().filter(|p| p.row == lane.row);
        gold_tag_par(ctx, &id, point(sb.first_row + sb.row_step * lane.row as f32), None, lane.diff, par);
    }
    gold_tag(ctx, "gold-team", point(sb.total_y), Some("Team"), state.gold.team_diff);
}

pub fn draw(ctx: &egui::Context, state: &State, emblems: &Emblems) {
    let screen = ctx.viewport_rect();
    let at = |frac: (f32, f32)| egui::pos2(screen.width() * frac.0.clamp(0.0, 0.95), screen.height() * frac.1.clamp(0.0, 0.95));

    if state.show_ranks && !state.rows.is_empty() {
        egui::Area::new(egui::Id::unique("ranks")).fixed_pos(at(state.ranks_pos)).interactable(false).show(ctx, |ui| {
            panel_frame().show(ui, |ui| {
                ranks_panel(ui, &state.rows, emblems);
            });
        });
    }
    if state.gold_visible() {
        gold_on_scoreboard(ctx, state, screen);
    }
    if state.shop_visible() {
        shop_frames(ctx, state, screen);
    }
}

/// A gold frame around each shop card holding a tagged unit; with outlines
/// on, a thin frame around every card.
fn shop_frames(ctx: &egui::Context, state: &State, screen: egui::Rect) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("tft-shop")));
    let zoom = ctx.zoom_factor().max(0.1);
    for slot in &state.shop {
        let (x, y, w, h) = slot.rect;
        // The drawing area is in points; the fractions are of the screen.
        let r = egui::Rect::from_min_size(
            egui::pos2(screen.left() + screen.width() * x, screen.top() + screen.height() * y),
            egui::vec2(screen.width() * w, screen.height() * h),
        );
        if slot.tagged {
            let gold = egui::Color32::from_rgb(255, 196, 64);
            painter.rect_stroke(r.expand(2.0 / zoom), 6.0, egui::Stroke::new(4.0 / zoom, gold), egui::StrokeKind::Outside);
            painter.text(r.left_top() + egui::vec2(6.0, 4.0) / zoom, egui::Align2::LEFT_TOP, "★", egui::FontId::proportional(16.0 / zoom), gold);
        } else if state.shop_outline {
            painter.rect_stroke(r, 4.0, egui::Stroke::new(1.5 / zoom, egui::Color32::from_rgb(200, 210, 225)), egui::StrokeKind::Inside);
        }
    }
}

/// Sample content for `--demo`.
pub fn demo_messages() -> Vec<Message> {
    let row = |ally: bool, me: bool, name: &str, champ: &str, rank: &str, tier: &str, wr: f32, games: u32| RankRow {
        ally,
        is_me: me,
        name: name.into(),
        champion: champ.into(),
        rank: rank.into(),
        tier: tier.into(),
        // Like the real data: a win rate for me, wins only for everyone else.
        win_rate: (me && games > 0).then_some(wr),
        games,
        wins: (games as f32 * wr / 100.0) as u32,
        // Sample mastery: more games, more points.
        mastery_level: if games > 0 { (games as i64 / 40 + 1).min(10) } else { 0 },
        mastery_points: games as i64 * 1_150,
        opgg: if name.is_empty() { String::new() } else { format!("https://www.op.gg/summoners/na/{name}-NA1") },
        // Sample account level.
        account_level: if name.is_empty() { 0 } else { 30 + games * 2 },
        // Sample icon ids; their images come with --emblems as icon-<id>.png.
        profile_icon: if name.is_empty() { 0 } else { [29, 588, 4568, 5208, 785, 1665, 3505, 4884, 23, 6][(games % 10) as usize] },
    };
    let lane = |pos: &str, row: u32, diff: i64| GoldLane { position: pos.into(), diff, row, ..Default::default() };
    vec![
        Message::Ranks {
            rows: vec![
                row(true, false, "TopAlly", "Garen", "Gold II 45 LP", "GOLD", 52.0, 120),
                row(true, false, "JungleAlly", "Vi", "Platinum IV 3 LP", "PLATINUM", 57.0, 88),
                row(true, true, "You", "Ahri", "Emerald III 71 LP", "EMERALD", 61.0, 203),
                row(true, false, "AdcAlly", "Jinx", "Unranked", "", 0.0, 0),
                row(true, false, "SupAlly", "Lulu", "Silver I 90 LP", "SILVER", 43.0, 61),
                row(false, false, "TopFoe", "Darius", "Diamond IV 12 LP", "DIAMOND", 55.0, 310),
                row(false, false, "JungleFoe", "Lee Sin", "Master 312 LP", "MASTER", 58.0, 420),
                row(false, false, "MidFoe", "Zed", "Gold I 0 LP", "GOLD", 49.0, 75),
                row(false, false, "", "Caitlyn", "", "", 0.0, 0),
                row(false, false, "SupFoe", "Thresh", "Bronze II 20 LP", "BRONZE", 47.0, 34),
            ],
        },
        Message::Gold(Gold {
            par: Some(proto::LanePar { row: 2, par: 1450, win_pct: 46.0 }),
            lanes: vec![lane("TOP", 0, 333), lane("JUNGLE", 1, -350), lane("MIDDLE", 2, 1250), lane("BOTTOM", 3, -450), lane("UTILITY", 4, 0)],
            team_diff: 783,
        }),
        Message::Show { ranks: true, gold: true },
    ]
}

#[cfg(test)]
mod tag_tests {
    use super::*;

    /// Lay out one gold tag on a fresh frame and return its box.
    fn tag_box(par: Option<proto::LanePar>) -> egui::Rect {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2560.0, 1440.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            gold_tag_par(&ctx, "t", egui::pos2(1280.0, 500.0), None, 1250, par.as_ref());
        });
        out.textures_delta.clear(); // no renderer here
        ctx.memory(|m| m.area_rect(egui::Id::unique("t"))).expect("the tag was drawn")
    }

    /// Several frames in a row, as in a game: the number grows from 0 and
    /// the par line arrives later. Returns the box after each frame.
    fn tag_boxes(frames: &[(i64, Option<proto::LanePar>)], zoom: f32) -> Vec<egui::Rect> {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        ctx.set_zoom_factor(zoom);
        frames
            .iter()
            .map(|(diff, par)| {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2560.0, 1440.0))), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    let ctx = ui.ctx().clone();
                    gold_tag_par(&ctx, "t", egui::pos2(900.0, 500.0), None, *diff, par.as_ref());
                });
                out.textures_delta.clear();
                ctx.memory(|m| m.area_rect(egui::Id::unique("t"))).expect("drawn")
            })
            .collect()
    }

    #[test]
    fn gold_numbers_stay_flat_as_they_change() {
        let par = Some(proto::LanePar { row: 2, par: 1450, win_pct: 46.0 });
        let frames = [(0, None), (0, None), (40, None), (1250, None), (1250, par.clone()), (-12_400, par.clone()), (5, None)];
        for zoom in [1.0, 1.25, 1.5] {
            for (i, r) in tag_boxes(&frames, zoom).iter().enumerate() {
                assert!(r.width() > r.height() && r.height() < 60.0 * zoom, "zoom {zoom}, frame {i} ({:?}): {:.0} wide, {:.0} tall", frames[i].0, r.width(), r.height());
            }
        }
    }

    #[test]
    fn gold_numbers_lie_flat_from_the_first_frame() {
        for par in [None, Some(proto::LanePar { row: 2, par: 1450, win_pct: 46.0 })] {
            let r = tag_box(par.clone());
            assert!(r.width() > r.height(), "tag is {:.0} wide and {:.0} tall (par line: {})", r.width(), r.height(), par.is_some());
            assert!(r.height() < 60.0, "one or two lines, not one per character: {:.0} tall", r.height());
        }
    }
}
