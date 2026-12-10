//! Inter maps a few of its stylistic alternates into the Unicode Private Use
//! Area, the same code points Phosphor uses for icons. egui picks the first
//! font that has a glyph, so those icons would come out as odd letters.
//! This drops Inter's Private Use Area mappings from its `cmap` table (in
//! memory, at startup) so egui falls through to Phosphor for them. Regular
//! text is untouched.

use std::ops::RangeInclusive;

const PUA: RangeInclusive<u32> = 0xE000..=0xF8FF;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *b.get(at)?,
        *b.get(at + 1)?,
        *b.get(at + 2)?,
        *b.get(at + 3)?,
    ]))
}

fn put_u16(b: &mut [u8], at: usize, v: u16) {
    if let Some(s) = b.get_mut(at..at + 2) {
        s.copy_from_slice(&v.to_be_bytes());
    }
}

fn put_u32(b: &mut [u8], at: usize, v: u32) {
    if let Some(s) = b.get_mut(at..at + 4) {
        s.copy_from_slice(&v.to_be_bytes());
    }
}

/// Offsets of every Unicode `cmap` subtable (format 4 or 12).
fn subtables(b: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let Some(num_tables) = u16_at(b, 4) else {
        return out;
    };
    let cmap = (0..num_tables as usize)
        .map(|i| 12 + i * 16)
        .find(|&rec| b.get(rec..rec + 4) == Some(b"cmap"))
        .and_then(|rec| u32_at(b, rec + 8));
    let Some(cmap) = cmap.map(|c| c as usize) else {
        return out;
    };
    let count = u16_at(b, cmap + 2).unwrap_or(0) as usize;
    for i in 0..count {
        let rec = cmap + 4 + i * 8;
        if let Some(off) = u32_at(b, rec + 4) {
            let at = cmap + off as usize;
            if matches!(u16_at(b, at), Some(4 | 12)) && !out.contains(&at) {
                out.push(at);
            }
        }
    }
    out
}

/// A copy of the font with no glyphs mapped in the Private Use Area.
pub fn without_private_use(font: &[u8]) -> Vec<u8> {
    let mut b = font.to_vec();
    for at in subtables(font) {
        match u16_at(font, at) {
            Some(4) => {
                let seg = u16_at(font, at + 6).unwrap_or(0) as usize / 2;
                for i in 0..seg {
                    let end_at = at + 14 + i * 2;
                    let start_at = at + 16 + seg * 2 + i * 2;
                    let delta_at = at + 16 + seg * 4 + i * 2;
                    let range_at = at + 16 + seg * 6 + i * 2;
                    let (Some(start), Some(end)) = (u16_at(font, start_at), u16_at(font, end_at))
                    else {
                        continue;
                    };
                    if PUA.contains(&u32::from(start)) && PUA.contains(&u32::from(end)) {
                        // One code point left, and it maps to glyph 0 (missing).
                        put_u16(&mut b, start_at, end);
                        put_u16(&mut b, range_at, 0);
                        put_u16(&mut b, delta_at, 0u16.wrapping_sub(end));
                    }
                }
            }
            Some(12) => {
                let groups = u32_at(font, at + 12).unwrap_or(0) as usize;
                for i in 0..groups {
                    let g = at + 16 + i * 12;
                    let (Some(start), Some(end)) = (u32_at(font, g), u32_at(font, g + 4)) else {
                        continue;
                    };
                    if PUA.contains(&start) && PUA.contains(&end) {
                        put_u32(&mut b, g + 4, start);
                        put_u32(&mut b, g + 8, 0);
                    }
                }
            }
            _ => {}
        }
    }
    b
}

/// Glyph id for a character (0 = missing), for tests.
#[cfg(test)]
fn glyph(b: &[u8], c: u32) -> u32 {
    for at in subtables(b) {
        let g = match u16_at(b, at) {
            Some(4) if c <= 0xFFFF => {
                let seg = u16_at(b, at + 6).unwrap_or(0) as usize / 2;
                (0..seg)
                    .find_map(|i| {
                        let end = u32::from(u16_at(b, at + 14 + i * 2)?);
                        let start = u32::from(u16_at(b, at + 16 + seg * 2 + i * 2)?);
                        if c > end || c < start {
                            return None;
                        }
                        let delta = u32::from(u16_at(b, at + 16 + seg * 4 + i * 2)?);
                        let range_at = at + 16 + seg * 6 + i * 2;
                        let ro = u16_at(b, range_at)? as usize;
                        if ro == 0 {
                            return Some((c + delta) & 0xFFFF);
                        }
                        let raw = u32::from(u16_at(b, range_at + ro + 2 * (c - start) as usize)?);
                        Some(if raw == 0 { 0 } else { (raw + delta) & 0xFFFF })
                    })
                    .unwrap_or(0)
            }
            Some(12) => {
                let groups = u32_at(b, at + 12).unwrap_or(0) as usize;
                (0..groups)
                    .find_map(|i| {
                        let g = at + 16 + i * 12;
                        let (s, e, id) = (u32_at(b, g)?, u32_at(b, g + 4)?, u32_at(b, g + 8)?);
                        (s <= c && c <= e).then(|| id + (c - s))
                    })
                    .unwrap_or(0)
            }
            _ => 0,
        };
        if g != 0 {
            return g;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inter_loses_private_use_glyphs_but_keeps_text() {
        for font in [
            super::super::theme::INTER,
            super::super::theme::INTER_MEDIUM,
            super::super::theme::INTER_SEMIBOLD,
            super::super::theme::JETBRAINS_MONO,
        ] {
            let patched = without_private_use(font);
            for c in PUA {
                assert_eq!(glyph(&patched, c), 0, "U+{c:04X} still mapped");
            }
            for c in "Aaz09 →·—…✓".chars() {
                assert_eq!(
                    glyph(&patched, c as u32),
                    glyph(font, c as u32),
                    "{c} changed"
                );
                if c.is_ascii_alphanumeric() {
                    assert_ne!(glyph(&patched, c as u32), 0, "{c} lost");
                }
            }
        }
    }
}
