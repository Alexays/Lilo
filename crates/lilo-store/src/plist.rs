//! Binary property lists (`bplist00`): Safari's bookmarks and last session, and the sidebars Lilo saved per space before
//! lilo-store. Read whole into values; an XML property list is not read.

use std::io;

#[derive(Clone, Debug, PartialEq)]
pub enum Plist {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    /// Seconds since 2001-01-01.
    Date(f64),
    Data(Vec<u8>),
    String(String),
    Array(Vec<Self>),
    Dict(Vec<(String, Self)>),
}

/// Seconds from 1970 to 2001, Apple's reference date.
pub const REFERENCE_DATE: f64 = 978_307_200.0;
/// Deeper nesting is a malformed file, not a list.
const MAX_DEPTH: usize = 256;
/// Objects decoded at most: a list can share an object many times over, which would expand without end.
const MAX_OBJECTS: usize = 1 << 22;

impl Plist {
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Dict(entries) => entries
                .iter()
                .find_map(|(name, value)| (name == key).then_some(value)),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_array(&self) -> &[Self] {
        match self {
            Self::Array(items) => items,
            _ => &[],
        }
    }

    pub const fn as_f64(&self) -> Option<f64> {
        match *self {
            #[expect(clippy::cast_precision_loss, reason = "a number's value")]
            Self::Int(value) => Some(value as f64),
            Self::Real(value) => Some(value),
            _ => None,
        }
    }

    pub const fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(value) => Some(value),
            _ => None,
        }
    }
}

fn malformed() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "malformed property list")
}

struct Reader<'a> {
    bytes: &'a [u8],
    offsets: Vec<usize>,
    ref_size: usize,
    decoded: usize,
}

fn be(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |value, &byte| (value << 8) | u64::from(byte))
}

/// Reads the property list in `bytes`.
pub fn parse(bytes: &[u8]) -> io::Result<Plist> {
    if bytes.len() < 40 || !bytes.starts_with(b"bplist00") {
        return Err(malformed());
    }
    let trailer = &bytes[bytes.len() - 32..];
    let offset_size = usize::from(trailer[6]);
    let ref_size = usize::from(trailer[7]);
    let count = usize::try_from(be(&trailer[8..16])).map_err(|_| malformed())?;
    let top = usize::try_from(be(&trailer[16..24])).map_err(|_| malformed())?;
    let table = usize::try_from(be(&trailer[24..32])).map_err(|_| malformed())?;
    if !(1..=8).contains(&offset_size) || !(1..=8).contains(&ref_size) || top >= count {
        return Err(malformed());
    }
    let end = count
        .checked_mul(offset_size)
        .and_then(|length| table.checked_add(length))
        .filter(|&end| end <= bytes.len() - 32)
        .ok_or_else(malformed)?;
    let offsets = bytes[table..end]
        .chunks(offset_size)
        .map(|offset| usize::try_from(be(offset)).map_err(|_| malformed()))
        .collect::<io::Result<_>>()?;
    let mut reader = Reader {
        bytes,
        offsets,
        ref_size,
        decoded: 0,
    };
    reader.object(top, 0)
}

impl Reader<'_> {
    fn slice(&self, at: usize, length: usize) -> io::Result<&[u8]> {
        at.checked_add(length)
            .and_then(|end| self.bytes.get(at..end))
            .ok_or_else(malformed)
    }

    /// The length after a marker of low nibble `low` at `at`, and where the content starts.
    fn length(&self, low: u8, at: usize) -> io::Result<(usize, usize)> {
        if low != 0xf {
            return Ok((usize::from(low), at + 1));
        }
        let marker = *self.bytes.get(at + 1).ok_or_else(malformed)?;
        if marker >> 4 != 1 {
            return Err(malformed());
        }
        let size = 1 << (marker & 0xf);
        let length = usize::try_from(be(self.slice(at + 2, size)?)).map_err(|_| malformed())?;
        Ok((length, at + 2 + size))
    }

    fn reference(&self, at: usize) -> io::Result<usize> {
        usize::try_from(be(self.slice(at, self.ref_size)?)).map_err(|_| malformed())
    }

    fn object(&mut self, index: usize, depth: usize) -> io::Result<Plist> {
        self.decoded += 1;
        if depth > MAX_DEPTH || self.decoded > MAX_OBJECTS {
            return Err(malformed());
        }
        let at = *self.offsets.get(index).ok_or_else(malformed)?;
        let marker = *self.bytes.get(at).ok_or_else(malformed)?;
        let low = marker & 0xf;
        Ok(match marker >> 4 {
            0 => match low {
                8 => Plist::Bool(false),
                9 => Plist::Bool(true),
                _ => Plist::Null,
            },
            1 => {
                let size = 1usize << low;
                let bytes = self.slice(at + 1, size)?;
                #[expect(clippy::cast_possible_wrap, reason = "an 8-byte integer is signed")]
                let value = match size {
                    1 | 2 | 4 | 8 => be(bytes) as i64,
                    // A 16-byte integer: its low 8 bytes, as Foundation reads it.
                    16 => be(&bytes[8..]) as i64,
                    _ => return Err(malformed()),
                };
                Plist::Int(value)
            }
            2 | 3 => {
                let bytes = self.slice(at + 1, 1 << low)?;
                let value = match bytes.len() {
                    4 => f64::from(f32::from_bits(u32::try_from(be(bytes)).unwrap_or(0))),
                    8 => f64::from_bits(be(bytes)),
                    _ => return Err(malformed()),
                };
                if marker >> 4 == 3 {
                    Plist::Date(value)
                } else {
                    Plist::Real(value)
                }
            }
            4 => {
                let (length, start) = self.length(low, at)?;
                Plist::Data(self.slice(start, length)?.to_vec())
            }
            5 => {
                let (length, start) = self.length(low, at)?;
                Plist::String(String::from_utf8_lossy(self.slice(start, length)?).into_owned())
            }
            6 => {
                let (length, start) = self.length(low, at)?;
                let units: Vec<u16> = self
                    .slice(start, length.checked_mul(2).ok_or_else(malformed)?)?
                    .chunks(2)
                    .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                    .collect();
                Plist::String(String::from_utf16_lossy(&units))
            }
            // A keyed archive's UID: no file read here holds one.
            8 => Plist::Null,
            0xa => {
                let (length, start) = self.length(low, at)?;
                let mut items = Vec::with_capacity(length.min(4096));
                for item in 0..length {
                    let reference = self.reference(start + item * self.ref_size)?;
                    items.push(self.object(reference, depth + 1)?);
                }
                Plist::Array(items)
            }
            0xd => {
                let (length, start) = self.length(low, at)?;
                let values = start + length.checked_mul(self.ref_size).ok_or_else(malformed)?;
                let mut entries = Vec::with_capacity(length.min(4096));
                for entry in 0..length {
                    let key = self.reference(start + entry * self.ref_size)?;
                    let Plist::String(key) = self.object(key, depth + 1)? else {
                        return Err(malformed());
                    };
                    let value = self.reference(values + entry * self.ref_size)?;
                    entries.push((key, self.object(value, depth + 1)?));
                }
                Plist::Dict(entries)
            }
            _ => return Err(malformed()),
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A binary property list of `value`, every object written once in order, as Foundation writes a tree.
    pub fn encode(value: &Plist) -> Vec<u8> {
        fn count(value: &Plist) -> usize {
            1 + match value {
                Plist::Array(items) => items.iter().map(count).sum(),
                Plist::Dict(entries) => entries.iter().map(|(_, value)| 1 + count(value)).sum(),
                _ => 0,
            }
        }
        fn length(out: &mut Vec<u8>, kind: u8, length: usize) {
            if length < 15 {
                out.push(kind << 4 | u8::try_from(length).unwrap());
            } else {
                out.extend_from_slice(&[kind << 4 | 0xf, 0x13]);
                out.extend_from_slice(&(length as u64).to_be_bytes());
            }
        }
        fn write(value: &Plist, out: &mut Vec<u8>, offsets: &mut Vec<u64>) -> u16 {
            let index = u16::try_from(offsets.len()).unwrap();
            offsets.push(0);
            let mut children = Vec::new();
            match value {
                Plist::Array(items) => {
                    for item in items {
                        children.push(write(item, out, offsets));
                    }
                }
                Plist::Dict(entries) => {
                    let mut keys = Vec::new();
                    for (key, value) in entries {
                        keys.push(write(&Plist::String(key.clone()), out, offsets));
                        children.push(write(value, out, offsets));
                    }
                    keys.extend(children);
                    children = keys;
                }
                _ => {}
            }
            offsets[usize::from(index)] = out.len() as u64;
            match value {
                Plist::Null => out.push(0),
                Plist::Bool(value) => out.push(if *value { 9 } else { 8 }),
                Plist::Int(value) => {
                    out.push(0x13);
                    out.extend_from_slice(&value.to_be_bytes());
                }
                Plist::Real(value) => {
                    out.push(0x23);
                    out.extend_from_slice(&value.to_bits().to_be_bytes());
                }
                Plist::Date(value) => {
                    out.push(0x33);
                    out.extend_from_slice(&value.to_bits().to_be_bytes());
                }
                Plist::Data(bytes) => {
                    length(out, 4, bytes.len());
                    out.extend_from_slice(bytes);
                }
                Plist::String(text) => {
                    length(out, 6, text.encode_utf16().count());
                    for unit in text.encode_utf16() {
                        out.extend_from_slice(&unit.to_be_bytes());
                    }
                }
                Plist::Array(_) => length(out, 0xa, children.len()),
                Plist::Dict(_) => length(out, 0xd, children.len() / 2),
            }
            for child in children {
                out.extend_from_slice(&child.to_be_bytes());
            }
            index
        }
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::with_capacity(count(value));
        write(value, &mut out, &mut offsets);
        let table = out.len() as u64;
        for offset in &offsets {
            out.extend_from_slice(&offset.to_be_bytes());
        }
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 8, 2]);
        out.extend_from_slice(&(offsets.len() as u64).to_be_bytes());
        out.extend_from_slice(&0u64.to_be_bytes());
        out.extend_from_slice(&table.to_be_bytes());
        out
    }

    #[test]
    fn a_tree_reads_back_and_a_damaged_file_fails() {
        let tree = Plist::Dict(vec![
            ("name".into(), Plist::String("Café 🚀".into())),
            ("count".into(), Plist::Int(-3)),
            ("ratio".into(), Plist::Real(0.5)),
            ("at".into(), Plist::Date(800_000_000.0)),
            ("on".into(), Plist::Bool(true)),
            ("blob".into(), Plist::Data(vec![1, 2, 3])),
            (
                "list".into(),
                Plist::Array((0..20).map(Plist::Int).collect()),
            ),
        ]);
        let bytes = encode(&tree);
        assert_eq!(parse(&bytes).unwrap(), tree);
        assert_eq!(
            parse(&bytes).unwrap().get("on").and_then(Plist::as_bool),
            Some(true)
        );
        assert!(parse(&bytes[..bytes.len() - 1]).is_err());
        assert!(parse(b"<?xml version=\"1.0\"?><plist></plist>").is_err());
    }
}
