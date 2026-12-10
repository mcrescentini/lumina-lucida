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
        return Err("non è un JPEG".into());
    }
    let mut pos = 2usize;
    let mut out = Vec::new();
    loop {
        let start = pos;
        if *b.get(pos).ok_or("JPEG troncato")? != 0xFF {
            return Err(format!("marker atteso a {pos}"));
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
            return Err("JPEG senza dati immagine".into());
        }
        let len = usize::from(u16::from_be_bytes([*b.get(pos).ok_or("JPEG troncato")?, *b.get(pos + 1).ok_or("JPEG troncato")?]));
        if len < 2 || pos + len > b.len() {
            return Err("segmento JPEG non valido".into());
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
        return Err("metadati XMP troppo grandi per un segmento JPEG".into());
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
        return Err("posizione per XMP non trovata".into());
    }
    let new_sos = out.len();
    out.extend_from_slice(&b[sos..]);
    // Verification: image data identical, structure parses, packet reads back.
    let (_, check_sos) = segments(&out)?;
    if check_sos != new_sos || out[new_sos..] != b[sos..] {
        return Err("verifica fallita: dati immagine diversi".into());
    }
    if read_xmp(&out).is_none() {
        return Err("verifica fallita: XMP non rileggibile".into());
    }
    Ok(out)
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
    fn rejects_non_jpeg_and_truncated() {
        assert!(replace_xmp(b"hello", "<x:xmpmeta/>").is_err());
        let mut t = tiny_jpeg(false);
        t.truncate(10);
        assert!(replace_xmp(&t, "<x:xmpmeta/>").is_err());
    }
}
