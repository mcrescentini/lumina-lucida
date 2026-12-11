//! GPS: reading from EXIF/XMP, XMP coordinate format, GPX tracks with interpolation, distances,
//! map tile maths and the small amount of networking (tiles, reverse geocoding) done through the
//! system `curl`, which ships with macOS, Windows 10+ and Linux distributions.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gps {
    pub lat: f64,
    pub lon: f64,
    /// Direction the camera was pointing, degrees from north.
    pub dir: Option<f32>,
}

fn rationals(v: &exif::Value) -> Option<Vec<f64>> {
    match v {
        exif::Value::Rational(r) => Some(r.iter().map(|x| x.to_f64()).collect()),
        _ => None,
    }
}

/// GPS position from parsed EXIF.
pub fn from_exif(e: &exif::Exif) -> Option<Gps> {
    let dms = |t: exif::Tag| -> Option<f64> {
        let v = rationals(&e.get_field(t, exif::In::PRIMARY)?.value)?;
        Some(v.first()? + v.get(1).unwrap_or(&0.0) / 60.0 + v.get(2).unwrap_or(&0.0) / 3600.0)
    };
    let refc = |t: exif::Tag| e.get_field(t, exif::In::PRIMARY).map(|f| f.display_value().to_string().trim_matches('"').to_string());
    let mut lat = dms(exif::Tag::GPSLatitude)?;
    let mut lon = dms(exif::Tag::GPSLongitude)?;
    if refc(exif::Tag::GPSLatitudeRef).is_some_and(|r| r.starts_with('S')) {
        lat = -lat;
    }
    if refc(exif::Tag::GPSLongitudeRef).is_some_and(|r| r.starts_with('W')) {
        lon = -lon;
    }
    if lat == 0.0 && lon == 0.0 {
        return None;
    }
    let dir = e.get_field(exif::Tag::GPSImgDirection, exif::In::PRIMARY).and_then(|f| rationals(&f.value)).and_then(|v| v.first().copied()).map(|d| d as f32);
    Some(Gps { lat, lon, dir })
}

/// XMP form: `45,27.6543N` (degrees, decimal minutes, hemisphere) or decimal degrees.
pub fn parse_xmp_coord(s: &str) -> Option<f64> {
    let s = s.trim();
    let (body, hemi) = match s.chars().last()? {
        c @ ('N' | 'S' | 'E' | 'W') => (&s[..s.len() - 1], Some(c)),
        _ => (s, None),
    };
    let parts: Vec<f64> = body.split(',').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    let v = match parts.as_slice() {
        [d] => *d,
        [d, m] => d + m / 60.0,
        [d, m, sec] => d + m / 60.0 + sec / 3600.0,
        _ => return None,
    };
    Some(if matches!(hemi, Some('S' | 'W')) { -v } else { v })
}

pub fn format_xmp_coord(v: f64, lat: bool) -> String {
    let hemi = match (lat, v >= 0.0) {
        (true, true) => 'N',
        (true, false) => 'S',
        (false, true) => 'E',
        (false, false) => 'W',
    };
    let a = v.abs();
    let deg = a.trunc();
    format!("{},{:.6}{hemi}", deg as i64, (a - deg) * 60.0)
}

pub fn from_xmp(xmp: &str) -> Option<Gps> {
    let lat = crate::meta::xmp_value(xmp, "exif:GPSLatitude").and_then(|v| parse_xmp_coord(&v))?;
    let lon = crate::meta::xmp_value(xmp, "exif:GPSLongitude").and_then(|v| parse_xmp_coord(&v))?;
    let dir = crate::meta::xmp_value(xmp, "exif:GPSImgDirection").and_then(|v| {
        let (a, b) = v.split_once('/').unwrap_or((v.as_str(), "1"));
        Some((a.parse::<f64>().ok()? / b.parse::<f64>().ok()?) as f32)
    });
    Some(Gps { lat, lon, dir })
}

/// Great-circle distance in kilometres.
pub fn distance_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, lo1, la2, lo2) = (a.0.to_radians(), a.1.to_radians(), b.0.to_radians(), b.1.to_radians());
    let h = ((la2 - la1) / 2.0).sin().powi(2) + la1.cos() * la2.cos() * ((lo2 - lo1) / 2.0).sin().powi(2);
    6371.0 * 2.0 * h.sqrt().asin()
}

// ----- GPX -------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackPoint {
    /// Seconds since 1970, UTC.
    pub t: i64,
    pub lat: f64,
    pub lon: f64,
}

/// Track points of a GPX file, sorted by time.
pub fn parse_gpx(text: &str) -> Result<Vec<TrackPoint>, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| tf!("GPX non valido: {e}", "invalid GPX: {e}"))?;
    let mut pts = Vec::new();
    for n in doc.descendants().filter(|n| n.is_element() && matches!(n.tag_name().name(), "trkpt" | "rtept" | "wpt")) {
        let (Some(lat), Some(lon)) = (n.attribute("lat").and_then(|v| v.parse().ok()), n.attribute("lon").and_then(|v| v.parse().ok())) else { continue };
        let Some(time) = n.children().find(|c| c.tag_name().name() == "time").and_then(|c| c.text()) else { continue };
        if let Some(t) = iso_to_secs(time) {
            pts.push(TrackPoint { t, lat, lon });
        }
    }
    pts.sort_by_key(|p| p.t);
    Ok(pts)
}

/// `2025-06-11T14:05:00Z` / `…+02:00` / fractional seconds → UTC seconds.
pub fn iso_to_secs(s: &str) -> Option<i64> {
    let s = s.trim();
    let (main, offset) = if let Some(m) = s.strip_suffix('Z') {
        (m, 0)
    } else if let Some(pos) = s.rfind(['+', '-']).filter(|&p| p > 10) {
        let off = &s[pos + 1..];
        let (h, m) = off.split_once(':').unwrap_or((off, "0"));
        let sign = if &s[pos..pos + 1] == "-" { -1 } else { 1 };
        (&s[..pos], sign * (h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60))
    } else {
        (s, 0)
    };
    let main = main.split('.').next()?;
    Some(crate::similar::date_secs(main)? - offset)
}

/// Position at time `t`, interpolated between the two nearest points if they are at most
/// `max_gap` seconds apart (or a point within `max_gap` before/after the track ends).
pub fn locate(track: &[TrackPoint], t: i64, max_gap: i64) -> Option<(f64, f64)> {
    if track.is_empty() {
        return None;
    }
    let i = track.partition_point(|p| p.t <= t);
    match (i.checked_sub(1).map(|j| track[j]), track.get(i).copied()) {
        (Some(a), Some(b)) if b.t - a.t <= max_gap.max(1) => {
            let f = if b.t == a.t { 0.0 } else { (t - a.t) as f64 / (b.t - a.t) as f64 };
            Some((a.lat + (b.lat - a.lat) * f, a.lon + (b.lon - a.lon) * f))
        }
        (Some(a), _) if t - a.t <= max_gap => Some((a.lat, a.lon)),
        (_, Some(b)) if b.t - t <= max_gap => Some((b.lat, b.lon)),
        _ => None,
    }
}

// ----- map tiles -------------------------------------------------------------------------------

/// Web Mercator: (lat, lon) → world pixel coordinates at `zoom` with 256 px tiles.
pub fn to_world(lat: f64, lon: f64, zoom: f64) -> (f64, f64) {
    let n = 256.0 * 2f64.powf(zoom);
    let lat = lat.clamp(-85.05, 85.05).to_radians();
    ((lon + 180.0) / 360.0 * n, (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * n)
}

pub fn from_world(x: f64, y: f64, zoom: f64) -> (f64, f64) {
    let n = 256.0 * 2f64.powf(zoom);
    let lon = x / n * 360.0 - 180.0;
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    (lat, lon)
}

pub fn tile_cache_dir() -> Option<PathBuf> {
    crate::paths::cache_dir().map(|d| d.join("tiles"))
}

const USER_AGENT: &str = "Lucida/0.1 (photo viewer; https://github.com/)";

/// Downloads `url` to `dest` with the system curl (no TLS library in the app).
pub fn fetch(url: &str, dest: &Path) -> Result<(), String> {
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = dest.with_extension("part");
    let out = std::process::Command::new("curl")
        .args(["-sSfL", "--max-time", "20", "-A", USER_AGENT, "-o"])
        .arg(&tmp)
        .arg(url)
        .output()
        .map_err(|e| tf!("curl non disponibile: {e}", "curl not available: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

/// OpenStreetMap tile, from the disk cache or downloaded.
pub fn tile(z: u32, x: u32, y: u32) -> Result<PathBuf, String> {
    let dir = tile_cache_dir().ok_or(tx!("cache non disponibile", "cache not available"))?;
    let p = dir.join(format!("{z}/{x}/{y}.png"));
    if !p.exists() {
        fetch(&format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png"), &p)?;
    }
    Ok(p)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub sublocation: String,
    pub city: String,
    pub state: String,
    pub country: String,
    pub country_code: String,
}

/// Reverse geocoding with OpenStreetMap Nominatim (at most one request per second).
pub fn reverse(lat: f64, lon: f64) -> Result<Place, String> {
    let out = std::process::Command::new("curl")
        .args(["-sSf", "--max-time", "20", "-A", USER_AGENT, "-H", "Accept-Language: it,en"])
        .arg(format!("https://nominatim.openstreetmap.org/reverse?format=jsonv2&lat={lat:.6}&lon={lon:.6}&zoom=16&addressdetails=1"))
        .output()
        .map_err(|e| tf!("curl non disponibile: {e}", "curl not available: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    parse_nominatim(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_nominatim(json: &str) -> Result<Place, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let a = v.get("address").ok_or("risposta senza indirizzo")?;
    let s = |k: &str| a.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let first = |ks: &[&str]| ks.iter().map(|k| s(k)).find(|x| !x.is_empty()).unwrap_or_default();
    Ok(Place {
        sublocation: first(&["suburb", "neighbourhood", "quarter", "hamlet"]),
        city: first(&["city", "town", "village", "municipality"]),
        state: first(&["state", "region", "province", "county"]),
        country: s("country"),
        country_code: s("country_code").to_uppercase(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_round_trip_and_distance() {
        for v in [45.4642, -33.8688, 0.5, -0.25] {
            let s = format_xmp_coord(v, true);
            assert!((parse_xmp_coord(&s).unwrap() - v).abs() < 1e-6, "{s}");
        }
        assert_eq!(parse_xmp_coord("9,11.5E"), Some(9.0 + 11.5 / 60.0));
        assert_eq!(parse_xmp_coord("12.5W"), Some(-12.5));
        let milano = (45.4642, 9.19);
        let roma = (41.9028, 12.4964);
        assert!((distance_km(milano, roma) - 477.0).abs() < 5.0);
        let xmp = r#"<x:xmpmeta><rdf:Description exif:GPSLatitude="45,27.852N" exif:GPSLongitude="9,11.4E" exif:GPSImgDirection="1800/10"/></x:xmpmeta>"#;
        let g = from_xmp(xmp).unwrap();
        assert!((g.lat - 45.4642).abs() < 1e-3 && g.dir == Some(180.0));
    }

    #[test]
    fn gpx_interpolation() {
        let gpx = r#"<?xml version="1.0"?><gpx xmlns="http://www.topografix.com/GPX/1/1"><trk><trkseg>
            <trkpt lat="45.0" lon="9.0"><time>2025-06-11T14:00:00Z</time></trkpt>
            <trkpt lat="45.1" lon="9.2"><time>2025-06-11T14:10:00Z</time></trkpt>
            <trkpt lat="46.0" lon="10.0"><time>2025-06-11T18:00:00+02:00</time></trkpt>
        </trkseg></trk></gpx>"#;
        let t = parse_gpx(gpx).unwrap();
        assert_eq!(t.len(), 3);
        let mid = iso_to_secs("2025-06-11T14:05:00Z").unwrap();
        let (lat, lon) = locate(&t, mid, 900).unwrap();
        assert!((lat - 45.05).abs() < 1e-9 && (lon - 9.1).abs() < 1e-9);
        // 16:00 UTC is the third point; a gap of hours is not interpolated.
        assert_eq!(locate(&t, iso_to_secs("2025-06-11T16:00:00Z").unwrap(), 900), Some((46.0, 10.0)));
        assert_eq!(locate(&t, iso_to_secs("2025-06-11T15:00:00Z").unwrap(), 900), None);
    }

    #[test]
    fn mercator_round_trip_and_nominatim() {
        let (x, y) = to_world(45.4642, 9.19, 12.0);
        let (lat, lon) = from_world(x, y, 12.0);
        assert!((lat - 45.4642).abs() < 1e-9 && (lon - 9.19).abs() < 1e-9);
        let p = parse_nominatim(r#"{"address":{"suburb":"Brera","city":"Milano","state":"Lombardia","country":"Italia","country_code":"it"}}"#).unwrap();
        assert_eq!(p, Place { sublocation: "Brera".into(), city: "Milano".into(), state: "Lombardia".into(), country: "Italia".into(), country_code: "IT".into() });
    }
}
