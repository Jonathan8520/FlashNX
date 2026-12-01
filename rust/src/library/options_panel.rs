//! A game's options in the launcher, and everything opened from them.
//!
//! The panel the mockup draws (Options.dc.html): at the right edge, over the
//! library dimmed behind it, the game's cover and name on top, then the rows
//! in titled groups. First the game in the library (favourite, cover, folders,
//! name, HOME icon), then the game as it plays, in the pause's own order and
//! words: Touches et curseur, Écran, Overclock (what the pause changes, here
//! before the game is even launched: a portrait game can be turned before its
//! first run), and the delete row last, on its own.
//!
//! A row with a chevron opens its page BESIDE the panel, which folds to a rail
//! at the right edge (`kit_cascade_on`, the in-game pause does the same from
//! the left): Touches et curseur, the shared profiles and their previews,
//! Écran, the folders. The path stays on screen and B goes back the way A
//! came. Only the questions (delete this game? this profile? empty this
//! folder?) and the cover picker sit on top, centred.

use super::*;
use crate::backend::render::{
    screen_own_bits, ui_col, Btn, HintItem, Icon, Row, ScreenDoor, ScreenView, Sheet, Side, OPTIONS_CHILD_W,
    OPTIONS_W, SCREEN_ITEMS,
};

/// The rows of the game options, in order. Matched by name, never by index:
/// `opt_row` finds where a row sits, so adding one moves nothing else.
///
/// The game rows are the pause's, in its order (Jonathan: "le modal oncover
/// pourquoi tu ne rajoutes pas en sous menu comme on fait dans modal ingame ?
/// genre Ecran>"): Touches et curseur and Écran open their pages beside the
/// panel, the overclock stays a choice on it. The picture's six settings used
/// to be listed here inline, under Image, which made the panel fourteen rows
/// deep and a second copy of the pause's ÉCRAN page.
pub(crate) const OPTIONS_ENTRIES: &[&str] = &[
    "FAVORI", "JAQUETTE", "DOSSIER", "RENOMMER", "RACCOURCI",
    "TOUCHES", "ECRAN", "OVERCLOCK",
    "SAUVEGARDE", "SUPPRIMER",
];

/// Where row `key` of `OPTIONS_ENTRIES` sits (0 if it is not there).
pub(crate) fn opt_row(key: &str) -> usize {
    OPTIONS_ENTRIES.iter().position(|k| *k == key).unwrap_or(0)
}

/// A game's picture and performance settings, and whether it has a HOME
/// icon, as its options and their Écran page show them.
#[derive(Clone, Copy)]
pub(crate) struct GamePrefs {
    pub display: u8,
    pub rotation: u8,
    pub zoom: u16,
    pub pixels: u8,
    pub filter: u8,
    pub power: u8,
    pub aa: u8,
    pub fps: u8,
    pub home_icon: bool,
    /// The settings this game has a value of its own for (the `.prefs` keys);
    /// the others follow the global default from Réglages.
    pub own: u8,
}

/// Bits of `GamePrefs::own`, and the `.prefs` keys behind each setting row:
/// the overclock on the panel, every row of its Écran page. Eight: all the
/// bits `own` has.
const OWN_KEYS: [(&str, &[&str]); 8] = [
    ("AFFICHAGE", &["display"]),
    ("ROTATION", &["rot"]),
    ("ZOOM", &["zoom", "panx", "pany"]),
    ("PIXELS", &["pixels"]),
    ("FILTRE", &["filter"]),
    ("OVERCLOCK", &["power"]),
    ("FPS", &["fps"]),
    ("AA", &["aa"]),
];

fn own_bit(key: &str) -> u8 {
    OWN_KEYS.iter().position(|(k, _)| *k == key).map_or(0, |i| 1 << i)
}

/// The last game's settings, keyed by its path. Each of them is a read of the
/// game's `.prefs` on the card and the HOME icon an IPC round trip through ns:
/// asked every frame, that was eight SD reads and a title listing sixty times
/// a second while the panel was open.
///
/// Forgotten after every write from the panel, and wherever they can change
/// behind it: when + opens the panel, back from a game (the pause writes the
/// game's own values), and when Réglages writes a default the game may
/// follow. Kept across those, the panel showed the settings from before and
/// "par défaut" on a setting the pause had just given the game, with an X
/// that did nothing.
static GAME_PREFS: Mutex<Option<(std::string::String, GamePrefs)>> = Mutex::new(None);

pub(crate) fn game_prefs(basename: &str, path: &str) -> GamePrefs {
    if let Ok(g) = GAME_PREFS.lock() {
        if let Some((k, p)) = g.as_ref() {
            if k == path {
                return *p;
            }
        }
    }
    let p = GamePrefs {
        display: keymap::display_mode_for(basename),
        rotation: keymap::rotation_for(basename),
        zoom: keymap::zoom_for(basename),
        pixels: keymap::pixel_filter_for(basename),
        filter: keymap::screen_filter_for(basename),
        power: keymap::power_mode_for(basename),
        aa: keymap::antialias_for(basename),
        fps: keymap::fps_counter_for(basename),
        home_icon: shortcut_here(path),
        own: {
            let keys = keymap::pref_keys(basename);
            OWN_KEYS
                .iter()
                .enumerate()
                .filter(|(_, (_, ks))| keys.iter().any(|k| k == ks[0]))
                .fold(0u8, |m, (i, _)| m | 1 << i)
        },
    };
    if let Ok(mut g) = GAME_PREFS.lock() {
        *g = Some((path.to_string(), p));
    }
    p
}

/// Read the settings again on the next frame (one of them just changed).
pub(crate) fn game_prefs_forget() {
    if let Ok(mut g) = GAME_PREFS.lock() {
        *g = None;
    }
}

/// The overclock's three settings in the order its row shows them.
const POWER_ORDER: [u8; 3] = [0, keymap::POWER_AUTO, 1];

/// `p` as the row of setting `key` shows it while A has it armed: at `v`,
/// where Left / Right have moved it, not yet written (what A would keep).
fn show_armed(p: &mut GamePrefs, key: &str, v: u16) {
    let i = v.min(u8::MAX as u16) as u8;
    match key {
        "AFFICHAGE" => p.display = i,
        "ROTATION" => p.rotation = i,
        "ZOOM" => p.zoom = v,
        "PIXELS" => p.pixels = i,
        "FILTRE" => p.filter = i,
        "OVERCLOCK" => p.power = POWER_ORDER[(i as usize).min(POWER_ORDER.len() - 1)],
        _ => {}
    }
}

/// Whether the game has a value of its own for setting `key` (else it
/// follows the default set in Réglages, and its row says so).
fn has_own(p: &GamePrefs, key: &str) -> bool {
    p.own & own_bit(key) != 0
}

/// The value of setting `key` as its row steps it: an index into its options,
/// or the zoom's percentage.
pub(crate) fn options_value(s: &State, game_idx: usize, key: &str) -> u16 {
    let Some(e) = s.entries.get(game_idx) else { return 0 };
    let p = game_prefs(&e.basename, &e.path);
    match key {
        "AFFICHAGE" => p.display as u16,
        "ROTATION" => p.rotation as u16,
        "ZOOM" => p.zoom,
        "PIXELS" => p.pixels as u16,
        "FILTRE" => p.filter as u16,
        "OVERCLOCK" => POWER_ORDER.iter().position(|m| *m == p.power).unwrap_or(0) as u16,
        _ => 0,
    }
}

/// One step `dir` along setting `key` from `cur`, stopping at the ends: the
/// next option, or the next zoom preset (`loc::zoom_preset_step`), as
/// Réglages › Jeu par défaut steps the zoom every game starts at. The free
/// percentage is the pause's framing mode, with the picture on screen.
pub(crate) fn options_next(key: &str, cur: u16, dir: i32) -> u16 {
    let n = match key {
        "AFFICHAGE" => keymap::DISPLAY_MODE_COUNT,
        "ROTATION" => keymap::ROTATION_COUNT,
        "PIXELS" => keymap::PIXEL_FILTER_COUNT,
        "FILTRE" => keymap::SCREEN_FILTER_COUNT,
        "OVERCLOCK" => POWER_ORDER.len() as u8,
        "ZOOM" => return crate::loc::zoom_preset_step(cur, dir),
        _ => return cur,
    };
    armed_step(cur, n as u16, dir)
}

/// Write setting `key` of the game at `game_idx`, its armed value kept: the
/// game has a value of its own for it from now on.
pub(crate) fn options_write(s: &mut State, game_idx: usize, key: &str, v: u16) {
    let Some(e) = s.entries.get(game_idx) else { return };
    let b = e.basename.clone();
    let i = v.min(u8::MAX as u16) as u8;
    match key {
        "AFFICHAGE" => keymap::set_display_mode_for(&b, i),
        "ROTATION" => keymap::set_rotation_for(&b, i),
        "ZOOM" => keymap::set_zoom_for(&b, v),
        "PIXELS" => keymap::set_pixel_filter_for(&b, i),
        "FILTRE" => keymap::set_screen_filter_for(&b, i),
        "OVERCLOCK" => keymap::set_power_mode_for(&b, POWER_ORDER[(i as usize).min(POWER_ORDER.len() - 1)]),
        _ => return,
    }
    game_prefs_forget();
}

/// A tap on option `part` of setting `key`'s choice (the overclock on the
/// panel, a row of its Écran page): set at once and written, with no arming
/// (input rule 6). The option already in force changes nothing.
pub(crate) fn options_tap(s: &mut State, game_idx: usize, key: &str, part: usize) {
    let v = part.min(u8::MAX as usize) as u16;
    if v != options_value(s, game_idx, key) {
        options_write(s, game_idx, key, v);
        crate::sfx::value_changed();
    }
}

/// A on the counter's switch (on the Écran page): flipped and written.
pub(crate) fn options_toggle_fps(s: &mut State, game_idx: usize) {
    let Some(e) = s.entries.get(game_idx) else { return };
    let (b, path) = (e.basename.clone(), e.path.clone());
    let on = game_prefs(&b, &path).fps == 1;
    keymap::set_fps_counter_for(&b, (!on) as u8);
    game_prefs_forget();
    crate::sfx::value_changed();
}

/// A on the antialiasing switch (on the Écran page, #148): flipped and written.
pub(crate) fn options_toggle_aa(s: &mut State, game_idx: usize) {
    let Some(e) = s.entries.get(game_idx) else { return };
    let (b, path) = (e.basename.clone(), e.path.clone());
    let on = game_prefs(&b, &path).aa == 1;
    keymap::set_antialias_for(&b, (!on) as u8);
    game_prefs_forget();
    crate::sfx::value_changed();
}

/// X on a setting row: the game drops its own value and follows the global
/// default again. Returns whether there was one to drop.
pub(crate) fn options_reset(s: &mut State, game_idx: usize, key: &str) -> bool {
    let Some(e) = s.entries.get(game_idx) else { return false };
    let (b, path) = (e.basename.clone(), e.path.clone());
    let p = game_prefs(&b, &path);
    let Some((_, keys)) = OWN_KEYS.iter().find(|(k, _)| *k == key) else { return false };
    if !has_own(&p, key) {
        return false;
    }
    keymap::clear_prefs(&b, keys);
    game_prefs_forget();
    true
}

/// "MARIO", "MARIO +2", or "Aucun": the folders a game is on, short enough
/// for the right of a row.
fn shelves_value(e: &Entry) -> std::string::String {
    let on = shelves_of(e);
    match on.len() {
        0 => crate::loc_ui::ui().folders_none.to_string(),
        1 => on[0].clone(),
        n => std::format!("{} +{}", on[0], n - 1),
    }
}

/// The options panel as data, handed to `f`. `armed` is the value the row
/// under the cursor shows while A has it armed (`Armed`: on the panel, only
/// the overclock is a value); `neighbours`, whether the list behind holds
/// another game for L / R to go to.
pub(crate) fn with_options_sheet<R>(
    backend: &mut SwitchRenderBackend,
    entry: &Entry,
    selection: usize,
    armed: Option<u16>,
    neighbours: bool,
    f: impl FnOnce(&mut SwitchRenderBackend, &Sheet) -> R,
) -> R {
    let lc = crate::loc::s();
    let u = crate::loc_ui::ui();
    let key = OPTIONS_ENTRIES.get(selection).copied().unwrap_or("");
    let mut p = game_prefs(&entry.basename, &entry.path);
    if let Some(v) = armed {
        show_armed(&mut p, key, v);
    }
    let fav = crate::favorites::is_favorite(&entry.basename);
    let shelves = shelves_value(entry);
    let oc_opts = [lc.overclock_off, lc.pixels_auto, lc.overclock_on];
    let oc_at = POWER_ORDER.iter().position(|m| *m == p.power).unwrap_or(0);
    let oc_armed = armed.is_some() && key == "OVERCLOCK";
    // An overclock with no value of its own says so ("par défaut"): keeping a
    // value gives the game its own, and X takes it back. Not while it is being
    // changed, where the arrows need the room.
    let oc_note = if oc_armed || has_own(&p, "OVERCLOCK") { None } else { Some(u.tag_default) };
    // The save row: Effacer while there is one, greyed with "Aucune" while
    // there is none (the games folder listed once for the panel).
    let has_save = crate::library::game_has_save(&entry.basename);
    let rows: std::vec::Vec<Row> = OPTIONS_ENTRIES
        .iter()
        .map(|k| match *k {
            // A switch, like the other on / off rows, and the star filled when
            // it is on: the row says what the game IS, not what A would do.
            "FAVORI" => Row::new(Icon::Star, lc.opt_favorite).filled_if(fav, ui_col::GOLD).toggle(fav),
            "JAQUETTE" => Row::new(Icon::Image, lc.opt_cover).opens(),
            "DOSSIER" => Row::new(Icon::Folder, lc.opt_folder).value(&shelves).opens(),
            // A brings up the Switch keyboard, as Réglages marks its own.
            "RENOMMER" => Row::new(Icon::Pencil, lc.opt_rename).keyboard(),
            "RACCOURCI" => Row::new(Icon::Home, u.opt_home_icon).toggle(p.home_icon),
            // The pause's own rows, icons and words: each opens the page the
            // pause opens (`menu::with_touches_view`, `with_screen_view`).
            "TOUCHES" => Row::new(Icon::Gamepad, lc.opt_keys).opens(),
            "ECRAN" => Row::new(Icon::Monitor, lc.menu_screen).opens(),
            "OVERCLOCK" => Row::new(Icon::Cpu, lc.set_overclock)
                .choice(&oc_opts, oc_at)
                .armed_if(oc_armed)
                .note_in_room(oc_note, u.tag_default),
            "SAUVEGARDE" if has_save => Row::new(Icon::Undo, u.opt_erase_save).danger(),
            "SAUVEGARDE" => Row::new(Icon::Undo, u.opt_erase_save).value(u.save_none).dim(true),
            _ => Row::new(Icon::Trash, u.opt_delete_game).danger(),
        })
        .collect();
    let help_of = |key: &str, power: u8| match key {
        "FAVORI" => u.help_opt_fav,
        "TOUCHES" => u.help_keys,
        "JAQUETTE" => u.help_opt_cover,
        "DOSSIER" => u.help_opt_folders,
        "RENOMMER" => u.help_opt_rename,
        "RACCOURCI" => u.help_opt_home,
        // Not the pause's, which says every change shows on the game behind
        // it: here there is no game behind yet.
        "ECRAN" => u.help_opt_screen,
        "OVERCLOCK" => match power {
            0 => u.help_oc_off,
            keymap::POWER_AUTO => u.help_oc_auto,
            _ => u.help_oc_on,
        },
        "SAUVEGARDE" if has_save => u.help_opt_erase_save,
        "SAUVEGARDE" => u.help_opt_no_save,
        _ => u.help_opt_delete,
    };
    let help = help_of(key, p.power);
    // Every row's, and the overclock's for each of its settings (the armed
    // row goes through them), for the help box's height.
    let mut helps: std::vec::Vec<&str> = OPTIONS_ENTRIES.iter().map(|k| help_of(k, p.power)).collect();
    helps.extend(POWER_ORDER.iter().map(|m| help_of("OVERCLOCK", *m)));
    // What A does on the row: arm the overclock, flip a switch, open, act.
    // The keyboard row says what Réglages' keyboard rows say: "Umbenennen"
    // made the German bar too long for the panel, and the bar dropped L R on
    // this row alone.
    let a_verb = match key {
        "TOUCHES" | "ECRAN" | "JAQUETTE" | "DOSSIER" => u.open,
        "RENOMMER" => u.type_text,
        "RACCOURCI" => {
            if p.home_icon {
                u.remove
            } else {
                u.install
            }
        }
        "FAVORI" => u.change,
        "OVERCLOCK" => u.edit,
        "SAUVEGARDE" => u.erase,
        _ => lc.opt_delete,
    };
    // Armed, what Left / Right, A and B do now (input rule 2). On an
    // overclock of the game's own, X goes back to the default. The bar drops
    // hints it has no room for from its end, keeping B (`kit_sheet_at`), so
    // L R, the one every other row also shows, goes first. L R only where
    // there is another game to go to: in a list of one they do nothing.
    let hints_armed = [(&[Btn::DpadLR][..], u.change), (&[Btn::A][..], u.validate), (&[Btn::B][..], u.cancel)];
    let other_game = neighbours.then_some((&[Btn::L, Btn::R][..], u.other_game));
    let hints_own: std::vec::Vec<HintItem> = [(&[Btn::A][..], a_verb), (&[Btn::X][..], u.reset_default)]
        .into_iter()
        .chain(other_game)
        .chain([(&[Btn::B][..], u.back)])
        .collect();
    let own_here = key == "OVERCLOCK" && has_own(&p, key);
    // No save to erase: A does nothing on that row, so it is not offered.
    let a_hint = (key != "SAUVEGARDE" || has_save).then_some((&[Btn::A][..], a_verb));
    let hints_act: std::vec::Vec<HintItem> = a_hint
        .into_iter()
        .chain(other_game)
        .chain([(&[Btn::B][..], u.back)])
        .collect();
    // Two groups under their titles, the game in the library and the game as
    // it plays, then the two rows that erase, on their own.
    let sections = [
        (opt_row("FAVORI"), u.sec_library),
        (opt_row("TOUCHES"), u.sec_in_game),
        (opt_row("SAUVEGARDE"), ""),
    ];
    let thumb = backend.cover_thumb(&entry.basename);
    let mut sheet = Sheet::new(&entry.display_name, &rows, selection);
    sheet.title_is_name = true;
    sheet.subtitle = Some(u.opt_subtitle);
    sheet.thumb = Some(thumb.unwrap_or((0, 0, 0, 0)));
    // The name the grid's tile shows, not the file's.
    sheet.thumb_tile = Some((entry.color_chip, &entry.display_name));
    sheet.sections = &sections;
    // 47 px rows, not 48: the kit takes a tap only on a row wholly inside
    // the list (`kit_sheet_at`), and at 48 the Écran row, the last in view
    // when the panel opens, ran 6 px past the list wherever the help takes
    // three lines (every language but Chinese). Drawn whole, only its empty
    // margin cut, it took no tap. Stepping by 49 px, it ends inside (at 413
    // of 414 px).
    sheet.row_h = 47.0;
    sheet.glide_key = 0x6200_0000;
    sheet.help = help;
    sheet.helps = &helps;
    sheet.hints = if armed.is_some() {
        &hints_armed
    } else if own_here {
        &hints_own
    } else {
        &hints_act
    };
    f(backend, &sheet)
}

/// The Écran page of `entry`'s options as `with_screen_view` draws it: the
/// game's own values, or the defaults it follows, and on row `selection`,
/// while A has it armed, the value Left / Right moved it to (`armed`).
fn screen_view(entry: &Entry, selection: usize, armed: Option<u16>) -> ScreenView {
    let mut p = game_prefs(&entry.basename, &entry.path);
    let key = SCREEN_ITEMS.get(selection).copied().unwrap_or("");
    if let Some(v) = armed {
        show_armed(&mut p, key, v);
    }
    ScreenView {
        display: p.display,
        rotation: p.rotation,
        pixels: p.pixels,
        filter: p.filter,
        zoom: p.zoom,
        aa: p.aa == 1,
        fps: p.fps == 1,
        own: screen_own_bits(|k| has_own(&p, k)),
        armed: armed.and(SCREEN_ITEMS.iter().position(|k| *k == key)),
        door: ScreenDoor::Options,
    }
}

/// The page last drawn beside the options, kept so it can fold back after B:
/// the screen state has already left it by then.
static LAST_CHILD: Mutex<Option<Screen>> = Mutex::new(None);

/// Whether `screen` is drawn by `draw_options_family`.
pub(crate) fn is_options_family(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::OptionsModal { .. }
            | Screen::DeleteConfirm { .. }
            | Screen::EraseSaveConfirm { .. }
            | Screen::CoverPicker { .. }
            | Screen::TouchesMenu { .. }
            | Screen::ProfileList { .. }
            | Screen::ProfilePreview { .. }
            | Screen::RevertPreview { .. }
            | Screen::ProfileShareConfirm { .. }
            | Screen::ProfileDeleteConfirm { .. }
            | Screen::ScreenMenu { .. }
            | Screen::GameFolderPicker { .. }
            | Screen::GameFolderDelete { .. }
    )
}

/// The left edge of the options panels on screen for `screen` (the panel, or
/// the rail and the page beside it), None when `screen` is not one of theirs.
pub(crate) fn panels_left_edge(screen: Screen, vw: f32) -> Option<f32> {
    if !is_options_family(screen) {
        return None;
    }
    let page_open = matches!(
        screen,
        Screen::TouchesMenu { .. }
            | Screen::ProfileList { .. }
            | Screen::ProfilePreview { .. }
            | Screen::RevertPreview { .. }
            | Screen::ProfileShareConfirm { .. }
            | Screen::ProfileDeleteConfirm { .. }
            | Screen::ScreenMenu { .. }
            | Screen::GameFolderPicker { .. }
            | Screen::GameFolderDelete { .. }
    );
    Some(if page_open { vw - 16.0 - 76.0 - 10.0 - OPTIONS_CHILD_W } else { vw - 16.0 - OPTIONS_W })
}

/// The game a family screen is about.
pub(crate) fn family_game(screen: Screen) -> Option<usize> {
    Some(match screen {
        Screen::OptionsModal { game_idx, .. }
        | Screen::DeleteConfirm { game_idx, .. }
        | Screen::EraseSaveConfirm { game_idx, .. }
        | Screen::CoverPicker { game_idx, .. }
        | Screen::TouchesMenu { game_idx, .. }
        | Screen::ProfileList { game_idx, .. }
        | Screen::ProfilePreview { game_idx, .. }
        | Screen::RevertPreview { game_idx }
        | Screen::ProfileShareConfirm { game_idx }
        | Screen::ProfileDeleteConfirm { game_idx, .. }
        | Screen::ScreenMenu { game_idx, .. }
        | Screen::GameFolderPicker { game_idx, .. }
        | Screen::GameFolderDelete { game_idx, .. } => game_idx,
        _ => return None,
    })
}

/// The options row a page hangs from (the rail marks it).
fn branch_of(screen: Screen) -> usize {
    match screen {
        Screen::GameFolderPicker { .. } | Screen::GameFolderDelete { .. } => opt_row("DOSSIER"),
        Screen::ScreenMenu { .. } => opt_row("ECRAN"),
        Screen::CoverPicker { .. } => opt_row("JAQUETTE"),
        Screen::DeleteConfirm { .. } => opt_row("SUPPRIMER"),
        Screen::EraseSaveConfirm { .. } => opt_row("SAUVEGARDE"),
        _ => opt_row("TOUCHES"),
    }
}

/// Draw `screen`, one of the options family, over the library: the home as it
/// was, dimmed; the options panel at the right, sliding in on `slide` (the
/// modal timeline, None when settled); the page beside it; a question on top.
/// `kind` is the touch tag the panels publish under.
pub(crate) fn draw_options_family(
    backend: &mut SwitchRenderBackend,
    screen: Screen,
    now: u64,
    anim_origin: u64,
    slide: Option<f32>,
    kind: u32,
) {
    let Some(game_idx) = family_game(screen) else { return };
    let snap = LIBRARY.lock().ok().map(|s| {
        (
            list_screen_for_abs(&s, game_idx),
            s.entries.get(game_idx).cloned(),
            (s.banner_tex, s.banner_w, s.banner_h),
            s.armed.filter(|a| a.screen == screen).map(|a| a.cur),
            options_has_neighbour(&s, game_idx),
        )
    });
    let Some((home, Some(entry), logo, armed, neighbours)) = snap else { return };

    // The library as it was, still, under the panels: the mockup shows it at
    // 62 %, and the tiles' clocks keep running instead of jumping when the
    // panel closes. It takes no taps.
    backend.clear_ui_transform();
    crate::backend::render::set_ui_screen_kind(0);
    if let Screen::List { selection, scroll_offset } = home {
        draw_gallery(backend, selection, scroll_offset, anim_origin);
    }
    // L and R pick the next game here, not the next tab: the strip goes
    // without its L / R chips, as over a page opened from RÉGLAGES.
    backend.draw_navbar_with(Tab::Jouer.index(), logo, false);
    crate::backend::render::navbar_clear();
    // The panel's slide, set before the scrim, which darkens the library as
    // far as the panel has come in.
    if let Some(p) = slide {
        backend.set_ui_sheet_slide_right(p);
    }
    backend.kit_scrim(ui_col::SCRIM);
    crate::backend::render::set_ui_screen_kind(kind);

    // The page beside the options, or none. A question keeps the page it was
    // asked over beside the options, under it.
    let page = match screen {
        Screen::OptionsModal { .. }
        | Screen::DeleteConfirm { .. }
        | Screen::EraseSaveConfirm { .. }
        | Screen::CoverPicker { .. } => None,
        Screen::ProfileDeleteConfirm { game_idx, profile_idx, .. } => {
            Some(Screen::ProfileList { game_idx, selection: profile_idx })
        }
        Screen::GameFolderDelete { game_idx, folder_idx, .. } => {
            Some(Screen::GameFolderPicker { game_idx, selection: folder_idx + 1 })
        }
        other => Some(other),
    };
    let t = crate::backend::render::cascade_step(page.is_some());
    // After B the page is gone from the screen state but folds back for a few
    // frames: drawn from memory, without a cursor (it takes no taps on its way
    // out). Forgotten once folded.
    let shown = match page {
        Some(p) => {
            if let Ok(mut g) = LAST_CHILD.lock() {
                *g = Some(p);
            }
            Some((p, true))
        }
        None => {
            let last = LAST_CHILD.lock().ok().and_then(|mut g| {
                if t <= 0.0 {
                    *g = None;
                }
                *g
            });
            last.map(|p| (p, false))
        }
    };
    let opt_sel = match screen {
        Screen::OptionsModal { selection, .. } => selection,
        other => branch_of(other),
    };
    // The panel's own armed row; a page beside it (Touches et curseur, Écran)
    // reads its own from the state.
    let opt_armed = if matches!(screen, Screen::OptionsModal { .. }) { armed } else { None };
    draw_family_panels(backend, &entry, opt_sel, opt_armed, neighbours, shown, t);
    // While a page folds back nothing publishes (the page has no cursor, the
    // options are still a rail or cut by their moving edge), and every screen
    // of the stack shares one touch kind: the page's own table stayed live
    // for those frames. A tap on its rail closed the options, and a tap on
    // one of its switches was read as an options row, the HOME icon's among
    // them (a tile installed or removed). An empty table until the options
    // publish theirs; a question drawn on top below publishes its own.
    if matches!(shown, Some((_, false))) {
        crate::backend::render::ui_cells_publish(kind, std::vec::Vec::new());
    }
    backend.clear_ui_transform();

    // A question or the cover picker on top, popping in by itself.
    let dialog_key = match screen {
        Screen::DeleteConfirm { .. } => 1,
        Screen::ProfileDeleteConfirm { .. } => 2,
        Screen::GameFolderDelete { .. } => 3,
        Screen::CoverPicker { .. } => 4,
        Screen::EraseSaveConfirm { .. } => 5,
        _ => 0,
    };
    if dialog_key != 0 {
        // With the panels on their way out (Supprimer said yes), the question
        // shrinks away on their timeline: it stayed at full size over the
        // panel sliding out under it.
        let scale = match slide {
            Some(p) => p.clamp(0.0, 1.0),
            None => crate::backend::render::dialog_pop_scale(dialog_key),
        };
        backend.set_ui_modal_scale(scale);
    }
    draw_family_dialog(backend, screen, &entry);
    backend.clear_ui_transform();
    if dialog_key == 0 {
        crate::backend::render::dialog_pop_scale(0);
    }
    // A question or the cover picker that has just gone (cancelled, answered
    // or applied without leaving the panels) shrinks away like every other
    // window, as it was last drawn: it grew in on its own and vanished in one
    // frame. Not when the panels themselves are leaving.
    let freq = unsafe { ruffle_tick_freq() }.max(1);
    let (prev, prev_tick) = LAST_DIALOG.lock().map(|g| *g).unwrap_or((0, 0));
    // A question drawn more than a few frames ago is not the one that just
    // went: the family was left since (the game deleted), and came back.
    let recent = now.saturating_sub(prev_tick) < freq / 10;
    if let Ok(mut g) = LAST_DIALOG.lock() {
        *g = (dialog_key, now);
    }
    if let Ok(mut g) = QUESTION_GHOST.lock() {
        if dialog_key != 0 {
            *g = None;
        } else if recent && matches!(prev, 1..=4) && slide.is_none() {
            *g = Some(now);
            GHOST_KEY.store(prev, core::sync::atomic::Ordering::Relaxed);
        }
    }
    if dialog_key == 0 {
        if let Some(scale) = question_ghost_scale(now, freq) {
            // It takes no taps on its way out.
            crate::backend::render::set_ui_screen_kind(0);
            backend.set_ui_modal_scale(scale);
            if GHOST_KEY.load(core::sync::atomic::Ordering::Relaxed) == 4 {
                let p = LAST_PICKER.lock().ok().and_then(|g| g.clone());
                if let Some(p) = p {
                    draw_picker(backend, &p, true);
                }
            } else {
                let q = LAST_QUESTION.lock().ok().and_then(|g| g.clone());
                if let Some(q) = q {
                    draw_question(backend, &q);
                }
            }
            backend.clear_ui_transform();
            crate::backend::render::set_ui_screen_kind(kind);
        }
    }
}

/// The dialog drawn on the last frame of the options family, and when.
static LAST_DIALOG: Mutex<(u32, u64)> = Mutex::new((0, 0));

/// When the last question went away, for its shrink.
static QUESTION_GHOST: Mutex<Option<u64>> = Mutex::new(None);

/// Which window is shrinking away: a question's `dialog_key`, or 4 for the
/// cover picker.
static GHOST_KEY: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The cover picker as it was last drawn, for its shrink: by then B or A has
/// already cleared the candidates it showed.
#[derive(Clone)]
struct Picker {
    name: std::string::String,
    selection: usize,
    titles: std::vec::Vec<std::string::String>,
    urls: std::vec::Vec<std::string::String>,
    msg: std::string::String,
    use_shot: bool,
    can_remove: bool,
}

static LAST_PICKER: Mutex<Option<Picker>> = Mutex::new(None);

fn draw_picker(backend: &mut SwitchRenderBackend, p: &Picker, still: bool) {
    let titles: std::vec::Vec<&str> = p.titles.iter().map(|x| x.as_str()).collect();
    let urls: std::vec::Vec<&str> = p.urls.iter().map(|x| x.as_str()).collect();
    backend.draw_library_cover_picker(&p.name, p.selection, &titles, &urls, &p.msg, p.use_shot, p.can_remove, still);
}

/// The scale of a question shrinking away, None once it has gone: the window
/// timeline's close, 110 ms accelerating away.
fn question_ghost_scale(now: u64, freq: u64) -> Option<f32> {
    let mut g = QUESTION_GHOST.lock().ok()?;
    let start = (*g)?;
    let t = now.saturating_sub(start) as f32 * 1000.0 / freq as f32 / 110.0;
    if t >= 1.0 {
        *g = None;
        return None;
    }
    Some(1.0 - t * t)
}

/// A question of the options family, as data: what `draw_confirm` draws, kept
/// from the last frame it was up so it can shrink away once answered.
#[derive(Clone)]
struct Question {
    icon: Icon,
    title: std::string::String,
    body: std::string::String,
    detail: Option<std::string::String>,
    /// The two answers: label, and whether it loses something.
    choices: [(&'static str, bool); 2],
    selection: usize,
    danger: bool,
}

static LAST_QUESTION: Mutex<Option<Question>> = Mutex::new(None);

fn draw_question(backend: &mut SwitchRenderBackend, q: &Question) {
    use crate::backend::render::Choice;
    let choices = q.choices.map(|(label, destructive)| Choice { label, destructive });
    backend.draw_confirm(
        q.icon,
        &q.title,
        &q.body,
        q.detail.as_deref(),
        &choices,
        q.selection,
        q.danger,
        crate::loc_ui::ui().cancel,
    );
}

/// Draw `q` and remember it for its shrink.
fn show_question(backend: &mut SwitchRenderBackend, q: Question) {
    draw_question(backend, &q);
    if let Ok(mut g) = LAST_QUESTION.lock() {
        *g = Some(q);
    }
}

/// Forget the question on screen and any still shrinking: the next frame
/// draws none. For a loading frame, which stays on the display for the whole
/// blocking call after it: a shrink cannot play over that call, and Supprimer
/// on a shared profile armed one there, so the question it had just answered
/// stayed at full size under the card until the call returned.
fn forget_question() {
    if let Ok(mut g) = LAST_DIALOG.lock() {
        *g = (0, 0);
    }
    if let Ok(mut g) = QUESTION_GHOST.lock() {
        *g = None;
    }
}

/// The loading frame of a deferred flow (a profile, a cover): `from`, the
/// screen it started from, as it was, and the spinner over it. Taking no taps.
/// No question on it: one that started the flow is answered (`defer_net`
/// keeps the list it was asked over).
///
/// It drew the last page beside the options instead, which a cover search has
/// none of: the panels then went under a veil over the whole screen.
pub(crate) fn draw_options_loading(
    backend: &mut SwitchRenderBackend,
    now: u64,
    anim_origin: u64,
    label: &str,
    from: Option<Screen>,
) {
    forget_question();
    match from.filter(|f| is_options_family(*f)) {
        Some(screen) => {
            draw_options_family(backend, screen, now, anim_origin, None, 0);
            // Over the library side, left of the panels; over the middle of
            // the screen when the cover picker's window covers it.
            let vw = backend.screen_size().0;
            let right = if matches!(screen, Screen::CoverPicker { .. }) {
                vw
            } else {
                panels_left_edge(screen, vw).unwrap_or(vw)
            };
            backend.draw_loading_card(label, now, 0.0, right);
        }
        None => backend.draw_loading_overlay(label, now),
    }
}

/// `page` is the page beside the options and whether it is live (false while
/// it folds back after B: no cursor, no taps). `neighbours`: see
/// `with_options_sheet`.
fn draw_family_panels(
    backend: &mut SwitchRenderBackend,
    entry: &Entry,
    opt_sel: usize,
    opt_armed: Option<u16>,
    neighbours: bool,
    page: Option<(Screen, bool)>,
    t: f32,
) {
    let lc = crate::loc::s();
    let u = crate::loc_ui::ui();
    let live = page.map_or(true, |(_, l)| l);
    let page = page.map(|(p, _)| p);
    let branch = page.map(branch_of).unwrap_or(0);
    // A page folding back is drawn without its cursor.
    let sel = |s: usize| if live { s } else { usize::MAX };
    let cascade = |b: &mut SwitchRenderBackend, parent: &Sheet, child: Option<&Sheet>| {
        b.kit_cascade_on(Side::Right, OPTIONS_W, OPTIONS_CHILD_W, parent, branch, child, t);
    };
    with_options_sheet(backend, entry, opt_sel, opt_armed, neighbours, |b, parent| {
        // The way back, spelled out over each page.
        let back_options = [u.hint_options];
        let back_keys = [u.hint_options, lc.menu_keys];
        match page {
            Some(Screen::TouchesMenu { game_idx, selection }) => {
                let v = LIBRARY.lock().ok().map(|s| {
                    // The armed row shows the value Left / Right moved it to.
                    let page_armed = s.armed.filter(|a| live && a.screen == Screen::TouchesMenu { game_idx, selection });
                    let armed_row = page_armed.and_then(|_| menu::TouchesRow::at(s.touches_can_revert, selection));
                    let speed_idx = match (armed_row, page_armed) {
                        (Some(menu::TouchesRow::Speed), Some(a)) => a.cur as usize,
                        _ => touches_speed_idx(s.touches_cursor_idx) as usize,
                    };
                    let gyro = match (armed_row, page_armed) {
                        (Some(menu::TouchesRow::Gyro), Some(a)) => a.cur.min(u8::MAX as u16) as u8,
                        _ => s.touches_gyro,
                    };
                    menu::TouchesView {
                        speed_idx,
                        speed_own: s.touches_cursor_idx >= 0,
                        shown: s.touches_show_cursor,
                        gyro,
                        can_revert: s.touches_can_revert,
                        has_backup: s.touches_has_backup,
                        armed: armed_row,
                    }
                });
                if let Some(v) = v {
                    menu::with_touches_view(b, &v, sel(selection), &back_options, |b, c| cascade(b, parent, Some(c)));
                }
            }
            Some(Screen::ProfileList { selection, .. }) => {
                let snap = LIBRARY.lock().ok().map(|s| {
                    (
                        s.profile_matches.iter().map(menu::ProfileItem::of).collect::<std::vec::Vec<_>>(),
                        s.active_profile_id.clone(),
                        s.profile_copy_mode,
                    )
                });
                if let Some((items, active, copy_mode)) = snap {
                    menu::with_profiles_view(b, &items, &active, copy_mode, sel(selection), &back_keys, |b, c| {
                        cascade(b, parent, Some(c))
                    });
                }
            }
            Some(Screen::ProfilePreview { profile_idx, .. }) => {
                let (rows, name) = LIBRARY
                    .lock()
                    .ok()
                    .map(|s| {
                        (
                            s.preview_rows.clone(),
                            s.profile_matches.get(profile_idx).map(|m| menu::profile_name(&m.profile)).unwrap_or_default(),
                        )
                    })
                    .unwrap_or_default();
                let crumbs = [u.hint_options, lc.menu_keys, u.shared_profiles];
                let hints = [(&[Btn::A][..], u.apply), (&[Btn::B][..], u.back)];
                menu::with_diff_view(b, &crumbs, &name, Some(u.preview_sub), &rows, &hints, |b, c| {
                    cascade(b, parent, Some(c))
                });
            }
            Some(Screen::RevertPreview { .. }) => {
                let (rows, has_backup) = LIBRARY
                    .lock()
                    .ok()
                    .map(|s| (s.preview_rows.clone(), s.touches_has_backup))
                    .unwrap_or_default();
                let title = if has_backup { lc.profile_revert } else { lc.touches_revert_default };
                let hints = [(&[Btn::A][..], u.restore), (&[Btn::B][..], u.back)];
                menu::with_diff_view(b, &back_keys, title, None, &rows, &hints, |b, c| cascade(b, parent, Some(c)));
            }
            Some(Screen::ProfileShareConfirm { .. }) => {
                let (rows, is_update) = LIBRARY
                    .lock()
                    .ok()
                    .map(|s| (s.preview_rows.clone(), s.share_is_update))
                    .unwrap_or_default();
                let question = if is_update { lc.share_confirm_update } else { lc.profile_share_confirm };
                let hints = [(&[Btn::A][..], u.share), (&[Btn::B][..], u.cancel)];
                menu::with_diff_view(b, &back_keys, lc.opt_share, Some(question), &rows, &hints, |b, c| {
                    cascade(b, parent, Some(c))
                });
            }
            Some(Screen::ScreenMenu { game_idx, selection }) => {
                // The armed row shows the value Left / Right moved it to.
                let page_armed = LIBRARY.lock().ok().and_then(|s| {
                    s.armed.filter(|a| live && a.screen == Screen::ScreenMenu { game_idx, selection }).map(|a| a.cur)
                });
                let v = screen_view(entry, selection, page_armed);
                b.with_screen_view(&v, sel(selection), &back_options, |b, c| cascade(b, parent, Some(c)));
            }
            Some(Screen::GameFolderPicker { selection, .. }) => {
                with_folders_view(b, entry, sel(selection), &back_options, |b, c| cascade(b, parent, Some(c)));
            }
            _ => cascade(b, parent, None),
        }
    });
}

/// The folders page as data, handed to `f`: "No folder" first, then every
/// folder with its count, the ones this game is on ticked (the one its file
/// sits in marked with the card instead: only "No folder" takes it out), then
/// a new folder.
fn with_folders_view<R>(
    backend: &mut SwitchRenderBackend,
    entry: &Entry,
    selection: usize,
    crumbs: &[&str],
    f: impl FnOnce(&mut SwitchRenderBackend, &Sheet) -> R,
) -> R {
    let lc = crate::loc::s();
    let u = crate::loc_ui::ui();
    let folders = LIBRARY.lock().map(|s| folder_counts(&s.entries)).unwrap_or_default();
    let physical = if entry.folder.is_empty() { None } else { Some(entry.folder.clone()) };
    let on = shelves_of(entry);
    let bare = on_no_shelf(entry);
    let counts: std::vec::Vec<std::string::String> =
        folders.iter().map(|(_, c)| crate::loc_ui::games(*c)).collect();
    let mut rows: std::vec::Vec<Row> = std::vec::Vec::with_capacity(folders.len() + 2);
    rows.push(Row::new(Icon::Grid, lc.folder_root).mark_if(bare, Icon::Check, ui_col::OK));
    for (i, (n, _)) in folders.iter().enumerate() {
        let row = Row::new(Icon::Folder, n).value(&counts[i]);
        rows.push(if physical.as_deref() == Some(n.as_str()) {
            row.mark(Icon::HardDrive, ui_col::TEXT2)
        } else if on.iter().any(|x| x == n) {
            row.mark(Icon::Check, ui_col::OK)
        } else {
            row
        });
    }
    rows.push(Row::new(Icon::FolderPlus, lc.games_dir_new).keyboard());
    let last = rows.len() - 1;
    let on_physical = selection >= 1
        && selection < last
        && folders.get(selection - 1).is_some_and(|(n, _)| physical.as_deref() == Some(n.as_str()));
    let a_verb = if selection == 0 {
        u.choose
    } else if selection == last {
        u.create
    } else {
        match folders.get(selection - 1) {
            Some((n, _)) if on.iter().any(|x| x == n) => u.remove,
            _ => u.add,
        }
    };
    let help = if on_physical { u.help_folder_physical } else { u.help_opt_folders };
    // The helps its rows can show, for the help box's height: the folder the
    // game's file sits in has its own.
    let has_physical = folders.iter().any(|(n, _)| physical.as_deref() == Some(n.as_str()));
    let helps: std::vec::Vec<&str> = if has_physical {
        std::vec![u.help_opt_folders, u.help_folder_physical]
    } else {
        std::vec![u.help_opt_folders]
    };
    let on_shelf_row = selection >= 1 && selection < last;
    let hints_physical = [(&[Btn::X][..], u.empty_verb), (&[Btn::B][..], u.back)];
    let hints_shelf = [(&[Btn::A][..], a_verb), (&[Btn::X][..], u.empty_verb), (&[Btn::B][..], u.back)];
    let hints_other = [(&[Btn::A][..], a_verb), (&[Btn::B][..], u.back)];
    let mut sheet = Sheet::new(u.folders, &rows, selection);
    sheet.kicker = Some(Icon::ChevronLeft);
    sheet.crumbs = crumbs;
    sheet.row_h = 48.0;
    sheet.glide_key = 0x6100_0000;
    sheet.help = help;
    sheet.helps = &helps;
    sheet.hints = if on_physical {
        &hints_physical
    } else if on_shelf_row {
        &hints_shelf
    } else {
        &hints_other
    };
    f(backend, &sheet)
}

fn draw_family_dialog(backend: &mut SwitchRenderBackend, screen: Screen, entry: &Entry) {
    let lc = crate::loc::s();
    let u = crate::loc_ui::ui();
    match screen {
        Screen::DeleteConfirm { selection, .. } => {
            let detail = if entry.display_name == entry.basename || pretty_name(&entry.basename) == entry.display_name {
                entry.display_name.clone()
            } else {
                std::format!("{}  \u{00B7}  {}", entry.display_name, entry.basename)
            };
            show_question(
                backend,
                Question {
                    icon: Icon::Trash,
                    title: u.delete_game_title.to_string(),
                    body: u.delete_game_body.to_string(),
                    detail: Some(detail),
                    choices: [(u.cancel, false), (lc.opt_delete, true)],
                    selection,
                    danger: true,
                },
            );
        }
        Screen::EraseSaveConfirm { selection, .. } => {
            show_question(
                backend,
                Question {
                    icon: Icon::Undo,
                    title: u.erase_save_title.to_string(),
                    body: u.erase_save_body.to_string(),
                    detail: Some(entry.display_name.clone()),
                    choices: [(u.cancel, false), (u.erase, true)],
                    selection,
                    danger: true,
                },
            );
        }
        Screen::ProfileDeleteConfirm { profile_idx, selection, .. } => {
            let name = LIBRARY
                .lock()
                .ok()
                .and_then(|s| s.profile_matches.get(profile_idx).map(|m| menu::profile_name(&m.profile)))
                .unwrap_or_default();
            show_question(
                backend,
                Question {
                    icon: Icon::Trash,
                    title: lc.profile_del_confirm.to_string(),
                    body: u.profile_del_body.to_string(),
                    detail: Some(name),
                    choices: [(u.cancel, false), (lc.opt_delete, true)],
                    selection,
                    danger: true,
                },
            );
        }
        Screen::GameFolderDelete { folder_idx, selection, .. } => {
            let folders = LIBRARY.lock().map(|s| folder_counts(&s.entries)).unwrap_or_default();
            if let Some((name, count)) = folders.get(folder_idx) {
                // Says WHICH folder and HOW MANY games leave it. Nothing is
                // deleted, so the panel is not red; only the button that takes
                // the folder away is.
                let title = u.folder_empty_title.replacen("{}", name, 1);
                // Both sentences in one string, punctuated by its language:
                // joined here with ". ", Chinese read a Latin full stop
                // between two of its own sentences.
                let body = crate::loc::fill_count(lc.folder_leave_1, lc.folder_leave_n, *count as i32);
                show_question(
                    backend,
                    Question {
                        icon: Icon::Folder,
                        title,
                        body,
                        detail: None,
                        choices: [(lc.games_dir_confirm_no, false), (u.empty_verb, true)],
                        selection,
                        danger: false,
                    },
                );
            }
        }
        Screen::CoverPicker { selection, .. } => {
            let snap = LIBRARY.lock().ok().map(|s| {
                let titles: std::vec::Vec<std::string::String> = s
                    .cover_candidates
                    .iter()
                    .map(|c| {
                        if c.developer.is_empty() {
                            c.title.clone()
                        } else {
                            std::format!("{}  \u{00B7}  {}", c.title, c.developer)
                        }
                    })
                    .collect();
                let urls: std::vec::Vec<std::string::String> = s
                    .cover_candidates
                    .iter()
                    .map(|c| cover_url_for_source(&c.cover_url, s.cover_use_shot))
                    .collect();
                (titles, urls, s.cover_msg.clone(), s.cover_use_shot)
            });
            if let Some((titles, urls, msg, use_shot)) = snap {
                // X deletes the cover the game has: offered only when it has
                // one (the cached answer the panel's header draws from).
                let can_remove = backend.cover_thumb(&entry.basename).is_some();
                let p = Picker { name: entry.display_name.clone(), selection, titles, urls, msg, use_shot, can_remove };
                draw_picker(backend, &p, false);
                if let Ok(mut g) = LAST_PICKER.lock() {
                    *g = Some(p);
                }
            }
        }
        _ => {}
    }
}
