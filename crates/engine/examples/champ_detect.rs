//! Look for the champion in one clip or screenshot, the way "Recognise from
//! video" does, and save a picture showing where it found the ability bar.
//!
//!   cargo run --release -p engine --example champ_detect -- <clip.mp4|screenshot.png> [seconds into the clip]
//!
//! Writes `<input>.detect.png` next to the input: the bottom of the frame
//! with a box around each ability icon it matched.

use library::Ffmpeg;
use std::path::PathBuf;
use vision::image::{Rgb, RgbImage};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(input) = args.first().map(PathBuf::from) else {
        eprintln!("usage: champ_detect <clip.mp4|screenshot.png> [seconds]");
        std::process::exit(2);
    };
    let at: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5.0);

    let cache = std::env::temp_dir().join("riftclip-ddragon");
    println!("Getting ability icons (cached in {}) ...", cache.display());
    let icons = league::ddragon::ability_icons(&cache).expect("could not get the ability icons from Data Dragon");
    let m = engine::champdetect::matcher(&icons);
    println!("{} champions", m.champions.len());

    let ext = input.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let frame: RgbImage = if ["png", "jpg", "jpeg"].contains(&ext.as_str()) {
        vision::image::open(&input).expect("could not read the picture").to_rgb8()
    } else {
        let png = Ffmpeg::locate(None).frame_png(&input, at).expect("ffmpeg could not read a frame");
        vision::image::load_from_memory(&png).expect("bad frame").to_rgb8()
    };
    println!("Frame {}x{}", frame.width(), frame.height());

    let t = std::time::Instant::now();
    let Some(d) = vision::find_layout(&frame, &m) else {
        println!("No ability bar found ({:?}).", t.elapsed());
        return;
    };
    let r = d.layout.slots[3];
    println!(
        "Best guess: {} (score {:.2}, ahead of the next by {:.2}; {}) in {:?}",
        m.champions[d.champion].name,
        d.score,
        d.margin,
        if d.confident() { "sure" } else { "NOT sure" },
        t.elapsed()
    );
    println!("R icon at x {:.3} y {:.3}, {:.3} of the height ({:.0} px)", r.x, r.y, r.h, r.h * frame.height() as f32);

    // The bottom part of the frame, with the matched icons boxed.
    let (w, h) = frame.dimensions();
    let y0 = (h as f32 * 0.7) as u32;
    let mut out = vision::image::imageops::crop_imm(&frame, 0, y0, w, h - y0).to_image();
    for s in d.layout.slots {
        let (x, y, sw, sh) = ((s.x * w as f32) as i64, (s.y * h as f32) as i64 - y0 as i64, (s.w * w as f32) as i64, (s.h * h as f32) as i64);
        for t in 0..2 {
            for i in 0..sw {
                put(&mut out, x + i, y - 1 - t);
                put(&mut out, x + i, y + sh + t);
            }
            for j in 0..sh {
                put(&mut out, x - 1 - t, y + j);
                put(&mut out, x + sw + t, y + j);
            }
        }
    }
    let dst = input.with_extension("detect.png");
    out.save(&dst).expect("could not save the picture");
    println!("Saved {}", dst.display());
}

fn put(img: &mut RgbImage, x: i64, y: i64) {
    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
        img.put_pixel(x as u32, y as u32, Rgb([255, 0, 255]));
    }
}
