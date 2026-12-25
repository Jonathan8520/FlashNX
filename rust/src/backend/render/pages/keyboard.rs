//! FlashNX's own keyboard (`kbd_fallback.rs`): its title and why it shows, the
//! text with its caret, the keys, and the hints along the bottom.
//!
//! The keys are the controls editor's: a cap with a darker lip under it, and
//! the cursor a gold cap gliding from key to key with the legend dark on it.

use super::super::kit::icons::Icon;
use super::super::kit::theme::{col, radius, size};
use super::super::*;
use crate::kbd_fallback::{Act, Geometry, Key, Page, Shift, FIELD_LINES, FIELD_LINE_H};

/// One frame of the keyboard, as `kbd_fallback::run` hands it over.
pub(crate) struct OwnKeyboardView<'a> {
    pub header: &'a str,
    pub guide: &'a str,
    pub text: &'a [char],
    pub caret: usize,
    pub caret_on: bool,
    pub password: bool,
    pub max_chars: usize,
    pub rows: &'a [std::vec::Vec<Key>],
    pub geo: &'a Geometry,
    pub focus: (usize, usize),
    pub shift: Shift,
    /// The letters come out as capitals (shift on, on a letters page).
    pub capitals: bool,
    pub digits: bool,
    /// The key pressed a moment ago, lit for a tenth of a second.
    pub flash: Option<(usize, usize)>,
    /// The keyboard's first frame: the cursor starts on its key instead of
    /// gliding in from wherever the last keyboard left it.
    pub snap: bool,
}

const GLIDE_KEY_OWN_KBD: u32 = 63;
/// A letter's cap, and the controls editor's lip under every cap.
const FACE: u32 = 0xFF_22_32_4F;
const LIP: u32 = 0xFF_0E_17_2A;
/// The keys that do something else than type: shift, erase, the pages, the
/// space bar, cancel.
const FACE_FN: u32 = 0xFF_2C_3D_61;
/// Shift while it holds, and a key in the instant it is pressed.
const FACE_ON: u32 = 0xFF_44_5E_94;
/// Validate: green, as what worked elsewhere (`col::OK`), darker for a cap.
const FACE_OK: u32 = 0xFF_23_6B_4E;
const ON_INK: u32 = 0xFF_1A_14_05;
/// A character's legend: larger than the words on the other keys.
const CHAR_PX: f32 = 24.0;
const ICON_PX: f32 = 26.0;
const TEXT_PX: f32 = 20.0;

impl SwitchRenderBackend {
    /// The whole keyboard, on the launcher's page colour or over the game's
    /// kept picture, dimmed (`in_game`).
    pub fn draw_own_keyboard(&mut self, v: &OwnKeyboardView, in_game: bool) {
        let u = crate::loc_ui::ui();
        self.clear_ui_transform();
        if in_game {
            self.frozen_frame_begin();
            self.fill_screen_dim(0xE8_0A_10_1E);
        } else {
            self.library_clear();
        }
        let (vw, vh) = self.screen_size();
        let m = v.geo.margin;

        // ── Title, and why this keyboard ─────────────────────────────────
        if !v.header.is_empty() {
            let t = self.kit_fit(v.header, size::TITLE, vw - 2.0 * m);
            self.kit_text_mid(m, 46.0, size::TITLE, &t, col::TEXT);
        }
        self.kit_icon(m, 80.0, 16.0, Icon::Info, col::TEXT3);
        let note = self.kit_fit(u.ownkbd_notice, size::LABEL, vw - 2.0 * m - 26.0);
        self.kit_text_mid(m + 26.0, 80.0, size::LABEL, &note, col::TEXT3);

        self.own_kbd_field(v);

        // ── The keys ─────────────────────────────────────────────────────
        for (r, row) in v.rows.iter().enumerate() {
            for (c, key) in row.iter().enumerate() {
                let Some(&(kx, ky, kw, kh)) = v.geo.keys.get(r).and_then(|g| g.get(c)) else { continue };
                let rr = (kh * 0.18).min(9.0);
                let face = if v.flash == Some((r, c)) {
                    FACE_ON
                } else {
                    match key.act {
                        Act::Char(_) => FACE,
                        Act::Ok => FACE_OK,
                        Act::Shift if v.shift != Shift::Off => FACE_ON,
                        _ => FACE_FN,
                    }
                };
                let ink = match key.act {
                    Act::Char(_) | Act::Ok => col::TEXT,
                    Act::Shift if v.shift != Shift::Off => col::TEXT,
                    _ => col::TEXT2,
                };
                self.kit_rrect(kx, ky + 2.0, kw, kh, rr, LIP);
                self.kit_rrect(kx, ky, kw, kh - 2.0, rr, face);
                self.own_kbd_legend(kx, ky, kw, kh - 2.0, key.act, v, ink);
            }
        }

        // The cursor: a gold cap gliding on its centre.
        let (r, c) = v.focus;
        if let (Some(key), Some(&(kx, ky, kw, kh))) =
            (v.rows.get(r).and_then(|g| g.get(c)), v.geo.keys.get(r).and_then(|g| g.get(c)))
        {
            let now = unsafe { ruffle_tick_now() };
            if v.snap {
                // Another slot first, so the next call starts on the key.
                let _ = eased_list_x(0.0, 0, now);
                let _ = eased_list_y(0.0, 0, now);
            }
            let ecx = eased_list_x(kx + kw * 0.5, GLIDE_KEY_OWN_KBD, now);
            let ecy = eased_list_y(ky + kh * 0.5, GLIDE_KEY_OWN_KBD, now);
            let rr = (kh * 0.18).min(9.0);
            let (cx0, cy0) = (ecx - kw * 0.5, ecy - kh * 0.5);
            self.kit_rrect(cx0, cy0, kw, kh - 2.0, rr, col::GOLD);
            self.own_kbd_legend(cx0, cy0, kw, kh - 2.0, key.act, v, ON_INK);
        }

        // ── Hints ────────────────────────────────────────────────────────
        let mut hints: std::vec::Vec<HintItem> = std::vec![(&[Btn::A], u.ownkbd_type), (&[Btn::B], u.ownkbd_erase)];
        if !v.digits {
            hints.push((&[Btn::Y], u.ownkbd_space));
        }
        hints.push((&[Btn::L, Btn::R], u.ownkbd_caret));
        hints.push((&[Btn::Plus], u.validate));
        hints.push((&[Btn::Minus], u.cancel));
        self.kit_hints_right(vw - m, vh - 30.0, &hints);

        unsafe {
            glUseProgram(0);
            glBindVertexArray(0);
        }
        self.gl_state.invalidate();
    }

    /// The text box: the text wrapped on up to `FIELD_LINES` lines, the ones
    /// around the caret; the guide while it is empty; the count against the
    /// most it takes.
    fn own_kbd_field(&mut self, v: &OwnKeyboardView) {
        let (fx, fy, fw, fh) = v.geo.field;
        self.kit_shape(fx, fy, fw, fh, radius::ROW, col::TILE, 1.0, col::PANEL_LINE, 0.0);
        let pad = 18.0;
        let px = TEXT_PX;
        let counter = if v.max_chars > 0 { std::format!("{}/{}", v.text.len(), v.max_chars) } else { std::string::String::new() };
        let counter_w = if counter.is_empty() { 0.0 } else { self.kit_measure(&counter, size::CAPTION) + 16.0 };
        let inner_w = fw - 2.0 * pad - counter_w;
        let shown: std::vec::Vec<char> = if v.password { std::vec!['\u{2022}'; v.text.len()] } else { v.text.to_vec() };
        let lines = self.own_kbd_wrap(&shown, px, inner_w);
        let caret = v.caret.min(shown.len());
        let caret_line = lines.iter().rposition(|&(s, _)| s <= caret).unwrap_or(0);
        let first = caret_line.saturating_sub(FIELD_LINES - 1);
        let line_cy = |i: usize| fy + 12.0 + FIELD_LINE_H * ((i - first) as f32 + 0.5);
        if shown.is_empty() && !v.guide.is_empty() {
            let g = self.kit_fit(v.guide, px, inner_w - 8.0);
            self.kit_text_mid(fx + pad + 6.0, line_cy(first), px, &g, col::TEXT3);
        }
        for (i, &(s, e)) in lines.iter().enumerate().skip(first).take(FIELD_LINES) {
            let cy = line_cy(i);
            if e > s {
                let t: std::string::String = shown[s..e].iter().filter(|&&c| c != '\n').collect();
                self.kit_text_mid(fx + pad, cy, px, &t, col::TEXT);
            }
            if i == caret_line && v.caret_on {
                let pre: std::string::String = shown[s..caret.max(s).min(e)].iter().collect();
                let cx = (fx + pad + self.kit_measure(&pre, px)).round();
                self.kit_rrect(cx, cy - 13.0, 2.0, 26.0, 1.0, col::GOLD);
            }
        }
        if !counter.is_empty() {
            let full = v.max_chars > 0 && v.text.len() >= v.max_chars;
            let w = self.kit_measure(&counter, size::CAPTION);
            self.kit_text_mid(fx + fw - pad - w, fy + fh - 16.0, size::CAPTION, &counter, if full { col::GOLD } else { col::TEXT3 });
        }
    }

    /// Lines of `text` no wider than `max_w`, as (start, end) indices: broken
    /// after the last space that fits, or inside a word longer than a line,
    /// and at every new line (left out of both lines). Always one line at
    /// least, so an empty text still has a caret.
    fn own_kbd_wrap(&mut self, text: &[char], px: f32, max_w: f32) -> std::vec::Vec<(usize, usize)> {
        let mut lines = std::vec::Vec::new();
        let mut buf = [0u8; 4];
        let (mut start, mut w, mut i) = (0usize, 0.0f32, 0usize);
        let mut last_space: Option<usize> = None;
        while i < text.len() {
            let c = text[i];
            if c == '\n' {
                lines.push((start, i));
                start = i + 1;
                w = 0.0;
                last_space = None;
                i += 1;
                continue;
            }
            let cw = self.kit_measure(c.encode_utf8(&mut buf), px);
            if w + cw > max_w && i > start {
                match last_space {
                    Some(sp) if sp >= start => {
                        lines.push((start, sp + 1));
                        start = sp + 1;
                    }
                    _ => {
                        lines.push((start, i));
                        start = i;
                    }
                }
                last_space = None;
                w = 0.0;
                for &k in &text[start..i] {
                    w += self.kit_measure(k.encode_utf8(&mut buf), px);
                }
                continue;
            }
            if c == ' ' {
                last_space = Some(i);
            }
            w += cw;
            i += 1;
        }
        lines.push((start, text.len()));
        lines
    }

    /// What a key shows, centred in its cap.
    #[allow(clippy::too_many_arguments)]
    fn own_kbd_legend(&mut self, x: f32, y: f32, w: f32, h: f32, act: Act, v: &OwnKeyboardView, ink: u32) {
        let u = crate::loc_ui::ui();
        let cy = y + h * 0.5;
        let icon = |s: &mut Self, i: Icon| {
            s.kit_icon((x + (w - ICON_PX) * 0.5).round(), cy, ICON_PX, i, ink);
        };
        let word = |s: &mut Self, t: &str, px: f32| {
            let t = s.kit_fit(t, px, w - 10.0);
            let tw = s.kit_measure(&t, px);
            s.kit_text_mid((x + (w - tw) * 0.5).round(), cy, px, &t, ink);
        };
        match act {
            Act::Char(c) => {
                let c = if v.capitals && c.is_alphabetic() { crate::kbd_fallback::upper(c) } else { c };
                let mut buf = [0u8; 4];
                word(self, c.encode_utf8(&mut buf), CHAR_PX);
            }
            Act::Shift => icon(self, if v.shift == Shift::Lock { Icon::CapsLock } else { Icon::Shift }),
            Act::Back => icon(self, Icon::Backspace),
            Act::Enter => icon(self, Icon::Enter),
            Act::Space => word(self, u.ownkbd_space, size::BODY),
            Act::To(p) => {
                let label = match p {
                    Page::Symbols => "?123",
                    Page::Accents => "\u{e0}\u{e9}",
                    Page::Cyrillic => "\u{430}\u{431}\u{432}",
                    Page::Latin | Page::Digits => "abc",
                };
                word(self, label, size::BODY + 1.0);
            }
            Act::Ok => word(self, u.validate, size::BODY),
            Act::Cancel => word(self, u.cancel, size::BODY),
        }
    }
}
