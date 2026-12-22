//! A terminal's state machine: libghostty-vt behind a safe interface, the only code that calls it.
#![expect(unsafe_code, reason = "libghostty-vt has a C interface")]
mod ffi;
mod input;
mod rows;
pub use ffi::Rgb;
pub use input::{ALT, CONTROL, Key, META, Mouse, SHIFT};
pub use rows::Line;

use std::collections::VecDeque;
use std::ffi::{c_int, c_void};
use std::ptr;

/// Commands older than the last this many lose their mark: the library updates each mark as rows move.
const MARKS: usize = 500;
/// A sequence cut in the middle by a snapshot is kept whole up to this size.
const CONTINUATION: usize = 64 * 1024;

/// What the output asked for or told, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Bytes to send to the program, as the answer to a query.
    Reply(Vec<u8>),
    Title,
    Folder,
    Bell,
    Notification {
        title: String,
        body: String,
    },
    Prompt,
    /// A command starts, with its line when the shell sends it.
    Started(Option<String>),
    Ended(Option<i32>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub visible: bool,
    pub blinking: bool,
    /// Bar, block, underline or hollow block.
    pub shape: i32,
}

/// The colors in use: the theme's, or what a program put in their place.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Option<Rgb>,
    pub colors: [Rgb; 256],
}

impl std::fmt::Debug for Palette {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Palette")
            .field("background", &self.background)
            .field("foreground", &self.foreground)
            .finish_non_exhaustive()
    }
}

/// Where the rows are. A line keeps its number while output scrolls and old lines go; another
/// `epoch` starts when they cannot: another width, another screen, an erased history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent {
    pub epoch: u64,
    /// The number of the oldest line kept.
    pub first: u64,
    /// The lines above the screen.
    pub history: usize,
    pub rows: usize,
}

/// A finished command, by its lines: its prompt, its output and its last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub id: u64,
    pub prompt: u64,
    pub output: u64,
    pub last: u64,
    pub exit: i32,
}

struct Block {
    id: u64,
    prompt: Mark,
    output: Option<Mark>,
    exit: Option<i32>,
}

/// A row followed as it moves.
struct Mark(ffi::Tracked);

impl Mark {
    fn row(&self) -> Option<usize> {
        let mut at = ffi::Coordinate::default();
        // SAFETY: a live reference, and the type the call writes.
        let found =
            unsafe { ffi::ghostty_tracked_grid_ref_point(self.0, ffi::SCREEN, &raw mut at) };
        (found == ffi::SUCCESS).then_some(at.y as usize)
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        // SAFETY: made by `Terminal::mark` and freed once.
        unsafe { ffi::ghostty_tracked_grid_ref_free(self.0) };
    }
}

/// Text of the library's, which holds during the call that gave it.
fn text(value: ffi::Str) -> String {
    if value.ptr.is_null() {
        return String::new();
    }
    // SAFETY: the library gives a pointer to `len` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(value.ptr, value.len) };
    String::from_utf8_lossy(bytes).into_owned()
}

/// Runs an encoder that tells the size it needs.
fn encoded(encode: impl Fn(*mut std::ffi::c_char, usize, *mut usize) -> c_int) -> Vec<u8> {
    let mut out = vec![0u8; 64];
    let mut len = 0;
    let mut result = encode(out.as_mut_ptr().cast(), out.len(), &raw mut len);
    if result == ffi::OUT_OF_SPACE {
        out.resize(len, 0);
        result = encode(out.as_mut_ptr().cast(), out.len(), &raw mut len);
    }
    out.truncate(if result == ffi::SUCCESS { len } else { 0 });
    out
}

struct Heard {
    raw: ffi::Terminal,
    events: Vec<Event>,
    blocks: VecDeque<Block>,
    commands: u64,
}

pub struct Terminal {
    raw: ffi::Terminal,
    render: ffi::Render,
    /// What the callbacks of a `write` reach. Nothing else touches it during one.
    heard: *mut Heard,
    extent: Extent,
    /// The newest line of the history when `extent` was read, and which screen it was.
    anchor: Option<(Mark, u64)>,
    screen: c_int,
}

// SAFETY: the library keeps no thread's state; every call goes through `&mut self` or `&self`, and
// the type is not `Sync`.
unsafe impl Send for Terminal {}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal")
            .field("extent", &self.extent)
            .finish_non_exhaustive()
    }
}

fn mark(terminal: ffi::Terminal, tag: c_int, y: u32) -> Option<Mark> {
    let mut tracked = ptr::null_mut();
    // SAFETY: a live terminal, a point the call checks, and a place for the handle.
    let made = unsafe {
        ffi::ghostty_terminal_grid_ref_track(terminal, rows::point(tag, y), &raw mut tracked)
    };
    (made == ffi::SUCCESS).then_some(Mark(tracked))
}

fn get<T: Default>(terminal: ffi::Terminal, key: &ffi::Key<T>) -> T {
    let mut value = T::default();
    // SAFETY: a live terminal, and the key carries the type the call writes.
    unsafe { ffi::ghostty_terminal_get(terminal, key.0, (&raw mut value).cast()) };
    value
}

fn hear(heard: *mut c_void, event: Event) {
    // SAFETY: what `Terminal::heard` owns, which no other reference reaches during a callback.
    let Some(heard) = (unsafe { heard.cast::<Heard>().as_mut() }) else {
        return;
    };
    heard.follow(&event);
    heard.events.push(event);
}

impl Heard {
    /// Marks the commands as they come: a prompt that ran nothing gives its mark to the next.
    fn follow(&mut self, event: &Event) {
        let here = || mark(self.raw, ffi::ACTIVE, get(self.raw, &ffi::CURSOR_Y).into());
        match event {
            Event::Prompt if get(self.raw, &ffi::ACTIVE_SCREEN) == 0 => {
                let prompt = here();
                if self.blocks.back().is_some_and(|last| last.output.is_none()) {
                    self.blocks.pop_back();
                }
                if let Some(prompt) = prompt {
                    self.commands += 1;
                    self.blocks.push_back(Block {
                        id: self.commands,
                        prompt,
                        output: None,
                        exit: None,
                    });
                }
                if self.blocks.len() > MARKS {
                    self.blocks.pop_front();
                }
            }
            Event::Started(_) => {
                let output = here();
                if let Some(last) = self.blocks.back_mut().filter(|last| last.output.is_none()) {
                    last.output = output;
                }
            }
            Event::Ended(exit) => {
                if let Some(last) = self.blocks.back_mut().filter(|last| last.output.is_some()) {
                    last.exit = Some(exit.unwrap_or_default());
                }
            }
            _ => {}
        }
    }
}

extern "C" fn write_pty(_: ffi::Terminal, heard: *mut c_void, data: *const u8, len: usize) {
    if data.is_null() {
        return;
    }
    // SAFETY: the library gives a pointer to `len` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    hear(heard, Event::Reply(bytes.to_vec()));
}

extern "C" fn title_changed(_: ffi::Terminal, heard: *mut c_void) {
    hear(heard, Event::Title);
}

extern "C" fn folder_changed(_: ffi::Terminal, heard: *mut c_void) {
    hear(heard, Event::Folder);
}

extern "C" fn bell(_: ffi::Terminal, heard: *mut c_void) {
    hear(heard, Event::Bell);
}

extern "C" fn prompted(_: ffi::Terminal, heard: *mut c_void, prompt: *const ffi::Prompt) {
    // SAFETY: null, or an event that holds during the call.
    let Some(prompt) = (unsafe { prompt.as_ref() }) else {
        return;
    };
    let event = match (prompt.kind, prompt.variant) {
        (1, 0) => Event::Prompt,
        (3, _) => Event::Started(Some(text(prompt.command)).filter(|line| !line.is_empty())),
        (4, _) => Event::Ended(prompt.has_exit_code.then_some(prompt.exit_code)),
        _ => return,
    };
    hear(heard, event);
}

extern "C" fn notified(_: ffi::Terminal, heard: *mut c_void, told: *const ffi::Notification) {
    // SAFETY: null, or a notification that holds during the call.
    if let Some(told) = unsafe { told.as_ref() } {
        let (title, body) = (text(told.title), text(told.body));
        hear(heard, Event::Notification { title, body });
    }
}

impl Terminal {
    /// A blank terminal that keeps about `scrollback` bytes of history. None when out of memory.
    pub fn new(cols: u16, rows: u16, scrollback: usize) -> Option<Self> {
        let mut raw = ptr::null_mut();
        // SAFETY: the default allocator, and a place for the handle.
        let made = unsafe {
            ffi::ghostty_terminal_new(ptr::null(), &raw mut raw, cols.max(1), rows.max(1))
        };
        if made == ffi::SUCCESS {
            Self::own(raw, scrollback)
        } else {
            None
        }
    }

    /// The terminal `snapshot` saved. None when this version of the library cannot read it.
    pub fn restore(snapshot: &[u8], scrollback: usize) -> Option<Self> {
        let (mut decoder, mut raw) = (ptr::null_mut(), ptr::null_mut());
        let (data, len) = (snapshot.as_ptr(), snapshot.len());
        // SAFETY: the snapshot outlives the decoder, freed below.
        let made = unsafe {
            ffi::ghostty_snapshot_decoder_new_buf(ptr::null(), &raw mut decoder, data, len)
        };
        if made != ffi::SUCCESS {
            return None;
        }
        // SAFETY: the decoder made above.
        let decoded = unsafe { ffi::ghostty_snapshot_decoder_decode(decoder, &raw mut raw) };
        // SAFETY: as above, used no more.
        unsafe { ffi::ghostty_snapshot_decoder_free(decoder) };
        if decoded == ffi::SUCCESS {
            Self::own(raw, scrollback)
        } else {
            None
        }
    }

    fn own(raw: ffi::Terminal, scrollback: usize) -> Option<Self> {
        let mut render = ptr::null_mut();
        // SAFETY: the default allocator, and a place for the handle.
        let made = unsafe { ffi::ghostty_render_state_new(ptr::null(), &raw mut render) };
        let terminal = Self {
            raw,
            render,
            heard: Box::into_raw(Box::new(Heard {
                raw,
                events: Vec::new(),
                blocks: VecDeque::new(),
                commands: 0,
            })),
            extent: Extent::default(),
            anchor: None,
            screen: 0,
        };
        if made != ffi::SUCCESS {
            return None;
        }
        terminal.keep(scrollback);
        terminal.set(ffi::option::CONTINUATION_BYTES, &CONTINUATION);
        terminal.call(ffi::option::USERDATA, terminal.heard.cast());
        // A callback is given as itself, not by a pointer to it.
        let changed = |function: ffi::Changed| function as *const c_void;
        let (written, prompted, notified): (ffi::WritePty, ffi::Prompted, ffi::Notified) =
            (write_pty, prompted, notified);
        terminal.call(ffi::option::WRITE_PTY, written as *const c_void);
        terminal.call(ffi::option::BELL, changed(bell));
        terminal.call(ffi::option::TITLE_CHANGED, changed(title_changed));
        terminal.call(ffi::option::FOLDER_CHANGED, changed(folder_changed));
        terminal.call(ffi::option::SEMANTIC_PROMPT, prompted as *const c_void);
        terminal.call(ffi::option::NOTIFICATION, notified as *const c_void);
        Some(terminal)
    }

    fn call(&self, option: c_int, value: *const c_void) {
        // SAFETY: a callback of the option's signature, or the pointer handed to every callback.
        unsafe { ffi::ghostty_terminal_set(self.raw, option, value) };
    }

    fn set<T>(&self, option: c_int, value: &T) {
        // SAFETY: every caller passes the type the header gives `option`, copied during the call.
        unsafe { ffi::ghostty_terminal_set(self.raw, option, ptr::from_ref(value).cast()) };
    }

    fn get<T: Default>(&self, key: &ffi::Key<T>) -> T {
        get(self.raw, key)
    }

    fn text(&self, key: c_int) -> String {
        let mut value = ffi::Str {
            ptr: ptr::null(),
            len: 0,
        };
        // SAFETY: both keys write a string, valid until the terminal changes.
        unsafe { ffi::ghostty_terminal_get(self.raw, key, (&raw mut value).cast()) };
        text(value)
    }

    /// Drops the oldest history past `bytes`.
    pub fn keep(&self, bytes: usize) {
        self.set(ffi::option::SCROLLBACK_BYTES, &bytes);
    }

    /// The screen, its history and the state of the parser. None in a sequence too long to keep.
    pub fn snapshot(&self) -> Option<Vec<u8>> {
        let (mut data, mut len) = (ptr::null_mut(), 0);
        // SAFETY: places for a buffer of the default allocator and its length.
        let encoded = unsafe {
            ffi::ghostty_snapshot_encode_alloc(self.raw, ptr::null(), &raw mut data, &raw mut len)
        };
        if encoded != ffi::SUCCESS || data.is_null() {
            return None;
        }
        // SAFETY: the library wrote `len` bytes there.
        let snapshot = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
        // SAFETY: allocated above, freed once with its length.
        unsafe { ffi::ghostty_free(ptr::null(), data, len) };
        Some(snapshot)
    }

    /// Runs the program's output, and tells what it asked for.
    pub fn write(&mut self, output: &[u8]) -> Vec<Event> {
        // SAFETY: the bytes hold during the call.
        unsafe { ffi::ghostty_terminal_vt_write(self.raw, output.as_ptr(), output.len()) };
        // SAFETY: owned by this terminal, and no callback runs after the call.
        std::mem::take(unsafe { &mut (*self.heard).events })
    }

    pub fn resize(&mut self, cols: u16, rows: u16, cell_width: u32, cell_height: u32) {
        let (cols, rows) = (cols.max(1), rows.max(1));
        if cols != self.get(&ffi::COLS) {
            self.renumber();
        }
        // SAFETY: plain numbers.
        unsafe { ffi::ghostty_terminal_resize(self.raw, cols, rows, cell_width, cell_height) };
    }

    fn renumber(&mut self) {
        self.anchor = None;
        self.extent = Extent {
            epoch: self.extent.epoch + 1,
            ..Extent::default()
        };
    }

    /// Where the rows are now.
    pub fn extent(&mut self) -> Extent {
        let screen = self.get(&ffi::ACTIVE_SCREEN);
        let rows = usize::from(self.get(&ffi::ROWS));
        let history = self.get(&ffi::TOTAL_ROWS).saturating_sub(rows);
        // The history alone keeps its rows in order: a program can move those of the screen.
        let anchored = self.anchor.as_ref().map(|(mark, line)| {
            let row = u64::try_from(mark.row()?).ok()?;
            line.checked_sub(row)
        });
        match anchored {
            Some(Some(first)) if screen == self.screen => self.extent.first = first,
            None if screen == self.screen && self.extent.history == history => {}
            _ => self.renumber(),
        }
        self.screen = screen;
        if history != self.extent.history || self.anchor.is_none() {
            let last = history
                .checked_sub(1)
                .and_then(|row| u32::try_from(row).ok());
            self.anchor = last.and_then(|row| {
                let line = self.extent.first + u64::from(row);
                Some((mark(self.raw, ffi::SCREEN, row)?, line))
            });
        }
        self.extent.history = history;
        self.extent.rows = rows;
        self.extent
    }

    /// The finished commands after the one numbered `after`, by the lines of `extent`.
    pub fn commands(&self, extent: &Extent, after: u64) -> Vec<Command> {
        if self.screen != 0 {
            return Vec::new();
        }
        let line = |mark: &Mark| Some(extent.first + u64::try_from(mark.row()?).ok()?);
        // SAFETY: owned by this terminal, and callbacks run in `write` alone.
        let blocks = unsafe { &(*self.heard).blocks };
        // A command ends where the next prompt starts, so the last block waits for one.
        let blocks = blocks.iter().zip(blocks.iter().skip(1));
        let finished = blocks.filter(|(block, _)| block.id > after);
        finished
            .filter_map(|(block, next)| {
                let prompt = line(&block.prompt)?;
                Some(Command {
                    id: block.id,
                    prompt,
                    output: line(block.output.as_ref()?)?,
                    last: line(&next.prompt)?.saturating_sub(1).max(prompt),
                    exit: block.exit?,
                })
            })
            .collect()
    }

    /// The cursor and the colors as drawn.
    pub fn look(&mut self) -> (Cursor, Palette) {
        // SAFETY: two live handles.
        unsafe { ffi::ghostty_render_state_update(self.render, self.raw) };
        let mut cursor = ffi::CursorState {
            size: size_of::<ffi::CursorState>(),
            ..ffi::CursorState::default()
        };
        let out = (&raw mut cursor).cast();
        // SAFETY: the key's own type, with its size.
        unsafe { ffi::ghostty_render_state_get(self.render, ffi::RENDER_CURSOR.0, out) };
        let black = Rgb::default();
        let mut colors = ffi::Colors {
            size: size_of::<ffi::Colors>(),
            background: black,
            foreground: black,
            cursor: black,
            cursor_set: false,
            palette: [black; 256],
        };
        let out = (&raw mut colors).cast();
        // SAFETY: the key's own type, with its size.
        unsafe { ffi::ghostty_render_state_get(self.render, ffi::RENDER_COLORS.0, out) };
        let cursor = Cursor {
            x: cursor.x - u16::from(cursor.wide_tail && cursor.x > 0),
            y: cursor.y,
            visible: cursor.visible && cursor.in_viewport,
            blinking: cursor.blinking,
            shape: cursor.shape,
        };
        let palette = Palette {
            background: colors.background,
            foreground: colors.foreground,
            cursor: colors.cursor_set.then_some(colors.cursor),
            colors: colors.palette,
        };
        (cursor, palette)
    }

    /// The colors wherever a program sets none: `ansi` holds the first 16.
    pub fn paint(&self, background: Rgb, foreground: Rgb, cursor: Rgb, ansi: &[Rgb]) {
        self.set(ffi::option::BACKGROUND, &background);
        self.set(ffi::option::FOREGROUND, &foreground);
        self.set(ffi::option::CURSOR, &cursor);
        let mut palette = [Rgb::default(); 256];
        let out = palette.as_mut_ptr().cast();
        // SAFETY: the key writes 256 colors.
        unsafe { ffi::ghostty_terminal_get(self.raw, ffi::DEFAULT_PALETTE.0, out) };
        for (color, chosen) in palette.iter_mut().zip(ansi.iter().take(16)) {
            *color = *chosen;
        }
        self.set(ffi::option::PALETTE, &palette);
    }

    pub fn title(&self) -> String {
        self.text(ffi::TITLE)
    }

    /// The folder the shell told, as it told it: often a file URL.
    pub fn folder(&self) -> String {
        self.text(ffi::FOLDER)
    }

    /// Whether the DEC private mode `number` is on.
    pub fn mode(&self, number: u16) -> bool {
        let mut mode = ffi::Mode {
            mode: number,
            on: false,
        };
        // SAFETY: the key reads and writes this type.
        unsafe { ffi::ghostty_terminal_get(self.raw, ffi::MODE.0, (&raw mut mode).cast()) };
        mode.on
    }

    /// Whether a full-screen program has the screen.
    pub fn alternate(&self) -> bool {
        self.get(&ffi::ACTIVE_SCREEN) != 0
    }

    /// Whether the mouse is the program's.
    pub fn tracks_mouse(&self) -> bool {
        self.get(&ffi::MOUSE_TRACKING)
    }

    /// Whether the program hears keys being released.
    pub fn hears_releases(&self) -> bool {
        self.get(&ffi::KEYBOARD_FLAGS) & 2 != 0
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.anchor = None;
        // SAFETY: as in `commands`. A mark goes before its terminal.
        unsafe { &mut (*self.heard).blocks }.clear();
        // SAFETY: made in `own`, or null, which it takes too; used no more.
        unsafe { ffi::ghostty_render_state_free(self.render) };
        // SAFETY: owned since `own`, used no more.
        unsafe { ffi::ghostty_terminal_free(self.raw) };
        // SAFETY: the box made in `own`, which only the terminal freed above could still reach.
        drop(unsafe { Box::from_raw(self.heard) });
    }
}

#[cfg(test)]
mod tests;
