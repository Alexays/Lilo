//! Rows as markup and as text.
use super::{Terminal, ffi, ffi::Rgb};
use std::ffi::c_int;
use std::fmt::Write as _;
use std::ptr;

/// The most code points drawn in one cell.
const CLUSTER: usize = 32;

/// One row: `html` draws it, and `wrapped` tells that its text goes on in the next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub html: String,
    pub text: String,
    pub wrapped: bool,
    /// Whether a shell prompt starts on it.
    pub prompt: bool,
}

pub(super) const fn point(tag: c_int, y: u32) -> ffi::Point {
    ffi::Point {
        tag,
        at: ffi::Aligned(ffi::Coordinate { x: 0, y }),
        padding: 0,
    }
}

fn cell<T: Default>(cell: u64, key: &ffi::Key<T>) -> T {
    let mut value = T::default();
    // SAFETY: the key carries the type the call writes, and a cell is a plain value.
    unsafe { ffi::ghostty_cell_get(cell, key.0, (&raw mut value).cast()) };
    value
}

fn row<T: Default>(row: u64, key: &ffi::Key<T>) -> T {
    let mut value = T::default();
    // SAFETY: as in `cell`.
    unsafe { ffi::ghostty_row_get(row, key.0, (&raw mut value).cast()) };
    value
}

/// How a run of cells looks.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Paint {
    style: u16,
    /// The color of cells that hold nothing else.
    fill: Option<Fill>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fill {
    Palette(u8),
    Color(Rgb),
}

impl Fill {
    const fn of(color: ffi::StyleColor) -> Option<Self> {
        let [r, g, b, ..] = color.value.0;
        match color.tag {
            1 => Some(Self::Palette(r)),
            2 => Some(Self::Color(Rgb { r, g, b })),
            _ => None,
        }
    }

    fn write(self, out: &mut String) {
        let _ = match self {
            Self::Palette(index) => write!(out, "var(--c{index})"),
            Self::Color(Rgb { r, g, b }) => write!(out, "#{r:02x}{g:02x}{b:02x}"),
        };
    }
}

fn escape(out: &mut String, c: char) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '"' => out.push_str("&quot;"),
        _ => out.push(c),
    }
}

/// Whether every monospaced font draws `c` one cell wide. Others get a box of their cells' width.
const fn steady(c: char) -> bool {
    matches!(c, '\0'..='\u{24f}' | '\u{370}'..='\u{52f}' | '\u{2500}'..='\u{259f}')
}

impl Terminal {
    /// The row `y` counted from the oldest kept. Its blank end is left out.
    pub fn line(&self, y: usize) -> Option<Line> {
        self.line_with(y, true, true)
    }

    /// Only the markup of row `y` and whether it wraps, skipping plain-text assembly.
    pub fn line_html(&self, y: usize) -> Option<(String, bool)> {
        let line = self.line_with(y, true, false)?;
        Some((line.html, line.wrapped))
    }

    /// Only the plain text of row `y` and whether it wraps, skipping style/hyperlink FFI and markup.
    pub fn line_text(&self, y: usize) -> Option<(String, bool)> {
        let line = self.line_with(y, false, true)?;
        Some((line.text, line.wrapped))
    }

    fn line_with(&self, y: usize, want_html: bool, want_text: bool) -> Option<Line> {
        let rows = usize::from(self.get(&ffi::ROWS));
        let history = self.get(&ffi::TOTAL_ROWS).saturating_sub(rows);
        // The library finds a row of the screen without going through the history.
        let (tag, y) = y
            .checked_sub(history)
            .map_or((ffi::SCREEN, y), |y| (ffi::ACTIVE, y));
        let mut at = ffi::GridRef {
            size: size_of::<ffi::GridRef>(),
            node: ptr::null_mut(),
            x: 0,
            y: 0,
        };
        let place = point(tag, u32::try_from(y).ok()?);
        // SAFETY: a point the call checks.
        let found = unsafe { ffi::ghostty_terminal_grid_ref(self.raw, place, &raw mut at) };
        if found != ffi::SUCCESS {
            return None;
        }
        let mut raw = 0;
        // SAFETY: the reference found above, the terminal unchanged since.
        unsafe { ffi::ghostty_grid_ref_row(&raw const at, &raw mut raw) };
        let cols = self.get(&ffi::COLS);
        let mut line = Line {
            html: if want_html {
                String::with_capacity(usize::from(cols))
            } else {
                String::new()
            },
            text: if want_text {
                String::with_capacity(usize::from(cols))
            } else {
                String::new()
            },
            wrapped: row(raw, &ffi::ROW_WRAPPED),
            prompt: row(raw, &ffi::ROW_PROMPT) == 1,
        };
        let mut open = Paint::default();
        let mut link = String::new();
        let mut blanks = 0;
        let mut cluster = [0u32; CLUSTER];
        for x in 0..cols {
            at.x = x;
            let mut raw = 0;
            // SAFETY: a cell of the same row, below its width.
            unsafe { ffi::ghostty_grid_ref_cell(&raw const at, &raw mut raw) };
            let width = match cell(raw, &ffi::CELL_WIDTH) {
                0 => 1,
                1 => 2,
                // The blank left where a wide character did not fit ends the row.
                _ => continue,
            };
            let content = cell(raw, &ffi::CELL_CONTENT);
            let fill_only = matches!(content, 2 | 3);
            let mut len = 0;
            if !fill_only {
                let out = cluster.as_mut_ptr();
                // SAFETY: a buffer of `CLUSTER` code points.
                let read = unsafe {
                    ffi::ghostty_grid_ref_graphemes(&raw const at, out, CLUSTER, &raw mut len)
                };
                len = if read == ffi::SUCCESS { len } else { 0 };
            }
            let mut chars = cluster[..len.min(CLUSTER)]
                .iter()
                .filter_map(|&c| char::from_u32(c).filter(|c| !c.is_control()));
            let first = chars.next().unwrap_or(' ');
            if !want_html {
                if first == ' ' {
                    blanks += 1;
                    continue;
                }
                for _ in 0..blanks {
                    line.text.push(' ');
                }
                blanks = 0;
                for c in std::iter::once(first).chain(chars) {
                    line.text.push(c);
                }
                continue;
            }
            let fill = match content {
                2 => Some(Fill::Palette(cell(raw, &ffi::CELL_PALETTE))),
                3 => Some(Fill::Color(cell(raw, &ffi::CELL_RGB))),
                _ => None,
            };
            let paint = Paint {
                style: if cell(raw, &ffi::CELL_STYLED) {
                    cell(raw, &ffi::CELL_STYLE)
                } else {
                    0
                },
                fill,
            };
            let linked = cell(raw, &ffi::CELL_LINKED);
            if paint == Paint::default() && first == ' ' && !linked && link.is_empty() {
                blanks += 1;
                continue;
            }
            let uri = if linked { uri(&at) } else { String::new() };
            if paint != open {
                close(&mut line.html, open);
            }
            if uri != link {
                if paint == open {
                    close(&mut line.html, open);
                }
                if !link.is_empty() {
                    line.html.push_str("</a>");
                }
            }
            for _ in 0..blanks {
                line.html.push(' ');
                if want_text {
                    line.text.push(' ');
                }
            }
            blanks = 0;
            let relinked = uri != link;
            if relinked && !uri.is_empty() {
                line.html.push_str("<a data-u=\"");
                uri.chars().for_each(|c| escape(&mut line.html, c));
                line.html.push_str("\">");
            }
            if paint != open || relinked {
                self::open(&mut line.html, &at, paint);
            }
            (open, link) = (paint, uri);
            let boxed = width == 2 || !steady(first);
            if boxed {
                line.html.push_str(if width == 2 { "<b>" } else { "<u>" });
            }
            for c in std::iter::once(first).chain(chars) {
                escape(&mut line.html, c);
                if want_text {
                    line.text.push(c);
                }
            }
            if boxed {
                line.html.push_str(if width == 2 { "</b>" } else { "</u>" });
            }
        }
        if want_html {
            close(&mut line.html, open);
            if !link.is_empty() {
                line.html.push_str("</a>");
            }
        }
        if want_text {
            line.text.truncate(line.text.trim_end_matches(' ').len());
        }
        if line.wrapped {
            // The blanks between two words cut by the edge belong to the text.
            for _ in 0..blanks {
                if want_html {
                    line.html.push(' ');
                }
                if want_text {
                    line.text.push(' ');
                }
            }
        }
        Some(line)
    }
}

fn close(out: &mut String, open: Paint) {
    if open != Paint::default() {
        out.push_str("</span>");
    }
}

fn uri(at: &ffi::GridRef) -> String {
    let mut out = vec![0; 256];
    let mut len = 0;
    let mut read = |out: &mut Vec<u8>| {
        // SAFETY: a buffer of its own length, and a place for the length needed.
        unsafe {
            ffi::ghostty_grid_ref_hyperlink_uri(at, out.as_mut_ptr(), out.len(), &raw mut len)
        }
    };
    let mut result = read(&mut out);
    if result == ffi::OUT_OF_SPACE {
        // A link of a page's length is no link.
        out.resize(64 * 1024, 0);
        result = read(&mut out);
    }
    out.truncate(if result == ffi::SUCCESS { len } else { 0 });
    String::from_utf8(out).unwrap_or_default()
}

/// Opens the run `paint` starts at `at`. The page's style sheet gives the classes their looks.
fn open(out: &mut String, at: &ffi::GridRef, paint: Paint) {
    if paint == Paint::default() {
        return;
    }
    let mut style = ffi::Style {
        size: size_of::<ffi::Style>(),
        ..ffi::Style::default()
    };
    if paint.style != 0 {
        // SAFETY: the reference of a cell just read, and the type the call writes with its size.
        unsafe { ffi::ghostty_grid_ref_style(at, &raw mut style) };
    }
    let mut foreground = Fill::of(style.foreground);
    let mut background = paint.fill.or_else(|| Fill::of(style.background));
    if style.inverse {
        std::mem::swap(&mut foreground, &mut background);
    }
    out.push_str("<span class=\"");
    for (on, class) in [
        (style.bold, "b "),
        (style.italic, "i "),
        (style.faint, "f "),
        (style.invisible, "h "),
        (style.strikethrough, "s "),
        (style.overline, "o "),
        (style.inverse, "r "),
        (background.is_some(), "g "),
        (style.underline == 1, "u1"),
        (style.underline == 2, "u2"),
        (style.underline == 3, "u3"),
        (style.underline == 4, "u4"),
        (style.underline == 5, "u5"),
    ] {
        if on {
            out.push_str(class);
        }
    }
    out.push_str("\" style=\"");
    for (name, color) in [
        ("color:", foreground),
        ("background:", background),
        ("text-decoration-color:", Fill::of(style.underline_color)),
    ] {
        if let Some(color) = color {
            out.push_str(name);
            color.write(out);
            out.push(';');
        }
    }
    out.push_str("\">");
}
