//! Turn GStreamer `spectrum` output (linear FFT bins in dB) into a small
//! number of log-spaced, normalized bands suitable for visualizers.
//!
//! Tuned against real music so every band uses the full height about
//! equally:
//! * energy is averaged over the FFT bins inside each band (taking the
//!   loudest bin made wide treble bands look louder than they are);
//! * a 7 dB/octave slope around 1 kHz compensates for music having far more
//!   energy in the bass (without it the left-most bars sit at the top);
//! * an automatic gain follows the loudest band (instant attack, slow
//!   release) and maps the 45 dB below it onto 0..1, so quiet and loud
//!   tracks both fill the display;
//! * each band is also normalized against its own recent average (≈4 s) and
//!   blended in at 70 %. This removes the song's static spectral shape
//!   (which otherwise shows up as a fixed ramp) so bars show movement, and
//!   keeps any one region from sitting at the top.

/// Number of bands sent to plugins.
pub const BANDS: usize = 48;
pub const F_MIN: f32 = 50.0;
pub const F_MAX: f32 = 16_000.0;
/// dB value treated as silence (must match the analyzer's `threshold`).
pub const FLOOR_DB: f32 = -80.0;
/// Spectral tilt compensation, dB per octave, pivoting at `SLOPE_PIVOT_HZ`.
const SLOPE_DB_PER_OCTAVE: f32 = 7.0;
const SLOPE_PIVOT_HZ: f32 = 1000.0;
/// Dynamic range shown between an empty and a full bar.
const RANGE_DB: f32 = 45.0;
/// How fast the gain reference falls after loud passages (dB per second).
const RELEASE_DB_PER_SEC: f32 = 6.0;
/// The reference never drops below this, so near-silence stays dark.
const MIN_REFERENCE_DB: f32 = -70.0;
/// Weight of the per-band normalization in the final value.
const LOCAL_WEIGHT: f32 = 0.7;
/// Range (dB) of the per-band normalization and where its average sits.
const LOCAL_RANGE_DB: f32 = 30.0;
const LOCAL_CENTRE: f32 = 0.55;
/// Time constant of each band's running average.
const LOCAL_TAU_SECS: f32 = 4.0;

/// Slope-compensated dB level per band (`None` = silent), before gain.
pub fn band_levels_db(mags_db: &[f32], sample_rate: u32, n: usize, f_min: f32, f_max: f32) -> Vec<Option<f32>> {
    if mags_db.is_empty() || n == 0 || sample_rate == 0 {
        return vec![None; n];
    }
    let nyquist = sample_rate as f32 / 2.0;
    let bin_width = nyquist / mags_db.len() as f32;
    let f_max = f_max.min(nyquist);
    let ratio = f_max / f_min;
    let power: Vec<f32> = mags_db.iter().map(|d| 10f32.powf(d / 10.0)).collect();
    // Power at an arbitrary frequency by interpolating bin centres.
    let at = |f: f32| -> f32 {
        let x = (f / bin_width - 0.5).max(0.0);
        let i = (x.floor() as usize).min(power.len() - 1);
        let j = (i + 1).min(power.len() - 1);
        let t = x - i as f32;
        power[i] * (1.0 - t) + power[j] * t
    };
    (0..n)
        .map(|b| {
            let lo = f_min * ratio.powf(b as f32 / n as f32);
            let hi = f_min * ratio.powf((b + 1) as f32 / n as f32);
            let centre = (lo * hi).sqrt();
            // Bins whose centre frequency lies inside [lo, hi).
            let first = ((lo / bin_width - 0.5).ceil().max(0.0)) as usize;
            let end = (((hi / bin_width) - 0.5).ceil().max(0.0) as usize).min(power.len());
            let p = if end > first {
                power[first..end].iter().sum::<f32>() / (end - first) as f32
            } else {
                at(centre) // narrow bass band: no bin centre inside
            };
            let db = 10.0 * p.max(1e-12).log10();
            (db > FLOOR_DB + 0.5).then(|| db + SLOPE_DB_PER_OCTAVE * (centre / SLOPE_PIVOT_HZ).log2())
        })
        .collect()
}

/// Stateful band mapper with automatic gain.
#[derive(Debug, Clone)]
pub struct Analyzer {
    reference_db: f32,
    /// Running average level per band (dB, slope-compensated).
    band_avg: Vec<Option<f32>>,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self {
            reference_db: -30.0,
            band_avg: vec![None; BANDS],
        }
    }
}

impl Analyzer {
    /// Map one analyzer frame to `BANDS` values in 0..=1. `dt_secs` is the
    /// time since the previous frame (drives the gain release).
    pub fn process(&mut self, mags_db: &[f32], sample_rate: u32, dt_secs: f32) -> Vec<f32> {
        let levels = band_levels_db(mags_db, sample_rate, BANDS, F_MIN, F_MAX);
        let top = levels.iter().flatten().copied().fold(f32::MIN, f32::max);
        if top >= self.reference_db {
            self.reference_db = top;
        } else {
            let released = self.reference_db - RELEASE_DB_PER_SEC * dt_secs.clamp(0.0, 1.0);
            self.reference_db = released.max(top).max(MIN_REFERENCE_DB);
        }
        let low = self.reference_db - RANGE_DB;
        let k = 1.0 - (-dt_secs.clamp(0.0, 1.0) / LOCAL_TAU_SECS).exp();
        levels
            .iter()
            .zip(self.band_avg.iter_mut())
            .map(|(l, avg)| {
                let Some(db) = *l else { return 0.0 };
                let global = ((db - low) / RANGE_DB).clamp(0.0, 1.0);
                let a = avg.get_or_insert(db);
                *a += (db - *a) * k;
                let local = ((db - (*a - LOCAL_RANGE_DB * LOCAL_CENTRE)) / LOCAL_RANGE_DB).clamp(0.0, 1.0);
                (1.0 - LOCAL_WEIGHT) * global + LOCAL_WEIGHT * local
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const BINS: usize = 1024;

    fn silent() -> Vec<f32> {
        vec![FLOOR_DB; BINS]
    }

    /// Spectrum with `db_per_octave` fall-off from 0 dB at 50 Hz.
    fn sloped(db_per_octave: f32) -> Vec<f32> {
        let bw = RATE as f32 / 2.0 / BINS as f32;
        (0..BINS)
            .map(|i| {
                let f = ((i as f32 + 0.5) * bw).max(F_MIN);
                (-db_per_octave * (f / F_MIN).log2()).max(FLOOR_DB)
            })
            .collect()
    }

    #[test]
    fn silence_is_zero() {
        let mut a = Analyzer::default();
        let b = a.process(&silent(), RATE, 0.033);
        assert_eq!(b.len(), BANDS);
        assert!(b.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn tone_lights_up_the_right_band() {
        let mut m = silent();
        let bw = RATE as f32 / 2.0 / BINS as f32;
        m[(1000.0 / bw) as usize] = -10.0;
        let b = Analyzer::default().process(&m, RATE, 0.033);
        let loudest = b.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        let ratio = F_MAX / F_MIN;
        let lo = F_MIN * ratio.powf(loudest as f32 / BANDS as f32);
        let hi = F_MIN * ratio.powf((loudest + 1) as f32 / BANDS as f32);
        assert!(lo <= 1100.0 && hi >= 900.0, "band {loudest}: {lo}..{hi}");
    }

    #[test]
    fn music_like_tilt_comes_out_balanced() {
        // Typical music falls ~7 dB/octave per bin; bass must not dominate.
        let b = Analyzer::default().process(&sloped(7.0), RATE, 0.033);
        let left: f32 = b[..8].iter().sum::<f32>() / 8.0;
        let right: f32 = b[BANDS - 8..].iter().sum::<f32>() / 8.0;
        assert!((left - right).abs() < 0.1, "left {left:.2} right {right:.2}: {b:?}");
        assert!(b.iter().all(|&v| v > 0.5), "{b:?}");
    }

    #[test]
    fn automatic_gain_adapts_to_quiet_tracks() {
        let mut a = Analyzer::default();
        let loud = a.process(&sloped(7.0), RATE, 0.033);
        let quiet_spec: Vec<f32> = sloped(7.0).iter().map(|d| (d - 25.0).max(FLOOR_DB)).collect();
        let first_quiet = a.process(&quiet_spec, RATE, 0.033);
        assert!(first_quiet[20] < loud[20] - 0.3, "drops right after a loud passage");
        // After a few seconds the gain has come down and bars fill again.
        let mut later = first_quiet.clone();
        for _ in 0..150 {
            later = a.process(&quiet_spec, RATE, 0.033);
        }
        assert!(
            later[20] > first_quiet[20] + 0.3 && later[20] > 0.45,
            "recovered to {}",
            later[20]
        );
    }

    #[test]
    fn static_spectral_shape_is_flattened_over_time() {
        // A constant spectrum with a strong tilt (bass ~17 dB above treble
        // after compensation) ends up with even bars once averages settle.
        let mut a = Analyzer::default();
        let mut b = Vec::new();
        for _ in 0..300 {
            b = a.process(&sloped(9.0), RATE, 0.033);
        }
        let spread = b.iter().copied().fold(f32::MIN, f32::max) - b.iter().copied().fold(f32::MAX, f32::min);
        assert!(spread < 0.35, "spread {spread:.2}: {b:?}");
    }

    #[test]
    fn degenerate_inputs() {
        assert_eq!(band_levels_db(&[], RATE, 4, F_MIN, F_MAX), vec![None; 4]);
        assert_eq!(band_levels_db(&[0.0; 8], 0, 2, F_MIN, F_MAX), vec![None; 2]);
        let b = Analyzer::default().process(&[0.0; 256], RATE, 0.033);
        assert!(b.iter().all(|v| (0.0..=1.0).contains(v)));
    }
}
