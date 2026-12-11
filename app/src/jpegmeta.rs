//! JPEG metadata segments: reading and replacing the XMP APP1 segment without touching the
//! compressed image data (everything from SOS on is copied byte for byte and verified).

use std::ops::Range;

pub const XMP_SIG: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const MAX_SEGMENT_PAYLOAD: usize = 65533;

#[derive(Debug, Clone)]
pub struct Segment {
    pub marker: u8,
    /// Whole segment, from the 0xFF of the marker to the end of its payload.
    pub range: Range<usize>,
    /// Payload after the two length bytes.
    pub payload: Range<usize>,
}

/// Header segments up to (not including) the start of scan, and the offset of the SOS marker.
pub fn segments(b: &[u8]) -> Result<(Vec<Segment>, usize), String> {
    if b.get(0..2) != Some(&[0xFF, 0xD8]) {
        return Err(tx!("non è un JPEG", "not a JPEG").into());
    }
    let mut pos = 2usize;
    let mut out = Vec::new();
    loop {
        let start = pos;
        if *b.get(pos).ok_or("JPEG troncato")? != 0xFF {
            return Err(tf!("marker atteso a {pos}", "marker expected at {pos}"));
        }
        while b.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let marker = *b.get(pos).ok_or("JPEG troncato")?;
        pos += 1;
        if marker == 0xDA {
            return Ok((out, start));
        }
        if matches!(marker, 0x01 | 0xD0..=0xD7) {
            continue;
        }
        if marker == 0xD9 {
            return Err(tx!("JPEG senza dati immagine", "JPEG without image data").into());
        }
        let len = usize::from(u16::from_be_bytes([*b.get(pos).ok_or("JPEG troncato")?, *b.get(pos + 1).ok_or("JPEG troncato")?]));
        if len < 2 || pos + len > b.len() {
            return Err(tx!("segmento JPEG non valido", "invalid JPEG segment").into());
        }
        out.push(Segment { marker, range: start..pos + len, payload: pos + 2..pos + len });
        pos += len;
    }
}

fn is_xmp(b: &[u8], s: &Segment) -> bool {
    s.marker == 0xE1 && b[s.payload.clone()].starts_with(XMP_SIG)
}

/// The main XMP packet of a JPEG, as text.
pub fn read_xmp(b: &[u8]) -> Option<&str> {
    let (segs, _) = segments(b).ok()?;
    let s = segs.iter().find(|s| is_xmp(b, s))?;
    let packet = &b[s.payload.start + XMP_SIG.len()..s.payload.end];
    crate::meta::find_xmp(packet)
}

/// A copy of the JPEG whose main XMP packet is `packet` (inserted after JFIF/EXIF if absent).
pub fn replace_xmp(b: &[u8], packet: &str) -> Result<Vec<u8>, String> {
    let (segs, sos) = segments(b)?;
    let payload_len = XMP_SIG.len() + packet.len();
    if payload_len > MAX_SEGMENT_PAYLOAD {
        return Err(tx!("metadati XMP troppo grandi per un segmento JPEG", "XMP metadata too large for a JPEG segment").into());
    }
    let mut seg = Vec::with_capacity(payload_len + 4);
    seg.extend_from_slice(&[0xFF, 0xE1]);
    seg.extend_from_slice(&((payload_len + 2) as u16).to_be_bytes());
    seg.extend_from_slice(XMP_SIG);
    seg.extend_from_slice(packet.as_bytes());

    let mut out = Vec::with_capacity(b.len() + seg.len());
    out.extend_from_slice(&b[..2]);
    let existing = segs.iter().position(|s| is_xmp(b, s));
    // Without an existing packet, insert after the leading APP0 (JFIF) / APP1 (EXIF) segments.
    let insert_after = if existing.is_none() { segs.iter().take_while(|s| matches!(s.marker, 0xE0 | 0xE1)).count() } else { usize::MAX };
    let mut inserted = false;
    if insert_after == 0 {
        out.extend_from_slice(&seg);
        inserted = true;
    }
    for (i, s) in segs.iter().enumerate() {
        if Some(i) == existing {
            out.extend_from_slice(&seg);
            inserted = true;
        } else if is_xmp(b, s) {
            // A second main packet is invalid; drop it.
        } else {
            out.extend_from_slice(&b[s.range.clone()]);
        }
        if i + 1 == insert_after {
            out.extend_from_slice(&seg);
            inserted = true;
        }
    }
    if !inserted {
        return Err(tx!("posizione per XMP non trovata", "no place found for the XMP").into());
    }
    let new_sos = out.len();
    out.extend_from_slice(&b[sos..]);
    // Verification: image data identical, structure parses, packet reads back.
    let (_, check_sos) = segments(&out)?;
    if check_sos != new_sos || out[new_sos..] != b[sos..] {
        return Err(tx!("verifica fallita: dati immagine diversi", "verification failed: image data differ").into());
    }
    if read_xmp(&out).is_none() {
        return Err(tx!("verifica fallita: XMP non rileggibile", "verification failed: the XMP cannot be read back").into());
    }
    Ok(out)
}

/// Rewrites the EXIF Orientation tag (IFD0, 0x0112) in place: same size, nothing else moves.
/// Returns `None` when the JPEG has no EXIF orientation tag to patch.
pub fn patch_exif_orientation(b: &[u8], value: u8) -> Option<Vec<u8>> {
    let (segs, _) = segments(b).ok()?;
    let s = segs.iter().find(|s| s.marker == 0xE1 && b[s.payload.clone()].starts_with(b"Exif\0\0"))?;
    let tiff = s.payload.start + 6;
    let le = match b.get(tiff..tiff + 2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let x = [*b.get(o)?, *b.get(o + 1)?];
        Some(if le { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let x = [*b.get(o)?, *b.get(o + 1)?, *b.get(o + 2)?, *b.get(o + 3)?];
        Some(if le { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) })
    };
    let ifd0 = tiff + u32_at(tiff + 4)? as usize;
    let count = usize::from(u16_at(ifd0)?);
    for i in 0..count.min(512) {
        let e = ifd0 + 2 + i * 12;
        if e + 12 > s.payload.end {
            return None;
        }
        if u16_at(e)? == 0x0112 && u16_at(e + 2)? == 3 {
            let mut out = b.to_vec();
            let v = u16::from(value);
            let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
            out[e + 8..e + 10].copy_from_slice(&bytes);
            return Some(out);
        }
    }
    None
}

/// Sets EXIF XResolution / YResolution (IFD0, RATIONAL) to `ppi`/1 and the unit to inches, in
/// place. Returns `None` when the tags are not there.
pub fn patch_exif_resolution(b: &[u8], ppi: u32) -> Option<Vec<u8>> {
    let (segs, _) = segments(b).ok()?;
    let s = segs.iter().find(|s| s.marker == 0xE1 && b[s.payload.clone()].starts_with(b"Exif\0\0"))?;
    let tiff = s.payload.start + 6;
    let le = match b.get(tiff..tiff + 2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let x = [*b.get(o)?, *b.get(o + 1)?];
        Some(if le { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let x = [*b.get(o)?, *b.get(o + 1)?, *b.get(o + 2)?, *b.get(o + 3)?];
        Some(if le { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) })
    };
    let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let ifd0 = tiff + u32_at(tiff + 4)? as usize;
    let count = usize::from(u16_at(ifd0)?);
    let mut out = b.to_vec();
    let mut found = false;
    for i in 0..count.min(512) {
        let e = ifd0 + 2 + i * 12;
        if e + 12 > s.payload.end {
            return None;
        }
        match (u16_at(e)?, u16_at(e + 2)?) {
            (0x011A | 0x011B, 5) => {
                let at = tiff + u32_at(e + 8)? as usize;
                if at + 8 > s.payload.end {
                    return None;
                }
                out[at..at + 4].copy_from_slice(&w32(ppi));
                out[at + 4..at + 8].copy_from_slice(&w32(1));
                found = true;
            }
            (0x0128, 3) => {
                out[e + 8..e + 10].copy_from_slice(&if le { 2u16.to_le_bytes() } else { 2u16.to_be_bytes() });
            }
            _ => {}
        }
    }
    found.then_some(out)
}

/// Removes the GPS IFD pointer (IFD0 tag 0x8825) from the EXIF segment: the entry is taken out of
/// the directory and the following ones shift left, so no other offset changes. The orphan GPS
/// bytes are zeroed too. Returns `None` when there is no GPS data.
pub fn strip_exif_gps(b: &[u8]) -> Option<Vec<u8>> {
    let (segs, _) = segments(b).ok()?;
    let s = segs.iter().find(|s| s.marker == 0xE1 && b[s.payload.clone()].starts_with(b"Exif\0\0"))?;
    let tiff = s.payload.start + 6;
    let le = match b.get(tiff..tiff + 2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let x = [*b.get(o)?, *b.get(o + 1)?];
        Some(if le { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let x = [*b.get(o)?, *b.get(o + 1)?, *b.get(o + 2)?, *b.get(o + 3)?];
        Some(if le { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) })
    };
    let ifd0 = tiff + u32_at(tiff + 4)? as usize;
    let count = usize::from(u16_at(ifd0)?);
    let end = ifd0 + 2 + count * 12 + 4;
    if count == 0 || end > s.payload.end {
        return None;
    }
    let i = (0..count).find(|&i| u16_at(ifd0 + 2 + i * 12) == Some(0x8825))?;
    let gps = tiff + u32_at(ifd0 + 2 + i * 12 + 8)? as usize;
    let mut out = b.to_vec();
    // Zero the GPS directory's values (the entries and the data they point to).
    if let Some(n) = u16_at(gps).map(usize::from)
        && gps + 2 + n * 12 <= s.payload.end
    {
        for k in 0..n {
            let e = gps + 2 + k * 12;
            let (typ, cnt) = (u16_at(e + 2)?, u32_at(e + 4)? as usize);
            let size = [0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8].get(usize::from(typ)).copied().unwrap_or(1) * cnt;
            if size > 4 {
                let at = tiff + u32_at(e + 8)? as usize;
                if at + size <= s.payload.end {
                    out[at..at + size].fill(0);
                }
            }
        }
        out[gps + 2..gps + 2 + n * 12].fill(0);
    }
    let e = ifd0 + 2 + i * 12;
    out.copy_within(e + 12..end, e);
    out[end - 12..end].fill(0);
    let c = (count - 1) as u16;
    out[ifd0..ifd0 + 2].copy_from_slice(&if le { c.to_le_bytes() } else { c.to_be_bytes() });
    Some(out)
}

/// Replaces every occurrence of the 19-byte EXIF date `old` with `new` inside the EXIF segment
/// (DateTimeOriginal, DateTimeDigitized, DateTime): same length, nothing moves.
pub fn patch_exif_dates(b: &[u8], old: &str, new: &str) -> Option<Vec<u8>> {
    if old.len() != 19 || new.len() != 19 || old == new {
        return None;
    }
    let (segs, _) = segments(b).ok()?;
    let s = segs.iter().find(|s| s.marker == 0xE1 && b[s.payload.clone()].starts_with(b"Exif\0\0"))?;
    let mut out = b.to_vec();
    let mut found = false;
    let mut from = s.payload.start;
    while let Some(pos) = memchr::memmem::find(&out[from..s.payload.end], old.as_bytes()) {
        let at = from + pos;
        out[at..at + 19].copy_from_slice(new.as_bytes());
        found = true;
        from = at + 19;
    }
    found.then_some(out)
}

/// EXIF orientation after rotating the displayed image 90° clockwise / counter-clockwise.
pub fn rotate_orientation(o: u8, clockwise: bool) -> u8 {
    const CW: [u8; 9] = [6, 6, 7, 8, 5, 2, 3, 4, 1];
    const CCW: [u8; 9] = [8, 8, 5, 6, 7, 4, 1, 2, 3];
    let i = usize::from(o.min(8));
    if clockwise { CW[i] } else { CCW[i] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_jpeg(with_exif: bool) -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8];
        b.extend_from_slice(&[0xFF, 0xE0, 0, 16]);
        b.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        if with_exif {
            b.extend_from_slice(&[0xFF, 0xE1, 0, 8]);
            b.extend_from_slice(b"Exif\0\0");
        }
        b.extend_from_slice(&[0xFF, 0xDB, 0, 4, 1, 2]);
        b.extend_from_slice(&[0xFF, 0xDA, 0, 4, 9, 9, 0x12, 0x34, 0xFF, 0x00, 0x56, 0xFF, 0xD9]);
        b
    }

    #[test]
    fn inserts_then_replaces_keeping_image_data() {
        for exif in [false, true] {
            let src = tiny_jpeg(exif);
            let one = replace_xmp(&src, "<x:xmpmeta a=\"1\"></x:xmpmeta>").unwrap();
            assert_eq!(read_xmp(&one), Some("<x:xmpmeta a=\"1\"></x:xmpmeta>"));
            let two = replace_xmp(&one, "<x:xmpmeta a=\"22\"></x:xmpmeta>").unwrap();
            assert_eq!(read_xmp(&two), Some("<x:xmpmeta a=\"22\"></x:xmpmeta>"));
            assert!(two.ends_with(&[0x12, 0x34, 0xFF, 0x00, 0x56, 0xFF, 0xD9]));
            let (segs, _) = segments(&two).unwrap();
            assert_eq!(segs.iter().filter(|s| is_xmp(&two, s)).count(), 1);
            // XMP comes after JFIF and EXIF.
            let pos = segs.iter().position(|s| is_xmp(&two, s)).unwrap();
            assert_eq!(pos, if exif { 2 } else { 1 });
        }
    }

    #[test]
    fn rotation_table_round_trips() {
        for o in 1..=8 {
            assert_eq!(rotate_orientation(rotate_orientation(o, true), false), o);
            let mut x = o;
            for _ in 0..4 {
                x = rotate_orientation(x, true);
            }
            assert_eq!(x, o);
        }
        assert_eq!(rotate_orientation(1, true), 6);
    }

    #[test]
    fn patches_orientation_in_generated_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("o.jpg");
        image::RgbImage::from_pixel(32, 16, image::Rgb([1, 2, 3])).save(&p).unwrap();
        // Add a minimal EXIF APP1 with Orientation = 1 (little endian).
        let src = std::fs::read(&p).unwrap();
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x01\0\0\0\0\0\0\0".to_vec();
        let mut seg = vec![0xFF, 0xE1];
        seg.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        seg.append(&mut exif);
        let mut j = src[..2].to_vec();
        j.extend_from_slice(&seg);
        j.extend_from_slice(&src[2..]);
        let out = patch_exif_orientation(&j, 6).unwrap();
        assert_eq!(out.len(), j.len());
        let e = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&out)).unwrap();
        assert_eq!(e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).unwrap().value.get_uint(0), Some(6));
        assert!(patch_exif_orientation(&src, 6).is_none(), "no EXIF → nothing to patch");
    }

    #[test]
    fn rejects_non_jpeg_and_truncated() {
        assert!(replace_xmp(b"hello", "<x:xmpmeta/>").is_err());
        let mut t = tiny_jpeg(false);
        t.truncate(10);
        assert!(replace_xmp(&t, "<x:xmpmeta/>").is_err());
    }
}
