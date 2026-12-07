//! Checks champion detection on made-up HUD frames: real ability icons at a
//! random size and place, cooldown-dimmed with numbers, framed, next to the
//! passive and summoner spells, over a busy background, blurred and saved as
//! JPEG. Usage: synthetic <championFull.json> <icon folder> [frames]
use image::{imageops, Rgb, RgbImage};
use vision::{classify, Matcher};

fn rng(seed: &mut u64) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed % 1_000_000) as f32 / 1_000_000.0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let full: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let dir = std::path::PathBuf::from(&args[2]);
    let frames: usize = args.get(3).and_then(|n| n.parse().ok()).unwrap_or(20);
    let mut champs = Vec::new();
    for c in full["data"].as_object().unwrap().values() {
        let spells: Vec<RgbImage> = c["spells"].as_array().unwrap().iter().map(|s| image::open(dir.join(s["image"]["full"].as_str().unwrap())).unwrap().to_rgb8()).collect();
        if spells.len() == 4 {
            champs.push((c["id"].as_str().unwrap().to_string(), c["name"].as_str().unwrap().to_string(), [spells[0].clone(), spells[1].clone(), spells[2].clone(), spells[3].clone()]));
        }
    }
    let icons: Vec<[RgbImage; 4]> = champs.iter().map(|c| c.2.clone()).collect();
    let t = std::time::Instant::now();
    let m = Matcher::new(champs);
    println!("{} champions loaded in {:?}", m.champions.len(), t.elapsed());

    let (fw, fh) = (2560u32, 1440u32);
    let mut seed = 0x9E3779B97F4A7C15u64;
    // SYNTH_DUMP=<dir>: just save frames (named <n>_<champion id>.png).
    if let Ok(dir) = std::env::var("SYNTH_DUMP") {
        for n in 0..frames {
            let share: f32 = std::env::var("SYNTH_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(0.041);
            let (truth, f) = make(fw, fh, share * fh as f32, &icons, &mut seed);
            f.save(std::path::Path::new(&dir).join(format!("{n:02}_{}.png", m.champions[truth].id))).unwrap();
        }
        return;
    }
    let (mut right, mut confident_wrong, mut unsure) = (0, 0, 0);
    let per_group = frames / 3;
    for (g, size_share) in [0.030f32, 0.041, 0.055].into_iter().enumerate() {
        let size = size_share * fh as f32;
        let made: Vec<(usize, RgbImage)> = (0..per_group).map(|_| make(fw, fh, size, &icons, &mut seed)).collect();
        let t = std::time::Instant::now();
        let calib: Vec<RgbImage> = made.iter().take(8).map(|(_, f)| f.clone()).collect();
        let layout = vision::calibrate(&calib, &m);
        println!("HUD size {:.0}px: calibrated {} in {:?}", size, if layout.is_some() { "ok" } else { "FAILED" }, t.elapsed());
        let Some(layout) = layout else { unsure += made.len(); continue };
        println!("  ability R at x {:.3} y {:.3} size {:.3}", layout.slots[3].x, layout.slots[3].y, layout.slots[3].w);
        for (n, (truth, f)) in made.iter().enumerate() {
            match classify(f, &layout, &m) {
                Some(d) if d.confident() => {
                    if d.champion == *truth { right += 1 } else { confident_wrong += 1 }
                    println!("  {g}.{n:>2} {:<12} -> {:<12} score {:.2} margin {:.2}", m.champions[*truth].name, m.champions[d.champion].name, d.score, d.margin);
                }
                other => {
                    unsure += 1;
                    println!("  {g}.{n:>2} {:<12} -> unsure {:?}", m.champions[*truth].name, other.map(|d| (m.champions[d.champion].name.clone(), d.score, d.margin)));
                }
            }
        }
    }
    println!("\nright {right}, wrong but confident {confident_wrong}, unsure {unsure} (of {})", per_group * 3);
}

/// One made-up frame with a random champion's ability bar at `size` pixels.
fn make(fw: u32, fh: u32, size: f32, icons: &[[RgbImage; 4]], seed: &mut u64) -> (usize, RgbImage) {
    let pitch = size * 1.16;
    let truth = (rng(seed) * icons.len() as f32) as usize % icons.len();
    let phase = rng(seed) * 100.0;
    let mut f = RgbImage::from_fn(fw, fh, |x, y| {
        let v = ((x as f32 * 0.013 + phase).sin() * 60.0 + (y as f32 * 0.021 + phase).cos() * 50.0 + 90.0) as u8;
        Rgb([v / 2 + 30, v, v / 3 + 40])
    });
    let x0 = (fw as f32 * 0.5 - pitch * 2.0) as i64;
    let y0 = (fh as f32 * 0.93 - size) as i64;
    imageops::overlay(&mut f, &RgbImage::from_pixel((pitch * 7.0) as u32, (size * 2.2) as u32, Rgb([14, 18, 24])), x0 - (pitch * 1.6) as i64, y0 - (size * 0.4) as i64);
    let other = &icons[(truth + 7) % icons.len()];
    let put = |f: &mut RgbImage, img: &RgbImage, x: i64, s: f32, dim: bool| {
        let s = s as u32;
        // A thin muted frame, as on the real HUD (its gaps measure about 40 of 255).
        imageops::overlay(f, &RgbImage::from_pixel(s + 4, s + 4, Rgb([70, 62, 48])), x - 2, y0 - 2);
        let mut icon = imageops::resize(img, s, s, imageops::FilterType::Triangle);
        if dim {
            for p in icon.pixels_mut() {
                *p = Rgb([p[0] / 3, p[1] / 3, p[2] / 3]);
            }
            imageops::overlay(&mut icon, &RgbImage::from_pixel(s / 4, s / 3, Rgb([230, 230, 230])), (s * 3 / 8) as i64, (s / 3) as i64);
        }
        imageops::overlay(f, &icon, x, y0);
    };
    put(&mut f, &other[0], x0 - (pitch * 1.2) as i64, size * 0.7, false);
    for (k, icon) in icons[truth].iter().enumerate() {
        let dim = rng(seed) < 0.3;
        put(&mut f, icon, x0 + (pitch * k as f32) as i64, size, dim);
    }
    put(&mut f, &other[1], x0 + (pitch * 4.3) as i64, size * 0.8, false);
    put(&mut f, &other[2], x0 + (pitch * 5.2) as i64, size * 0.8, false);
    let f = imageops::resize(&imageops::resize(&f, fw / 2, fh / 2, imageops::FilterType::Triangle), fw, fh, imageops::FilterType::Triangle);
    let mut jpg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 55).encode_image(&f).unwrap();
    (truth, image::load_from_memory(&jpg).unwrap().to_rgb8())
}
