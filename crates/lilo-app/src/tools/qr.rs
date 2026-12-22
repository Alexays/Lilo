//! A QR code (ISO/IEC 18004) of a text's bytes at correction level M, as a PNG.

/// Of each version, at level M: the correction bytes of a block, and the blocks.
const LEVEL: [(usize, usize); 40] = [
    (10, 1),
    (16, 1),
    (26, 1),
    (18, 2),
    (24, 2),
    (16, 4),
    (18, 4),
    (22, 4),
    (22, 5),
    (26, 5),
    (30, 5),
    (22, 8),
    (22, 9),
    (24, 9),
    (24, 10),
    (28, 10),
    (28, 11),
    (26, 13),
    (26, 14),
    (26, 16),
    (26, 17),
    (28, 17),
    (28, 18),
    (28, 20),
    (28, 21),
    (28, 23),
    (28, 25),
    (28, 26),
    (28, 28),
    (28, 29),
    (28, 31),
    (28, 33),
    (28, 35),
    (28, 37),
    (28, 38),
    (28, 40),
    (28, 43),
    (28, 45),
    (28, 47),
    (28, 49),
];

/// The light modules around a code, which readers need.
const QUIET: usize = 4;

/// The centers of a version's alignment patterns, on both axes.
fn alignments(version: usize) -> Vec<usize> {
    if version == 1 {
        return Vec::new();
    }
    let count = version / 7 + 2;
    let step = (version * 8 + count * 3 + 5) / (count * 4 - 4) * 2;
    let last = version * 4 + 10;
    let mut centers: Vec<_> = (0..count - 1).map(|n| last - n * step).collect();
    centers.push(6);
    centers.reverse();
    centers
}

/// The bytes a version holds, data and correction.
const fn capacity(version: usize) -> usize {
    let mut bits = (16 * version + 128) * version + 64;
    if version >= 2 {
        let count = version / 7 + 2;
        bits -= (25 * count - 10) * count - 55;
        if version >= 7 {
            bits -= 36;
        }
    }
    bits / 8
}

/// A product in GF(256) modulo x^8 + x^4 + x^3 + x^2 + 1.
fn product(a: u8, b: u8) -> u8 {
    (0..8).rev().fold(0, |z: u8, bit| {
        let doubled = (z << 1) ^ if z & 0x80 == 0 { 0 } else { 0x1D };
        doubled ^ if b >> bit & 1 == 0 { 0 } else { a }
    })
}

/// The `count` correction bytes of `data`: its remainder by the generator polynomial of that degree.
fn correction(data: &[u8], count: usize) -> Vec<u8> {
    let mut divisor = vec![0; count];
    divisor[count - 1] = 1;
    let mut root = 1;
    for _ in 0..count {
        for at in 0..count {
            divisor[at] = product(divisor[at], root);
            if at + 1 < count {
                divisor[at] ^= divisor[at + 1];
            }
        }
        root = product(root, 2);
    }
    let mut left = vec![0; count];
    for byte in data {
        let factor = byte ^ left.remove(0);
        left.push(0);
        for (to, from) in left.iter_mut().zip(&divisor) {
            *to ^= product(*from, factor);
        }
    }
    left
}

/// The version `text` fits in and its bytes there, blocks interleaved; none when it is too long.
fn codewords(text: &[u8]) -> Option<(usize, Vec<u8>)> {
    let length = |version| if version < 10 { 1 } else { 2 };
    let (version, room) = (1..=40).find_map(|version| {
        let (bytes, blocks) = LEVEL[version - 1];
        let room = capacity(version) - bytes * blocks;
        // The mode and the end of the text take a half byte each.
        (text.len() + length(version) < room).then_some((version, room))
    })?;
    let mut nibbles = vec![4];
    let size = text.len().to_be_bytes();
    for byte in size[size.len() - length(version)..].iter().chain(text) {
        nibbles.extend([byte >> 4, byte & 15]);
    }
    nibbles.push(0);
    let mut data: Vec<u8> = nibbles.chunks(2).map(|n| n[0] << 4 | n[1]).collect();
    while data.len() < room {
        data.push(if (data.len() - text.len() - length(version)) % 2 == 1 {
            0xEC
        } else {
            0x11
        });
    }

    let (bytes, count) = LEVEL[version - 1];
    let (short, longer) = (room / count, room % count);
    let mut blocks = Vec::with_capacity(count);
    let mut rest = &*data;
    for block in 0..count {
        let (head, tail) = rest.split_at(short + usize::from(block >= count - longer));
        blocks.push((head, correction(head, bytes)));
        rest = tail;
    }
    let mut out = Vec::with_capacity(capacity(version));
    for at in 0..=short {
        out.extend(blocks.iter().filter_map(|(data, _)| data.get(at)));
    }
    for at in 0..bytes {
        out.extend(blocks.iter().map(|(_, correction)| correction[at]));
    }
    Some((version, out))
}

struct Code {
    side: usize,
    dark: Vec<bool>,
    /// The modules that hold no data.
    fixed: Vec<bool>,
}

impl Code {
    fn set(&mut self, x: usize, y: usize, dark: bool) {
        let at = y * self.side + x;
        (self.dark[at], self.fixed[at]) = (dark, true);
    }

    /// A square pattern of rings around `x`, `y`: `light` is the distance of its light ones.
    fn rings(&mut self, x: usize, y: usize, reach: usize, light: [usize; 2]) {
        let end = |center: usize| self.side.min(center + reach + 1);
        let (right, bottom) = (end(x), end(y));
        for row in y.saturating_sub(reach)..bottom {
            for column in x.saturating_sub(reach)..right {
                let distance = row.abs_diff(y).max(column.abs_diff(x));
                self.set(column, row, !light.contains(&distance));
            }
        }
    }

    /// The level and the mask, twice.
    fn format(&mut self, mask: usize) {
        let mut rest = mask;
        for _ in 0..10 {
            rest = (rest << 1) ^ ((rest >> 9) * 0x537);
        }
        let bits = (mask << 10 | rest) ^ 0x5412;
        let last = self.side - 1;
        for at in 0..15 {
            let dark = bits >> at & 1 == 1;
            let near = match at {
                0..=5 => at,
                6 | 7 => at + 1,
                8 => 7,
                _ => 14 - at,
            };
            if at < 8 {
                self.set(8, near, dark);
                self.set(last - at, 8, dark);
            } else {
                self.set(near, 8, dark);
                self.set(8, last - 14 + at, dark);
            }
        }
        self.set(8, self.side - 8, true);
    }

    fn new(version: usize) -> Self {
        let side = version * 4 + 17;
        let mut code = Self {
            side,
            dark: vec![false; side * side],
            fixed: vec![false; side * side],
        };
        for at in 0..side {
            code.set(6, at, at % 2 == 0);
            code.set(at, 6, at % 2 == 0);
        }
        for (x, y) in [(3, 3), (side - 4, 3), (3, side - 4)] {
            code.rings(x, y, 4, [2, 4]);
        }
        let centers = alignments(version);
        let last = centers.len().saturating_sub(1);
        for (row, &y) in centers.iter().enumerate() {
            for (column, &x) in centers.iter().enumerate() {
                if ![(0, 0), (0, last), (last, 0)].contains(&(row, column)) {
                    code.rings(x, y, 2, [1, 1]);
                }
            }
        }
        code.format(0);
        if version >= 7 {
            let mut rest = version;
            for _ in 0..12 {
                rest = (rest << 1) ^ ((rest >> 11) * 0x1F25);
            }
            let bits = version << 12 | rest;
            for at in 0..18 {
                let (far, near) = (side - 11 + at % 3, at / 3);
                code.set(far, near, bits >> at & 1 == 1);
                code.set(near, far, bits >> at & 1 == 1);
            }
        }
        code
    }

    /// Lays the bytes in pairs of columns, from the right, up then down.
    fn fill(&mut self, bytes: &[u8]) {
        let mut bits = bytes
            .iter()
            .flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1 == 1));
        let (mut right, mut up) = (self.side - 1, true);
        loop {
            for step in 0..self.side {
                let y = if up { self.side - 1 - step } else { step };
                for x in [right, right - 1] {
                    if !self.fixed[y * self.side + x] {
                        self.dark[y * self.side + x] = bits.next().unwrap_or_default();
                    }
                }
            }
            up = !up;
            right = match right {
                1 => break,
                // The upright timing pattern takes a column of its own.
                8 => 5,
                _ => right - 2,
            };
        }
    }

    fn mask(&mut self, mask: usize) {
        for y in 0..self.side {
            for x in 0..self.side {
                let flips = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => x * y % 2 + x * y % 3 == 0,
                    6 => (x * y % 2 + x * y % 3) % 2 == 0,
                    _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                };
                let at = y * self.side + x;
                self.dark[at] ^= flips && !self.fixed[at];
            }
        }
    }

    /// How hard the code is to read: long runs, squares, look-alikes of the corners, and a tint.
    fn penalty(&self) -> usize {
        const CORNER: [bool; 11] = [
            true, false, true, true, true, false, true, false, false, false, false,
        ];
        let at = |x: usize, y: usize| self.dark[y * self.side + x];
        let mut total = 0;
        for upright in [false, true] {
            for line in 0..self.side {
                let get = |n| if upright { at(line, n) } else { at(n, line) };
                let (mut run, mut color) = (0, !get(0));
                for n in 0..self.side {
                    run = if get(n) == color { run + 1 } else { 1 };
                    color = get(n);
                    total += match run {
                        5 => 3,
                        6.. => 1,
                        _ => 0,
                    };
                }
                for start in 0..=self.side - CORNER.len() {
                    let found = |reversed| {
                        (0..CORNER.len()).all(|n| {
                            let part = if reversed { CORNER.len() - 1 - n } else { n };
                            get(start + n) == CORNER[part]
                        })
                    };
                    total += 40 * (usize::from(found(false)) + usize::from(found(true)));
                }
            }
        }
        for y in 1..self.side {
            for x in 1..self.side {
                let square = [at(x - 1, y), at(x, y - 1), at(x - 1, y - 1)];
                total += if square == [at(x, y); 3] { 3 } else { 0 };
            }
        }
        let dark = self.dark.iter().filter(|dark| **dark).count();
        total + (dark * 20).abs_diff(self.dark.len() * 10) / self.dark.len() * 10
    }

    fn of(text: &[u8]) -> Option<Self> {
        let (version, bytes) = codewords(text)?;
        let mut code = Self::new(version);
        code.fill(&bytes);
        let mut best = (usize::MAX, 0);
        for mask in 0..8 {
            code.mask(mask);
            code.format(mask);
            best = best.min((code.penalty(), mask));
            code.mask(mask);
        }
        code.mask(best.1);
        code.format(best.1);
        Some(code)
    }
}

fn chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    let length = u32::try_from(data.len()).unwrap_or_default();
    out.extend(length.to_be_bytes());
    let start = out.len();
    out.extend(kind);
    out.extend(data);
    let crc = out[start..].iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ if crc & 1 == 1 { 0xEDB8_8320 } else { 0 }
        })
    });
    out.extend((!crc).to_be_bytes());
}

/// `text` as a black and white PNG at least `side` pixels wide, its rows stored as they are.
pub(super) fn png(text: &str, side: usize) -> Option<Vec<u8>> {
    let code = Code::of(text.as_bytes())?;
    let modules = code.side + 2 * QUIET;
    let scale = side.div_ceil(modules);
    let width = modules * scale;
    let mut rows = Vec::with_capacity(width * (width / 8 + 2));
    for y in 0..modules {
        let light = |x: usize| {
            let inside = |at: usize| (QUIET..QUIET + code.side).contains(&at);
            !(inside(x) && inside(y) && code.dark[(y - QUIET) * code.side + x - QUIET])
        };
        let mut row = vec![0; width.div_ceil(8) + 1];
        for x in (0..width).filter(|x| light(x / scale)) {
            row[x / 8 + 1] |= 0x80 >> (x % 8);
        }
        for _ in 0..scale {
            rows.extend_from_slice(&row);
        }
    }
    let mut data = vec![0x78, 0x01];
    let mut blocks = rows.chunks(usize::from(u16::MAX)).peekable();
    while let Some(block) = blocks.next() {
        let length = u16::try_from(block.len()).ok()?;
        data.push(blocks.peek().is_none().into());
        data.extend(length.to_le_bytes());
        data.extend((!length).to_le_bytes());
        data.extend_from_slice(block);
    }
    let (a, b) = rows.iter().fold((1u32, 0u32), |(a, b), byte| {
        let a = (a + u32::from(*byte)) % 65521;
        (a, (b + a) % 65521)
    });
    data.extend((b << 16 | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let width = u32::try_from(width).ok()?.to_be_bytes();
    chunk(
        &mut out,
        *b"IHDR",
        &[&width[..], &width, &[1, 0, 0, 0, 0]].concat(),
    );
    chunk(&mut out, *b"IDAT", &data);
    chunk(&mut out, *b"IEND", &[]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_takes_the_smallest_version_that_holds_it() {
        // The capacities of ISO/IEC 18004 in bytes at level M, table 7.
        for (version, most) in [(1, 14), (2, 26), (7, 122), (9, 180), (10, 213), (40, 2331)] {
            assert_eq!(codewords(&vec![b'a'; most]).unwrap().0, version);
            let next = codewords(&vec![b'a'; most + 1]).map(|found| found.0);
            assert_eq!(next, (version < 40).then_some(version + 1));
        }
        assert_eq!(alignments(7), [6, 22, 38]);
        assert_eq!(alignments(32), [6, 34, 60, 86, 112, 138]);
    }

    #[test]
    fn correction_divides_by_the_generator() {
        // "HELLO WORLD" at 1-M, the standard's worked example.
        let data = [
            32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17,
        ];
        let expected = [196, 35, 39, 119, 235, 215, 231, 226, 93, 23];
        assert_eq!(correction(&data, 10), expected);
    }

    #[test]
    fn a_code_keeps_its_marks_whatever_its_mask() {
        let code = Code::of(b"https://example.com/a?b=c").unwrap();
        let dark = |x: usize, y: usize| code.dark[y * code.side + x];
        assert_eq!(code.side, 25);
        for (x, y) in [(0, 0), (24, 0), (0, 24), (3, 3), (18, 18), (8, 17)] {
            assert!(dark(x, y), "{x} {y}");
        }
        assert!(!dark(1, 1) && !dark(7, 7) && !dark(17, 18));
        assert!((8..17).all(|at| dark(at, 6) == (at % 2 == 0)));
    }

    #[test]
    fn the_image_is_square_and_wide_enough() {
        let image = png("https://example.com/", 440).unwrap();
        let side = |at: usize| u32::from_be_bytes(image[at..at + 4].try_into().unwrap());
        assert_eq!((side(16), side(20)), (462, 462));
        assert!(png(&"a".repeat(3000), 440).is_none());
    }
}
