//! DNG ProfileHueSatMap: hue shifts and saturation / value scales by hue, saturation (and value),
//! applied to linear ProPhoto RGB right after the camera → ProPhoto conversion (DNG spec 6, "Camera
//! Profiles"). Without it, profiles that rely on it (DJI drones, many phones) look dull.

/// One map: `hue × sat × val` entries of (hue shift in degrees, saturation scale, value scale),
/// value divisions outermost, then hue, saturation innermost (the DNG layout).
#[derive(Debug, Clone, PartialEq)]
pub struct HueSatMap {
    pub hue: usize,
    pub sat: usize,
    pub val: usize,
    pub data: Vec<[f32; 3]>,
}

impl HueSatMap {
    /// From ProfileHueSatMapDims and a data tag; `None` when the sizes don't match or a value is
    /// unusable.
    pub fn new(dims: &[u32], data: &[f64]) -> Option<Self> {
        let [hue, sat, val] = match dims {
            [h, s] => [*h as usize, *s as usize, 1],
            [h, s, v] => [*h as usize, *s as usize, (*v as usize).max(1)],
            _ => return None,
        };
        let n = hue.checked_mul(sat)?.checked_mul(val)?;
        if hue == 0 || sat < 2 || n > 1 << 20 || data.len() != n * 3 || data.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let data = data.as_chunks::<3>().0.iter().map(|e| [e[0] as f32, e[1] as f32, e[2] as f32]).collect();
        Some(HueSatMap { hue, sat, val, data })
    }

    /// `a · g + b · (1 − g)`, for the two calibrations' maps; `None` if their sizes differ.
    pub fn blend(a: &Self, b: &Self, g: f64) -> Option<Self> {
        if (a.hue, a.sat, a.val) != (b.hue, b.sat, b.val) {
            return None;
        }
        let g = g as f32;
        let data = a.data.iter().zip(&b.data).map(|(x, y)| [0, 1, 2].map(|k| x[k] * g + y[k] * (1.0 - g))).collect();
        Some(HueSatMap { data, ..a.clone() })
    }

    /// `true` when the map changes nothing (all shifts 0, all scales 1).
    pub fn is_identity(&self) -> bool {
        self.data.iter().all(|e| e[0] == 0.0 && e[1] == 1.0 && e[2] == 1.0)
    }

    /// The map applied to one linear RGB pixel.
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let [r, g, b] = rgb;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        if max <= 0.0 {
            return rgb;
        }
        let gap = max - min;
        let mut h = if gap <= 0.0 {
            0.0
        } else if r == max {
            let h = (g - b) / gap;
            if h < 0.0 { h + 6.0 } else { h }
        } else if g == max {
            2.0 + (b - r) / gap
        } else {
            4.0 + (r - g) / gap
        };
        let mut s = gap / max;
        let mut v = max;

        let h_scaled = h * self.hue as f32 / 6.0;
        let s_scaled = s.clamp(0.0, 1.0) * (self.sat - 1) as f32;
        let mut h0 = (h_scaled as usize).min(self.hue - 1);
        let mut h1 = h0 + 1;
        if h0 >= self.hue - 1 {
            h0 = self.hue - 1;
            h1 = 0;
        }
        let s0 = (s_scaled as usize).min(self.sat - 2);
        let hf = (h_scaled - h0 as f32).clamp(0.0, 1.0);
        let sf = (s_scaled - s0 as f32).clamp(0.0, 1.0);
        // Value divisions (rare): the nearest lower slice, interpolated with the next one.
        let (v0, vf) = if self.val > 1 {
            let vs = v.clamp(0.0, 1.0) * (self.val - 1) as f32;
            let v0 = (vs as usize).min(self.val - 2);
            (v0, vs - v0 as f32)
        } else {
            (0, 0.0)
        };
        let at = |vi: usize, hi: usize, si: usize| self.data[(vi * self.hue + hi) * self.sat + si];
        let slice = |vi: usize| {
            let e00 = at(vi, h0, s0);
            let e01 = at(vi, h1, s0);
            let e10 = at(vi, h0, s0 + 1);
            let e11 = at(vi, h1, s0 + 1);
            [0, 1, 2].map(|k| (e00[k] * (1.0 - hf) + e01[k] * hf) * (1.0 - sf) + (e10[k] * (1.0 - hf) + e11[k] * hf) * sf)
        };
        let e = if self.val > 1 {
            let (a, b) = (slice(v0), slice(v0 + 1));
            [0, 1, 2].map(|k| a[k] * (1.0 - vf) + b[k] * vf)
        } else {
            slice(0)
        };
        h += e[0] * 6.0 / 360.0;
        s = (s * e[1]).clamp(0.0, 1.0);
        v *= e[2];
        hsv_to_rgb(h, s, v)
    }
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    if s <= 0.0 {
        return [v; 3];
    }
    let h = h.rem_euclid(6.0);
    let i = (h as usize).min(5);
    let f = h - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(entry: [f64; 3]) -> HueSatMap {
        let data: Vec<f64> = (0..6 * 3).flat_map(|_| entry).collect();
        HueSatMap::new(&[6, 3, 1], &data).expect("map")
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    #[test]
    fn identity_keeps_colours() {
        let m = map([0.0, 1.0, 1.0]);
        assert!(m.is_identity());
        for p in [[0.2, 0.5, 0.1], [0.9, 0.1, 0.4], [0.3, 0.3, 0.3], [0.0, 0.0, 0.0], [1.4, 0.2, 0.7]] {
            assert!(close(m.apply(p), p), "{p:?} → {:?}", m.apply(p));
        }
    }

    #[test]
    fn saturation_scale_spares_neutrals() {
        let m = map([0.0, 1.5, 1.0]);
        assert!(close(m.apply([0.4, 0.4, 0.4]), [0.4, 0.4, 0.4]));
        let out = m.apply([0.5, 0.25, 0.25]);
        // s 0.5 → 0.75, v kept: the red stays the max, the others drop.
        assert!(close(out, [0.5, 0.125, 0.125]), "{out:?}");
    }

    #[test]
    fn hue_shift_rotates() {
        // +120° turns pure red into pure green.
        let m = map([120.0, 1.0, 1.0]);
        assert!(close(m.apply([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
    }

    #[test]
    fn bad_sizes_are_refused() {
        assert!(HueSatMap::new(&[6, 3, 1], &[0.0; 10]).is_none());
        assert!(HueSatMap::new(&[6, 1, 1], &[0.0; 18]).is_none());
        assert!(HueSatMap::new(&[0, 3, 1], &[]).is_none());
        assert!(HueSatMap::new(&[6, 3, 1], &[f64::NAN; 54]).is_none());
    }
}
