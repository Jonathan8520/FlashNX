// A USB keyboard and mouse (issue #154). See usb_input.h; the keys are turned
// into Flash's on the Rust side (rust/src/usb_keys.rs).

#include "usb_input.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "ruffle_bridge.h"

extern "C" {
void ruffle_usb_key(int usage, bool down, uint32_t mods);
void ruffle_usb_set_layout(int layout);
void ruffle_handle_mouse_move(int x, int y);
void ruffle_handle_mouse_button(bool down);
void ruffle_handle_mouse_right(bool down);
void ruffle_handle_mouse_middle(bool down);
void ruffle_handle_mouse_wheel(int notches);
uint64_t ruffle_frame_interval_us(void);
}

namespace {

// The console keeps 17 samples of each device.
constexpr size_t HISTORY = 16;

// The modifier keys' usage codes, Left Control to Right GUI.
constexpr int MOD_FIRST = 0xE0;
constexpr int MOD_LAST = 0xE7;

inline bool key_bit(const u64* w, int k) { return (w[k >> 6] >> (k & 63)) & 1; }
inline void key_set(u64* w, int k) { w[k >> 6] |= 1ULL << (k & 63); }
inline void key_clear(u64* w, int k) { w[k >> 6] &= ~(1ULL << (k & 63)); }

// The keyboard, as last read.
u64 s_kbd_sampling = 0;
u64 s_kbd_prev[4] = {};
// The keys the game was told are down, the ones of them already let go on the
// board whose release waits for the game's frame, and when each went down.
u64 s_game_down[4] = {};
u64 s_game_wait[4] = {};
u64 s_down_at[256] = {};
// Menu buttons pressed and let go between two reads: let go on the next one.
u64 s_menu_tap = 0;

// The mouse, as last read, and the game's side of its buttons (as the keys).
u64 s_mouse_sampling = 0;
u32 s_mouse_prev = 0;
u32 s_mouse_game = 0;
u32 s_mouse_wait = 0;
u64 s_mouse_down_at[3] = {};
// The next read only takes where the mouse stands: what it did meanwhile (in
// the pause, in the launcher) was not the game's.
bool s_mouse_rebase = true;
bool s_mouse_seen = false;
bool s_wheel_logged = false;

// What a sample holds: its keys, with the modifiers the console reports only
// as flags added as their keys, and the modifiers for the Rust side.
u32 sample_keys(const HidKeyboardState& s, u64 out[4]) {
    for (int i = 0; i < 4; ++i) out[i] = s.keys[i];
    // Codes 0 to 3 are "no key" and the board's error reports.
    out[0] &= ~0xFULL;
    const u64 m = s.modifiers;
    auto fold = [&](u64 flag, int a, int b) {
        if ((m & flag) && !key_bit(out, a) && (b < 0 || !key_bit(out, b))) key_set(out, a);
    };
    fold(HidKeyboardModifier_Control, 0xE0, 0xE4);
    fold(HidKeyboardModifier_Shift, 0xE1, 0xE5);
    fold(HidKeyboardModifier_LeftAlt, 0xE2, -1);
    fold(HidKeyboardModifier_RightAlt, 0xE6, -1);
    fold(HidKeyboardModifier_Gui, 0xE3, 0xE7);
    u32 mods = (u32)(m & (HidKeyboardModifier_CapsLock | HidKeyboardModifier_ScrollLock |
                          HidKeyboardModifier_NumLock));
    if (key_bit(out, 0xE0) || key_bit(out, 0xE4)) mods |= HidKeyboardModifier_Control;
    if (key_bit(out, 0xE1) || key_bit(out, 0xE5)) mods |= HidKeyboardModifier_Shift;
    if (key_bit(out, 0xE2)) mods |= HidKeyboardModifier_LeftAlt;
    if (key_bit(out, 0xE6)) mods |= HidKeyboardModifier_RightAlt;
    if (key_bit(out, 0xE3) || key_bit(out, 0xE7)) mods |= HidKeyboardModifier_Gui;
    return mods;
}

// A read after this long without one (the console's keyboard, HOME, a game
// loading) takes the latest sample only: what was typed meanwhile went to
// something else, and replayed it would press Enter in a menu with the Enter
// that closed the console's keyboard.
bool long_gap(u64* last_read, u64 now) {
    const bool gap = *last_read != 0 && now - *last_read > armGetSystemTickFreq() / 2;
    *last_read = now;
    return gap;
}
u64 s_kbd_last_read = 0;
u64 s_mouse_last_read = 0;

// Each sample the console took since the last read, oldest first, with the
// keys of the sample before it (`s_kbd_prev` until `f` returns).
template <typename F>
void for_each_new_sample(F&& f) {
    HidKeyboardState st[HISTORY];
    size_t n = hidGetKeyboardStates(st, HISTORY);
    const bool gap = long_gap(&s_kbd_last_read, armGetSystemTick());
    if (n == 0) return;
    if (gap) n = 1;
    // The count starts again (after a sleep): take the history as new.
    if (st[0].sampling_number < s_kbd_sampling) s_kbd_sampling = 0;
    for (size_t i = n; i-- > 0;) {
        if (st[i].sampling_number <= s_kbd_sampling) continue;
        s_kbd_sampling = st[i].sampling_number;
        u64 cur[4];
        const u32 mods = sample_keys(st[i], cur);
        if (std::memcmp(cur, s_kbd_prev, sizeof(cur)) != 0) f(cur, mods);
        std::memcpy(s_kbd_prev, cur, sizeof(cur));
    }
}

// One frame of the game: how long a key stays down at least.
u64 min_hold_ticks() {
    u64 us = ruffle_frame_interval_us();
    if (us < 16667) us = 16667;
    if (us > 200000) us = 200000;
    return us * armGetSystemTickFreq() / 1000000ULL;
}

void game_key_up(int k) {
    ruffle_usb_key(k, false, 0);
    key_clear(s_game_down, k);
    key_clear(s_game_wait, k);
}

void game_key_down(int k, u32 mods, u64 now) {
    // Pressed again while its last release still waited: that one goes first.
    if (key_bit(s_game_wait, k)) game_key_up(k);
    if (key_bit(s_game_down, k)) return;
    ruffle_usb_key(k, true, mods);
    key_set(s_game_down, k);
    s_down_at[k] = now;
}

void game_key_let_go(int k, u64 now, u64 hold) {
    if (!key_bit(s_game_down, k)) return;
    if (now - s_down_at[k] < hold) {
        key_set(s_game_wait, k);
        return;
    }
    game_key_up(k);
}

constexpr u32 MOUSE_BUTTONS = HidMouseButton_Left | HidMouseButton_Right | HidMouseButton_Middle;

void mouse_send(int i, bool down) {
    if (i == 0) ruffle_handle_mouse_button(down);
    else if (i == 1) ruffle_handle_mouse_right(down);
    else ruffle_handle_mouse_middle(down);
}

void mouse_up(int i) {
    mouse_send(i, false);
    s_mouse_game &= ~(1u << i);
    s_mouse_wait &= ~(1u << i);
}

// The menu buttons a set of keys presses.
u64 menu_bits(const u64* k) {
    u64 b = 0;
    if (key_bit(k, 0x52)) b |= HidNpadButton_Up;
    if (key_bit(k, 0x51)) b |= HidNpadButton_Down;
    if (key_bit(k, 0x50)) b |= HidNpadButton_Left;
    if (key_bit(k, 0x4F)) b |= HidNpadButton_Right;
    if (key_bit(k, 0x28) || key_bit(k, 0x58)) b |= HidNpadButton_A;  // Enter, keypad Enter
    if (key_bit(k, 0x29) || key_bit(k, 0x2A)) b |= HidNpadButton_B;  // Escape, Backspace
    return b;
}

void mouse_rebase_now() {
    HidMouseState st[1];
    if (hidGetMouseStates(st, 1) == 0) return;
    s_mouse_sampling = st[0].sampling_number;
    s_mouse_prev = (st[0].attributes & HidMouseAttribute_IsConnected) ? (st[0].buttons & MOUSE_BUTTONS) : 0;
    s_mouse_rebase = false;
    // A button the game holds that was let go meanwhile is let go for it.
    for (int i = 0; i < 3; ++i) {
        if ((s_mouse_game & (1u << i)) && !(s_mouse_prev & (1u << i))) mouse_up(i);
    }
}

}  // namespace

void usb_input_init(void) {
    hidInitializeKeyboard();
    hidInitializeMouse();
    int layout = SetKeyboardLayout_EnglishUs;
    if (R_SUCCEEDED(setsysInitialize())) {
        SetKeyboardLayout l;
        if (R_SUCCEEDED(setsysGetKeyboardLayout(&l))) layout = (int)l;
        setsysExit();
    }
    ruffle_usb_set_layout(layout);
    // What is held or was done before FlashNX started is not news.
    HidKeyboardState st[1];
    if (hidGetKeyboardStates(st, 1) > 0) {
        s_kbd_sampling = st[0].sampling_number;
        sample_keys(st[0], s_kbd_prev);
    }
    mouse_rebase_now();
    std::printf("usb: keyboard and mouse read, keyboard layout %d\n", layout);
    std::fflush(stdout);
}

void usb_game_begin(void) {
    std::memset(s_game_down, 0, sizeof(s_game_down));
    std::memset(s_game_wait, 0, sizeof(s_game_wait));
    s_mouse_game = 0;
    s_mouse_wait = 0;
    s_mouse_rebase = true;
}

void usb_game_keyboard(void) {
    const u64 now = armGetSystemTick();
    const u64 hold = min_hold_ticks();
    // Releases whose frame has come.
    for (int w = 0; w < 4; ++w) {
        u64 bits = s_game_wait[w];
        while (bits) {
            const int k = w * 64 + __builtin_ctzll(bits);
            bits &= bits - 1;
            if (now - s_down_at[k] >= hold) game_key_up(k);
        }
    }
    for_each_new_sample([&](const u64* cur, u32 mods) {
        // Presses: the modifiers first, so Shift is down before the letter
        // of the same sample. Releases: the other keys first.
        for (int k = MOD_FIRST; k <= MOD_LAST; ++k) {
            if (key_bit(cur, k) && !key_bit(s_kbd_prev, k)) game_key_down(k, mods, now);
        }
        for (int w = 0; w < 4; ++w) {
            u64 pressed = cur[w] & ~s_kbd_prev[w];
            u64 released = ~cur[w] & s_kbd_prev[w];
            if (w == 3) {
                const u64 modmask = 0xFFULL << (MOD_FIRST - 192);
                pressed &= ~modmask;
                released &= ~modmask;
            }
            while (pressed) {
                const int k = w * 64 + __builtin_ctzll(pressed);
                pressed &= pressed - 1;
                game_key_down(k, mods, now);
            }
            while (released) {
                const int k = w * 64 + __builtin_ctzll(released);
                released &= released - 1;
                game_key_let_go(k, now, hold);
            }
        }
        for (int k = MOD_FIRST; k <= MOD_LAST; ++k) {
            if (!key_bit(cur, k) && key_bit(s_kbd_prev, k)) game_key_let_go(k, now, hold);
        }
    });
}

bool usb_game_mouse(float* x, float* y, float w, float h) {
    const u64 now = armGetSystemTick();
    if (long_gap(&s_mouse_last_read, now) || s_mouse_rebase) {
        mouse_rebase_now();
        return false;
    }
    const u64 hold = min_hold_ticks();
    for (int i = 0; i < 3; ++i) {
        if ((s_mouse_wait & (1u << i)) && now - s_mouse_down_at[i] >= hold) mouse_up(i);
    }
    HidMouseState st[HISTORY];
    const size_t n = hidGetMouseStates(st, HISTORY);
    if (n == 0) return false;
    if (st[0].sampling_number < s_mouse_sampling) s_mouse_sampling = 0;
    bool moved = false;
    bool moved_unsent = false;
    int wheel = 0;
    for (size_t i = n; i-- > 0;) {
        const HidMouseState& m = st[i];
        if (m.sampling_number <= s_mouse_sampling) continue;
        s_mouse_sampling = m.sampling_number;
        const bool connected = (m.attributes & HidMouseAttribute_IsConnected) != 0;
        const u32 b = connected ? (m.buttons & MOUSE_BUTTONS) : 0;
        if (connected && (m.delta_x != 0 || m.delta_y != 0)) {
            *x += (float)m.delta_x;
            *y += (float)m.delta_y;
            if (*x < 0) *x = 0;
            if (*y < 0) *y = 0;
            if (*x > w - 1) *x = w - 1;
            if (*y > h - 1) *y = h - 1;
            moved = true;
            moved_unsent = true;
            if (!s_mouse_seen) {
                s_mouse_seen = true;
                std::printf("usb: mouse in use\n");
                std::fflush(stdout);
            }
        }
        // The wheel: RetroArch reads `wheel_delta_y`; the console's own
        // autopilot (hid:dbg) has a single wheel field. Whichever of the two
        // holds the turn of the wheel is taken.
        if (connected) {
            if (!s_wheel_logged && (m.wheel_delta_x != 0 || m.wheel_delta_y != 0)) {
                s_wheel_logged = true;
                std::printf("usb: mouse wheel, first reading x %d y %d\n", m.wheel_delta_x, m.wheel_delta_y);
                std::fflush(stdout);
            }
            wheel += (m.wheel_delta_y != 0) ? m.wheel_delta_y : m.wheel_delta_x;
        }
        if (b != s_mouse_prev) {
            // The click lands where the pointer is now.
            if (moved_unsent) {
                ruffle_handle_mouse_move((int)*x, (int)*y);
                moved_unsent = false;
            }
            for (int bi = 0; bi < 3; ++bi) {
                const u32 bit = 1u << bi;
                if ((b & bit) && !(s_mouse_prev & bit)) {
                    if (s_mouse_wait & bit) mouse_up(bi);
                    if (!(s_mouse_game & bit)) {
                        mouse_send(bi, true);
                        s_mouse_game |= bit;
                        s_mouse_down_at[bi] = now;
                    }
                } else if (!(b & bit) && (s_mouse_prev & bit) && (s_mouse_game & bit)) {
                    if (now - s_mouse_down_at[bi] < hold) s_mouse_wait |= bit;
                    else mouse_up(bi);
                }
            }
            s_mouse_prev = b;
        }
    }
    if (wheel != 0) {
        // One notch is one line; a wheel that counts in 120ths (as Windows
        // does) is brought back to notches.
        int notches = (std::abs(wheel) >= 120) ? wheel / 120 : wheel;
        ruffle_handle_mouse_wheel(notches);
    }
    return moved;
}

void usb_game_release(void) {
    for (int w = 0; w < 4; ++w) {
        u64 bits = s_game_down[w];
        while (bits) {
            const int k = w * 64 + __builtin_ctzll(bits);
            bits &= bits - 1;
            game_key_up(k);
        }
    }
    for (int i = 0; i < 3; ++i) {
        if (s_mouse_game & (1u << i)) mouse_up(i);
    }
    s_mouse_rebase = true;
}

void usb_menu_buttons(u64* held, u64* down, u64* up) {
    const u64 before = menu_bits(s_kbd_prev) | s_menu_tap;
    u64 pressed = 0;
    for_each_new_sample([&](const u64* cur, u32) {
        pressed |= menu_bits(cur) & ~menu_bits(s_kbd_prev);
    });
    const u64 now_bits = menu_bits(s_kbd_prev);
    // Pressed and let go between two reads: held this frame, let go the next.
    const u64 taps = pressed & ~now_bits;
    const u64 kbd_held = now_bits | taps;
    const u64 kbd_up = before & ~kbd_held;
    s_menu_tap = taps;
    // Not a second press, nor a release, of a button the controller holds.
    const u64 pad_held = *held;
    *down |= pressed & ~pad_held;
    *up |= kbd_up & ~pad_held;
    *held |= kbd_held;
}
