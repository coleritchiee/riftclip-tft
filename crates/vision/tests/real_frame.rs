//! A real in-game screenshot (1000x563, Kalista at level 1, so three of her
//! four abilities are greyed out) over snowy scenery. Earlier versions read
//! the scenery as Sejuani or Braum with more confidence than the real bar.

use vision::image::{self, RgbImage};
use vision::Matcher;

fn matcher() -> Matcher {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/icons");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().split_once('-').map(|(n, _)| n.to_string()))
        .collect();
    names.sort();
    names.dedup();
    let champs = names
        .into_iter()
        .map(|n| {
            let icon = |k: usize| image::open(dir.join(format!("{n}-{k}.png"))).unwrap().to_rgb8();
            let icons: [RgbImage; 4] = [icon(0), icon(1), icon(2), icon(3)];
            (n.clone(), n, icons)
        })
        .collect();
    Matcher::new(champs)
}

fn frame() -> RgbImage {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kalista-1000x563.jpg");
    image::open(path).unwrap().to_rgb8()
}

#[test]
fn finds_the_real_ability_bar_not_the_scenery() {
    let m = matcher();
    let d = vision::find_layout(&frame(), &m).expect("an ability bar");
    assert_eq!(m.champions[d.champion].name, "Kalista", "{d:?}");
    assert!(d.confident(), "{d:?}");
    // The bar is at the bottom middle of the screen.
    let r = d.layout.slots[3];
    assert!((r.y - 0.914).abs() < 0.02 && (r.x - 0.489).abs() < 0.02, "R icon at {r:?}");
}

#[test]
fn a_place_off_the_hud_panel_is_not_read() {
    let m = matcher();
    // Where the scenery was once mistaken for Braum's abilities.
    let s = |x: f32| vision::Rect { x, y: 0.859, w: 0.027, h: 0.048 };
    let layout = vision::Layout { slots: [s(0.546), s(0.588), s(0.630), s(0.673)] };
    assert!(vision::classify(&frame(), &layout, &m).is_none());
}
