// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! EXIF metadata — it MUST NOT be lost during retouching (a user requirement). Our own small reader and writer of the TIFF/EXIF structure:
//! reading from JPEG (APP1 segment) and from TIFF, carrying it over to the output file without fields that would be wrong
//! after rotation/cropping/re-encoding (dimensions, orientation, strip structure, thumbnail), and setting the description, title, tags and author
//! (`Windows…` fields in UTF-16, so Polish characters are safe — unlike the earlier version that used the ExifLibNet library).

// Reading TIFF fields with chunks_exact(n) and indexing c[0], c[1] is clearer here than as_chunks.
#![allow(clippy::chunks_exact_to_as_chunks)]

use std::collections::BTreeMap;
use std::path::Path;

use tiff::encoder::{DirectoryEncoder, Rational, SRational};
use tiff::tags::Tag;

pub const TAG_IMAGE_DESCRIPTION: u16 = 0x010E;
pub const TAG_X_RESOLUTION: u16 = 0x011A;
pub const TAG_Y_RESOLUTION: u16 = 0x011B;
pub const TAG_RESOLUTION_UNIT: u16 = 0x0128;
pub const TAG_SOFTWARE: u16 = 0x0131;
pub const TAG_DATE_TIME: u16 = 0x0132;
pub const TAG_ARTIST: u16 = 0x013B;
pub const TAG_ORIENTATION: u16 = 0x0112;
pub const TAG_EXIF_IFD: u16 = 0x8769;
pub const TAG_GPS_IFD: u16 = 0x8825;
pub const TAG_DATE_TIME_ORIGINAL: u16 = 0x9003;
pub const TAG_USER_COMMENT: u16 = 0x9286;
pub const TAG_XP_TITLE: u16 = 0x9C9B;
pub const TAG_XP_COMMENT: u16 = 0x9C9C;
pub const TAG_XP_AUTHOR: u16 = 0x9C9D;
pub const TAG_XP_KEYWORDS: u16 = 0x9C9E;
pub const TAG_XP_SUBJECT: u16 = 0x9C9F;

/// Fields we do NOT carry over: dimensions and orientation (wrong after rotation/cropping, and the rotation is "burned in"
/// into the pixels), the strip structure and compression of the source file, the thumbnail and MakerNote (it holds its own offsets).
const DROP_IFD0: &[u16] = &[
    0x0100, 0x0101, 0x0102, 0x0103, 0x0106, 0x0107, 0x0111, 0x0112, 0x0115, 0x0116, 0x0117, 0x011C, 0x013D, 0x0140, 0x0142, 0x0143, 0x0144,
    0x0145, 0x014A, 0x0201, 0x0202, 0x0212, 0x0213, 0x8769, 0x8825, 0xA005,
];
const DROP_EXIF: &[u16] = &[0xA002, 0xA003, 0xA005, 0x927C, 0x0112];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tag: u16,
    pub typ: u16,
    pub count: u32,
    /// data in little-endian byte order
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exif {
    pub ifd0: Vec<Entry>,
    pub exif: Vec<Entry>,
    pub gps: Vec<Entry>,
}

fn type_size(t: u16) -> usize {
    match t {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

struct Reader<'a> {
    b: &'a [u8],
    be: bool,
}

impl Reader<'_> {
    fn u16(&self, o: usize) -> Option<u16> {
        let s = self.b.get(o..o + 2)?;
        Some(if self.be { u16::from_be_bytes([s[0], s[1]]) } else { u16::from_le_bytes([s[0], s[1]]) })
    }
    fn u32(&self, o: usize) -> Option<u32> {
        let s = self.b.get(o..o + 4)?;
        Some(if self.be { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) })
    }
    fn ifd(&self, off: usize) -> Option<Vec<Entry>> {
        let n = self.u16(off)? as usize;
        let mut out = Vec::new();
        for i in 0..n {
            let e = off + 2 + i * 12;
            let (tag, typ, count) = (self.u16(e)?, self.u16(e + 2)?, self.u32(e + 4)?);
            let size = type_size(typ);
            let total = size.checked_mul(count as usize)?;
            if size == 0 || total > 8 * 1024 * 1024 {
                continue;
            }
            let raw = if total <= 4 {
                self.b.get(e + 8..e + 8 + total)?
            } else {
                let p = self.u32(e + 8)? as usize;
                self.b.get(p..p.checked_add(total)?)?
            };
            let mut data = raw.to_vec();
            if self.be && size > 1 {
                // normalization to little-endian (each element separately; RATIONAL = two u32)
                let unit = if size == 8 && typ != 12 { 4 } else { size };
                for ch in data.chunks_mut(unit) {
                    ch.reverse();
                }
            }
            out.push(Entry { tag, typ, count, data });
        }
        Some(out)
    }
}

impl Exif {
    /// From a bare TIFF structure (the `II*\0` / `MM\0*` header).
    pub fn from_tiff(b: &[u8]) -> Option<Exif> {
        let be = match b.get(0..4)? {
            [0x49, 0x49, 0x2A, 0] => false,
            [0x4D, 0x4D, 0, 0x2A] => true,
            _ => return None,
        };
        let r = Reader { b, be };
        let ifd0 = r.ifd(r.u32(4)? as usize)?;
        let sub = |tag: u16| -> Vec<Entry> {
            ifd0.iter()
                .find(|e| e.tag == tag && e.data.len() >= 4)
                .and_then(|e| r.ifd(u32::from_le_bytes([e.data[0], e.data[1], e.data[2], e.data[3]]) as usize))
                .unwrap_or_default()
        };
        let (exif, gps) = (sub(TAG_EXIF_IFD), sub(TAG_GPS_IFD));
        Some(Exif { ifd0, exif, gps })
    }

    /// From JPEG: the APP1 segment starting with `Exif\0\0`.
    pub fn from_jpeg(b: &[u8]) -> Option<Exif> {
        if b.get(0..2)? != [0xFF, 0xD8] {
            return None;
        }
        let mut p = 2;
        while p + 4 <= b.len() && b[p] == 0xFF {
            let marker = b[p + 1];
            if marker == 0xDA || marker == 0xD9 {
                break;
            }
            let len = u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
            if marker == 0xE1 && b.get(p + 4..p + 10) == Some(b"Exif\0\0") {
                return Exif::from_tiff(b.get(p + 10..p + 2 + len)?);
            }
            p += 2 + len;
        }
        None
    }

    /// From a file (JPEG or TIFF, recognized by content); other formats have no EXIF.
    pub fn from_file(path: &Path) -> Option<Exif> {
        let b = std::fs::read(path).ok()?;
        Exif::from_jpeg(&b).or_else(|| Exif::from_tiff(&b))
    }

    pub fn is_empty(&self) -> bool {
        self.ifd0.is_empty() && self.exif.is_empty() && self.gps.is_empty()
    }

    /// A version to carry over to another file (without dimensions, orientation, strip structure, thumbnail).
    pub fn sanitized(&self) -> Exif {
        Exif {
            ifd0: self.ifd0.iter().filter(|e| !DROP_IFD0.contains(&e.tag)).cloned().collect(),
            exif: self.exif.iter().filter(|e| !DROP_EXIF.contains(&e.tag)).cloned().collect(),
            gps: self.gps.clone(),
        }
    }

    fn put(list: &mut Vec<Entry>, e: Entry) {
        list.retain(|x| x.tag != e.tag);
        list.push(e);
    }

    pub fn set_ascii(&mut self, tag: u16, text: &str) {
        let mut data = text.as_bytes().to_vec();
        data.push(0);
        Exif::put(&mut self.ifd0, Entry { tag, typ: 2, count: data.len() as u32, data });
    }

    /// Windows fields (XPTitle, XPKeywords…): UTF-16LE terminated with a zero, type BYTE.
    pub fn set_xp(&mut self, tag: u16, text: &str) {
        let mut data: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        data.extend_from_slice(&[0, 0]);
        Exif::put(&mut self.ifd0, Entry { tag, typ: 1, count: data.len() as u32, data });
    }

    pub fn remove(&mut self, tag: u16) {
        self.ifd0.retain(|e| e.tag != tag);
        self.exif.retain(|e| e.tag != tag);
    }

    /// The resolution in dots per inch (XResolution/YResolution as RATIONAL dpi/1, ResolutionUnit = 2 "inch").
    /// Without it Windows shows 96 DPI and a print shop has to guess the photo's physical size.
    pub fn set_resolution(&mut self, dpi: u32) {
        let rational = [dpi.to_le_bytes(), 1u32.to_le_bytes()].concat();
        Exif::put(&mut self.ifd0, Entry { tag: TAG_X_RESOLUTION, typ: 5, count: 1, data: rational.clone() });
        Exif::put(&mut self.ifd0, Entry { tag: TAG_Y_RESOLUTION, typ: 5, count: 1, data: rational });
        Exif::put(&mut self.ifd0, Entry { tag: TAG_RESOLUTION_UNIT, typ: 3, count: 1, data: 2u16.to_le_bytes().to_vec() });
    }

    /// The horizontal resolution in dots per inch, if the file states one in a real unit (inch or centimetre).
    pub fn resolution_dpi(&self) -> Option<u32> {
        let x = self.ifd0.iter().find(|e| e.tag == TAG_X_RESOLUTION && e.typ == 5 && e.data.len() >= 8)?;
        let n = u32::from_le_bytes(x.data[0..4].try_into().ok()?) as f64;
        let d = u32::from_le_bytes(x.data[4..8].try_into().ok()?) as f64;
        if d == 0.0 || n == 0.0 {
            return None;
        }
        let unit = self
            .ifd0
            .iter()
            .find(|e| e.tag == TAG_RESOLUTION_UNIT && e.data.len() >= 2)
            .map(|e| u16::from_le_bytes([e.data[0], e.data[1]]))
            .unwrap_or(2); // TIFF default: inch
        let per_inch = match unit {
            2 => n / d,
            3 => n / d * 2.54,
            _ => return None, // 1 = no unit (aspect ratio only)
        };
        let dpi = per_inch.round();
        (1.0..=100_000.0).contains(&dpi).then_some(dpi as u32)
    }

    pub fn get_ascii(&self, tag: u16) -> Option<String> {
        let e = self.ifd0.iter().chain(&self.exif).find(|e| e.tag == tag)?;
        let s = e.data.split(|&b| b == 0).next().unwrap_or(&[]);
        Some(String::from_utf8_lossy(s).to_string())
    }

    pub fn get_xp(&self, tag: u16) -> Option<String> {
        let e = self.ifd0.iter().find(|e| e.tag == tag)?;
        let units: Vec<u16> = e.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        Some(String::from_utf16_lossy(&units))
    }

    /// The year from `DateTimeOriginal`, if present.
    pub fn original_year(&self) -> Option<i32> {
        self.get_ascii(TAG_DATE_TIME_ORIGINAL).and_then(|s| s.get(0..4)?.parse().ok())
    }

    // ---------- zapis struktury TIFF (little-endian) ----------

    pub fn to_tiff_bytes(&self) -> Vec<u8> {
        let mut ifd0: Vec<&Entry> = self.ifd0.iter().filter(|e| e.tag != TAG_EXIF_IFD && e.tag != TAG_GPS_IFD).collect();
        ifd0.sort_by_key(|e| e.tag);
        let mut out = vec![0x49, 0x49, 0x2A, 0, 8, 0, 0, 0];
        // pointers to sub-directories are appended as extra IFD0 entries, with the value filled in after the sub-IFD is written
        let want_exif = !self.exif.is_empty();
        let want_gps = !self.gps.is_empty();
        let mut ptr_entries: Vec<(u16, usize)> = Vec::new(); // (tag, position of the value field in `out`)
        let n0 = ifd0.len() + want_exif as usize + want_gps as usize;
        let mut all: Vec<(u16, Option<&Entry>)> = ifd0.iter().map(|e| (e.tag, Some(*e))).collect();
        if want_exif {
            all.push((TAG_EXIF_IFD, None));
        }
        if want_gps {
            all.push((TAG_GPS_IFD, None));
        }
        all.sort_by_key(|(t, _)| *t);
        write_ifd(&mut out, &all, n0, &mut ptr_entries);
        let exif_off = if want_exif { Some(write_sub(&mut out, &self.exif)) } else { None };
        let gps_off = if want_gps { Some(write_sub(&mut out, &self.gps)) } else { None };
        for (tag, pos) in ptr_entries {
            let off = if tag == TAG_EXIF_IFD { exif_off } else { gps_off }.unwrap_or(0) as u32;
            out[pos..pos + 4].copy_from_slice(&off.to_le_bytes());
        }
        out
    }

    /// Inserts EXIF into a JPEG (replaces an existing Exif APP1 segment; placed after the APP0 segment, if any).
    pub fn write_into_jpeg(&self, jpeg: &[u8]) -> Vec<u8> {
        if jpeg.len() < 4 || jpeg[0..2] != [0xFF, 0xD8] {
            return jpeg.to_vec();
        }
        let mut tiff = self.to_tiff_bytes();
        // a segment has at most 65533 bytes — when it does not fit, we drop GPS and the largest entries
        let mut me = self.clone();
        while tiff.len() + 8 > 65535 {
            if !me.gps.is_empty() {
                me.gps.clear();
            } else if let Some(i) = me.exif.iter().enumerate().max_by_key(|(_, e)| e.data.len()).map(|(i, _)| i) {
                me.exif.remove(i);
            } else if let Some(i) = me.ifd0.iter().enumerate().max_by_key(|(_, e)| e.data.len()).map(|(i, _)| i) {
                me.ifd0.remove(i);
            } else {
                break;
            }
            tiff = me.to_tiff_bytes();
        }
        let mut seg = vec![0xFF, 0xE1];
        seg.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        seg.extend_from_slice(b"Exif\0\0");
        seg.extend_from_slice(&tiff);

        let mut out = vec![0xFF, 0xD8];
        let mut p = 2;
        let mut inserted = false;
        let mut first = true;
        while p + 4 <= jpeg.len() && jpeg[p] == 0xFF {
            let marker = jpeg[p + 1];
            if marker == 0xDA {
                break;
            }
            let len = u16::from_be_bytes([jpeg[p + 2], jpeg[p + 3]]) as usize;
            let end = (p + 2 + len).min(jpeg.len());
            let is_exif = marker == 0xE1 && jpeg.get(p + 4..p + 10) == Some(b"Exif\0\0");
            if !is_exif {
                out.extend_from_slice(&jpeg[p..end]);
            }
            if first && marker == 0xE0 {
                out.extend_from_slice(&seg);
                inserted = true;
            }
            first = false;
            p = end;
        }
        if !inserted {
            out.extend_from_slice(&seg);
        }
        out.extend_from_slice(&jpeg[p..]);
        out
    }

    // ---------- writing to TIFF through `tiff::encoder` ----------

    /// Appends entries to the IFD0 directory of the image being created. `exif_dir` — a pointer to the Exif sub-directory (written earlier).
    pub fn write_ifd0_tags<W: std::io::Write + std::io::Seek, K: tiff::encoder::TiffKind>(
        &self,
        dir: &mut DirectoryEncoder<'_, W, K>,
    ) -> tiff::TiffResult<()> {
        for e in &self.ifd0 {
            write_entry(dir, e)?;
        }
        Ok(())
    }
}

pub fn write_entry<W: std::io::Write + std::io::Seek, K: tiff::encoder::TiffKind>(
    dir: &mut DirectoryEncoder<'_, W, K>,
    e: &Entry,
) -> tiff::TiffResult<()> {
    let tag = Tag::Unknown(e.tag);
    let d = &e.data;
    let u16s = || d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>();
    let u32s = || d.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect::<Vec<_>>();
    match e.typ {
        2 => {
            let text = &d[..d.iter().position(|&b| b == 0).unwrap_or(d.len())];
            match std::str::from_utf8(text) {
                Ok(s) if s.is_ascii() => dir.write_tag(tag, s),
                _ => dir.write_tag(tag, &d[..]), // non-ASCII: we write the raw bytes (type BYTE) so nothing is lost
            }
        }
        1 | 7 => dir.write_tag(tag, &d[..]),
        6 => dir.write_tag(tag, &d.iter().map(|&b| b as i8).collect::<Vec<_>>()[..]),
        3 => dir.write_tag(tag, &u16s()[..]),
        8 => dir.write_tag(tag, &u16s().into_iter().map(|v| v as i16).collect::<Vec<_>>()[..]),
        4 => dir.write_tag(tag, &u32s()[..]),
        9 => dir.write_tag(tag, &u32s().into_iter().map(|v| v as i32).collect::<Vec<_>>()[..]),
        5 => {
            let v = u32s();
            let r: Vec<Rational> = v.chunks_exact(2).map(|c| Rational { n: c[0], d: c[1] }).collect();
            dir.write_tag(tag, &r[..])
        }
        10 => {
            let v = u32s();
            let r: Vec<SRational> = v.chunks_exact(2).map(|c| SRational { n: c[0] as i32, d: c[1] as i32 }).collect();
            dir.write_tag(tag, &r[..])
        }
        11 => dir.write_tag(tag, &u32s().into_iter().map(f32::from_bits).collect::<Vec<_>>()[..]),
        12 => dir.write_tag(tag, &d.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>()[..]),
        _ => Ok(()),
    }
}

/// Writes an IFD (entries `(tag, Some(entry))` or pointers `(tag, None)`) at the end of `out`; returns the positions of the pointers' value fields.
fn write_ifd(out: &mut Vec<u8>, entries: &[(u16, Option<&Entry>)], n: usize, ptrs: &mut Vec<(u16, usize)>) {
    let start = out.len();
    out.extend_from_slice(&(n as u16).to_le_bytes());
    let table = out.len();
    out.resize(table + n * 12 + 4, 0);
    for (i, (tag, e)) in entries.iter().enumerate() {
        let pos = table + i * 12;
        match e {
            Some(e) => {
                out[pos..pos + 2].copy_from_slice(&e.tag.to_le_bytes());
                out[pos + 2..pos + 4].copy_from_slice(&e.typ.to_le_bytes());
                out[pos + 4..pos + 8].copy_from_slice(&e.count.to_le_bytes());
                if e.data.len() <= 4 {
                    out[pos + 8..pos + 8 + e.data.len()].copy_from_slice(&e.data);
                } else {
                    if out.len() % 2 == 1 {
                        out.push(0);
                    }
                    let off = out.len() as u32;
                    out.extend_from_slice(&e.data);
                    out[pos + 8..pos + 12].copy_from_slice(&off.to_le_bytes());
                }
            }
            None => {
                out[pos..pos + 2].copy_from_slice(&tag.to_le_bytes());
                out[pos + 2..pos + 4].copy_from_slice(&4u16.to_le_bytes());
                out[pos + 4..pos + 8].copy_from_slice(&1u32.to_le_bytes());
                ptrs.push((*tag, pos + 8));
            }
        }
    }
    let _ = start;
}

fn write_sub(out: &mut Vec<u8>, entries: &[Entry]) -> usize {
    if out.len() % 2 == 1 {
        out.push(0);
    }
    let off = out.len();
    let mut sorted: Vec<&Entry> = entries.iter().collect();
    sorted.sort_by_key(|e| e.tag);
    let all: Vec<(u16, Option<&Entry>)> = sorted.iter().map(|e| (e.tag, Some(*e))).collect();
    write_ifd(out, &all, all.len(), &mut Vec::new());
    off
}

// ---------- the description of a photo entered by the user (a port of `PhotoExif` from the C# version) ----------

/// Fields visible in Windows Explorer: Title, Tags (people), Subject (place), Authors, Comments.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PhotoMeta {
    pub title: String,
    pub description: String,
    /// people / keywords separated by "; "
    pub keywords: String,
    pub place: String,
    pub author: String,
    /// data wykonania w dowolnym zapisie („ok. 1938”)
    pub date_text: String,
    pub comment: String,
}

impl PhotoMeta {
    pub fn is_empty(&self) -> bool {
        *self == PhotoMeta::default()
    }

    pub fn read(x: &Exif) -> PhotoMeta {
        PhotoMeta {
            title: x.get_xp(TAG_XP_TITLE).unwrap_or_default(),
            description: x.get_ascii(TAG_IMAGE_DESCRIPTION).unwrap_or_default(),
            keywords: x.get_xp(TAG_XP_KEYWORDS).unwrap_or_default(),
            place: x.get_xp(TAG_XP_SUBJECT).unwrap_or_default(),
            author: x.get_ascii(TAG_ARTIST).unwrap_or_default(),
            date_text: String::new(),
            comment: x.get_xp(TAG_XP_COMMENT).unwrap_or_default(),
        }
    }

    /// Writes the description into the metadata. An empty value REMOVES the field (a deliberate clearing). The original date text ALWAYS lands in the comment
    /// ("Photo date: …"), because a historical date is often incomplete, while the EXIF field requires a full yyyy:mm:dd hh:mm:ss.
    pub fn apply(&self, x: &mut Exif) {
        let set_xp = |x: &mut Exif, tag: u16, v: &str| if v.is_empty() { x.remove(tag) } else { x.set_xp(tag, v) };
        set_xp(x, TAG_XP_TITLE, &self.title);
        let desc = if self.description.is_empty() { &self.title } else { &self.description };
        if desc.is_empty() {
            x.remove(TAG_IMAGE_DESCRIPTION)
        } else {
            x.set_ascii(TAG_IMAGE_DESCRIPTION, desc)
        }
        set_xp(x, TAG_XP_KEYWORDS, &self.keywords);
        set_xp(x, TAG_XP_SUBJECT, &self.place);
        if self.author.is_empty() {
            x.remove(TAG_ARTIST)
        } else {
            x.set_ascii(TAG_ARTIST, &self.author)
        }
        let mut comment = self.comment.clone();
        if !self.date_text.is_empty() {
            if !comment.is_empty() {
                comment.push_str(" | ");
            }
            comment.push_str(&format!("Data zdjęcia: {}", self.date_text));
        }
        set_xp(x, TAG_XP_COMMENT, &comment);
        if let Some(stamp) = parse_full_date(&self.date_text) {
            for tag in [TAG_DATE_TIME_ORIGINAL, 0x9004] {
                x.exif.retain(|e| e.tag != tag);
                let mut data = stamp.clone().into_bytes();
                data.push(0);
                x.exif.push(Entry { tag, typ: 2, count: data.len() as u32, data });
            }
        }
    }
}

/// "22 lutego 1968", "22.02.1968", "1968-02-22" → "1968:02:22 00:00:00"; incomplete dates ("ok. 1938") → None.
pub fn parse_full_date(s: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["stycz", "lut", "mar", "kwie", "maj", "czerw", "lip", "sierp", "wrze", "paźdz", "listop", "grud"];
    let low = s.trim().to_lowercase();
    let nums: Vec<u32> = low.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect();
    let (d, m, y) = if nums.len() == 3 && low.chars().filter(|c| c.is_alphabetic()).count() == 0 {
        if nums[0] > 31 {
            (nums[2], nums[1], nums[0])
        } else {
            (nums[0], nums[1], nums[2])
        }
    } else if nums.len() == 2 {
        let word = low.split_whitespace().find(|w| w.chars().any(|c| c.is_alphabetic()))?;
        let m = MONTHS.iter().position(|p| word.starts_with(p))? as u32 + 1;
        (nums[0], m, nums[1])
    } else {
        return None;
    };
    ((1..=31).contains(&d) && (1..=12).contains(&m) && (1000..=2200).contains(&y)).then(|| format!("{y:04}:{m:02}:{d:02} 00:00:00"))
}

/// A summary for tests and diagnostics: tag → data length.
pub fn summary(e: &Exif) -> BTreeMap<u16, usize> {
    e.ifd0.iter().chain(&e.exif).map(|x| (x.tag, x.data.len())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Exif {
        let mut e = Exif::default();
        e.set_ascii(TAG_IMAGE_DESCRIPTION, "Ślub dziadków 1932");
        e.set_ascii(TAG_ARTIST, "Jan Autor");
        e.set_xp(TAG_XP_KEYWORDS, "Wróblewski Józef; Żółć Anna");
        e.set_xp(TAG_XP_TITLE, "Wesele");
        e.ifd0.push(Entry { tag: TAG_ORIENTATION, typ: 3, count: 1, data: vec![6, 0] });
        e.ifd0.push(Entry { tag: 0x0100, typ: 4, count: 1, data: vec![10, 0, 0, 0] });
        e.exif.push(Entry { tag: TAG_DATE_TIME_ORIGINAL, typ: 2, count: 20, data: b"1932:06:12 10:00:00\0".to_vec() });
        e.exif.push(Entry { tag: 0xA002, typ: 4, count: 1, data: vec![99, 0, 0, 0] });
        e.exif.push(Entry { tag: 0x829A, typ: 5, count: 1, data: vec![1, 0, 0, 0, 125, 0, 0, 0] });
        e.gps.push(Entry { tag: 0x0001, typ: 2, count: 2, data: b"N\0".to_vec() });
        e
    }

    #[test]
    fn serializacja_i_odczyt_tiff_sa_wzajemnie_odwrotne() {
        let e = sample();
        let back = Exif::from_tiff(&e.to_tiff_bytes()).unwrap();
        assert_eq!(back.get_ascii(TAG_IMAGE_DESCRIPTION).unwrap(), "Ślub dziadków 1932");
        assert_eq!(back.get_xp(TAG_XP_KEYWORDS).unwrap(), "Wróblewski Józef; Żółć Anna");
        assert_eq!(back.original_year(), Some(1932));
        assert_eq!(back.exif.iter().find(|x| x.tag == 0x829A).unwrap().data, vec![1, 0, 0, 0, 125, 0, 0, 0]);
        assert_eq!(back.gps.len(), 1);
    }

    #[test]
    fn oczyszczanie_zdejmuje_wymiary_i_orientacje_ale_nie_opis() {
        let s = sample().sanitized();
        assert!(s.ifd0.iter().all(|e| e.tag != TAG_ORIENTATION && e.tag != 0x0100));
        assert!(s.exif.iter().all(|e| e.tag != 0xA002));
        assert!(s.get_ascii(TAG_IMAGE_DESCRIPTION).is_some());
        assert!(s.get_xp(TAG_XP_KEYWORDS).is_some());
    }

    #[test]
    fn exif_przezywa_jpeg_i_zastepuje_stary() {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode(&[10u8, 120, 200].repeat(16 * 16), 16, 16, image::ExtendedColorType::Rgb8)
            .unwrap();
        let once = sample().sanitized().write_into_jpeg(&jpeg);
        let back = Exif::from_jpeg(&once).unwrap();
        assert_eq!(back.get_xp(TAG_XP_KEYWORDS).unwrap(), "Wróblewski Józef; Żółć Anna");
        assert!(back.ifd0.iter().all(|e| e.tag != TAG_ORIENTATION));
        // the second write replaces rather than duplicates; the image still decodes
        let mut other = sample().sanitized();
        other.set_ascii(TAG_ARTIST, "Ktoś inny");
        let twice = other.write_into_jpeg(&once);
        assert_eq!(twice.windows(6).filter(|w| *w == b"Exif\0\0").count(), 1);
        assert_eq!(Exif::from_jpeg(&twice).unwrap().get_ascii(TAG_ARTIST).unwrap(), "Ktoś inny");
        assert_eq!(image::load_from_memory(&twice).unwrap().width(), 16);
    }

    #[test]
    fn opis_zdjecia_zapis_odczyt_i_data() {
        let mut x = Exif::default();
        let m = PhotoMeta {
            title: "Ślub dziadków".into(),
            description: String::new(),
            keywords: "Józef Wróblewski; Anna Żółć".into(),
            place: "Lipnica".into(),
            author: "Jan Fotograf".into(),
            date_text: "12 czerwca 1932".into(),
            comment: "z albumu".into(),
        };
        m.apply(&mut x);
        assert_eq!(x.get_ascii(TAG_IMAGE_DESCRIPTION).unwrap(), "Ślub dziadków"); // empty description → title
        assert_eq!(x.get_xp(TAG_XP_COMMENT).unwrap(), "z albumu | Data zdjęcia: 12 czerwca 1932");
        assert_eq!(x.original_year(), Some(1932));
        let back = PhotoMeta::read(&Exif::from_tiff(&x.to_tiff_bytes()).unwrap());
        assert_eq!(
            (back.title.as_str(), back.keywords.as_str(), back.place.as_str()),
            ("Ślub dziadków", "Józef Wróblewski; Anna Żółć", "Lipnica")
        );
        // an incomplete date does not touch the date field, but stays in the comment
        let mut y = Exif::default();
        PhotoMeta { date_text: "ok. 1938".into(), ..Default::default() }.apply(&mut y);
        assert!(y.original_year().is_none() && y.get_xp(TAG_XP_COMMENT).unwrap().contains("ok. 1938"));
        assert_eq!(parse_full_date("1968-02-22").as_deref(), Some("1968:02:22 00:00:00"));
        assert_eq!(parse_full_date("22.02.1968").as_deref(), Some("1968:02:22 00:00:00"));
        assert!(parse_full_date("1938").is_none());
        // pusty opis usuwa pola
        PhotoMeta::default().apply(&mut x);
        assert!(x.get_xp(TAG_XP_TITLE).is_none() && x.get_xp(TAG_XP_KEYWORDS).is_none());
    }

    #[test]
    fn tiff_big_endian_jest_normalizowany() {
        // IFD0 z jednym wpisem SHORT (Orientation=6) zapisany jako big-endian
        let mut b = vec![0x4D, 0x4D, 0, 0x2A, 0, 0, 0, 8, 0, 1];
        b.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0]);
        b.extend_from_slice(&[0, 0, 0, 0]);
        let e = Exif::from_tiff(&b).unwrap();
        assert_eq!(e.ifd0[0].data, vec![6, 0]); // little-endian
    }
}
