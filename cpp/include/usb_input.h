#pragma once
#include <switch.h>

// A USB keyboard and mouse (issue #154), plugged into the dock or into an
// adapter in handheld mode. A Switch 1 takes no Bluetooth keyboard or mouse.
//
// In the game the keyboard is the game's keyboard, every key as it is (the
// controls editor does not see it), and the mouse moves the same cursor as the
// sticks and clicks with its three buttons; its wheel is the game's wheel. In
// the launcher and the pause the arrows, Enter and Escape move, take and go
// back, as the d-pad, A and B do. Nothing to set: what is plugged in works.
//
// Both are read from the console's history of samples, not only the latest
// one, so a key tapped between two frames of a slow game is not lost, and a
// key let go less than one frame of the game after it went down is let go a
// frame later, so a game that reads its keys once a frame still sees it.

// Once, at start: the console's keyboard language (System Settings), and where
// the history of both devices stands now.
void usb_input_init(void);

// A game starts (or restarts, or its page loads another movie): nothing is
// held for it, and the mouse starts again from where it is.
void usb_game_begin(void);

// Each frame of the game: the keyboard's keys to the game.
void usb_game_keyboard(void);

// Each frame of the game: the mouse moves `*x`, `*y` (the cursor, in the
// game's screen space, kept inside `w` x `h`) and clicks there. Returns
// whether it moved the cursor.
bool usb_game_mouse(float* x, float* y, float w, float h);

// The pause opens: the game lets go of every key and button the keyboard and
// mouse held for it.
void usb_game_release(void);

// A frame of a menu (the launcher, the pause): the keyboard's arrows, Enter,
// Escape and Backspace merged into the controller's buttons as the d-pad, A
// and B.
void usb_menu_buttons(u64* held, u64* down, u64* up);
