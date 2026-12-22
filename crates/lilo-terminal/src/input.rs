//! Keys, the mouse, pastes and focus as the bytes the running program expects.
use super::{Terminal, encoded, ffi};
use std::ffi::c_int;
use std::ptr;

pub const SHIFT: u16 = 1;
pub const CONTROL: u16 = 2;
pub const ALT: u16 = 4;
pub const META: u16 = 8;

/// The codes of a keyboard event, in the order the library numbers its keys, from 1.
const CODES: &str = "Backquote Backslash BracketLeft BracketRight Comma Digit0 Digit1 Digit2 Digit3 \
Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Equal IntlBackslash IntlRo IntlYen KeyA KeyB KeyC KeyD KeyE \
KeyF KeyG KeyH KeyI KeyJ KeyK KeyL KeyM KeyN KeyO KeyP KeyQ KeyR KeyS KeyT KeyU KeyV KeyW KeyX KeyY \
KeyZ Minus Period Quote Semicolon Slash AltLeft AltRight Backspace CapsLock ContextMenu ControlLeft \
ControlRight Enter MetaLeft MetaRight ShiftLeft ShiftRight Space Tab Convert KanaMode NonConvert Delete \
End Help Home Insert PageDown PageUp ArrowDown ArrowLeft ArrowRight ArrowUp NumLock Numpad0 Numpad1 \
Numpad2 Numpad3 Numpad4 Numpad5 Numpad6 Numpad7 Numpad8 Numpad9 NumpadAdd NumpadBackspace NumpadClear \
NumpadClearEntry NumpadComma NumpadDecimal NumpadDivide NumpadEnter NumpadEqual NumpadMemoryAdd \
NumpadMemoryClear NumpadMemoryRecall NumpadMemoryStore NumpadMemorySubtract NumpadMultiply \
NumpadParenLeft NumpadParenRight NumpadSubtract NumpadSeparator NumpadUp NumpadDown NumpadRight \
NumpadLeft NumpadBegin NumpadHome NumpadEnd NumpadInsert NumpadDelete NumpadPageUp NumpadPageDown \
Escape F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12 F13 F14 F15 F16 F17 F18 F19 F20 F21 F22 F23 F24";

/// A key as a page's keyboard event tells it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Key<'a> {
    pub code: &'a str,
    /// What it types, if anything.
    pub text: &'a str,
    /// What it types alone, without a modifier.
    pub plain: Option<char>,
    pub mods: u16,
    pub released: bool,
    pub repeated: bool,
    /// Option prefixes the key with Escape and types no character of its own.
    pub option_is_meta: bool,
}

/// The mouse over a cell. `button` counts as the library: left 1, right 2, middle 3, the wheel up 4 and down 5.
#[derive(Clone, Copy, Debug)]
pub struct Mouse {
    /// Press 0, release 1, motion 2.
    pub action: i32,
    pub button: Option<i32>,
    pub mods: u16,
    pub x: u16,
    pub y: u16,
}

impl Terminal {
    pub fn key(&self, key: &Key<'_>) -> Vec<u8> {
        let (mut encoder, mut event) = (ptr::null_mut(), ptr::null_mut());
        // SAFETY: the default allocator, and a place for the handle.
        let made = unsafe { ffi::ghostty_key_encoder_new(ptr::null(), &raw mut encoder) };
        if made != ffi::SUCCESS {
            return Vec::new();
        }
        // SAFETY: as above.
        let made = unsafe { ffi::ghostty_key_event_new(ptr::null(), &raw mut event) };
        let mut out = Vec::new();
        if made == ffi::SUCCESS {
            // SAFETY: two live handles.
            unsafe { ffi::ghostty_key_encoder_setopt_from_terminal(encoder, self.raw) };
            let meta = c_int::from(key.option_is_meta);
            // SAFETY: option 6 reads whether Option is Alt, an enumeration.
            unsafe { ffi::ghostty_key_encoder_setopt(encoder, 6, (&raw const meta).cast()) };
            let action = if key.released {
                0
            } else {
                1 + c_int::from(key.repeated)
            };
            // SAFETY: a live event, as below.
            unsafe { ffi::ghostty_key_event_set_action(event, action) };
            let code = CODES.split(' ').position(|code| code == key.code);
            let code = code.and_then(|at| c_int::try_from(at + 1).ok());
            // SAFETY: a key of the library's, or 0 for none.
            unsafe { ffi::ghostty_key_event_set_key(event, code.unwrap_or_default()) };
            // SAFETY: plain numbers.
            unsafe { ffi::ghostty_key_event_set_mods(event, key.mods) };
            // The modifiers that made the text are part of it: Option-E types a character, not Alt-E.
            let typing = if key.option_is_meta {
                SHIFT
            } else {
                SHIFT | ALT
            };
            let consumed = if key.text.is_empty() {
                0
            } else {
                key.mods & typing
            };
            // SAFETY: plain numbers.
            unsafe { ffi::ghostty_key_event_set_consumed_mods(event, consumed) };
            let plain = key.plain.map_or(0, u32::from);
            // SAFETY: plain numbers.
            unsafe { ffi::ghostty_key_event_set_unshifted_codepoint(event, plain) };
            let (text, len) = (key.text.as_ptr().cast(), key.text.len());
            // SAFETY: the text outlives the event.
            unsafe { ffi::ghostty_key_event_set_utf8(event, text, len) };
            out = encoded(|to, capacity, len| {
                // SAFETY: a buffer of `capacity` bytes, and two live handles.
                unsafe { ffi::ghostty_key_encoder_encode(encoder, event, to, capacity, len) }
            });
            // SAFETY: made above, used no more.
            unsafe { ffi::ghostty_key_event_free(event) };
        }
        // SAFETY: made above, used no more.
        unsafe { ffi::ghostty_key_encoder_free(encoder) };
        out
    }

    /// Nothing unless the program follows the mouse.
    pub fn mouse(&self, mouse: &Mouse) -> Vec<u8> {
        let (mut encoder, mut event) = (ptr::null_mut(), ptr::null_mut());
        // SAFETY: the default allocator, and a place for the handle.
        let made = unsafe { ffi::ghostty_mouse_encoder_new(ptr::null(), &raw mut encoder) };
        if made != ffi::SUCCESS {
            return Vec::new();
        }
        // SAFETY: as above.
        let made = unsafe { ffi::ghostty_mouse_event_new(ptr::null(), &raw mut event) };
        let mut out = Vec::new();
        if made == ffi::SUCCESS {
            // SAFETY: two live handles.
            unsafe { ffi::ghostty_mouse_encoder_setopt_from_terminal(encoder, self.raw) };
            // The page tells cells, so a cell is one unit here.
            let size = ffi::MouseSize {
                size: size_of::<ffi::MouseSize>(),
                width: self.get(&ffi::COLS).into(),
                height: self.get(&ffi::ROWS).into(),
                cell_width: 1,
                cell_height: 1,
                padding: [0; 4],
            };
            // SAFETY: option 2 reads this type.
            unsafe { ffi::ghostty_mouse_encoder_setopt(encoder, 2, (&raw const size).cast()) };
            let pressed = mouse.action == 2 && mouse.button.is_some();
            // SAFETY: option 3 reads a boolean.
            unsafe { ffi::ghostty_mouse_encoder_setopt(encoder, 3, (&raw const pressed).cast()) };
            // SAFETY: a live event, as below.
            unsafe { ffi::ghostty_mouse_event_set_action(event, mouse.action.clamp(0, 2)) };
            if let Some(button) = mouse.button {
                // SAFETY: a button of the library's.
                unsafe { ffi::ghostty_mouse_event_set_button(event, button.clamp(1, 11)) };
            }
            // SAFETY: plain numbers.
            unsafe { ffi::ghostty_mouse_event_set_mods(event, mouse.mods) };
            let position = ffi::Position {
                x: f32::from(mouse.x) + 0.5,
                y: f32::from(mouse.y) + 0.5,
            };
            // SAFETY: plain numbers.
            unsafe { ffi::ghostty_mouse_event_set_position(event, position) };
            out = encoded(|to, capacity, len| {
                // SAFETY: a buffer of `capacity` bytes, and two live handles.
                unsafe { ffi::ghostty_mouse_encoder_encode(encoder, event, to, capacity, len) }
            });
            // SAFETY: made above, used no more.
            unsafe { ffi::ghostty_mouse_event_free(event) };
        }
        // SAFETY: made above, used no more.
        unsafe { ffi::ghostty_mouse_encoder_free(encoder) };
        out
    }

    /// Whether `text` could run commands as soon as it is pasted.
    pub fn risky_paste(&self, text: &str) -> bool {
        // SAFETY: the text holds during the call.
        !self.mode(2004) && !unsafe { ffi::ghostty_paste_is_safe(text.as_ptr().cast(), text.len()) }
    }

    pub fn paste(&self, text: &str) -> Vec<u8> {
        let bracketed = self.mode(2004);
        encoded(|to, capacity, len| {
            // The library cleans the text in place.
            let mut text = text.as_bytes().to_vec();
            let (data, size) = (text.as_mut_ptr().cast(), text.len());
            // SAFETY: two buffers with their sizes.
            unsafe { ffi::ghostty_paste_encode(data, size, bracketed, to, capacity, len) }
        })
    }

    /// Nothing unless the program asked to hear about focus.
    pub fn focus(&self, gained: bool) -> Vec<u8> {
        if !self.mode(1004) {
            return Vec::new();
        }
        encoded(|to, capacity, len| {
            // SAFETY: a buffer of `capacity` bytes.
            unsafe { ffi::ghostty_focus_encode(c_int::from(!gained), to, capacity, len) }
        })
    }
}
