//! FlashNX's own keyboard, for the consoles where the system's would crash.
//!
//! Every module a console starts at boot takes its memory from one pool the
//! system keeps for its own modules. With many homebrew modules running (an
//! overlay loader, sys-botbase, a screenshot uploader, an amiibo emulator...)
//! little is left, and opening the console's keyboard makes some module ask
//! that pool for more: it gets nothing, aborts, and the whole console stops on
//! an error screen (2001-0132 in hid, on a console with five homebrew modules
//! at boot, 2026-12-24). FlashNX takes nothing from that pool and cannot give
//! any back, but it can read what is left (`flashnx_system_pool_free_kib`):
//! under `MIN_POOL_KIB` it draws this keyboard instead. Everywhere else the
//! console's keyboard stays, with its Japanese, Chinese and Korean input.
//!
//! What it holds: the Latin letters laid out the way the interface's language
//! types them (AZERTY in French, QWERTZ in German, QWERTY otherwise), Cyrillic
//! in Russian, accented letters and symbols on pages of their own, and a number
//! pad for a game's digits-only field. Its buttons are the console keyboard's:
//! A types the key under the cursor, B erases, Y is a space, L and R move the
//! caret, + validates, - cancels. Keys can be tapped too.
//!
//! It blocks like `swkbdShow`, so its callers did not change: the launcher's
//! prompts (`net.rs`, through the C++ `swkbd_prompt_*`) and a game's text field
//! (main.cpp). `kbdfallback.off` on the card brings the console's keyboard back
//! whatever is left.

use core::ffi::c_int;

use crate::backend::render::SwitchRenderBackend;
use crate::sfx::{play, Sfx};

extern "C" {
    fn flashnx_system_pool_free_kib() -> i64;
    fn flashnx_frozen_pad_reset();
    fn flashnx_kbd_pad(down: *mut u32, held: *mut u32, tx: *mut c_int, ty: *mut c_int, touching: *mut c_int);
    fn flashnx_applet_ok() -> c_int;
    fn flashnx_take_minus_pressed() -> c_int;
    fn gl_context_swap();
    fn ruffle_tick_now() -> u64;
    fn ruffle_tick_freq() -> u64;
}

/// Under this much free in the system modules' pool, in KiB, FlashNX's keyboard
/// is shown. From one console with five homebrew modules at boot (ChatNX's
/// tests, 2026-12-15 to 24): the console's keyboard crashed it three times at
/// 3252 KiB free, and opened dozens of times at 3708 and 3964.
pub(crate) const MIN_POOL_KIB: i64 = 3700;

/// A build made with `FLASHNX_KBD_FALLBACK` set always shows FlashNX's
/// keyboard: the only way to try it on a console that has the memory.
const FORCED: bool = option_env!("FLASHNX_KBD_FALLBACK").is_some();

/// Whether the next keyboard must be FlashNX's. Never on a pool the kernel
/// does not report: the console's keyboard is the better one.
pub(crate) fn wanted() -> bool {
    let free = unsafe { flashnx_system_pool_free_kib() };
    if FORCED {
        crate::log_str(&std::format!(
            "keyboard: FlashNX's own (FLASHNX_KBD_FALLBACK build), system modules' memory {} KiB free\n",
            free
        ));
        return true;
    }
    if crate::backend::render::marker_present("kbdfallback.off") {
        return false;
    }
    if free < 0 || free >= MIN_POOL_KIB {
        return false;
    }
    crate::log_str(&std::format!(
        "keyboard: system modules' memory {} KiB free, under {}: FlashNX's own keyboard, the console's would crash it\n",
        free, MIN_POOL_KIB
    ));
    true
}

/// What the caller asks for (net.cpp's `KBD_*`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Free text: a name, a search, a description.
    Text,
    /// An address: Latin letters only, as the console's keyboard is asked.
    Url,
    /// A game's text field, shaped by its flags.
    Field,
}

impl Kind {
    pub(crate) fn from_c(k: c_int) -> Kind {
        match k {
            1 => Kind::Url,
            2 => Kind::Field,
            _ => Kind::Text,
        }
    }
}

/// One keyboard, as asked.
pub(crate) struct Spec {
    pub header: std::string::String,
    pub guide: std::string::String,
    pub initial: std::string::String,
    pub kind: Kind,
    pub password: bool,
    pub multiline: bool,
    pub numeric: bool,
    /// In characters, 0 for none. Never more than the caller's buffer holds.
    pub max_chars: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Page {
    Latin,
    Cyrillic,
    Accents,
    Symbols,
    Digits,
}

/// What a key does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Act {
    Char(char),
    Shift,
    Back,
    Space,
    Enter,
    To(Page),
    Ok,
    Cancel,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Key {
    pub act: Act,
    /// Width in twelfths of the board.
    pub units: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Shift {
    Off,
    /// The next letter only, as on the console's keyboard.
    Once,
    /// Every letter until pressed again.
    Lock,
}

/// Units across a row: every row of a page fills them.
const ROW_UNITS: f32 = 12.0;

/// The three letter rows of each layout. The fourth row's letters leave room
/// at its left for the shift key.
const QWERTY: [&str; 3] = ["qwertyuiop-/", "asdfghjkl:'@", "zxcvbnm,.?"];
const AZERTY: [&str; 3] = ["azertyuiop-/", "qsdfghjklm\u{e9}'", "wxcvbn,.@?"];
const QWERTZ: [&str; 3] = ["qwertzuiop\u{fc}-", "asdfghjkl\u{f6}\u{e4}'", "yxcvbnm,.\u{df}"];
const CYRILLIC: [&str; 3] = [
    "\u{439}\u{446}\u{443}\u{43a}\u{435}\u{43d}\u{433}\u{448}\u{449}\u{437}\u{445}\u{44a}",
    "\u{444}\u{44b}\u{432}\u{430}\u{43f}\u{440}\u{43e}\u{43b}\u{434}\u{436}\u{44d}\u{451}",
    "\u{44f}\u{447}\u{441}\u{43c}\u{438}\u{442}\u{44c}\u{431}\u{44e},.",
];
/// Western European and Turkish letters: what the interface's Latin languages
/// write, one page for all of them.
const ACCENTS: [&str; 3] = [
    "\u{e0}\u{e1}\u{e2}\u{e4}\u{e3}\u{e5}\u{e6}\u{e7}\u{e8}\u{e9}\u{ea}\u{eb}",
    "\u{ec}\u{ed}\u{ee}\u{ef}\u{f1}\u{f2}\u{f3}\u{f4}\u{f6}\u{f5}\u{f8}\u{153}",
    "\u{f9}\u{fa}\u{fb}\u{fc}\u{fd}\u{ff}\u{df}\u{11f}\u{15f}\u{131}",
];
const SYMBOLS: [&str; 3] = ["!@#$%&*()-_=", "+/\\:;\"'<>[]~", "?{}^`|\u{20ac}\u{a3}\u{b0}\u{a7},."];

/// The capital a key gives with shift. ß has none worth typing, and the
/// dotless ı gives the dotted İ, the capital Turkish needs (I is on the
/// letters page already).
pub(crate) fn upper(c: char) -> char {
    match c {
        '\u{df}' => c,
        '\u{131}' => '\u{130}',
        _ => {
            let mut u = c.to_uppercase();
            match (u.next(), u.next()) {
                (Some(f), None) => f,
                _ => c,
            }
        }
    }
}

fn chars(s: &str) -> impl Iterator<Item = Key> + '_ {
    s.chars().map(|c| Key { act: Act::Char(c), units: 1.0 })
}

/// The keyboard's state between two frames.
pub(crate) struct Board {
    pub spec: Spec,
    pub text: std::vec::Vec<char>,
    pub caret: usize,
    pub page: Page,
    /// The letters page "abc" goes back to: Latin, or Cyrillic in Russian.
    pub letters: Page,
    pub cyrillic: bool,
    latin: [&'static str; 3],
    pub shift: Shift,
    pub rows: std::vec::Vec<std::vec::Vec<Key>>,
    pub focus: (usize, usize),
    /// When the caret last moved or the text changed: it stays lit while typing.
    pub typed_at: u64,
    /// The key last pressed and when, for its flash.
    pub flash: Option<((usize, usize), u64)>,
}

impl Board {
    pub(crate) fn new(spec: Spec) -> Board {
        use crate::loc::Lang;
        let lang = crate::loc::current();
        let latin = match lang {
            Lang::Fr => AZERTY,
            Lang::De => QWERTZ,
            _ => QWERTY,
        };
        let cyrillic = lang == Lang::Ru && spec.kind != Kind::Url && !spec.numeric;
        let page = if spec.numeric {
            Page::Digits
        } else if cyrillic {
            Page::Cyrillic
        } else {
            Page::Latin
        };
        let mut text: std::vec::Vec<char> = spec.initial.chars().collect();
        if spec.max_chars > 0 && text.len() > spec.max_chars {
            text.truncate(spec.max_chars);
        }
        let caret = text.len();
        let mut b = Board {
            spec,
            text,
            caret,
            page,
            letters: page,
            cyrillic,
            latin,
            shift: Shift::Off,
            rows: std::vec::Vec::new(),
            focus: (0, 0),
            typed_at: 0,
            flash: None,
        };
        b.rows = b.layout();
        // The cursor starts on the first letter, as on the console's keyboard;
        // on the number pad, on 1.
        b.focus = if b.page == Page::Digits { (0, 0) } else { (1, 0) };
        b
    }

    /// The rows of the page shown.
    fn layout(&self) -> std::vec::Vec<std::vec::Vec<Key>> {
        let mut rows: std::vec::Vec<std::vec::Vec<Key>> = std::vec::Vec::new();
        if self.page == Page::Digits {
            for r in ["123", "456", "789"] {
                rows.push(r.chars().map(|c| Key { act: Act::Char(c), units: 4.0 }).collect());
            }
            rows.push(std::vec![
                Key { act: Act::Cancel, units: 4.0 },
                Key { act: Act::Char('0'), units: 4.0 },
                Key { act: Act::Back, units: 4.0 },
            ]);
            rows.push(std::vec![Key { act: Act::Ok, units: 12.0 }]);
            return rows;
        }
        let mut top: std::vec::Vec<Key> = chars("1234567890").collect();
        top.push(Key { act: Act::Back, units: 2.0 });
        rows.push(top);
        let src = match self.page {
            Page::Cyrillic => CYRILLIC,
            Page::Accents => ACCENTS,
            Page::Symbols => SYMBOLS,
            _ => self.latin,
        };
        rows.push(chars(src[0]).collect());
        rows.push(chars(src[1]).collect());
        let mut third: std::vec::Vec<Key> = std::vec::Vec::new();
        let n = src[2].chars().count() as f32;
        if self.page != Page::Symbols && n < ROW_UNITS {
            third.push(Key { act: Act::Shift, units: ROW_UNITS - n });
        }
        third.extend(chars(src[2]));
        rows.push(third);
        // The bottom row: symbols (or back to the letters), the second page
        // (accents, or the other alphabet in Russian), the space bar, a new
        // line for a field that takes several, cancel and validate.
        let to_symbols = if self.page == Page::Symbols { Act::To(self.letters) } else { Act::To(Page::Symbols) };
        let second = if self.cyrillic {
            if self.page == Page::Cyrillic { Act::To(Page::Latin) } else { Act::To(Page::Cyrillic) }
        } else if self.page == Page::Accents {
            Act::To(Page::Latin)
        } else {
            Act::To(Page::Accents)
        };
        let enter = self.spec.multiline;
        let space = ROW_UNITS - 1.5 - 1.5 - 2.0 - 2.5 - if enter { 1.5 } else { 0.0 };
        let mut bottom = std::vec![
            Key { act: to_symbols, units: 1.5 },
            Key { act: second, units: 1.5 },
            Key { act: Act::Space, units: space },
        ];
        if enter {
            bottom.push(Key { act: Act::Enter, units: 1.5 });
        }
        bottom.push(Key { act: Act::Cancel, units: 2.0 });
        bottom.push(Key { act: Act::Ok, units: 2.5 });
        rows.push(bottom);
        rows
    }

    /// Whether the page's letters come out as capitals now.
    pub(crate) fn capitals(&self) -> bool {
        self.shift != Shift::Off && matches!(self.page, Page::Latin | Page::Cyrillic | Page::Accents)
    }

    /// What a character key types now.
    pub(crate) fn typed(&self, c: char) -> char {
        if self.capitals() && c.is_alphabetic() { upper(c) } else { c }
    }

    fn insert(&mut self, c: char) -> bool {
        if self.spec.max_chars > 0 && self.text.len() >= self.spec.max_chars {
            return false;
        }
        self.text.insert(self.caret, c);
        self.caret += 1;
        true
    }

    fn erase(&mut self) -> bool {
        if self.caret == 0 {
            return false;
        }
        self.caret -= 1;
        self.text.remove(self.caret);
        true
    }

    fn go_to(&mut self, page: Page) {
        self.page = page;
        if matches!(page, Page::Latin | Page::Cyrillic) {
            self.letters = page;
        }
        self.rows = self.layout();
        // Same place on the new page, the rows being the same shape.
        let (r, c) = self.focus;
        let r = r.min(self.rows.len() - 1);
        self.focus = (r, c.min(self.rows[r].len() - 1));
    }

    /// Press a key: Some(true) validates, Some(false) cancels.
    fn press(&mut self, act: Act, now: u64) -> Option<bool> {
        match act {
            Act::Char(c) => {
                let ch = self.typed(c);
                if self.insert(ch) {
                    play(Sfx::Toggle);
                    if self.shift == Shift::Once && c.is_alphabetic() {
                        self.shift = Shift::Off;
                    }
                } else {
                    play(Sfx::Error);
                }
            }
            Act::Space | Act::Enter => {
                let ch = if act == Act::Space { ' ' } else { '\n' };
                play(if self.insert(ch) { Sfx::Toggle } else { Sfx::Error });
            }
            Act::Back => play(if self.erase() { Sfx::Toggle } else { Sfx::Error }),
            Act::Shift => {
                self.shift = match self.shift {
                    Shift::Off => Shift::Once,
                    Shift::Once => Shift::Lock,
                    Shift::Lock => Shift::Off,
                };
                play(Sfx::Toggle);
            }
            Act::To(p) => {
                self.go_to(p);
                play(Sfx::Toggle);
            }
            Act::Ok => return Some(true),
            Act::Cancel => return Some(false),
        }
        self.typed_at = now;
        None
    }

    fn move_caret(&mut self, right: bool, now: u64) {
        let to = if right { (self.caret + 1).min(self.text.len()) } else { self.caret.saturating_sub(1) };
        if to != self.caret {
            self.caret = to;
            self.typed_at = now;
            play(Sfx::Move);
        }
    }

    /// Move the cursor across the board: sideways within a row, wrapping round;
    /// up and down to the key of the next row whose centre is nearest.
    fn move_focus(&mut self, geo: &Geometry, dx: i32, dy: i32) {
        let (r, c) = self.focus;
        if dx != 0 {
            let n = self.rows[r].len() as i32;
            self.focus = (r, ((c as i32 + dx).rem_euclid(n)) as usize);
        } else if dy != 0 {
            let rows = self.rows.len() as i32;
            let nr = ((r as i32 + dy).rem_euclid(rows)) as usize;
            let (x, _, w, _) = geo.keys[r][c];
            let cx = x + w * 0.5;
            let mut best = 0usize;
            let mut best_d = f32::MAX;
            for (i, &(kx, _, kw, _)) in geo.keys[nr].iter().enumerate() {
                let d = (kx + kw * 0.5 - cx).abs();
                if d < best_d {
                    best_d = d;
                    best = i;
                }
            }
            self.focus = (nr, best);
        }
        play(Sfx::Move);
    }

    /// The text as it is written back: the characters, whole.
    fn result(&self) -> std::string::String {
        self.text.iter().collect()
    }
}

/// Where everything is on a screen `vw` by `vh`, in the interface's pixels.
pub(crate) struct Geometry {
    /// The text box.
    pub field: (f32, f32, f32, f32),
    /// Every key's box, row by row, as `Board::rows`.
    pub keys: std::vec::Vec<std::vec::Vec<(f32, f32, f32, f32)>>,
    pub margin: f32,
}

pub(crate) const FIELD_LINES: usize = 3;
pub(crate) const FIELD_LINE_H: f32 = 30.0;
const FIELD_TOP: f32 = 106.0;
const KEY_GAP: f32 = 10.0;
const FOOT_H: f32 = 64.0;

pub(crate) fn geometry(rows: &[std::vec::Vec<Key>], vw: f32, vh: f32, numeric: bool) -> Geometry {
    let margin = if vw >= 1000.0 { 64.0 } else { 24.0 };
    let field_h = FIELD_LINES as f32 * FIELD_LINE_H + 24.0;
    let field = (margin, FIELD_TOP, vw - 2.0 * margin, field_h);
    // The number pad is three keys wide: on the whole width they would be
    // bars, so it keeps the width of a phone's.
    let board_w = if numeric { (vw - 2.0 * margin).min(560.0) } else { vw - 2.0 * margin };
    let left = ((vw - board_w) * 0.5).round();
    let unit = (board_w + KEY_GAP) / ROW_UNITS;
    let area_top = FIELD_TOP + field_h + 24.0;
    let area_bot = vh - FOOT_H;
    let n = rows.len().max(1) as f32;
    let key_h = ((area_bot - area_top) / n - KEY_GAP).clamp(28.0, 64.0).floor();
    let block_h = n * (key_h + KEY_GAP) - KEY_GAP;
    let top = (area_top + ((area_bot - area_top) - block_h) * 0.5).max(area_top).round();
    let keys = rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            let used: f32 = row.iter().map(|k| k.units).sum();
            let mut x = left + ((ROW_UNITS - used) * unit * 0.5);
            let y = top + r as f32 * (key_h + KEY_GAP);
            row.iter()
                .map(|k| {
                    let w = k.units * unit - KEY_GAP;
                    let rect = (x.round(), y, w.round(), key_h);
                    x += k.units * unit;
                    rect
                })
                .collect()
        })
        .collect();
    Geometry { field, keys, margin }
}

/// One held button repeating, as on the console's keyboard.
#[derive(Clone, Copy, Default)]
struct Repeat {
    next: u64,
}

const REPEAT_FIRST_MS: u64 = 380;
const REPEAT_EVERY_MS: u64 = 55;

/// Bits of `mask` to act on this frame: the new presses, and the ones held
/// long enough to repeat.
fn repeating(down: u32, held: u32, mask: u32, now: u64, freq: u64, reps: &mut [Repeat; 16]) -> u32 {
    let ms = |m: u64| m * freq / 1000;
    let mut fire = 0;
    for bit in 0..16 {
        let b = 1u32 << bit;
        if mask & b == 0 {
            continue;
        }
        if down & b != 0 {
            fire |= b;
            reps[bit].next = now + ms(REPEAT_FIRST_MS);
        } else if held & b != 0 && now >= reps[bit].next {
            fire |= b;
            reps[bit].next = now + ms(REPEAT_EVERY_MS);
        }
    }
    fire
}

const BTN_A: u32 = 1 << 0;
const BTN_B: u32 = 1 << 1;
const BTN_Y: u32 = 1 << 3;
const BTN_L: u32 = 1 << 4;
const BTN_R: u32 = 1 << 5;
const BTN_PLUS: u32 = 1 << 8;
const BTN_MINUS: u32 = 1 << 9;
const BTN_UP: u32 = 1 << 10;
const BTN_DOWN: u32 = 1 << 11;
const BTN_LEFT: u32 = 1 << 12;
const BTN_RIGHT: u32 = 1 << 13;

/// Show the keyboard until it is validated (Some(text)) or cancelled (None).
/// `in_game`: drawn over the game's last picture, dimmed; otherwise over the
/// launcher's page colour.
pub(crate) fn run(backend: &mut SwitchRenderBackend, spec: Spec, in_game: bool) -> Option<std::string::String> {
    let freq = unsafe { ruffle_tick_freq() }.max(1);
    let mut board = Board::new(spec);
    board.typed_at = unsafe { ruffle_tick_now() };
    crate::log_str(&std::format!(
        "keyboard: FlashNX's own opened ({} characters at most, {} given)\n",
        board.spec.max_chars,
        board.text.len()
    ));
    unsafe { flashnx_frozen_pad_reset() };
    if in_game {
        // What the screen holds: the game's last frame, kept to draw under.
        backend.pause_snapshot_capture();
    }
    play(Sfx::Open);
    let mut reps = [Repeat::default(); 16];
    // A finger still on the screen from the tap that opened it (a game's text
    // field) is lifted before a touch presses anything: it would type the key
    // under it.
    let mut was_touching = true;
    let mut first = true;
    let outcome: Option<bool> = loop {
        if unsafe { flashnx_applet_ok() } == 0 {
            // The console closes FlashNX: nothing typed is kept.
            break None;
        }
        let now = unsafe { ruffle_tick_now() };
        let (mut down, mut held, mut tx, mut ty, mut touching) = (0u32, 0u32, 0, 0, 0);
        unsafe { flashnx_kbd_pad(&mut down, &mut held, &mut tx, &mut ty, &mut touching) };
        let (vw, vh) = backend.screen_size();
        let geo = geometry(&board.rows, vw, vh, board.page == Page::Digits);
        let mut done: Option<bool> = None;

        let fire = repeating(down, held, BTN_UP | BTN_DOWN | BTN_LEFT | BTN_RIGHT | BTN_B | BTN_L | BTN_R, now, freq, &mut reps);
        if fire & BTN_UP != 0 {
            board.move_focus(&geo, 0, -1);
        } else if fire & BTN_DOWN != 0 {
            board.move_focus(&geo, 0, 1);
        } else if fire & BTN_LEFT != 0 {
            board.move_focus(&geo, -1, 0);
        } else if fire & BTN_RIGHT != 0 {
            board.move_focus(&geo, 1, 0);
        }
        if fire & BTN_L != 0 {
            board.move_caret(false, now);
        }
        if fire & BTN_R != 0 {
            board.move_caret(true, now);
        }
        if down & BTN_A != 0 {
            let (r, c) = board.focus;
            let act = board.rows[r][c].act;
            board.flash = Some(((r, c), now));
            done = board.press(act, now);
        }
        if fire & BTN_B != 0 {
            if board.text.is_empty() && down & BTN_B != 0 {
                // B on an empty field closes, as the console's keyboard does;
                // never a B held from erasing the last letters.
                done = Some(false);
            } else if !board.text.is_empty() {
                board.press(Act::Back, now);
            }
        }
        if down & BTN_Y != 0 && board.page != Page::Digits {
            board.press(Act::Space, now);
        }
        if down & BTN_PLUS != 0 {
            done = Some(true);
        }
        if down & BTN_MINUS != 0 {
            done = Some(false);
        }
        // A tap presses the key under the finger, where the screen is the
        // handheld one the touch panel reads (not turned, not on a TV).
        let touch_ok = (vw - 1280.0).abs() < 0.5 && (vh - 720.0).abs() < 0.5;
        if touching != 0 && !was_touching && touch_ok && done.is_none() {
            let (px, py) = (tx as f32, ty as f32);
            'hit: for (r, row) in geo.keys.iter().enumerate() {
                for (c, &(kx, ky, kw, kh)) in row.iter().enumerate() {
                    if px >= kx - KEY_GAP * 0.5 && px < kx + kw + KEY_GAP * 0.5 && py >= ky - KEY_GAP * 0.5 && py < ky + kh + KEY_GAP * 0.5 {
                        board.focus = (r, c);
                        board.flash = Some(((r, c), now));
                        let act = board.rows[r][c].act;
                        done = board.press(act, now);
                        break 'hit;
                    }
                }
            }
        }
        was_touching = touching != 0;

        // The page may have changed with the press: draw the new one.
        let geo = geometry(&board.rows, vw, vh, board.page == Page::Digits);
        draw(backend, &board, &geo, in_game, now, first);
        first = false;
        unsafe { gl_context_swap() };
        if let Some(ok) = done {
            break Some(ok);
        }
    };
    play(if outcome == Some(true) { Sfx::Decide } else { Sfx::Close });
    // The button that closed it is let go here, not in the page behind, which
    // would take it as a press of its own (+ or - there, an A on a row).
    if outcome.is_some() {
        let until = unsafe { ruffle_tick_now() } + freq;
        loop {
            let now = unsafe { ruffle_tick_now() };
            let (mut down, mut held, mut tx, mut ty, mut touching) = (0u32, 0u32, 0, 0, 0);
            unsafe { flashnx_kbd_pad(&mut down, &mut held, &mut tx, &mut ty, &mut touching) };
            if (held == 0 && touching == 0) || now >= until || unsafe { flashnx_applet_ok() } == 0 {
                break;
            }
            let (vw, vh) = backend.screen_size();
            let geo = geometry(&board.rows, vw, vh, board.page == Page::Digits);
            draw(backend, &board, &geo, in_game, now, false);
            unsafe { gl_context_swap() };
        }
    }
    if in_game {
        backend.pause_snapshot_release();
        // The watch thread saw the `-` that cancelled: it is not a press that
        // opens the pause once the game runs again.
        unsafe { flashnx_take_minus_pressed() };
    }
    backend.clear_ui_transform();
    let text = board.result();
    crate::log_str(&std::format!(
        "keyboard: FlashNX's own closed, {}\n",
        match outcome {
            Some(true) => std::format!("{} characters validated", board.text.len()),
            Some(false) => "cancelled".to_string(),
            None => "FlashNX is closing".to_string(),
        }
    ));
    if outcome == Some(true) { Some(text) } else { None }
}

fn draw(backend: &mut SwitchRenderBackend, board: &Board, geo: &Geometry, in_game: bool, now: u64, first: bool) {
    let freq = unsafe { ruffle_tick_freq() }.max(1);
    // Lit for half a second after each key, then blinking at that pace.
    let caret_on = (now.saturating_sub(board.typed_at) / (freq / 2).max(1)) % 2 == 0;
    let flash = board
        .flash
        .filter(|&(_, t)| now.saturating_sub(t) < freq / 10)
        .map(|(k, _)| k);
    let view = crate::backend::render::OwnKeyboardView {
        header: &board.spec.header,
        guide: &board.spec.guide,
        text: &board.text,
        caret: board.caret,
        caret_on,
        password: board.spec.password,
        max_chars: board.spec.max_chars,
        rows: &board.rows,
        geo,
        focus: board.focus,
        shift: board.shift,
        capitals: board.capitals(),
        digits: board.page == Page::Digits,
        flash,
        snap: first,
    };
    backend.draw_own_keyboard(&view, in_game);
}
