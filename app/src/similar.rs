//! Duplicates and similar photos: exact content hash, same name, perceptual hash (dHash, also
//! rotation-invariant), burst grouping by capture time, and a sharpness score to suggest the best shot.

use std::collections::HashMap;
use std::path::Path;

use crate::catalog::Item;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Signature {
    /// dHash of the image as shown and of its 90°, 180° and 270° rotations.
    pub dhash: [u64; 4],
    /// Variance of the Laplacian: higher is sharper (relative within a group).
    pub sharpness: f32,
}

fn gray(img: &egui::ColorImage) -> (usize, usize, Vec<f32>) {
    let [w, h] = img.size;
    (w, h, img.pixels.iter().map(|p| 0.299 * f32::from(p.r()) + 0.587 * f32::from(p.g()) + 0.114 * f32::from(p.b())).collect())
}

/// Area-average resample of a grey image to `nw`×`nh`.
fn shrink(w: usize, h: usize, g: &[f32], nw: usize, nh: usize) -> Vec<f32> {
    let mut out = vec![0.0; nw * nh];
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1).min(h));
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1).min(w));
            let mut s = 0.0;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    s += g[yy * w + xx];
                }
            }
            out[y * nw + x] = s / ((y1 - y0) * (x1 - x0)) as f32;
        }
    }
    out
}

fn dhash_of(m: &[f32]) -> u64 {
    // m is 9×8: compare horizontal neighbours.
    let mut h = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            h = (h << 1) | u64::from(m[y * 9 + x] < m[y * 9 + x + 1]);
        }
    }
    h
}

/// Rotates a w×h grey image 90° clockwise.
fn rot90(w: usize, h: usize, g: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            out[x * h + (h - 1 - y)] = g[y * w + x];
        }
    }
    out
}

pub fn signature_of(img: &egui::ColorImage) -> Signature {
    let (w, h, g) = gray(img);
    let mut dhash = [0u64; 4];
    let (mut cw, mut ch, mut cur) = (w, h, g.clone());
    for d in &mut dhash {
        *d = dhash_of(&shrink(cw, ch, &cur, 9, 8));
        cur = rot90(cw, ch, &cur);
        std::mem::swap(&mut cw, &mut ch);
    }
    let mut sum = 0.0f64;
    let mut sum2 = 0.0f64;
    let mut n = 0.0f64;
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let l = 4.0 * g[y * w + x] - g[y * w + x - 1] - g[y * w + x + 1] - g[(y - 1) * w + x] - g[(y + 1) * w + x];
            sum += f64::from(l);
            sum2 += f64::from(l * l);
            n += 1.0;
        }
    }
    let var = if n > 0.0 { sum2 / n - (sum / n).powi(2) } else { 0.0 };
    Signature { dhash, sharpness: var as f32 }
}

pub fn signature(cache: Option<&Path>, path: &Path) -> Result<Signature, String> {
    let t = crate::cache::thumb(cache, path)?;
    Ok(signature_of(&t.image))
}

pub fn distance(a: &Signature, b: &Signature, ignore_rotation: bool) -> u32 {
    if ignore_rotation { a.dhash.iter().map(|r| (r ^ b.dhash[0]).count_ones()).min().unwrap_or(64) } else { (a.dhash[0] ^ b.dhash[0]).count_ones() }
}

struct Dsu(Vec<usize>);

impl Dsu {
    fn new(n: usize) -> Self {
        Dsu((0..n).collect())
    }
    fn find(&mut self, x: usize) -> usize {
        let mut r = x;
        while self.0[r] != r {
            r = self.0[r];
        }
        let mut c = x;
        while self.0[c] != r {
            let n = self.0[c];
            self.0[c] = r;
            c = n;
        }
        r
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[b] = a;
        }
    }
    fn groups(mut self) -> Vec<Vec<usize>> {
        let mut m: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in 0..self.0.len() {
            let r = self.find(i);
            m.entry(r).or_default().push(i);
        }
        let mut g: Vec<Vec<usize>> = m.into_values().filter(|g| g.len() > 1).collect();
        g.sort_by_key(|g| g[0]);
        g
    }
}

/// Groups of indices (into `sigs`) whose pictures look alike.
pub fn similar_groups(sigs: &[Signature], threshold: u32, ignore_rotation: bool) -> Vec<Vec<usize>> {
    let mut d = Dsu::new(sigs.len());
    for i in 0..sigs.len() {
        for j in i + 1..sigs.len() {
            if distance(&sigs[i], &sigs[j], ignore_rotation) <= threshold {
                d.union(i, j);
            }
        }
    }
    d.groups()
}

/// Groups of byte-identical files (size first, then a full hash).
pub fn exact_groups(items: &[Item]) -> Vec<Vec<usize>> {
    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, it) in items.iter().enumerate() {
        if let Ok(m) = std::fs::metadata(it.display()) {
            by_size.entry(m.len()).or_default().push(i);
        }
    }
    let mut out = Vec::new();
    for (_, idxs) in by_size.into_iter().filter(|(_, v)| v.len() > 1) {
        let mut by_hash: HashMap<u64, Vec<usize>> = HashMap::new();
        for i in idxs {
            if let Ok(b) = std::fs::read(items[i].display()) {
                by_hash.entry(xxhash_rust::xxh3::xxh3_64(&b)).or_default().push(i);
            }
        }
        out.extend(by_hash.into_values().filter(|v| v.len() > 1));
    }
    out.sort_by_key(|g| g[0]);
    out
}

pub fn same_name_groups(items: &[Item]) -> Vec<Vec<usize>> {
    let mut m: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, it) in items.iter().enumerate() {
        m.entry(it.name.to_lowercase()).or_default().push(i);
    }
    let mut g: Vec<Vec<usize>> = m.into_values().filter(|v| v.len() > 1).collect();
    g.sort_by_key(|g| g[0]);
    g
}

/// `YYYY:MM:DD HH:MM:SS` → seconds since 1970 (no time zone: only differences matter).
pub fn date_secs(d: &str) -> Option<i64> {
    let p: Vec<i64> = d.split([':', ' ', '-', 'T']).filter_map(|x| x.trim().parse().ok()).collect();
    if p.len() < 6 {
        return None;
    }
    let (y, m, day) = (p[0], p[1], p[2]);
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + p[3] * 3600 + p[4] * 60 + p[5])
}

/// Bursts: consecutive shots (by capture time) no more than `gap` seconds apart that also look
/// alike. `times[i]` and `sigs[i]` describe the same photo.
pub fn bursts(times: &[Option<i64>], sigs: &[Signature], gap: i64, threshold: u32) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..times.len()).filter(|&i| times[i].is_some()).collect();
    order.sort_by_key(|&i| times[i]);
    let mut out = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for i in order {
        if let Some(&last) = cur.last()
            && times[i].unwrap_or(0) - times[last].unwrap_or(0) <= gap
            && distance(&sigs[i], &sigs[last], false) <= threshold
        {
            cur.push(i);
            continue;
        }
        if cur.len() > 1 {
            out.push(std::mem::take(&mut cur));
        }
        cur = vec![i];
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(f: impl Fn(usize, usize) -> u8, w: usize, h: usize) -> egui::ColorImage {
        let mut px = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let v = f(x, y);
                px.extend_from_slice(&[v, v, v]);
            }
        }
        egui::ColorImage::from_rgb([w, h], &px)
    }

    #[test]
    fn similar_rotated_and_different() {
        let a = img(|x, y| ((x * 255 / 200) as u8).wrapping_add((y / 20) as u8 * 9), 200, 150);
        let a2 = img(|x, y| ((x * 255 / 200) as u8).wrapping_add((y / 20) as u8 * 9).saturating_add(6), 200, 150);
        // `a` rotated 90° clockwise.
        let r = img(|x, y| ((y * 255 / 200) as u8).wrapping_add(((149 - x) / 20) as u8 * 9), 150, 200);
        let b = img(|x, y| if (x / 10 + y / 10) % 2 == 0 { 255 } else { 0 }, 200, 150);
        let (sa, sa2, sr, sb) = (signature_of(&a), signature_of(&a2), signature_of(&r), signature_of(&b));
        assert!(distance(&sa, &sa2, false) <= 6, "brightness change keeps the hash");
        assert!(distance(&sa, &sb, false) > 20);
        assert!(distance(&sr, &sa, true) <= 6, "rotation is ignored when asked: {}", distance(&sr, &sa, true));
        assert!(sb.sharpness > sa.sharpness * 10.0);
        let g = similar_groups(&[sa, sb, sa2], 8, false);
        assert_eq!(g, vec![vec![0, 2]]);
    }

    #[test]
    fn bursts_by_time_and_look() {
        let s = signature_of(&img(|x, _| (x % 256) as u8, 100, 80));
        let o = signature_of(&img(|x, y| if (x / 5 + y / 5) % 2 == 0 { 255 } else { 0 }, 100, 80));
        let t = |s: &str| date_secs(s);
        let times = [t("2025:06:11 16:05:00"), t("2025:06:11 16:05:01"), t("2025:06:11 16:05:02"), t("2025:06:11 16:09:00"), t("2025:06:11 16:09:01")];
        let sigs = [s, s, s, s, o];
        assert_eq!(bursts(&times, &sigs, 2, 8), vec![vec![0, 1, 2]]);
        assert_eq!(date_secs("1970:01:02 00:00:01"), Some(86_401));
    }
}
