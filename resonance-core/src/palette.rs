//! Color analysis of album art: a small vibrant palette for the lyrics glow
//! and one accent color for the interface.

pub type Rgb = [u8; 3];

/// Accent used when there is no cover, or the cover is grey.
pub const DEFAULT_ACCENT: Rgb = [124, 108, 245];

/// Colors below this saturation are treated as grey.
const MIN_SATURATION: f32 = 0.22;
const MIN_VALUE: f32 = 0.22;
const HUE_BINS: usize = 12;
/// How many glow colors to return at most.
const MAX_COLORS: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    /// Plain average of the whole image.
    pub average: Rgb,
    /// Up to four distinct, vibrant colors, most prominent first. Never empty.
    pub colors: Vec<Rgb>,
    /// True when the image has no meaningful color (grey / near-black / white).
    pub grey: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Accent {
    /// Fill color that works under white text (buttons, progress, highlights).
    pub bg: Rgb,
    /// Lighter variant for text and icons on dark backgrounds.
    pub text: Rgb,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            average: [70, 72, 110],
            colors: vec![DEFAULT_ACCENT],
            grey: true,
        }
    }
}

pub fn rgb_to_hsl([r, g, b]: Rgb) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to8 = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    [to8(r), to8(g), to8(b)]
}

pub fn lerp_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    [mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2])]
}

pub fn to_hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Analyze `pixels` (interleaved, `channels` ≥ 3 bytes per pixel,
/// `stride` bytes per row). Samples at most ~48×48 points.
pub fn analyze(pixels: &[u8], channels: usize, width: usize, height: usize, stride: usize) -> Palette {
    if channels < 3 || width == 0 || height == 0 {
        return Palette::default();
    }
    let step = (width.max(height) / 48).max(1);
    let mut sum = [0f64; 3];
    let mut n = 0f64;
    let mut bins = [([0f64; 3], 0f64); HUE_BINS];
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let i = y * stride + x * channels;
            let Some(px) = pixels.get(i..i + 3) else { continue };
            let rgb = [px[0], px[1], px[2]];
            for k in 0..3 {
                sum[k] += rgb[k] as f64;
            }
            n += 1.0;
            let (h, s, _) = rgb_to_hsl(rgb);
            let v = rgb.iter().copied().max().unwrap_or(0) as f32 / 255.0;
            if s >= MIN_SATURATION && v >= MIN_VALUE {
                let w = (s * v) as f64;
                let bin = ((h / 360.0 * HUE_BINS as f32) as usize).min(HUE_BINS - 1);
                for k in 0..3 {
                    bins[bin].0[k] += rgb[k] as f64 * w;
                }
                bins[bin].1 += w;
            }
        }
    }
    if n == 0.0 {
        return Palette::default();
    }
    let average = [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8];
    let total: f64 = bins.iter().map(|b| b.1).sum();
    // Not enough colorful pixels (under ~3% of the weight of a fully
    // saturated image): treat as grey.
    if total < n * 0.03 {
        return Palette {
            average,
            colors: vec![DEFAULT_ACCENT],
            grey: true,
        };
    }
    let mut order: Vec<usize> = (0..HUE_BINS).filter(|&b| bins[b].1 > 0.0).collect();
    order.sort_by(|&a, &b| bins[b].1.total_cmp(&bins[a].1));
    let mut picked: Vec<usize> = Vec::new();
    for b in order {
        let far_enough = picked.iter().all(|&p| {
            let d = (p as i32 - b as i32).unsigned_abs() as usize;
            d.min(HUE_BINS - d) >= 2
        });
        // Skip tiny bins unless nothing else was picked.
        if far_enough && (picked.is_empty() || bins[b].1 > total * 0.08) {
            picked.push(b);
        }
        if picked.len() == MAX_COLORS {
            break;
        }
    }
    let colors = picked
        .into_iter()
        .map(|b| {
            let (c, w) = bins[b];
            [(c[0] / w) as u8, (c[1] / w) as u8, (c[2] / w) as u8]
        })
        .collect();
    Palette {
        average,
        colors,
        grey: false,
    }
}

/// Interface accent for a palette: vivid and bright enough for dark UI.
pub fn accent_from(p: &Palette) -> Accent {
    let base = if p.grey { DEFAULT_ACCENT } else { p.colors[0] };
    let (h, s, _) = rgb_to_hsl(base);
    let s = s.clamp(0.50, 0.80);
    Accent {
        bg: hsl_to_rgb(h, s, 0.56),
        text: hsl_to_rgb(h, s.min(0.85), 0.74),
    }
}

/// Boost a color for use in the blurred glow: vivid but never muddy.
pub fn glow_color(c: Rgb) -> Rgb {
    let (h, s, l) = rgb_to_hsl(c);
    hsl_to_rgb(h, s.clamp(0.5, 0.95), l.clamp(0.38, 0.6))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(rgb: Rgb, w: usize, h: usize) -> Vec<u8> {
        (0..w * h).flat_map(|_| rgb).collect()
    }

    #[test]
    fn hsl_roundtrip() {
        for c in [
            [255, 0, 0],
            [12, 200, 90],
            [40, 40, 200],
            [250, 250, 10],
            [128, 128, 128],
        ] {
            let (h, s, l) = rgb_to_hsl(c);
            let back = hsl_to_rgb(h, s, l);
            for k in 0..3 {
                assert!((back[k] as i32 - c[k] as i32).abs() <= 1, "{c:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn red_cover_gives_red_accent() {
        let p = analyze(&solid([200, 30, 30], 64, 64), 3, 64, 64, 64 * 3);
        assert!(!p.grey);
        let a = accent_from(&p);
        let (h, s, l) = rgb_to_hsl(a.bg);
        assert!(h < 8.0 || h > 352.0, "hue {h}");
        assert!(s >= 0.5 && (0.5..=0.62).contains(&l), "s {s} l {l}");
        let (_, _, lt) = rgb_to_hsl(a.text);
        assert!(lt > l + 0.1, "text accent must be lighter than the fill");
    }

    #[test]
    fn grey_cover_falls_back_to_default() {
        let p = analyze(&solid([120, 120, 120], 64, 64), 3, 64, 64, 64 * 3);
        assert!(p.grey);
        assert_eq!(p.colors, vec![DEFAULT_ACCENT]);
        assert_eq!(accent_from(&p), accent_from(&Palette::default()));
        let black = analyze(&solid([0, 0, 0], 8, 8), 3, 8, 8, 24);
        assert!(black.grey);
    }

    #[test]
    fn two_color_cover_returns_both_most_prominent_first() {
        // 70 % blue, 30 % yellow (left to right).
        let (w, h) = (100, 40);
        let mut px = Vec::new();
        for _y in 0..h {
            for x in 0..w {
                px.extend_from_slice(if x < 70 { &[20u8, 60, 220] } else { &[230u8, 210, 30] });
            }
        }
        let p = analyze(&px, 3, w, h, w * 3);
        assert_eq!(p.colors.len(), 2, "{:?}", p.colors);
        let (h0, ..) = rgb_to_hsl(p.colors[0]);
        let (h1, ..) = rgb_to_hsl(p.colors[1]);
        assert!((200.0..260.0).contains(&h0), "first should be blue, hue {h0}");
        assert!((40.0..70.0).contains(&h1), "second should be yellow, hue {h1}");
    }

    #[test]
    fn handles_rgba_stride_and_degenerate_input() {
        // RGBA with padding after each row.
        let (w, h, stride) = (4usize, 4usize, 20usize);
        let mut px = vec![0u8; stride * h];
        for y in 0..h {
            for x in 0..w {
                px[y * stride + x * 4..y * stride + x * 4 + 4].copy_from_slice(&[30, 200, 60, 255]);
            }
        }
        let p = analyze(&px, 4, w, h, stride);
        let (hue, ..) = rgb_to_hsl(p.colors[0]);
        assert!((100.0..150.0).contains(&hue), "{hue}");
        assert_eq!(analyze(&[], 3, 0, 0, 0), Palette::default());
        assert_eq!(analyze(&[1, 2], 2, 1, 1, 2), Palette::default());
    }

    #[test]
    fn glow_colors_are_vivid_but_not_muddy() {
        let (_, s, l) = rgb_to_hsl(glow_color([60, 55, 50]));
        assert!(s >= 0.45 && (0.37..=0.61).contains(&l), "s {s} l {l}");
        let (_, s, l) = rgb_to_hsl(glow_color([250, 250, 250]));
        assert!(l <= 0.61, "{l} {s}");
        assert_eq!(to_hex([255, 0, 128]), "#ff0080");
        assert_eq!(lerp_rgb([0, 0, 0], [100, 200, 50], 0.5), [50, 100, 25]);
    }
}
