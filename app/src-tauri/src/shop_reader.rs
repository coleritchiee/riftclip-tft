//! Frames tagged units in TFT's shop: while a TFT game runs (and the setting
//! is on), the five shop cards' names are read off the screen about twice a
//! second with Windows' text recognition, matched to units, and the cards
//! holding a tagged unit (Lines > Shop tags) are framed by the overlay.
//! Only the screen is read, never the game.

use crate::{commands, current_settings, log, AppState};
use engine::runner::Command;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// Start reading the shop, unless already reading. Stops when
/// `AppState::tft_shop_reading` is cleared (the match ended) or the setting
/// is turned off.
pub fn start(app: AppHandle) {
    if app.state::<AppState>().tft_shop_reading.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let reader = match recorder::screen_text::ScreenText::new() {
            Ok(r) => r,
            Err(e) => {
                log(&state.base_dir, &format!("shop highlight: text recognition is not available: {e}"));
                state.tft_shop_reading.store(false, Ordering::SeqCst);
                return;
            }
        };
        log(&state.base_dir, "shop highlight: reading the shop");
        let mut settings = current_settings(&state);
        let mut units: Vec<(String, String)> = Vec::new();
        let mut tagged: BTreeSet<String> = BTreeSet::new();
        let mut loaded = Instant::now() - Duration::from_secs(60);
        let mut last: Option<proto::Message> = None;
        let mut failed = false;
        while state.tft_shop_reading.load(Ordering::SeqCst) {
            // Settings and tags can change during the game: look again every few seconds.
            if loaded.elapsed() > Duration::from_secs(4) {
                loaded = Instant::now();
                settings = current_settings(&state);
                if !settings.tft_shop_highlight {
                    break;
                }
                if let Some(data) = commands::tft_dataset(&state) {
                    units = data.units.values().filter(|u| u.cost > 0).map(|u| (u.api.clone(), u.name.clone())).collect();
                    tagged = tft::shop::tagged_units(&data, &commands::read_tft_tags(&state).current).into_keys().collect();
                }
            }
            let l = settings.tft_shop;
            let cards = tft::shop::slot_rects(&tft::shop::ShopLayout { x: l.x, y: l.y, step: l.step, width: l.width, height: l.height });
            let names: Vec<tft::shop::Rect> = cards.iter().map(|c| tft::shop::name_rect(*c)).collect();
            match reader.read(&names) {
                Ok(texts) => {
                    failed = false;
                    let slots = cards
                        .iter()
                        .zip(texts)
                        .map(|(rect, text)| {
                            let api = tft::shop::match_name(&text, units.iter().map(|(a, n)| (a.as_str(), n.as_str())));
                            proto::ShopSlot {
                                rect: *rect,
                                tagged: api.is_some_and(|a| tagged.contains(a)),
                                name: api.and_then(|a| units.iter().find(|(x, _)| x == a)).map(|(_, n)| n.clone()).unwrap_or_default(),
                            }
                        })
                        .collect();
                    let msg = proto::Message::Shop { slots, outline: settings.tft_shop_outline };
                    if last.as_ref() != Some(&msg) {
                        state.send(Command::Overlay(msg.clone()));
                        last = Some(msg);
                    }
                }
                Err(e) if !failed => {
                    failed = true;
                    log(&state.base_dir, &format!("shop highlight: could not read the shop: {e}"));
                }
                Err(_) => {}
            }
            std::thread::sleep(Duration::from_millis(450));
        }
        state.send(Command::Overlay(proto::Message::Shop { slots: Vec::new(), outline: false }));
        state.tft_shop_reading.store(false, Ordering::SeqCst);
        log(&state.base_dir, "shop highlight: stopped");
    });
}
