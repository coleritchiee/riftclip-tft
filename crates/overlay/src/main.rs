// No console window when started by the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! The in-game overlay: a transparent, click-through, always-on-top window
//! that draws the rank and gold panels. It is told what to show through JSON
//! lines on standard input (see the `proto` crate) and exits when that closes.
//!
//!   riftclip-overlay          normal mode, driven by the app
//!   riftclip-overlay --demo        show the rank panel with sample data
//!   riftclip-overlay --demo-gold   show sample gold numbers where the scoreboard rows are
//!   riftclip-overlay --demo-shop   outline TFT's five shop cards and frame two of them
//!   --transparency colorkey|alpha|none   how the see-through background is made
//!   --log FILE                           write a diagnostic log
//!   --protocol                           print the message version and exit
//!   --emblems FOLDER                     ranked emblems (emblem-<tier>.png) for the demo

mod emblem;
mod format;
mod panels;
mod platform;

use eframe::egui;
use proto::Message;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex, OnceLock};

static LOG: OnceLock<Mutex<std::fs::File>> = OnceLock::new();

/// Appends a line to the file given with `--log`, if any. Used to diagnose
/// why panels do not appear, since the overlay has no console.
pub fn log(line: &str) {
    if let Some(file) = LOG.get() {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(file.lock().unwrap(), "[{secs}] {line}");
    }
}

/// Everything the panels draw from; written by the input thread.
#[derive(Default)]
pub struct State {
    pub rows: Vec<proto::RankRow>,
    pub gold: proto::Gold,
    pub show_ranks: bool,
    pub show_gold: bool,
    pub ranks_pos: (f32, f32),
    pub gold_pos: (f32, f32),
    pub scale: f32,
    pub scoreboard: proto::Scoreboard,
    /// Tab is held while League is the active window (the scoreboard is up).
    pub tab_held: bool,
    /// Demo mode: gold numbers show without Tab.
    pub demo: bool,
    /// Ranked emblem files by tier, and whether they changed since loaded.
    pub emblem_files: Vec<(String, String)>,
    pub emblems_changed: bool,
    /// TFT shop cards, and whether every card is outlined.
    pub shop: Vec<proto::ShopSlot>,
    pub shop_outline: bool,
}

impl State {
    fn new() -> Self {
        State { ranks_pos: (0.35, 0.2), gold_pos: (0.01, 0.3), scale: 1.0, scoreboard: proto::Scoreboard::default(), ..Default::default() }
    }

    fn apply(&mut self, msg: Message) {
        match msg {
            Message::Ranks { rows } => self.rows = rows,
            Message::Emblems { files } => {
                self.emblem_files = files;
                self.emblems_changed = true;
            }
            Message::Gold(gold) => self.gold = gold,
            Message::Show { ranks, gold } => {
                self.show_ranks = ranks;
                self.show_gold = gold;
            }
            Message::Config { ranks_pos, gold_pos, scale, scoreboard } => {
                self.ranks_pos = ranks_pos;
                self.gold_pos = gold_pos;
                self.scoreboard = scoreboard;
                self.scale = scale.clamp(0.5, 3.0);
            }
            Message::Shop { slots, outline } => {
                self.shop = slots;
                self.shop_outline = outline;
            }
        }
    }

    /// Something to draw over TFT's shop.
    pub fn shop_visible(&self) -> bool {
        self.shop_outline || self.shop.iter().any(|s| s.tagged)
    }

    /// Gold numbers are drawn only while the scoreboard is up.
    pub fn gold_visible(&self) -> bool {
        self.show_gold && (self.tab_held || self.demo)
    }

    fn anything_visible(&self) -> bool {
        self.show_ranks || self.gold_visible() || self.shop_visible()
    }
}

struct Overlay {
    state: Arc<Mutex<State>>,
    placed: bool,
    frames: u64,
    last_shown: (bool, bool),
    window: platform::Window,
    /// Ranked emblems by tier, loaded on the drawing thread.
    emblems: std::collections::HashMap<String, egui::TextureHandle>,
}

impl eframe::App for Overlay {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0] // fully transparent background
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        // Cover the monitor once its size is known.
        if !self.placed {
            if let Some(size) = ctx.input(|i| i.viewport().monitor_size) {
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(0.0, 0.0)));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                self.placed = true;
                log(&format!("monitor size {size:?}, window resized to cover it"));
            }
        }
        let mut state = self.state.lock().unwrap();
        if std::mem::take(&mut state.emblems_changed) {
            for (tier, path) in &state.emblem_files {
                match emblem::load(std::path::Path::new(path)) {
                    Some(img) => {
                        let tex = ctx.load_texture(format!("emblem-{tier}"), img, egui::TextureOptions::LINEAR);
                        self.emblems.insert(tier.clone(), tex);
                    }
                    None => log(&format!("could not load the emblem {path}")),
                }
            }
            log(&format!("{} ranked emblems loaded", self.emblems.len()));
        }
        self.frames += 1;
        let shown = (state.show_ranks, state.gold_visible());
        if self.frames <= 3 || shown != self.last_shown {
            self.last_shown = shown;
            log(&format!(
                "frame {}: drawing area {:?}, ranks shown {} ({} rows), gold shown {}",
                self.frames,
                ctx.viewport_rect(),
                shown.0,
                state.rows.len(),
                shown.1
            ));
            // The windowing library may have changed styles since creation.
            if self.frames == 2 {
                self.window.make_overlay();
            }
            log(&format!("window: {}", self.window.describe()));
        }
        if (ctx.zoom_factor() - state.scale).abs() > 0.001 {
            ctx.set_zoom_factor(state.scale);
        }
        panels::draw(ctx, &state, &self.emblems);
    }
}

/// `emblem-<tier>.png` and `mastery-<level>.png` files in a folder, as
/// ("GOLD" / "MASTERY7", path).
fn emblem_files(dir: &std::path::Path) -> Vec<(String, String)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".png")?;
            let key = match stem.strip_prefix("emblem-") {
                Some(tier) => tier.to_ascii_uppercase(),
                None => format!("MASTERY{}", stem.strip_prefix("mastery-")?.parse::<u32>().ok()?),
            };
            Some((key, e.path().to_string_lossy().into_owned()))
        })
        .collect()
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--protocol") {
        println!("{}", proto::PROTOCOL);
        return Ok(());
    }
    // --demo shows the rank panel; --demo-gold shows the scoreboard gold
    // numbers (always, so they can be lined up with the real scoreboard).
    let demo_gold = args.iter().any(|a| a == "--demo-gold");
    let demo_shop = args.iter().any(|a| a == "--demo-shop");
    let demo = demo_gold || demo_shop || args.iter().any(|a| a == "--demo");
    if let Some(path) = args.iter().position(|a| a == "--log").and_then(|i| args.get(i + 1)) {
        if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = LOG.set(Mutex::new(file));
        }
    }
    let transparency = args
        .iter()
        .position(|a| a == "--transparency")
        .and_then(|i| args.get(i + 1))
        .and_then(|m| platform::Transparency::parse(m))
        .unwrap_or(platform::Transparency::ColorKey);
    platform::set_mode(transparency);
    log(&format!("overlay starting (demo: {demo}, transparency: {transparency:?})"));
    let state = Arc::new(Mutex::new(State::new()));
    if demo {
        let mut s = state.lock().unwrap();
        s.demo = true;
        for m in panels::demo_messages() {
            s.apply(m);
        }
        if let Some(dir) = args.iter().position(|a| a == "--emblems").and_then(|i| args.get(i + 1)) {
            s.apply(Message::Emblems { files: emblem_files(std::path::Path::new(dir)) });
        }
        s.show_ranks = !demo_gold && !demo_shop;
        s.show_gold = demo_gold;
        if demo_shop {
            // The default 16:9 layout (Settings > Teamfight Tactics can move it).
            let slots = (0..5)
                .map(|i| proto::ShopSlot { rect: (0.2505 + 0.1051 * i as f32, 0.858, 0.101, 0.134), tagged: i == 1 || i == 3, name: String::new() })
                .collect();
            s.apply(Message::Shop { slots, outline: true });
        }
        println!("Showing demo panels. Press Ctrl+C in this window to close the overlay.");
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Riftclip Overlay")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_mouse_passthrough(true)
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_visible(demo)
            .with_position([0.0, 0.0])
            .with_inner_size([1280.0, 720.0]),
        ..Default::default()
    };

    let thread_state = state.clone();
    eframe::run_native(
        "Riftclip Overlay",
        options,
        Box::new(move |cc| {
            let window = platform::Window::from_creation(cc);
            // Panels grow to fit their text; nothing on the overlay wraps.
            cc.egui_ctx.all_styles_mut(|s| s.wrap_mode = Some(egui::TextWrapMode::Extend));
            log(&format!("window created, native handle found: {}", window.is_valid()));
            window.make_overlay();
            log(&format!("window after setup: {}", window.describe()));
            // Watch the scoreboard key: the game keeps it (nothing is claimed),
            // the overlay only reads whether it is held.
            {
                let (ctx, state) = (cc.egui_ctx.clone(), thread_state.clone());
                std::thread::spawn(move || loop {
                    let held = platform::scoreboard_key_held();
                    let changed = {
                        let mut s = state.lock().unwrap();
                        let changed = s.tab_held != held;
                        s.tab_held = held;
                        changed.then(|| s.anything_visible())
                    };
                    if let Some(visible) = changed {
                        window.set_visible(visible);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(visible));
                        ctx.request_repaint();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(30));
                });
            }
            if !demo {
                let ctx = cc.egui_ctx.clone();
                std::thread::spawn(move || {
                    for line in std::io::stdin().lock().lines() {
                        let Ok(line) = line else { break };
                        let Some(msg) = Message::from_line(&line) else {
                            log("ignored a line that is not a known message");
                            continue;
                        };
                        match &msg {
                            Message::Ranks { rows } => log(&format!("received ranks: {} rows", rows.len())),
                            Message::Emblems { files } => log(&format!("received {} emblem files", files.len())),
                            Message::Gold(g) => log(&format!("received gold: {} lanes, team {}", g.lanes.len(), g.team_diff)),
                            Message::Show { ranks, gold } => log(&format!("received show: ranks {ranks}, gold {gold}")),
                            Message::Config { .. } => log("received config"),
                            Message::Shop { slots, outline } => log(&format!("received shop: {} tagged, outline {outline}", slots.iter().filter(|s| s.tagged).count())),
                        }
                        let visible = {
                            let mut s = thread_state.lock().unwrap();
                            s.apply(msg);
                            s.anything_visible()
                        };
                        // Hidden entirely when there is nothing to draw, so the
                        // overlay costs nothing most of the time.
                        // Shown without activating so the game keeps focus; the
                        // UI library is told as well so it paints the window.
                        window.set_visible(visible);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(visible));
                        ctx.request_repaint();
                    }
                    // The app closed our input: it is gone or the game ended.
                    log("input closed, exiting");
                    std::process::exit(0);
                });
            }
            Ok(Box::new(Overlay { state, placed: false, frames: 0, last_shown: (false, false), window, emblems: Default::default() }))
        }),
    )
}
