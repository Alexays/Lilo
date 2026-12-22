//! The part of libghostty-vt's C API Lilo calls, as `ghostty/vt.h` of the pinned commit declares it.
use std::ffi::{c_char, c_int, c_void};
use std::marker::PhantomData;

pub const SUCCESS: c_int = 0;
pub const OUT_OF_SPACE: c_int = -3;

macro_rules! handles {
    ($($name:ident)*) => { $(pub type $name = *mut c_void;)* };
}
handles! { Terminal Decoder Tracked Render KeyEncoder KeyEvent MouseEncoder MouseEvent }

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Str {
    pub ptr: *const u8,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GridRef {
    pub size: usize,
    pub node: *mut c_void,
    pub x: u16,
    pub y: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Coordinate {
    pub x: u16,
    pub y: u32,
}

pub const ACTIVE: c_int = 0;
pub const SCREEN: c_int = 2;

/// The union of its last two fields is 16 bytes, of which a coordinate takes the first 8.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    pub tag: c_int,
    pub at: Aligned<Coordinate>,
    pub padding: u64,
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Default)]
pub struct Aligned<T>(pub T);

/// `value` holds a palette index in its first byte, or the three bytes of a color.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct StyleColor {
    pub tag: c_int,
    pub value: Aligned<[u8; 8]>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Style {
    pub size: usize,
    pub foreground: StyleColor,
    pub background: StyleColor,
    pub underline_color: StyleColor,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub blink: bool,
    pub inverse: bool,
    pub invisible: bool,
    pub strikethrough: bool,
    pub overline: bool,
    pub underline: c_int,
}

#[repr(C)]
pub struct Prompt {
    pub size: usize,
    pub kind: c_int,
    pub variant: c_int,
    pub has_exit_code: bool,
    pub exit_code: i32,
    pub command: Str,
    pub error: Str,
}

#[repr(C)]
pub struct Notification {
    pub size: usize,
    pub title: Str,
    pub body: Str,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CursorState {
    pub size: usize,
    pub in_viewport: bool,
    pub x: u16,
    pub y: u16,
    pub wide_tail: bool,
    pub visible: bool,
    pub blinking: bool,
    pub password: bool,
    pub shape: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Colors {
    pub size: usize,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub cursor_set: bool,
    pub palette: [Rgb; 256],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Mode {
    pub mode: u16,
    pub on: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct MouseSize {
    pub size: usize,
    pub width: u32,
    pub height: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub padding: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

/// A value the library writes out, with the type its header gives it.
pub struct Key<T>(pub c_int, PhantomData<fn() -> T>);

impl<T> Key<T> {
    const fn new(key: c_int) -> Self {
        Self(key, PhantomData)
    }
}

pub const ROWS: Key<u16> = Key::new(2);
pub const COLS: Key<u16> = Key::new(1);
pub const CURSOR_Y: Key<u16> = Key::new(4);
pub const ACTIVE_SCREEN: Key<c_int> = Key::new(6);
pub const KEYBOARD_FLAGS: Key<u8> = Key::new(8);
pub const MOUSE_TRACKING: Key<bool> = Key::new(11);
pub const TOTAL_ROWS: Key<usize> = Key::new(14);
pub const DEFAULT_PALETTE: Key<[Rgb; 256]> = Key::new(25);
pub const MODE: Key<Mode> = Key::new(37);

pub const CELL_CONTENT: Key<c_int> = Key::new(2);
pub const CELL_WIDTH: Key<c_int> = Key::new(3);
pub const CELL_STYLED: Key<bool> = Key::new(5);
pub const CELL_STYLE: Key<u16> = Key::new(6);
pub const CELL_LINKED: Key<bool> = Key::new(7);
pub const CELL_PALETTE: Key<u8> = Key::new(10);
pub const CELL_RGB: Key<Rgb> = Key::new(11);
pub const ROW_WRAPPED: Key<bool> = Key::new(1);
pub const ROW_PROMPT: Key<c_int> = Key::new(6);
pub const RENDER_CURSOR: Key<CursorState> = Key::new(18);
pub const RENDER_COLORS: Key<Colors> = Key::new(19);

pub const TITLE: c_int = 12;
pub const FOLDER: c_int = 13;

pub mod option {
    use std::ffi::c_int;
    pub const USERDATA: c_int = 0;
    pub const WRITE_PTY: c_int = 1;
    pub const BELL: c_int = 2;
    pub const TITLE_CHANGED: c_int = 5;
    pub const FOREGROUND: c_int = 11;
    pub const BACKGROUND: c_int = 12;
    pub const CURSOR: c_int = 13;
    pub const PALETTE: c_int = 14;
    pub const FOLDER_CHANGED: c_int = 25;
    pub const SCROLLBACK_BYTES: c_int = 27;
    pub const NOTIFICATION: c_int = 29;
    pub const CONTINUATION_BYTES: c_int = 31;
    pub const SEMANTIC_PROMPT: c_int = 42;
}

pub type Changed = extern "C" fn(Terminal, *mut c_void);
pub type WritePty = extern "C" fn(Terminal, *mut c_void, *const u8, usize);
pub type Prompted = extern "C" fn(Terminal, *mut c_void, *const Prompt);
pub type Notified = extern "C" fn(Terminal, *mut c_void, *const Notification);

unsafe extern "C" {
    pub fn ghostty_free(allocator: *const c_void, ptr: *mut u8, len: usize);
    pub fn ghostty_terminal_new(
        a: *const c_void,
        out: *mut Terminal,
        cols: u16,
        rows: u16,
    ) -> c_int;
    pub fn ghostty_terminal_free(terminal: Terminal);
    pub fn ghostty_terminal_resize(
        terminal: Terminal,
        cols: u16,
        rows: u16,
        cell_width: u32,
        cell_height: u32,
    ) -> c_int;
    pub fn ghostty_terminal_set(terminal: Terminal, option: c_int, value: *const c_void) -> c_int;
    pub fn ghostty_terminal_get(terminal: Terminal, data: c_int, out: *mut c_void) -> c_int;
    pub fn ghostty_terminal_vt_write(terminal: Terminal, data: *const u8, len: usize);
    pub fn ghostty_terminal_grid_ref(terminal: Terminal, point: Point, out: *mut GridRef) -> c_int;
    pub fn ghostty_terminal_grid_ref_track(
        terminal: Terminal,
        point: Point,
        out: *mut Tracked,
    ) -> c_int;
    pub fn ghostty_tracked_grid_ref_free(tracked: Tracked);
    pub fn ghostty_tracked_grid_ref_point(
        tracked: Tracked,
        tag: c_int,
        out: *mut Coordinate,
    ) -> c_int;
    pub fn ghostty_grid_ref_cell(at: *const GridRef, out: *mut u64) -> c_int;
    pub fn ghostty_grid_ref_row(at: *const GridRef, out: *mut u64) -> c_int;
    pub fn ghostty_grid_ref_style(at: *const GridRef, out: *mut Style) -> c_int;
    pub fn ghostty_grid_ref_graphemes(
        at: *const GridRef,
        buffer: *mut u32,
        capacity: usize,
        len: *mut usize,
    ) -> c_int;
    pub fn ghostty_grid_ref_hyperlink_uri(
        at: *const GridRef,
        buffer: *mut u8,
        capacity: usize,
        len: *mut usize,
    ) -> c_int;
    pub fn ghostty_cell_get(cell: u64, data: c_int, out: *mut c_void) -> c_int;
    pub fn ghostty_row_get(row: u64, data: c_int, out: *mut c_void) -> c_int;

    pub fn ghostty_snapshot_encode_alloc(
        terminal: Terminal,
        allocator: *const c_void,
        out: *mut *mut u8,
        len: *mut usize,
    ) -> c_int;
    pub fn ghostty_snapshot_decoder_new_buf(
        allocator: *const c_void,
        out: *mut Decoder,
        data: *const u8,
        len: usize,
    ) -> c_int;
    pub fn ghostty_snapshot_decoder_decode(decoder: Decoder, out: *mut Terminal) -> c_int;
    pub fn ghostty_snapshot_decoder_free(decoder: Decoder);

    pub fn ghostty_render_state_new(allocator: *const c_void, out: *mut Render) -> c_int;
    pub fn ghostty_render_state_free(render: Render);
    pub fn ghostty_render_state_update(render: Render, terminal: Terminal) -> c_int;
    pub fn ghostty_render_state_get(render: Render, data: c_int, out: *mut c_void) -> c_int;

    pub fn ghostty_key_event_new(allocator: *const c_void, out: *mut KeyEvent) -> c_int;
    pub fn ghostty_key_event_free(event: KeyEvent);
    pub fn ghostty_key_event_set_action(event: KeyEvent, action: c_int);
    pub fn ghostty_key_event_set_key(event: KeyEvent, key: c_int);
    pub fn ghostty_key_event_set_mods(event: KeyEvent, mods: u16);
    pub fn ghostty_key_event_set_consumed_mods(event: KeyEvent, mods: u16);
    pub fn ghostty_key_event_set_utf8(event: KeyEvent, text: *const c_char, len: usize);
    pub fn ghostty_key_event_set_unshifted_codepoint(event: KeyEvent, codepoint: u32);
    pub fn ghostty_key_encoder_new(allocator: *const c_void, out: *mut KeyEncoder) -> c_int;
    pub fn ghostty_key_encoder_free(encoder: KeyEncoder);
    pub fn ghostty_key_encoder_setopt(encoder: KeyEncoder, option: c_int, value: *const c_void);
    pub fn ghostty_key_encoder_setopt_from_terminal(encoder: KeyEncoder, terminal: Terminal);
    pub fn ghostty_key_encoder_encode(
        encoder: KeyEncoder,
        event: KeyEvent,
        out: *mut c_char,
        capacity: usize,
        len: *mut usize,
    ) -> c_int;

    pub fn ghostty_mouse_event_new(allocator: *const c_void, out: *mut MouseEvent) -> c_int;
    pub fn ghostty_mouse_event_free(event: MouseEvent);
    pub fn ghostty_mouse_event_set_action(event: MouseEvent, action: c_int);
    pub fn ghostty_mouse_event_set_button(event: MouseEvent, button: c_int);
    pub fn ghostty_mouse_event_set_mods(event: MouseEvent, mods: u16);
    pub fn ghostty_mouse_event_set_position(event: MouseEvent, position: Position);
    pub fn ghostty_mouse_encoder_new(allocator: *const c_void, out: *mut MouseEncoder) -> c_int;
    pub fn ghostty_mouse_encoder_free(encoder: MouseEncoder);
    pub fn ghostty_mouse_encoder_setopt(encoder: MouseEncoder, option: c_int, value: *const c_void);
    pub fn ghostty_mouse_encoder_setopt_from_terminal(encoder: MouseEncoder, terminal: Terminal);
    pub fn ghostty_mouse_encoder_encode(
        encoder: MouseEncoder,
        event: MouseEvent,
        out: *mut c_char,
        capacity: usize,
        len: *mut usize,
    ) -> c_int;

    pub fn ghostty_focus_encode(
        event: c_int,
        out: *mut c_char,
        capacity: usize,
        len: *mut usize,
    ) -> c_int;
    pub fn ghostty_paste_is_safe(data: *const c_char, len: usize) -> bool;
    pub fn ghostty_paste_encode(
        data: *mut c_char,
        data_len: usize,
        bracketed: bool,
        out: *mut c_char,
        capacity: usize,
        len: *mut usize,
    ) -> c_int;
}
