//! Shared player, lyric and settings colors, in 0xRRGGBB order.
use std::sync::{Arc, Mutex};
use tiny_skia::Pixmap;

const PLAIN: [u32; 3] = [0xffffff; 3];
const SLICES: usize = 12;
const SAMPLE: usize = 24;

/// The decoder publishes just the accent with the media snapshot. Keep the other
/// colors alongside the last immutable cover, so the renderer needn't resample it.
pub fn colors(accent: u32, art: Option<&Arc<Pixmap>>) -> [u32; 3] {
    if accent != 0 {
        return [accent, rotate(accent, 28.), rotate(accent, -28.)];
    }
    let Some(art) = art else { return PLAIN };
    struct Cover {
        art: Arc<Pixmap>,
        colors: [u32; 3],
    }
    static LAST: Mutex<Option<Cover>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if let Some(cached) = &*last
        && Arc::ptr_eq(&cached.art, art)
    {
        return cached.colors;
    }
    let colors = extract(art);
    *last = Some(Cover {
        art: Arc::clone(art),
        colors,
    });
    colors
}

fn rgb(color: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 255u32) as f64)
}

fn pack([r, g, b]: [f64; 3]) -> u32 {
    u32::from_be_bytes([0, r as u8, g as u8, b as u8])
}

fn hue([r, g, b]: [f64; 3]) -> f64 {
    let peak = r.max(g).max(b);
    let span = peak - r.min(g).min(b);
    if span == 0. {
        return 0.;
    }
    let sector = if peak == r {
        (g - b) / span
    } else if peak == g {
        2. + (b - r) / span
    } else {
        4. + (r - g) / span
    };
    (sector * 60. + 360.) % 360.
}

fn rotate(color: u32, degrees: f64) -> u32 {
    let channels @ [r, g, b] = rgb(color);
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let h = (hue(channels) + degrees + 360.) % 360. / 60.;
    let mid = lo + (hi - lo) * (1. - (h % 2. - 1.).abs());
    pack(match h as usize {
        0 => [hi, mid, lo],
        1 => [mid, hi, lo],
        2 => [lo, hi, mid],
        3 => [lo, mid, hi],
        4 => [mid, lo, hi],
        _ => [hi, lo, mid],
    })
}

// Box filter in units of 1/24 pixel. Average premultiplied data before
// converting to straight RGB, including for non-integral scale factors.
fn sample(art: &Pixmap, x: usize, y: usize) -> [f64; 3] {
    let (w, h) = (art.width() as usize, art.height() as usize);
    let (l, t, r, b) = (x * w, y * h, (x + 1) * w, (y + 1) * h);
    let mut sums = [0u64; 4];
    for row in t / SAMPLE..b.div_ceil(SAMPLE) {
        let dy = b.min((row + 1) * SAMPLE) - t.max(row * SAMPLE);
        for col in l / SAMPLE..r.div_ceil(SAMPLE) {
            let dx = r.min((col + 1) * SAMPLE) - l.max(col * SAMPLE);
            let at = 4 * (row * w + col);
            for (sum, &value) in sums.iter_mut().zip(&art.data()[at..at + 4]) {
                *sum += u64::from(value) * (dx * dy) as u64;
            }
        }
    }
    let [r, g, b, alpha] = sums;
    if alpha == 0 {
        return [0.; 3];
    }
    [r, g, b].map(|v| ((v * 255 + alpha / 2) / alpha) as f64)
}

#[derive(Default, Copy, Clone)]
struct Mean {
    channels: [f64; 3],
    weight: f64,
}

impl Mean {
    fn add(&mut self, color: [f64; 3], weight: f64) {
        for (sum, v) in self.channels.iter_mut().zip(color) {
            *sum += v * weight;
        }
        self.weight += weight;
    }

    fn lifted(self) -> Option<u32> {
        let channels = self.channels.map(|v| v / self.weight);
        let [r, g, b] = channels;
        let peak = r.max(g).max(b);
        if peak < 1. {
            return None;
        }
        let lift = 235. / peak;
        Some(pack(channels.map(|v| {
            let v = v * lift;
            v + (255. - v) * 0.18
        })))
    }
}

fn extract(art: &Pixmap) -> [u32; 3] {
    let mut total = Mean::default();
    let mut slices = [Mean::default(); SLICES];
    for y in 0..SAMPLE {
        for x in 0..SAMPLE {
            let color @ [r, g, b] = sample(art, x, y);
            let peak = r.max(g).max(b);
            let sat = if peak == 0. {
                0.
            } else {
                (peak - r.min(g).min(b)) / peak
            };
            let weight = sat * sat * (peak / 255.) + 0.01;
            total.add(color, weight);
            slices[(hue(color) / 30.) as usize].add(color, weight);
        }
    }
    let Some(accent) = total.lifted() else {
        return PLAIN;
    };
    let mut palette = [accent; 3];
    let mut used = 1;
    slices.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    for slice in slices {
        if used == palette.len() || slice.weight < 0.08 * total.weight {
            break;
        }
        let Some(candidate) = slice.lifted() else {
            continue;
        };
        if palette[..used].iter().any(|&taken| {
            rgb(taken)
                .into_iter()
                .zip(rgb(candidate))
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                < 64. * 64.
        }) {
            continue;
        }
        palette[used] = candidate;
        used += 1;
    }
    for (color, turn) in palette[used..].iter_mut().zip([28., -28.]) {
        *color = rotate(accent, turn);
    }
    palette
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_hues_survive_alongside_the_lifted_mean() {
        let mut art = Pixmap::new(160, 160).unwrap();
        let (top, bottom) = art.data_mut().split_at_mut(160 * 80 * 4);
        top.as_chunks_mut::<4>().0.fill([255, 0, 0, 255]);
        bottom.as_chunks_mut::<4>().0.fill([0, 0, 255, 255]);
        assert_eq!(extract(&art), [0xee2dee, 0xee2d2d, 0x2d2dee]);
    }

    #[test]
    fn cover_changes_and_manual_tint_do_not_reuse_stale_colors() {
        let black = Arc::new(Pixmap::new(1, 1).unwrap());
        assert_eq!(colors(0, Some(&black)), PLAIN);
        let mut red = Pixmap::new(1, 1).unwrap();
        red.data_mut().copy_from_slice(&[64, 0, 0, 64]);
        let red = Arc::new(red);
        assert_eq!(colors(0, Some(&red)), [0xee2d2d, 0xee872d, 0xee2d87]);
        assert_eq!(colors(0x445566, Some(&red)), colors(0x445566, None));
        assert_eq!(colors(0, Some(&black)), PLAIN);
    }
}
