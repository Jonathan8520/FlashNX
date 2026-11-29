//! A USB keyboard and mouse on the console (issue #154).
//!
//! The console reads a USB keyboard or mouse plugged into the dock (or into
//! an adapter in handheld mode); a Switch 1 takes no Bluetooth keyboard or
//! mouse. The C++ loop reads them (`usb_input.cpp`) and hands each key over by
//! its USB usage code, the code of the key's PLACE on the board, along with the
//! modifiers held. What that place types depends on the board's language,
//! which the player sets in the console's System Settings: it comes from
//! `setsysGetKeyboardLayout` (`ruffle_usb_set_layout`), and the tables below
//! turn place into character for the European layouts the console offers.
//! The others type as a US board.
//!
//! Each key is sent as Ruffle desktop sends a real keyboard's
//! (`desktop/src/app.rs`): a KeyDown, then either a TextControl (Enter,
//! Backspace, the arrows, Ctrl+A/C/V/X... in a text field) or the TextInput of
//! the character it typed, and a KeyUp on release. The Flash key code comes
//! from the logical key (`map_to_key_code_logical`), which knows the US board
//! only; so a letter is the letter printed on the key, and any other key gives
//! the code of its place on a US board, as Windows' virtual key codes did for
//! Flash Player: the `1/&` key of a French board is 49 with or without Shift,
//! and its text is still `&` or `1`.
//!
//! Dead keys (the `^` of a French board, the accents of a Spanish one) type
//! nothing: there is no composition.

use core::ffi::c_int;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

use ruffle_core::events::{
    KeyDescriptor, KeyLocation, LogicalKey, MouseButton, MouseWheelDelta, NamedKey, PhysicalKey,
    PlayerEvent, TextControlCode,
};

// HidKeyboardModifier (libnx hid.h): what the C++ side passes in `mods`.
const MOD_CONTROL: u32 = 1 << 0;
const MOD_SHIFT: u32 = 1 << 1;
const MOD_LEFT_ALT: u32 = 1 << 2;
const MOD_RIGHT_ALT: u32 = 1 << 3;
const MOD_GUI: u32 = 1 << 4;
const MOD_CAPS_LOCK: u32 = 1 << 8;

// SetKeyboardLayout (libnx set.h).
const L_ENGLISH_UK: u8 = 3;
const L_FRENCH: u8 = 4;
const L_SPANISH: u8 = 6;
const L_SPANISH_LATIN: u8 = 7;
const L_GERMAN: u8 = 8;
const L_ITALIAN: u8 = 9;
const L_PORTUGUESE: u8 = 10;

/// The board's language, from the console's settings. US until told.
static LAYOUT: AtomicU8 = AtomicU8::new(1);

/// A key of a USB keyboard was pressed since FlashNX started. A game's text
/// field then stops opening the console's keyboard on its own
/// (`SwitchUiBackend::open_virtual_keyboard`): the player types on the board.
static KEYBOARD_USED: AtomicBool = AtomicBool::new(false);

/// What each held key was sent as, so its KeyUp is the same key even when
/// Shift changed in between (the `)` of a French board is a different logical
/// key with Shift, `°`, and a KeyUp for the other one would leave it stuck).
static DOWN: Mutex<[Option<KeyDescriptor>; 256]> = Mutex::new([None; 256]);

pub(crate) fn keyboard_used() -> bool {
    KEYBOARD_USED.load(Ordering::Relaxed)
}

/// Which language the console's System Settings give the USB keyboard
/// (`SetKeyboardLayout`). Read by the C++ side once at start.
#[no_mangle]
pub extern "C" fn ruffle_usb_set_layout(layout: c_int) {
    LAYOUT.store(layout.clamp(0, 255) as u8, Ordering::Relaxed);
}

const N: char = '\0';

/// What a key types on a US board: without Shift, with Shift, with AltGr.
fn us_chars(usage: u8) -> [char; 3] {
    match usage {
        0x04..=0x1D => {
            let c = (b'a' + (usage - 0x04)) as char;
            [c, c.to_ascii_uppercase(), N]
        }
        0x1E => ['1', '!', N],
        0x1F => ['2', '@', N],
        0x20 => ['3', '#', N],
        0x21 => ['4', '$', N],
        0x22 => ['5', '%', N],
        0x23 => ['6', '^', N],
        0x24 => ['7', '&', N],
        0x25 => ['8', '*', N],
        0x26 => ['9', '(', N],
        0x27 => ['0', ')', N],
        0x2D => ['-', '_', N],
        0x2E => ['=', '+', N],
        0x2F => ['[', '{', N],
        0x30 => [']', '}', N],
        // 0x32 is the key left of Enter on a European board, 0x64 the one
        // right of the left Shift: a US board has neither, both are `\`.
        0x31 | 0x32 | 0x64 => ['\\', '|', N],
        0x33 => [';', ':', N],
        0x34 => ['\'', '"', N],
        0x35 => ['`', '~', N],
        0x36 => [',', '<', N],
        0x37 => ['.', '>', N],
        0x38 => ['/', '?', N],
        _ => [N, N, N],
    }
}

/// The keys where a layout types something else than a US board. `None` =
/// as on a US board.
fn layout_chars(layout: u8, usage: u8) -> Option<[char; 3]> {
    Some(match layout {
        L_ENGLISH_UK => match usage {
            0x1F => ['2', '"', N],
            0x20 => ['3', '£', N],
            0x21 => ['4', '$', '€'],
            0x31 | 0x32 => ['#', '~', N],
            0x34 => ['\'', '@', N],
            0x35 => ['`', '¬', '¦'],
            _ => return None,
        },
        L_FRENCH => match usage {
            0x04 => ['q', 'Q', N],
            0x14 => ['a', 'A', N],
            0x1A => ['z', 'Z', N],
            0x1D => ['w', 'W', N],
            0x08 => ['e', 'E', '€'],
            0x10 => [',', '?', N],
            0x33 => ['m', 'M', N],
            0x1E => ['&', '1', N],
            0x1F => ['é', '2', '~'],
            0x20 => ['"', '3', '#'],
            0x21 => ['\'', '4', '{'],
            0x22 => ['(', '5', '['],
            0x23 => ['-', '6', '|'],
            0x24 => ['è', '7', '`'],
            0x25 => ['_', '8', '\\'],
            0x26 => ['ç', '9', '^'],
            0x27 => ['à', '0', '@'],
            0x2D => [')', '°', ']'],
            0x2E => ['=', '+', '}'],
            0x2F => [N, N, N], // ^ and ¨, dead
            0x30 => ['$', '£', '¤'],
            0x31 | 0x32 => ['*', 'µ', N],
            0x34 => ['ù', '%', N],
            0x35 => ['²', N, N],
            0x36 => [';', '.', N],
            0x37 => [':', '/', N],
            0x38 => ['!', '§', N],
            0x64 => ['<', '>', N],
            _ => return None,
        },
        L_GERMAN => match usage {
            0x1C => ['z', 'Z', N],
            0x1D => ['y', 'Y', N],
            0x14 => ['q', 'Q', '@'],
            0x08 => ['e', 'E', '€'],
            0x10 => ['m', 'M', 'µ'],
            0x1E => ['1', '!', N],
            0x1F => ['2', '"', '²'],
            0x20 => ['3', '§', '³'],
            0x21 => ['4', '$', N],
            0x22 => ['5', '%', N],
            0x23 => ['6', '&', N],
            0x24 => ['7', '/', '{'],
            0x25 => ['8', '(', '['],
            0x26 => ['9', ')', ']'],
            0x27 => ['0', '=', '}'],
            0x2D => ['ß', '?', '\\'],
            0x2E => [N, N, N], // ´ and `, dead
            0x2F => ['ü', 'Ü', N],
            0x30 => ['+', '*', '~'],
            0x31 | 0x32 => ['#', '\'', N],
            0x33 => ['ö', 'Ö', N],
            0x34 => ['ä', 'Ä', N],
            0x35 => [N, '°', N], // ^, dead
            0x36 => [',', ';', N],
            0x37 => ['.', ':', N],
            0x38 => ['-', '_', N],
            0x64 => ['<', '>', '|'],
            _ => return None,
        },
        L_SPANISH => match usage {
            0x08 => ['e', 'E', '€'],
            0x1E => ['1', '!', '|'],
            0x1F => ['2', '"', '@'],
            0x20 => ['3', '·', '#'],
            0x21 => ['4', '$', '~'],
            0x22 => ['5', '%', N],
            0x23 => ['6', '&', '¬'],
            0x24 => ['7', '/', N],
            0x25 => ['8', '(', N],
            0x26 => ['9', ')', N],
            0x27 => ['0', '=', N],
            0x2D => ['\'', '?', N],
            0x2E => ['¡', '¿', N],
            0x2F => [N, N, '['], // ` and ^, dead
            0x30 => ['+', '*', ']'],
            0x31 | 0x32 => ['ç', 'Ç', '}'],
            0x33 => ['ñ', 'Ñ', N],
            0x34 => [N, N, '{'], // ´ and ¨, dead
            0x35 => ['º', 'ª', '\\'],
            0x36 => [',', ';', N],
            0x37 => ['.', ':', N],
            0x38 => ['-', '_', N],
            0x64 => ['<', '>', N],
            _ => return None,
        },
        L_SPANISH_LATIN => match usage {
            0x14 => ['q', 'Q', '@'],
            0x1E => ['1', '!', N],
            0x1F => ['2', '"', N],
            0x20 => ['3', '#', N],
            0x21 => ['4', '$', N],
            0x22 => ['5', '%', N],
            0x23 => ['6', '&', N],
            0x24 => ['7', '/', N],
            0x25 => ['8', '(', N],
            0x26 => ['9', ')', N],
            0x27 => ['0', '=', N],
            0x2D => ['\'', '?', '\\'],
            0x2E => ['¿', '¡', N],
            0x2F => [N, N, N], // ´ and ¨, dead
            0x30 => ['+', '*', '~'],
            0x31 | 0x32 => ['}', ']', '`'],
            0x33 => ['ñ', 'Ñ', N],
            0x34 => ['{', '[', '^'],
            0x35 => ['|', '°', '¬'],
            0x36 => [',', ';', N],
            0x37 => ['.', ':', N],
            0x38 => ['-', '_', N],
            0x64 => ['<', '>', N],
            _ => return None,
        },
        L_ITALIAN => match usage {
            0x08 => ['e', 'E', '€'],
            0x1E => ['1', '!', N],
            0x1F => ['2', '"', N],
            0x20 => ['3', '£', N],
            0x21 => ['4', '$', N],
            0x22 => ['5', '%', N],
            0x23 => ['6', '&', N],
            0x24 => ['7', '/', N],
            0x25 => ['8', '(', N],
            0x26 => ['9', ')', N],
            0x27 => ['0', '=', N],
            0x2D => ['\'', '?', N],
            0x2E => ['ì', '^', N],
            0x2F => ['è', 'é', '['],
            0x30 => ['+', '*', ']'],
            0x31 | 0x32 => ['ù', '§', N],
            0x33 => ['ò', 'ç', '@'],
            0x34 => ['à', '°', '#'],
            0x35 => ['\\', '|', N],
            0x36 => [',', ';', N],
            0x37 => ['.', ':', N],
            0x38 => ['-', '_', N],
            0x64 => ['<', '>', N],
            _ => return None,
        },
        L_PORTUGUESE => match usage {
            0x08 => ['e', 'E', '€'],
            0x1E => ['1', '!', N],
            0x1F => ['2', '"', '@'],
            0x20 => ['3', '#', '£'],
            0x21 => ['4', '$', '§'],
            0x22 => ['5', '%', N],
            0x23 => ['6', '&', N],
            0x24 => ['7', '/', '{'],
            0x25 => ['8', '(', '['],
            0x26 => ['9', ')', ']'],
            0x27 => ['0', '=', '}'],
            0x2D => ['\'', '?', N],
            0x2E => ['«', '»', N],
            0x2F => ['+', '*', N],
            0x30 => [N, N, N], // ´ and `, dead
            0x31 | 0x32 => [N, N, N], // ~ and ^, dead
            0x33 => ['ç', 'Ç', N],
            0x34 => ['º', 'ª', N],
            0x35 => ['\\', '|', N],
            0x36 => [',', ';', N],
            0x37 => ['.', ':', N],
            0x38 => ['-', '_', N],
            0x64 => ['<', '>', N],
            _ => return None,
        },
        _ => return None,
    })
}

/// AltGr exists on the European boards only; on a US one the right Alt is Alt.
fn has_altgr(layout: u8) -> bool {
    matches!(
        layout,
        L_ENGLISH_UK
            | L_FRENCH
            | L_SPANISH
            | L_SPANISH_LATIN
            | L_GERMAN
            | L_ITALIAN
            | L_PORTUGUESE
    )
}

/// The place of a key of the main block that types a character, as Ruffle
/// names it (after the US board).
fn char_physical(usage: u8) -> Option<PhysicalKey> {
    use PhysicalKey as P;
    const LETTERS: [PhysicalKey; 26] = [
        P::KeyA, P::KeyB, P::KeyC, P::KeyD, P::KeyE, P::KeyF, P::KeyG, P::KeyH, P::KeyI,
        P::KeyJ, P::KeyK, P::KeyL, P::KeyM, P::KeyN, P::KeyO, P::KeyP, P::KeyQ, P::KeyR,
        P::KeyS, P::KeyT, P::KeyU, P::KeyV, P::KeyW, P::KeyX, P::KeyY, P::KeyZ,
    ];
    const DIGITS: [PhysicalKey; 10] = [
        P::Digit1, P::Digit2, P::Digit3, P::Digit4, P::Digit5, P::Digit6, P::Digit7,
        P::Digit8, P::Digit9, P::Digit0,
    ];
    Some(match usage {
        0x04..=0x1D => LETTERS[(usage - 0x04) as usize],
        0x1E..=0x27 => DIGITS[(usage - 0x1E) as usize],
        0x2D => P::Minus,
        0x2E => P::Equal,
        0x2F => P::BracketLeft,
        0x30 => P::BracketRight,
        0x31 | 0x32 => P::Backslash,
        0x33 => P::Semicolon,
        0x34 => P::Quote,
        0x35 => P::Backquote,
        0x36 => P::Comma,
        0x37 => P::Period,
        0x38 => P::Slash,
        0x64 => P::IntlBackslash,
        _ => return None,
    })
}

/// The other keys: their place, their name, and where on the board.
fn named_key(usage: u8, altgr_board: bool) -> Option<(PhysicalKey, LogicalKey, KeyLocation)> {
    use KeyLocation as L;
    use NamedKey as K;
    use PhysicalKey as P;
    let n = |p: PhysicalKey, k: NamedKey, l: KeyLocation| Some((p, LogicalKey::Named(k), l));
    const F: [(PhysicalKey, NamedKey); 12] = [
        (P::F1, K::F1), (P::F2, K::F2), (P::F3, K::F3), (P::F4, K::F4),
        (P::F5, K::F5), (P::F6, K::F6), (P::F7, K::F7), (P::F8, K::F8),
        (P::F9, K::F9), (P::F10, K::F10), (P::F11, K::F11), (P::F12, K::F12),
    ];
    match usage {
        0x28 => n(P::Enter, K::Enter, L::Standard),
        0x29 => n(P::Escape, K::Escape, L::Standard),
        0x2A => n(P::Backspace, K::Backspace, L::Standard),
        0x2B => n(P::Tab, K::Tab, L::Standard),
        0x2C => Some((P::Space, LogicalKey::Character(' '), L::Standard)),
        0x39 => n(P::CapsLock, K::CapsLock, L::Standard),
        0x3A..=0x45 => {
            let (p, k) = F[(usage - 0x3A) as usize];
            n(p, k, L::Standard)
        }
        0x46 => n(P::PrintScreen, K::PrintScreen, L::Standard),
        0x47 => n(P::ScrollLock, K::ScrollLock, L::Standard),
        0x48 => n(P::Pause, K::Pause, L::Standard),
        0x49 => n(P::Insert, K::Insert, L::Standard),
        0x4A => n(P::Home, K::Home, L::Standard),
        0x4B => n(P::PageUp, K::PageUp, L::Standard),
        0x4C => n(P::Delete, K::Delete, L::Standard),
        0x4D => n(P::End, K::End, L::Standard),
        0x4E => n(P::PageDown, K::PageDown, L::Standard),
        0x4F => n(P::ArrowRight, K::ArrowRight, L::Standard),
        0x50 => n(P::ArrowLeft, K::ArrowLeft, L::Standard),
        0x51 => n(P::ArrowDown, K::ArrowDown, L::Standard),
        0x52 => n(P::ArrowUp, K::ArrowUp, L::Standard),
        0x53 => n(P::NumLock, K::NumLock, L::Standard),
        // The keypad always types its digits (keyCodes 96-105), whatever Num
        // Lock says: the games that read it are the two-player ones, which
        // want the digits, and a console has no light to show the lock.
        0x54 => Some((P::NumpadDivide, LogicalKey::Character('/'), L::Numpad)),
        0x55 => Some((P::NumpadMultiply, LogicalKey::Character('*'), L::Numpad)),
        0x56 => Some((P::NumpadSubtract, LogicalKey::Character('-'), L::Numpad)),
        0x57 => Some((P::NumpadAdd, LogicalKey::Character('+'), L::Numpad)),
        0x58 => n(P::NumpadEnter, K::Enter, L::Numpad),
        0x59..=0x61 => {
            const KP: [PhysicalKey; 9] = [
                P::Numpad1, P::Numpad2, P::Numpad3, P::Numpad4, P::Numpad5, P::Numpad6,
                P::Numpad7, P::Numpad8, P::Numpad9,
            ];
            let d = usage - 0x59;
            Some((KP[d as usize], LogicalKey::Character((b'1' + d) as char), L::Numpad))
        }
        0x62 => Some((P::Numpad0, LogicalKey::Character('0'), L::Numpad)),
        0x63 => Some((P::NumpadDecimal, LogicalKey::Character('.'), L::Numpad)),
        0x65 => n(P::ContextMenu, K::ContextMenu, L::Standard),
        0xE0 => n(P::ControlLeft, K::Control, L::Left),
        0xE1 => n(P::ShiftLeft, K::Shift, L::Left),
        0xE2 => n(P::AltLeft, K::Alt, L::Left),
        0xE3 => n(P::SuperLeft, K::Super, L::Left),
        0xE4 => n(P::ControlRight, K::Control, L::Right),
        0xE5 => n(P::ShiftRight, K::Shift, L::Right),
        0xE6 if altgr_board => n(P::AltRight, K::AltGraph, L::Right),
        0xE6 => n(P::AltRight, K::Alt, L::Right),
        0xE7 => n(P::SuperRight, K::Super, L::Right),
        _ => None,
    }
}

/// What a key sends: the key itself, the text it types, and what it does in a
/// text field.
fn translate(usage: u8, mods: u32) -> Option<(KeyDescriptor, Option<char>, Option<TextControlCode>)> {
    let layout = LAYOUT.load(Ordering::Relaxed);
    let altgr_board = has_altgr(layout);
    let shift = mods & MOD_SHIFT != 0;
    let ctrl = mods & MOD_CONTROL != 0;
    let altgr = altgr_board && (mods & MOD_RIGHT_ALT != 0 || (ctrl && mods & MOD_LEFT_ALT != 0));
    // Ctrl and Alt make shortcuts, not text (AltGr apart, which is Ctrl+Alt
    // on Windows and types the third layer).
    let no_text = !altgr && (ctrl || mods & (MOD_LEFT_ALT | MOD_GUI) != 0 || mods & MOD_RIGHT_ALT != 0);

    if let Some(physical) = char_physical(usage) {
        let us = us_chars(usage);
        let chars = layout_chars(layout, usage).unwrap_or(us);
        let typed = if altgr {
            chars[2]
        } else {
            let c = chars[if shift { 1 } else { 0 }];
            // Caps Lock turns the letters only (Shift on top turns them back).
            if mods & MOD_CAPS_LOCK != 0 && c.is_alphabetic() {
                let flipped = if shift { chars[0] } else { chars[1] };
                if flipped.is_alphabetic() { flipped } else { c }
            } else {
                c
            }
        };
        // The key code: a letter key is the letter on the key (with AltGr too:
        // the € of AltGr+E is still E); any other key is its place on a US
        // board (see the module's notes), unless that place is a letter there,
        // where the character typed is taken (the `,` of a French board sits
        // where a US one has M).
        let us_here = us[if shift { 1 } else { 0 }];
        let logical = if chars[0].is_ascii_alphabetic() {
            LogicalKey::Character(if typed.is_ascii_alphabetic() { typed } else { chars[0] })
        } else if us_here != N && !us_here.is_ascii_alphabetic() {
            LogicalKey::Character(us_here)
        } else if typed != N {
            LogicalKey::Character(typed)
        } else {
            LogicalKey::Unknown
        };
        let control = if ctrl && !altgr {
            match typed.to_ascii_lowercase() {
                'a' => Some(TextControlCode::SelectAll),
                'c' => Some(TextControlCode::Copy),
                'v' => Some(TextControlCode::Paste),
                'x' => Some(TextControlCode::Cut),
                _ => None,
            }
        } else {
            None
        };
        let text = if typed != N && !no_text { Some(typed) } else { None };
        let key = KeyDescriptor { physical_key: physical, logical_key: logical, key_location: KeyLocation::Standard };
        return Some((key, text, control));
    }

    let (physical, logical, location) = named_key(usage, altgr_board)?;
    let key = KeyDescriptor { physical_key: physical, logical_key: logical, key_location: location };
    // As `winit_to_ruffle_text_control` (Ruffle desktop).
    use TextControlCode as T;
    let control = match logical {
        LogicalKey::Named(NamedKey::Enter) => Some(T::Enter),
        LogicalKey::Named(NamedKey::Backspace) => Some(if ctrl { T::BackspaceWord } else { T::Backspace }),
        LogicalKey::Named(NamedKey::Delete) => Some(if ctrl { T::DeleteWord } else { T::Delete }),
        LogicalKey::Named(NamedKey::ArrowLeft) => Some(match (ctrl, shift) {
            (true, true) => T::SelectLeftWord,
            (true, false) => T::MoveLeftWord,
            (false, true) => T::SelectLeft,
            (false, false) => T::MoveLeft,
        }),
        LogicalKey::Named(NamedKey::ArrowRight) => Some(match (ctrl, shift) {
            (true, true) => T::SelectRightWord,
            (true, false) => T::MoveRightWord,
            (false, true) => T::SelectRight,
            (false, false) => T::MoveRight,
        }),
        LogicalKey::Named(NamedKey::Home) => Some(match (ctrl, shift) {
            (true, true) => T::SelectLeftDocument,
            (true, false) => T::MoveLeftDocument,
            (false, true) => T::SelectLeftLine,
            (false, false) => T::MoveLeftLine,
        }),
        LogicalKey::Named(NamedKey::End) => Some(match (ctrl, shift) {
            (true, true) => T::SelectRightDocument,
            (true, false) => T::MoveRightDocument,
            (false, true) => T::SelectRightLine,
            (false, false) => T::MoveRightLine,
        }),
        _ => None,
    };
    let text = match logical {
        LogicalKey::Character(c) if !no_text => Some(c),
        _ => None,
    };
    Some((key, text, control))
}

/// A key of the USB keyboard, by its usage code (`HidKeyboardKey`), pressed or
/// let go, with the modifiers held (`HidKeyboardModifier`).
#[no_mangle]
pub extern "C" fn ruffle_usb_key(usage: c_int, down: bool, mods: u32) {
    if !(0..256).contains(&usage) {
        return;
    }
    let u = usage as u8;
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(crate::STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    let Ok(mut held) = DOWN.lock() else {
        return;
    };
    if down {
        let Some((key, text, control)) = translate(u, mods) else {
            return;
        };
        if !KEYBOARD_USED.swap(true, Ordering::Relaxed) {
            crate::log_str("usb: first key of the USB keyboard, a game's text field no longer opens the console's keyboard\n");
        }
        held[u as usize] = Some(key);
        drop(held);
        if let Ok(mut p) = state.player.lock() {
            p.handle_event(PlayerEvent::KeyDown { key });
            if let Some(code) = control {
                p.handle_event(PlayerEvent::TextControl { code });
            } else if let Some(codepoint) = text {
                p.handle_event(PlayerEvent::TextInput { codepoint });
            }
        }
    } else {
        let Some(key) = held[u as usize].take() else {
            return;
        };
        drop(held);
        if let Ok(mut p) = state.player.lock() {
            p.handle_event(PlayerEvent::KeyUp { key });
        }
    }
}

/// The middle button of a USB mouse, at the cursor.
#[no_mangle]
pub extern "C" fn ruffle_handle_mouse_middle(down: bool) {
    crate::handle_mouse_button_impl(MouseButton::Middle, down);
}

/// The wheel of a USB mouse: `notches` up (positive) or down.
#[no_mangle]
pub extern "C" fn ruffle_handle_mouse_wheel(notches: c_int) {
    if notches == 0 {
        return;
    }
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(crate::STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    if let Ok(mut p) = state.player.lock() {
        crate::note_pointer_use(&mut p);
        p.handle_event(PlayerEvent::MouseWheel { delta: MouseWheelDelta::Lines(notches as f64) });
    }
}
