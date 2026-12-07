//! Telling which champion a League clip shows, from the ability icons in the
//! HUD (Q, W, E, R next to the portrait). Unlike the portrait, they look the
//! same in almost every skin, and every champion's four are unique.
//!
//! Each icon is reduced to a small colour thumbnail, made zero-mean and unit
//! length, so comparing two is a dot product (normalised correlation) that
//! ignores brightness and contrast: an ability dimmed by its cooldown still
//! matches. Where the ability bar is depends on the resolution and League's
//! HUD scale, so it is searched for once ([`find_layout`]) and the layout is
//! then reused for other frames ([`classify`]).

pub use image;
use image::RgbImage;

/// Thumbnail size (N x N, three colours).
const N: usize = 12;
/// Part of each icon's edge left out (frames, level pips, cooldown rim).
const MARGIN: f32 = 0.14;

/// One champion's ability icons, as normalised thumbnails.
#[derive(Debug, Clone)]
pub struct Champion {
    /// Data Dragon id, e.g. "MonkeyKing".
    pub id: String,
    /// Display name, e.g. "Wukong".
    pub name: String,
    spells: [Vec<f32>; 4],
}

#[derive(Debug, Clone, Default)]
pub struct Matcher {
    pub champions: Vec<Champion>,
}

/// A rectangle as fractions of the frame (so a layout works at any size).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Where the four ability icons are, Q to R.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub slots: [Rect; 4],
}

impl Layout {
    /// x, y, w, h of each slot in turn, for saving.
    pub fn to_vec(&self) -> Vec<f32> {
        self.slots.iter().flat_map(|r| [r.x, r.y, r.w, r.h]).collect()
    }

    pub fn from_slice(v: &[f32]) -> Option<Layout> {
        if v.len() != 16 || v.iter().any(|x| !x.is_finite()) {
            return None;
        }
        let r = |i: usize| Rect { x: v[i * 4], y: v[i * 4 + 1], w: v[i * 4 + 2], h: v[i * 4 + 3] };
        Some(Layout { slots: [r(0), r(1), r(2), r(3)] })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    /// Index into [`Matcher::champions`].
    pub champion: usize,
    /// Mean correlation of the four icons (1 is a perfect match).
    pub score: f32,
    /// How far ahead of the second-best champion.
    pub margin: f32,
    pub layout: Layout,
}

impl Detection {
    /// Sure enough to fill in.
    pub fn confident(&self) -> bool {
        self.score >= 0.42 && self.margin >= 0.12
    }
}

/// Per-channel summed-area table, for averaging any box in constant time.
struct Integral {
    w: usize,
    h: usize,
    sums: [Vec<f64>; 3],
}

impl Integral {
    fn new(img: &RgbImage) -> Self {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let mut sums = [vec![0.0; (w + 1) * (h + 1)], vec![0.0; (w + 1) * (h + 1)], vec![0.0; (w + 1) * (h + 1)]];
        for y in 0..h {
            let mut row = [0.0f64; 3];
            for x in 0..w {
                let p = img.get_pixel(x as u32, y as u32);
                for c in 0..3 {
                    row[c] += p[c] as f64;
                    sums[c][(y + 1) * (w + 1) + x + 1] = sums[c][y * (w + 1) + x + 1] + row[c];
                }
            }
        }
        Integral { w, h, sums }
    }

    /// Mean of channel `c` over pixels [x0, x1) x [y0, y1) (clamped).
    fn mean(&self, c: usize, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
        let cl = |v: f32, m: usize| (v.round().max(0.0) as usize).min(m);
        let (x0, x1) = (cl(x0, self.w), cl(x1, self.w).max(cl(x0, self.w) + 1).min(self.w));
        let (y0, y1) = (cl(y0, self.h), cl(y1, self.h).max(cl(y0, self.h) + 1).min(self.h));
        if x0 >= x1 || y0 >= y1 {
            return 0.0;
        }
        let s = &self.sums[c];
        let at = |x: usize, y: usize| s[y * (self.w + 1) + x];
        let total = at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0);
        (total / ((x1 - x0) * (y1 - y0)) as f64) as f32
    }

    /// Mean brightness (0-255) of a box in pixels.
    fn luma(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
        0.3 * self.mean(0, x0, y0, x1, y1) + 0.59 * self.mean(1, x0, y0, x1, y1) + 0.11 * self.mean(2, x0, y0, x1, y1)
    }

    /// The normalised thumbnail of the box at (x, y) of size (w, h) pixels,
    /// without its margin.
    fn feature(&self, x: f32, y: f32, w: f32, h: f32) -> Vec<f32> {
        let (x, y, w, h) = (x + w * MARGIN, y + h * MARGIN, w * (1.0 - 2.0 * MARGIN), h * (1.0 - 2.0 * MARGIN));
        let mut f = Vec::with_capacity(N * N * 3);
        for j in 0..N {
            for i in 0..N {
                let (x0, y0) = (x + w * i as f32 / N as f32, y + h * j as f32 / N as f32);
                let (x1, y1) = (x + w * (i + 1) as f32 / N as f32, y + h * (j + 1) as f32 / N as f32);
                for c in 0..3 {
                    f.push(self.mean(c, x0, y0, x1, y1));
                }
            }
        }
        normalise(&mut f);
        f
    }
}

fn normalise(f: &mut [f32]) {
    let mean = f.iter().sum::<f32>() / f.len() as f32;
    let mut norm = 0.0;
    for v in f.iter_mut() {
        *v -= mean;
        norm += *v * *v;
    }
    let norm = norm.sqrt().max(1e-6);
    for v in f.iter_mut() {
        *v /= norm;
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl Matcher {
    /// From each champion's four ability images (Q, W, E, R).
    pub fn new(champions: Vec<(String, String, [RgbImage; 4])>) -> Self {
        let champions = champions
            .into_iter()
            .map(|(id, name, imgs)| {
                let f = |img: &RgbImage| Integral::new(img).feature(0.0, 0.0, img.width() as f32, img.height() as f32);
                Champion { id, name, spells: [f(&imgs[0]), f(&imgs[1]), f(&imgs[2]), f(&imgs[3])] }
            })
            .collect();
        Matcher { champions }
    }

    pub fn is_empty(&self) -> bool {
        self.champions.is_empty()
    }

    /// Mean correlation of four icon thumbnails with each champion; the best
    /// and the runner-up.
    fn rank(&self, slots: &[Vec<f32>; 4]) -> Option<(usize, f32, f32)> {
        let mut best = (usize::MAX, f32::MIN);
        let mut second = f32::MIN;
        for (i, c) in self.champions.iter().enumerate() {
            let s = (0..4).map(|k| dot(&slots[k], &c.spells[k])).sum::<f32>() / 4.0;
            if s > best.1 {
                second = best.1;
                best = (i, s);
            } else if s > second {
                second = s;
            }
        }
        (best.0 != usize::MAX).then_some((best.0, best.1, best.1 - second.max(-1.0)))
    }
}

/// Brightest the HUD panel around the ability icons gets (0-255). Measured on
/// a real frame: about 40 around the bar, 100-150 on the snowy scenery that
/// was mistaken for one.
const PANEL_MAX: f32 = 85.0;

/// The ability bar sits on League's dark HUD panel: the gaps between the
/// icons and the strip under them (with the key letters) are dark. Scenery
/// that happens to look like ability icons is not.
fn on_dark_panel(ii: &Integral, layout: &Layout) -> bool {
    let (w, h) = (ii.w as f32, ii.h as f32);
    let px = |r: &Rect| (r.x * w, r.y * h, r.w * w, r.h * h);
    let mut sum = 0.0;
    for k in 0..3 {
        let (x, y, sw, sh) = px(&layout.slots[k]);
        let next = layout.slots[k + 1].x * w;
        // The middle half of the gap (icon frames sit at its edges), at
        // least a pixel wide.
        let (g0, g1) = (x + sw, next.max(x + sw + 1.0));
        let mid = (g0 + g1) / 2.0;
        let half = ((g1 - g0) / 4.0).max(0.5);
        sum += ii.luma(mid - half, y + sh * 0.15, mid + half, y + sh * 0.85);
    }
    let (x0, y, _, sh) = px(&layout.slots[0]);
    let (x3, _, sw3, _) = px(&layout.slots[3]);
    let below = ii.luma(x0, y + sh * 1.04, x3 + sw3, y + sh * 1.22);
    (sum / 3.0).max(below) <= PANEL_MAX
}

fn slot_features(ii: &Integral, layout: &Layout) -> [Vec<f32>; 4] {
    let (w, h) = (ii.w as f32, ii.h as f32);
    let f = |r: &Rect| ii.feature(r.x * w, r.y * h, r.w * w, r.h * h);
    [f(&layout.slots[0]), f(&layout.slots[1]), f(&layout.slots[2]), f(&layout.slots[3])]
}

/// Which champion a frame shows, with the ability bar where `layout` says;
/// nothing when that place is not on the HUD's dark panel (the HUD is hidden,
/// or the layout is wrong for this frame).
pub fn classify(frame: &RgbImage, layout: &Layout, m: &Matcher) -> Option<Detection> {
    let ii = Integral::new(frame);
    if !on_dark_panel(&ii, layout) {
        return None;
    }
    let (champion, score, margin) = m.rank(&slot_features(&ii, layout))?;
    Some(Detection { champion, score, margin, layout: *layout })
}

/// Look for the ability bar in the bottom middle of a frame, at a range of
/// sizes (League's HUD scale), and say which champion it shows.
pub fn find_layout(frame: &RgbImage, m: &Matcher) -> Option<Detection> {
    if m.is_empty() {
        return None;
    }
    let ii = Integral::new(frame);
    let (fw, fh) = (frame.width() as f32, frame.height() as f32);
    // Where the HUD's ability bar can be: the bottom strip, middle half.
    // Searching higher found champions in the game's own scenery (snow read
    // as Sejuani) with more confidence than the real bar.
    let (rx0, rx1, ry0, ry1) = (fw * 0.28, fw * 0.72, fh * 0.84, fh * 0.995);
    // Icon sizes to try, as a share of the frame height.
    let mut sizes = Vec::new();
    let mut s = 0.018;
    while s <= 0.075 {
        sizes.push(s * fh);
        s *= 1.06;
    }

    // 1. Ultimate icons: best few windows at each size, in parallel.
    let candidates: Vec<(f32, f32, f32, usize, f32)> = std::thread::scope(|scope| {
        let handles: Vec<_> = sizes
            .iter()
            .map(|&size| {
                let ii = &ii;
                scope.spawn(move || {
                    let stride = (size / 5.0).max(1.0);
                    let mut best: Vec<(f32, f32, f32, usize, f32)> = Vec::new();
                    let mut y = ry0;
                    while y + size <= ry1 {
                        let mut x = rx0;
                        while x + size <= rx1 {
                            // The R icon has the dark panel under it.
                            if ii.luma(x, y + size * 1.04, x + size, y + size * 1.22) > PANEL_MAX {
                                x += stride;
                                continue;
                            }
                            let f = ii.feature(x, y, size, size);
                            // A real ultimate icon matches one champion clearly
                            // better than the rest; a smooth patch matches many
                            // about equally. Rank by both.
                            let (mut top, mut second) = ((0usize, f32::MIN), f32::MIN);
                            for (i, c) in m.champions.iter().enumerate() {
                                let d = dot(&f, &c.spells[3]);
                                if d > top.1 {
                                    second = top.1;
                                    top = (i, d);
                                } else if d > second {
                                    second = d;
                                }
                            }
                            if top.1 > 0.45 {
                                best.push((x, y, size, top.0, top.1 + (top.1 - second.max(0.0))));
                            }
                            x += stride;
                        }
                        y += stride;
                    }
                    best.sort_by(|a, b| b.4.total_cmp(&a.4));
                    best.truncate(12);
                    best
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });

    // 2. For each, the three icons to its left at an even pitch: the best
    //    whole bar wins, refined a little around it.
    let mut found: Option<(Layout, f32)> = None;
    for &(x, y, size, _, _) in &candidates {
        let mut try_bar = |x: f32, y: f32, size: f32, pitch: f32| {
            let slot = |k: usize| Rect { x: (x - pitch * (3 - k) as f32) / fw, y: y / fh, w: size / fw, h: size / fh };
            let layout = Layout { slots: [slot(0), slot(1), slot(2), slot(3)] };
            if layout.slots[0].x < 0.0 || !on_dark_panel(&ii, &layout) {
                return;
            }
            if let Some((_, score, margin)) = m.rank(&slot_features(&ii, &layout)) {
                // A real ability bar matches one champion clearly; a stretch of
                // background matches many a little. Judge by both.
                let quality = score + 2.0 * margin;
                if found.as_ref().is_none_or(|(_, q)| quality > *q) {
                    found = Some((layout, quality));
                }
            }
        };
        let mut p = 1.0;
        while p <= 1.6 {
            try_bar(x, y, size, size * p);
            p += 0.03;
        }
    }
    let (mut layout, mut score) = found?;
    // Refine position and size in small steps.
    for _ in 0..3 {
        let base = layout;
        let r = base.slots[3];
        let pitch = (base.slots[3].x - base.slots[2].x) * fw;
        let (size, x, y) = (r.w * fw, r.x * fw, r.y * fh);
        let step = (size / 10.0).max(1.0);
        for ds in [-1.0f32, 0.0, 1.0] {
            for dx in [-1.0f32, 0.0, 1.0] {
                for dy in [-1.0f32, 0.0, 1.0] {
                    for dp in [-1.0f32, 0.0, 1.0] {
                        let (s2, x2, y2, p2) = (size + ds * step, x + dx * step, y + dy * step, pitch + dp * step * 0.5);
                        let slot = |k: usize| Rect { x: (x2 - p2 * (3 - k) as f32) / fw, y: y2 / fh, w: s2 / fw, h: s2 / fh };
                        let l = Layout { slots: [slot(0), slot(1), slot(2), slot(3)] };
                        if !on_dark_panel(&ii, &l) {
                            continue;
                        }
                        if let Some((_, sc, mg)) = m.rank(&slot_features(&ii, &l)) {
                            if sc + 2.0 * mg > score {
                                score = sc + 2.0 * mg;
                                layout = l;
                            }
                        }
                    }
                }
            }
        }
    }
    classify(frame, &layout, m)
}

/// Two layouts in the same place at the same size (within a little).
pub fn same_place(a: &Layout, b: &Layout) -> bool {
    let (p, q) = (a.slots[3], b.slots[3]);
    let (p0, q0) = (a.slots[0], b.slots[0]);
    (p.x - q.x).abs() < p.w * 0.35 && (p.y - q.y).abs() < p.h * 0.35 && (p.w / q.w - 1.0).abs() < 0.12 && (p0.x - q0.x).abs() < p.w * 0.5
}

/// Find where the ability bar is for a set of frames from one setup (same
/// resolution and HUD scale): searched in each, and only trusted where at
/// least two different frames agree (a stretch of background can't, as it
/// differs from game to game). The agreed layout, refined on the best frame.
pub fn calibrate(frames: &[RgbImage], m: &Matcher) -> Option<Layout> {
    calibrate_with(frames, m, &mut |_| {})
}

/// [`calibrate`], reporting how many frames have been searched so far.
pub fn calibrate_with(frames: &[RgbImage], m: &Matcher, progress: &mut dyn FnMut(usize)) -> Option<Layout> {
    let mut found = Vec::new();
    for (n, f) in frames.iter().enumerate() {
        found.extend(find_layout(f, m));
        progress(n + 1);
    }
    agree(&found)
}

/// The place most of the searches agree on (at least two), refined on the
/// one that matched most clearly; searches that matched no champion clearly
/// are left out. Searches are given as fractions of the frame, so frames of
/// different sizes with the same shape and HUD scale can agree.
pub fn agree(found: &[Detection]) -> Option<Layout> {
    let found: Vec<&Detection> = found.iter().filter(|d| d.margin >= 0.05).collect();
    let mut best: Option<(Layout, usize, f32)> = None;
    for d in &found {
        let agree: Vec<&Detection> = found.iter().copied().filter(|e| same_place(&d.layout, &e.layout)).collect();
        if agree.len() < 2 {
            continue;
        }
        let quality = agree.iter().map(|e| e.score + 2.0 * e.margin).sum::<f32>();
        if best.as_ref().is_none_or(|(_, n, q)| agree.len() > *n || (agree.len() == *n && quality > *q)) {
            // The agreeing frame that matched most clearly gives the exact place.
            let top = agree.iter().max_by(|a, b| (a.score + 2.0 * a.margin).total_cmp(&(b.score + 2.0 * b.margin))).unwrap();
            best = Some((top.layout, agree.len(), quality));
        }
    }
    best.map(|(l, _, _)| l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_images_correlate_fully_and_brightness_does_not_matter() {
        let mut img = RgbImage::new(64, 64);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgb([(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8]);
        }
        let a = Integral::new(&img).feature(0.0, 0.0, 64.0, 64.0);
        let dim = RgbImage::from_fn(64, 64, |x, y| {
            let p = img.get_pixel(x, y);
            image::Rgb([p[0] / 2, p[1] / 2, p[2] / 2])
        });
        let b = Integral::new(&dim).feature(0.0, 0.0, 64.0, 64.0);
        assert!((dot(&a, &a) - 1.0).abs() < 1e-4);
        assert!(dot(&a, &b) > 0.99, "darkened (cooldown) still matches: {}", dot(&a, &b));
    }
}
