//! Community control profiles (issue #20).
//!
//! A "profile" is a ready-made keymap for a specific game, so a player doesn't
//! have to configure controls by hand. Profiles are matched to the local game
//! by, in priority order: Flashpoint UUID, a stable hash of the `.swf` bytes,
//! then a normalized title (fuzzy — only ever *suggested*, never auto-applied).
//!
//! ## Provenance & non-destructive apply
//! Applying a profile writes the game's `<basename>.keymap.json` with
//! `source = "community:<id>"`, after backing up any hand-made keymap so the
//! user can revert (see `keymap::apply_keymap` / `keymap::revert_profile`).
//!
//! ## Sources (phased — see issue #20)
//! - Phase 1 (here): a small CURATED catalog bundled in the `.nro`
//!   (`assets/profiles/*.json`), plus sharing your own via the existing relay.
//! - Phase 2: fetch the community catalog over HTTPS (an `index.json` + files).
//! - Phase 3: popularity signal ("most applied") via the relay Worker.
//
// TODO(#20, next increment): wire these into the library OPTIONS list (an
// "Apply a profile" row + preview, and a "Share my controls" row). Until then
// the public surface is unused, hence the module-level allow.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;

use serde::Deserialize;

use crate::keymap::Keymap;

/// Profiles baked into the binary. Empty on purpose: the control-profile catalog
/// is 100% community-driven (shared via the in-game button), so we don't ship
/// any "official" seed. The lone former entry (Super Mario 63) just duplicated
/// the default keymap, so applying it was a no-op. To add a bundled profile,
/// drop a JSON under `assets/profiles/` and list it here.
const BUNDLED_JSON: &[&str] = &[];

#[derive(Debug, Clone, Deserialize)]
struct ProfileGame {
    #[serde(default)]
    title: std::string::String,
    /// Flashpoint UUID this profile targets (empty = not a Flashpoint match).
    #[serde(default)]
    fp_uuid: std::string::String,
    /// `swf_hash` of the exact `.swf` this profile was made for (empty = match
    /// by title only).
    #[serde(default)]
    swf_hash: std::string::String,
}

/// One control profile (the on-disk / on-wire format, distinct from the local
/// `Keymap` because it carries matching keys + curation metadata).
#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub schema: u32,
    pub id: std::string::String,
    game: ProfileGame,
    #[serde(default)]
    pub author: std::string::String,
    /// Curated/tested by a maintainer — sorted to the top of the list.
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub notes: std::string::String,
    pub bindings: BTreeMap<std::string::String, std::string::String>,
    #[serde(default)]
    pub bindings_p2: BTreeMap<std::string::String, std::string::String>,
    // Per-modifier combo layers (issue #57), keyed by modifier ("ZL"/"ZR"/"L"/"R").
    // `#[serde(default)]` keeps pre-#57 catalog entries loading (absent = no combos).
    #[serde(default)]
    pub combo_layers: BTreeMap<std::string::String, BTreeMap<std::string::String, std::string::String>>,
    #[serde(default)]
    pub combo_layers_p2: BTreeMap<std::string::String, BTreeMap<std::string::String, std::string::String>>,
    /// Players 3 and 4 (issue #128), as player 2. Absent from every profile
    /// shared before them, which then read as those players' defaults
    /// (`to_keymap`).
    #[serde(default)]
    pub bindings_p3: BTreeMap<std::string::String, std::string::String>,
    #[serde(default)]
    pub bindings_p4: BTreeMap<std::string::String, std::string::String>,
    #[serde(default)]
    pub combo_layers_p3: BTreeMap<std::string::String, BTreeMap<std::string::String, std::string::String>>,
    #[serde(default)]
    pub combo_layers_p4: BTreeMap<std::string::String, BTreeMap<std::string::String, std::string::String>>,
    /// Per-game cursor speed preset index, -1 = unset (the game keeps its own /
    /// the default). Lives in a separate `.cursor` file locally; carried here so a
    /// shared profile restores the author's pointer speed too.
    #[serde(default = "default_cursor_speed")]
    pub cursor_speed: i32,
    /// Per-game "show cursor" toggle (default SHOWN), carried so a shared profile
    /// restores the author's pointer visibility choice too. `#[serde(default …)]`
    /// keeps pre-toggle catalog entries loading as SHOWN.
    #[serde(default = "crate::keymap::default_show_cursor")]
    pub show_cursor: bool,
}

fn default_cursor_speed() -> i32 {
    -1
}

impl Profile {
    pub fn title(&self) -> &str {
        &self.game.title
    }
    /// Rough completeness signal for ranking: how many P1 buttons are mapped.
    fn completeness(&self) -> usize {
        self.bindings.values().filter(|v| !v.is_empty()).count()
    }
    /// This profile's controls as a `Keymap` (base + combos), so preview diffs and
    /// apply share one representation. Cursor speed lives outside the keymap.
    pub fn to_keymap(&self) -> Keymap {
        let mut km = Keymap {
            version: 1,
            bindings: self.bindings.clone(),
            bindings_p2: self.bindings_p2.clone(),
            combo_layers: self.combo_layers.clone(),
            combo_layers_p2: self.combo_layers_p2.clone(),
            bindings_p3: self.bindings_p3.clone(),
            bindings_p4: self.bindings_p4.clone(),
            combo_layers_p3: self.combo_layers_p3.clone(),
            combo_layers_p4: self.combo_layers_p4.clone(),
            // Legacy single-layer fields are unused here (migration-only on load).
            bindings_layer2: BTreeMap::new(),
            bindings_layer2_p2: BTreeMap::new(),
            combo_modifier: std::string::String::new(),
            combo_modifier_p2: std::string::String::new(),
            // A copy from another game is the player's own controls, tagged
            // with where they came from (see `local_copies`).
            source: match self.id.strip_prefix(LOCAL_PREFIX) {
                Some(b) => std::format!("copy:{}", b),
                None => std::format!("community:{}", self.id),
            },
            show_cursor: self.show_cursor,
        };
        // The buttons the profile predates get what loading it would give
        // them, as a fresh keymap would. A player it says nothing about
        // (players 3 and 4 in every profile shared before #128, player 2
        // before #40) gets that player's defaults: left empty, the preview
        // listed every one of their buttons as going to "None", and applying
        // it took their keys away. A profile from before SL and SR (issue
        // #128) previewed them going to "None" too, when once applied they
        // take the profile's L and R.
        crate::keymap::merge_all_defaults(&mut km);
        km
    }
}

/// Parse the bundled catalog (skips any entry that fails to parse, loudly).
pub fn bundled() -> std::vec::Vec<Profile> {
    let mut out = std::vec::Vec::new();
    for (i, raw) in BUNDLED_JSON.iter().enumerate() {
        match serde_json::from_str::<Profile>(raw) {
            Ok(p) => out.push(p),
            Err(e) => crate::net::log(&std::format!(
                "profiles: bundled entry {} failed to parse: {}\n",
                i, e,
            )),
        }
    }
    out
}

/// Stable 64-bit content hash (FNV-1a, hex) of a `.swf` file, used as a match
/// key. NOT cryptographic — only the app ever computes it (on both the share
/// and the lookup side), so it just has to be deterministic across builds:
/// the value must never change, or every shared profile stops matching.
///
/// It reads the whole file, which the controls menu did on every visit: on New
/// Super Smash Flash (416 MB) a search sat for a long while (#116). So reads
/// are 256 KB (they were 8 KB: 32x the calls into the SD driver, for the same
/// bytes), and the result is kept for the session, per path and size. Nothing
/// is written anywhere, so a file changed between two sessions is hashed anew;
/// the size is taken from the open file, `std::fs::metadata` being unreliable
/// on Horizon.
pub fn swf_hash_of(path: &str) -> Option<std::string::String> {
    use std::io::{Seek, SeekFrom};
    static SESSION: std::sync::Mutex<std::vec::Vec<(std::string::String, u64, std::string::String)>> =
        std::sync::Mutex::new(std::vec::Vec::new());

    let mut file = File::open(path).ok()?;
    let size = file.seek(SeekFrom::End(0)).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    let cached = SESSION.lock().ok().and_then(|cache| {
        cache
            .iter()
            .find(|(p, s, _)| p == path && *s == size)
            .map(|(_, _, hash)| hash.clone())
    });
    if cached.is_some() {
        return cached;
    }

    let started = unsafe { ruffle_tick_now() };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325; // FNV offset basis
    let mut buf = std::vec![0u8; 256 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                for &b in &buf[..n] {
                    hash ^= b as u64;
                    hash = hash.wrapping_mul(0x0000_0100_0000_01b3); // FNV prime
                }
            }
            Err(_) => return None,
        }
    }
    let hash = std::format!("{:016x}", hash);
    // Once per file and session: the key a shared profile needs, and what the
    // read cost, which is the whole wait on a big game.
    let ticks = unsafe { ruffle_tick_now() }.wrapping_sub(started);
    let freq = unsafe { ruffle_tick_freq() }.max(1);
    crate::net::log(&std::format!(
        "profiles: swf hash {} for {} ({} MB in {} ms)\n",
        hash,
        path,
        size / (1024 * 1024),
        ticks.saturating_mul(1000) / freq,
    ));
    if let Ok(mut cache) = SESSION.lock() {
        cache.retain(|(p, _, _)| p != path);
        cache.push((std::string::String::from(path), size, hash.clone()));
    }
    Some(hash)
}

extern "C" {
    /// Monotonic system tick (`armGetSystemTick`). Only used here to SEED the
    /// one-time install id — the custom getrandom backend is a fixed-seed LCG
    /// (see `__getrandom_v03_custom` in lib.rs), so it can't give two installs
    /// different ids on its own.
    fn ruffle_tick_now() -> u64;
    /// Ticks per second of the same clock (`armGetSystemTickFreq`).
    fn ruffle_tick_freq() -> u64;
}

/// A short, per-INSTALL identifier (8 hex chars), generated once and persisted
/// to `sdmc:/flashnx/install_id`. It's appended to every shared profile's id so
/// two people sharing controls for the SAME game land on DIFFERENT files (they
/// coexist in the catalog) instead of clobbering each other — while this same
/// install re-sharing a game keeps the same id, so it UPDATES its own profile
/// rather than piling up duplicates. Not an identity/login: it's only a dedup
/// key, carries no personal data, and a fresh value on a reset SD is harmless.
///
/// Read once a session, then kept: it was a file read on every call, and
/// `is_mine` calls it for each profile, which made Settings, Profile's figures
/// cost 80 ms over 101 catalog entries (measured 2026-10-14) and the in-game
/// list of profiles read it for each row on every frame. Nothing but this
/// function writes the file, and only when there was none.
pub fn install_id() -> std::string::String {
    static CACHED: std::sync::Mutex<Option<std::string::String>> = std::sync::Mutex::new(None);
    if let Some(id) = CACHED.lock().ok().and_then(|g| g.clone()) {
        return id;
    }
    let id = install_id_uncached();
    if let Ok(mut g) = CACHED.lock() {
        *g = Some(id.clone());
    }
    id
}

/// `install_id` from the card, written there on the first run.
fn install_id_uncached() -> std::string::String {
    // Reuse an existing id if one is on the SD (either root, for legacy installs).
    {
        let p = crate::library::config_read_path("install_id");
        if let Some(txt) = read_small_file(&p) {
            let t = txt.trim();
            if t.len() >= 4 {
                return t.chars().take(16).filter(|c| c.is_ascii_hexdigit()).collect();
            }
        }
    }
    // First run: seed an xorshift from the boot tick (differs per install/boot),
    // mix a few rounds, keep 32 bits → 8 hex chars.
    let mut state = unsafe { ruffle_tick_now() } ^ 0x9E37_79B9_7F4A_7C15;
    if state == 0 {
        state = 0x2545_F491_4F6C_DD1D; // never seed the xorshift with all-zero
    }
    for _ in 0..8 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
    }
    let id = std::format!("{:08x}", state as u32);
    // Persist best-effort. If the write fails the id just regenerates next boot
    // (worst case: this install's future shares land as new files rather than
    // updates — never a clobber of someone else's profile).
    let path = crate::library::config_write_path("install_id");
    if std::fs::write(&path, id.as_bytes()).is_ok() {
        crate::sd::commit();
    }
    id
}

/// Read a tiny text file with the chunked-read workaround (Horizon newlib
/// dislikes large `std::fs::read` buffers). Returns None if absent/unreadable.
fn read_small_file(path: &str) -> Option<std::string::String> {
    let mut file = File::open(path).ok()?;
    let mut data = std::vec::Vec::new();
    let mut buf = [0u8; 256];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&buf[..n]),
            Err(_) => return None,
        }
        if data.len() > 4096 {
            break; // an install_id is 8 bytes; bail on anything absurd
        }
    }
    std::string::String::from_utf8(data).ok()
}

/// The longest nickname kept, in characters. The keyboard that asks for it is
/// sized to stop there (`net::prompt_pseudo`), so nothing typed is cut later.
pub const AUTHOR_MAX_CHARS: usize = 24;

/// The player's chosen nickname, shown next to their shared profiles so several
/// profiles for the same game are distinguishable. Empty if unset. It's an
/// anonymous LABEL only, not an identity — the install id stays the dedup key, so
/// two people picking the same nickname still never collide. Stored in
/// `sdmc:/flashnx/author`, capped to `AUTHOR_MAX_CHARS`.
pub fn author_name() -> std::string::String {
    {
        if let Some(txt) = read_small_file(&crate::library::config_read_path("author")) {
            let t = txt.trim();
            if !t.is_empty() {
                return t.chars().take(AUTHOR_MAX_CHARS).collect();
            }
        }
    }
    std::string::String::new()
}

/// Persist the player's nickname (RÉGLAGES > PSEUDO). Empty clears it.
pub fn set_author_name(name: &str) {
    let clean: std::string::String = name.trim().chars().take(AUTHOR_MAX_CHARS).collect();
    // Beside the LIBRARY, like everything else the app owns. These three files
    // were the last ones still writing to a hardcoded root while reading through
    // `config_read_path`: after a library move (#79) the nickname was written
    // where nothing would ever read it again, so it simply could not be changed.
    if clean.is_empty() {
        crate::library::config_remove_everywhere("author");
    } else if std::fs::write(crate::library::config_write_path("author"), clean.as_bytes()).is_err()
    {
        return;
    }
    crate::sd::commit();
}

/// Secret per-install token that proves ownership of this install's shared
/// profiles (#20). SERVER-generated on the first share (trust-on-first-use) and
/// returned in the share response; we persist it in an `owner_token` file beside
/// the library.
/// Required to UPDATE or DELETE our own profiles. Unlike `install_id` (a PUBLIC
/// dedup key, visible in every shared id), this never leaves the device except
/// over HTTPS to the relay. Empty until the first successful share. Hex/alnum.
fn owner_token() -> std::string::String {
    {
        if let Some(txt) = read_small_file(&crate::library::config_read_path("owner_token")) {
            let t: std::string::String =
                txt.trim().chars().take(64).filter(|c| c.is_ascii_alphanumeric()).collect();
            if !t.is_empty() {
                return t;
            }
        }
    }
    std::string::String::new()
}

/// Persist the owner token returned by the relay (idempotent; ignores empties).
fn set_owner_token(token: &str) {
    let clean: std::string::String =
        token.chars().take(64).filter(|c| c.is_ascii_alphanumeric()).collect();
    if clean.len() < 16 {
        return; // ignore junk / too-short to be a real token
    }
    if std::fs::write(crate::library::config_write_path("owner_token"), clean.as_bytes()).is_ok() {
        crate::sd::commit();
    }
}

/// True when `profile_id` was shared by THIS install (its id carries our
/// install-id suffix). The picker only offers "delete" on these. The real
/// authorization is the server-side owner-token check; this is just the UI gate.
pub fn is_mine(profile_id: &str) -> bool {
    let suffix = std::format!("-{}", install_id());
    suffix.len() > 1 && profile_id.ends_with(&suffix)
}

/// Normalize a title for fuzzy matching: lowercase, drop a trailing `.swf`, keep
/// only alphanumerics. "Super Mario 63!" and "super-mario_63" both become
/// "supermario63". Stripping `.swf` matters because the community catalog holds
/// the same game under both "Super Mario 63" and "Super Mario 63.swf" (the extension
/// leaked into the raw filename title) — without it they'd normalize to
/// "supermario63" vs "supermario63swf" and never fuzzy-match each other.
pub(crate) fn normalize_title(s: &str) -> std::string::String {
    let lower: std::string::String = s.chars().flat_map(|c| c.to_lowercase()).collect();
    let base = lower.strip_suffix(".swf").unwrap_or(&lower);
    base.chars().filter(|c| c.is_alphanumeric()).collect()
}

// ── Copy from another game (2026-10-09) ─────────────────────────────────────
// The APPLY picker ends with a COPY FROM ANOTHER GAME row. Picking it swaps the
// community list for the player's own games whose controls were set up, each
// wrapped as a local profile (`local:<basename>`), so the preview, the
// non-destructive apply and REVERT work on them unchanged. Applied, a copy is
// tagged `copy:<basename>`: still the player's own controls (sharing stays
// open), but `apply_keymap` does not back it up as user work, so a second copy
// never overwrites the backup of the controls the first one replaced. Sequels
// usually share their controls (Super Smash Flash 1 and 2, Papa Louie 2 and
// 3), and even Steam Input has no way to copy a layout between games.

/// Id of the COPY FROM ANOTHER GAME row (never a real profile id).
pub const COPY_ROW_ID: &str = "\u{1}copy-from-game";
const LOCAL_PREFIX: &str = "local:";
/// Rows the picker shows at once; longer lists scroll
/// (`draw_library_list_modal_window`). Ten made the modal as tall as the
/// screen (140 + 52 per row + 60 px), touching its top and bottom edges.
pub const PICKER_VISIBLE_ROWS: usize = 8;

pub fn is_copy_row(id: &str) -> bool {
    id == COPY_ROW_ID
}

pub fn is_local(id: &str) -> bool {
    id.starts_with(LOCAL_PREFIX)
}

fn blank_profile(id: std::string::String, title: std::string::String) -> Profile {
    Profile {
        schema: 1,
        id,
        game: ProfileGame { title, fp_uuid: std::string::String::new(), swf_hash: std::string::String::new() },
        author: std::string::String::new(),
        verified: false,
        notes: std::string::String::new(),
        bindings: BTreeMap::new(),
        bindings_p2: BTreeMap::new(),
        combo_layers: BTreeMap::new(),
        combo_layers_p2: BTreeMap::new(),
        bindings_p3: BTreeMap::new(),
        bindings_p4: BTreeMap::new(),
        combo_layers_p3: BTreeMap::new(),
        combo_layers_p4: BTreeMap::new(),
        cursor_speed: -1,
        show_cursor: true,
    }
}

/// The community matches as the picker shows them, then the COPY FROM
/// ANOTHER GAME row.
pub fn with_copy_row(mut matches: std::vec::Vec<Match>) -> std::vec::Vec<Match> {
    matches.push(Match {
        profile: blank_profile(COPY_ROW_ID.into(), crate::loc::s().profile_copy_row.into()),
        kind: MatchKind::Title,
        applied: 0,
    });
    matches
}

fn title_words(s: &str) -> std::vec::Vec<std::string::String> {
    let lower: std::string::String = s.chars().flat_map(|c| c.to_lowercase()).collect();
    let base = lower.strip_suffix(".swf").unwrap_or(&lower);
    base.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

/// The player's other games with controls of their own, as local profiles:
/// sequels first (most title words in common with `title`), then the most
/// recently played, every one of them. Skips `basename` itself, games whose sidecar
/// is still the default controls, and games whose controls already equal this
/// one's (copying them would change nothing).
pub fn local_copies(basename: &str, title: &str) -> std::vec::Vec<Match> {
    let current = crate::keymap::effective_for(basename);
    let current_speed = crate::keymap::cursor_speed_for(basename);
    let default = crate::keymap::default_effective();
    let words = title_words(title);
    let mut scored: std::vec::Vec<(usize, u64, Match)> = std::vec::Vec::new();
    for (other, name) in crate::library::owned_games() {
        if other == basename || !crate::keymap::has_own_keymap(&other) {
            continue;
        }
        let km = crate::keymap::effective_for(&other);
        let speed = crate::keymap::cursor_speed_for(&other);
        if crate::keymap::binding_diff_rows(&km, &default).is_empty() && speed < 0 && km.show_cursor {
            continue;
        }
        if crate::keymap::binding_diff_rows(&km, &current).is_empty() && speed == current_speed {
            continue;
        }
        let shared = title_words(&name).iter().filter(|w| words.contains(w)).count();
        let mut p = blank_profile(std::format!("{}{}", LOCAL_PREFIX, other), name);
        p.bindings = km.bindings;
        p.bindings_p2 = km.bindings_p2;
        p.combo_layers = km.combo_layers;
        p.combo_layers_p2 = km.combo_layers_p2;
        p.bindings_p3 = km.bindings_p3;
        p.bindings_p4 = km.bindings_p4;
        p.combo_layers_p3 = km.combo_layers_p3;
        p.combo_layers_p4 = km.combo_layers_p4;
        p.cursor_speed = speed;
        p.show_cursor = km.show_cursor;
        scored.push((shared, crate::playtime::get_last(&other), Match { profile: p, kind: MatchKind::Title, applied: 0 }));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    scored.into_iter().map(|(_, _, m)| m).collect()
}

/// How a profile matched the local game — drives the UI (exact = offer to
/// apply; fuzzy = only suggest, the user confirms it's the right game).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchKind {
    Uuid,
    Hash,
    Title,
}

#[derive(Clone)]
pub struct Match {
    pub profile: Profile,
    pub kind: MatchKind,
    /// "Most applied" popularity count from the relay (#20, Phase 3); 0 when
    /// unknown / the counter is unavailable.
    pub applied: u32,
}

/// Find profiles for a game identified by its Flashpoint UUID (may be empty),
/// `.swf` hash (may be empty), and display title. Exact matches (UUID/hash)
/// come first, then title suggestions; within each, verified + more-complete
/// profiles rank higher. Phase 1 searches only the bundled catalog.
pub fn matches_for(fp_uuid: &str, swf_hash: &str, title: &str) -> std::vec::Vec<Match> {
    let title_norm = normalize_title(title);
    let mut matches: std::vec::Vec<Match> = std::vec::Vec::new();
    for p in bundled() {
        let kind = if !fp_uuid.is_empty() && p.game.fp_uuid == fp_uuid {
            Some(MatchKind::Uuid)
        } else if !swf_hash.is_empty() && p.game.swf_hash == swf_hash {
            Some(MatchKind::Hash)
        } else if !title_norm.is_empty() && normalize_title(&p.game.title) == title_norm {
            Some(MatchKind::Title)
        } else {
            None
        };
        if let Some(kind) = kind {
            matches.push(Match { profile: p, kind, applied: 0 });
        }
    }
    // Exact (UUID/hash) before fuzzy (title); then verified; then completeness.
    matches.sort_by(|a, b| {
        let exact = |m: &Match| m.kind != MatchKind::Title;
        exact(b)
            .cmp(&exact(a))
            .then(b.profile.verified.cmp(&a.profile.verified))
            .then(b.profile.completeness().cmp(&a.profile.completeness()))
    });
    matches
}

// ── Phase 2: online community catalog ───────────────────────────────────────
//
// The catalog lives on the dedicated `community-profiles` branch: an
// `index.json` (match keys + file names) plus one `<id>.profile.json` per entry,
// at the branch root. The app fetches the index once per session, then a profile
// file on demand when it matches the open game. Shares are auto-pushed onto this
// branch by the relay Worker (`handleProfileShare`), which also maintains
// index.json — the app only ever READS these (see `share()` for the upload side).

// We read the catalog through the GitHub **API** (contents endpoint) rather than
// raw.githubusercontent.com. raw has BOTH a CDN cache AND an origin propagation
// delay, so a just-shared profile wouldn't appear for seconds-to-minutes (a
// `?cb=` busts the CDN but not the origin lag). The API reads straight from git
// → always fresh. It returns the file as base64 JSON, which we decode.
// Dedicated orphan `community-profiles` branch so shares never touch `main`.
const GH_API_BASE: &str = "https://api.github.com/repos/Jonathan8520/FlashNX/contents/";
const GH_REF: &str = "community-profiles";

/// Fetch a file from the catalog branch via the GitHub API and return its text.
/// The API responds `{ "content": "<base64>", "encoding": "base64" }`; we decode
/// it. `_=<tick>` defeats any conditional caching. None on any failure (network,
/// rate limit, missing file).
fn gh_api_fetch_text(path: &str, cap: usize) -> Option<std::string::String> {
    let bytes = crate::net::http_get(&gh_api_url(path), cap).ok()?;
    gh_api_decode(bytes)
}

/// The GitHub API's address of `path` on the catalog branch.
fn gh_api_url(path: &str) -> std::string::String {
    std::format!("{}{}?ref={}&_={}", GH_API_BASE, path, GH_REF, unsafe { ruffle_tick_now() })
}

/// A file's text out of the GitHub API's answer (base64 in a JSON object).
fn gh_api_decode(bytes: std::vec::Vec<u8>) -> Option<std::string::String> {
    let text = std::string::String::from_utf8(bytes).ok()?;
    #[derive(serde::Deserialize)]
    struct ApiFile {
        #[serde(default)]
        content: std::string::String,
    }
    let f: ApiFile = serde_json::from_str(&text).ok()?;
    let decoded = base64_decode(&f.content)?;
    std::string::String::from_utf8(decoded).ok()
}

/// Minimal standard-base64 decoder (GitHub wraps `content` at 60 cols with
/// newlines, which we skip). Avoids pulling a crate for this one use.
fn base64_decode(s: &str) -> Option<std::vec::Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None, // whitespace / padding → skipped
        }
    }
    let mut out = std::vec::Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u32;
    for &c in s.as_bytes() {
        if c == b'=' {
            break;
        }
        let Some(v) = val(c) else { continue };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

#[derive(Debug, Clone, Deserialize)]
struct IndexEntry {
    id: std::string::String,
    #[serde(default)]
    title: std::string::String,
    #[serde(default)]
    fp_uuid: std::string::String,
    #[serde(default)]
    swf_hash: std::string::String,
    /// Path of the profile file on the branch, relative to its root. Grouped
    /// under a per-game folder now (e.g. "super-mario-63/super-mario-63-ab12-cd34
    /// .profile.json"); the app just GETs it via the API, so the layout is opaque.
    file: std::string::String,
    #[serde(default)]
    verified: bool,
}

static ONLINE_INDEX: std::sync::Mutex<Option<std::vec::Vec<IndexEntry>>> =
    std::sync::Mutex::new(None);
static INDEX_TRIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether the last catalog read succeeded. Starts true so a picker opened before
/// any fetch does not accuse the network of anything.
static INDEX_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Whether every profile file the last picker needed could be read. The
/// index stays cached for the session, so once the console goes offline the
/// index still names this game's profiles while their files all fail: the
/// list came back empty and said "no profile for this game yet".
static FILES_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Fetch + cache the online catalog index (once per session). A network failure
/// caches an empty index so we don't re-hit it on every picker open.
fn fetch_index() -> std::vec::Vec<IndexEntry> {
    use std::sync::atomic::Ordering;
    if INDEX_TRIED.load(Ordering::Relaxed) {
        return ONLINE_INDEX
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_default();
    }
    // Fetch via the GitHub API (fresh; raw.githubusercontent lags new commits).
    take_index(gh_api_fetch_text("index.json", INDEX_CAP))
}

/// The most the index's API answer may weigh. The contents API serves a file
/// of at most 1 MB this way (past it `content` comes back empty), and its
/// answer is that file in base64 plus a few fields: 1.40 times the file,
/// measured on the live index (35 559 bytes in, 49 854 out, 2026-12-15). So
/// 1.5 MiB holds the largest index GitHub will ever send here, about 3 900
/// profiles. It was 256 KiB, about 720 profiles: a cap the versions already
/// installed keep, and past which they lose the whole catalog at once.
const INDEX_CAP: usize = 1536 * 1024;

/// The catalog index's text (or its failure) into the session's cache.
fn take_index(text: Option<std::string::String>) -> std::vec::Vec<IndexEntry> {
    use std::sync::atomic::Ordering;
    match text {
        Some(text) => {
            // A parse failure is NOT an empty catalog. `unwrap_or_default` made it
            // one, logged it as "index fetched (0 entries)" and cached that as a
            // success for the whole session — and past 1 MB the GitHub API returns
            // an empty `content`, so this is the branch that actually fires.
            let Ok(entries) = serde_json::from_str::<std::vec::Vec<IndexEntry>>(&text) else {
                crate::net::log("profiles: index is not valid JSON - catalog unavailable\n");
                INDEX_OK.store(false, Ordering::Relaxed);
                return std::vec::Vec::new();
            };
            crate::net::log(&std::format!(
                "profiles: index fetched ({} entries)\n",
                entries.len(),
            ));
            // Cache ONLY a successful fetch, so a transient failure retries on the
            // next picker open instead of sticking empty for the whole session.
            if let Ok(mut g) = ONLINE_INDEX.lock() {
                *g = Some(entries.clone());
            }
            INDEX_OK.store(true, Ordering::Relaxed);
            INDEX_TRIED.store(true, Ordering::Relaxed);
            entries
        }
        None => {
            crate::net::log("profiles: index fetch failed (api)\n");
            INDEX_OK.store(false, Ordering::Relaxed);
            std::vec::Vec::new()
        }
    }
}

/// False when the last catalog read did not happen — no connection, a wrong
/// clock (TLS), a GitHub error, a body that will not parse.
///
/// The pickers used to state "NO PROFILE FOR THIS GAME YET. SHARE YOURS TO HELP!"
/// in exactly that case: a false claim about other people's work, plus an
/// invitation to act on it, on the most ordinary trigger there is — an offline
/// console.
pub fn catalog_unavailable() -> bool {
    use std::sync::atomic::Ordering;
    !INDEX_OK.load(Ordering::Relaxed) || !FILES_OK.load(Ordering::Relaxed) || crate::net::offline()
}

/// What a picker that found nothing says: no connection at all, a catalog
/// that could not be read, or truly no profile for this game.
pub fn empty_notice() -> &'static str {
    let lc = crate::loc::s();
    if crate::net::offline() {
        lc.err_no_internet
    } else if catalog_unavailable() {
        lc.profile_catalog_offline
    } else {
        lc.profile_none
    }
}

/// Drop the cached online catalog + apply counts so the next picker open
/// re-fetches them. Called after a share so the player sees their own profile
/// appear without relaunching (we read via the GitHub API, which is fresh).
pub fn invalidate_online_cache() {
    use std::sync::atomic::Ordering;
    INDEX_TRIED.store(false, Ordering::Relaxed);
    if let Ok(mut g) = ONLINE_INDEX.lock() {
        *g = None;
    }
    COUNTS_TRIED.store(false, Ordering::Relaxed);
    if let Ok(mut g) = COUNTS.lock() {
        *g = None;
    }
}

/// Online profiles matching the game (one HTTPS GET per matching index entry,
/// usually 0–2). Network-bound — only call from a hoisted flow.
fn online_matches_for(fp_uuid: &str, swf_hash: &str, title: &str) -> std::vec::Vec<Match> {
    let title_norm = normalize_title(title);
    let mut out = std::vec::Vec::new();
    FILES_OK.store(true, std::sync::atomic::Ordering::Relaxed);
    for e in fetch_index() {
        let kind = if !fp_uuid.is_empty() && e.fp_uuid == fp_uuid {
            MatchKind::Uuid
        } else if !swf_hash.is_empty() && e.swf_hash == swf_hash {
            MatchKind::Hash
        } else if !title_norm.is_empty() && normalize_title(&e.title) == title_norm {
            MatchKind::Title
        } else {
            continue;
        };
        // Fetch the profile file via the API too (fresh): a file gets overwritten
        // in place on re-share, and a just-shared file lags on raw — fetching it
        // from the API means it shows up immediately.
        match gh_api_fetch_text(&e.file, 64 * 1024) {
            Some(text) => {
                if let Ok(p) = serde_json::from_str::<Profile>(&text) {
                    out.push(Match { profile: p, kind, applied: 0 });
                } else {
                    crate::net::log(&std::format!("profiles: parse {} failed\n", e.file));
                }
            }
            None => {
                crate::net::log(&std::format!("profiles: fetch {} failed (api)\n", e.file));
                FILES_OK.store(false, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    out
}

/// All matches (bundled + online), deduped by profile id (bundled wins), sorted
/// exact-before-fuzzy / verified / completeness. The entry point the picker
/// uses; does network, so call it hoisted.
pub fn all_matches_for(fp_uuid: &str, swf_hash: &str, title: &str) -> std::vec::Vec<Match> {
    let mut matches = matches_for(fp_uuid, swf_hash, title); // bundled
    let mut seen: std::collections::BTreeSet<std::string::String> =
        matches.iter().map(|m| m.profile.id.clone()).collect();
    for m in online_matches_for(fp_uuid, swf_hash, title) {
        if seen.insert(m.profile.id.clone()) {
            matches.push(m);
        }
    }
    // Popularity signal (#20, Phase 3): tag each with its "most applied" count.
    let counts = fetch_counts();
    for m in matches.iter_mut() {
        m.applied = counts.get(&m.profile.id).copied().unwrap_or(0);
    }
    matches.sort_by(|a, b| {
        let exact = |m: &Match| m.kind != MatchKind::Title;
        exact(b)
            .cmp(&exact(a))
            .then(b.profile.verified.cmp(&a.profile.verified))
            .then(b.applied.cmp(&a.applied))
            .then(b.profile.completeness().cmp(&a.profile.completeness()))
    });
    matches
}

// ── Phase 3: "most applied" popularity counter (via the relay Worker + KV) ───

/// Build a relay URL for `path` from the bug-report endpoint (same Worker).
fn worker_url(path: &str) -> std::string::String {
    let ep = crate::bugreport::BUG_REPORT_ENDPOINT;
    let base = ep.strip_suffix("/report").unwrap_or(ep);
    std::format!("{}{}", base, path)
}

static COUNTS: std::sync::Mutex<Option<std::collections::BTreeMap<std::string::String, u32>>> =
    std::sync::Mutex::new(None);
static COUNTS_TRIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Fetch + cache the per-profile apply counts (once per session). Empty on any
/// failure (the picker then just orders by verified + completeness).
fn fetch_counts() -> std::collections::BTreeMap<std::string::String, u32> {
    use std::sync::atomic::Ordering;
    if COUNTS_TRIED.load(Ordering::Relaxed) {
        return COUNTS.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    }
    match crate::net::http_get(&worker_url("/counts"), 64 * 1024) {
        // Only an answer counts as tried: a request made offline is asked
        // again at the next picker, once the console is back online.
        Ok(bytes) => take_counts(bytes),
        Err(_) => std::collections::BTreeMap::new(),
    }
}

/// The counters' answer into the session's cache.
fn take_counts(bytes: std::vec::Vec<u8>) -> std::collections::BTreeMap<std::string::String, u32> {
    let map = std::string::String::from_utf8(bytes)
        .ok()
        .and_then(|t| serde_json::from_str::<std::collections::BTreeMap<std::string::String, u32>>(&t).ok())
        .unwrap_or_default();
    COUNTS_TRIED.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut g) = COUNTS.lock() {
        *g = Some(map.clone());
    }
    map
}

// ── Settings › Profile: the player's figures ──────────────────────────────

/// Where the catalog index and the counters are, for a caller that fetches
/// them itself, off the frame (Settings, through the thumbnail pool): the
/// pickers' own reads block, behind their loading card.
pub fn index_request_url() -> std::string::String {
    gh_api_url("index.json")
}

pub fn counts_request_url() -> std::string::String {
    worker_url("/counts")
}

/// Whether the index and the counters are already in this session's cache.
pub fn index_cached() -> bool {
    INDEX_TRIED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn counts_cached() -> bool {
    COUNTS_TRIED.load(std::sync::atomic::Ordering::Relaxed)
}

/// An index fetched by `index_request_url` into the cache, as `fetch_index`
/// would have it. False when it is not a readable index.
pub fn ingest_index(bytes: std::vec::Vec<u8>) -> bool {
    take_index(gh_api_decode(bytes));
    index_cached()
}

/// Counters fetched by `counts_request_url` into the cache.
pub fn ingest_counts(bytes: std::vec::Vec<u8>) {
    take_counts(bytes);
}

/// Réglages › Profil's figures: the player's own shared profiles, and the
/// whole catalog's.
#[derive(Clone, Copy)]
pub struct ShareStats {
    /// Profiles shared from this console.
    pub mine: usize,
    /// The times they were applied, by anyone (the counters do not say who,
    /// so the player's own applies are in it). `None` while the counters are
    /// not in.
    pub applied: Option<u32>,
    /// Every profile in the catalog.
    pub total: usize,
    /// The games they are for, one per SWF: two versions of a game count twice.
    pub games: usize,
    /// The consoles they were shared from (the install part of each id).
    pub players: usize,
}

/// The figures, from the cached index and counters. `None` while the index is
/// not in. Copies the index: once when it comes in, not every frame.
pub fn share_stats() -> Option<ShareStats> {
    let index = ONLINE_INDEX.lock().ok().and_then(|g| g.clone())?;
    let counts = COUNTS.lock().ok().and_then(|g| g.clone());
    let mine: std::vec::Vec<&IndexEntry> = index.iter().filter(|e| is_mine(&e.id)).collect();
    let applied = counts
        .as_ref()
        .map(|counts| mine.iter().map(|e| counts.get(&e.id).copied().unwrap_or(0)).sum());
    let mut games = std::collections::BTreeSet::new();
    let mut players = std::collections::BTreeSet::new();
    for e in &index {
        games.insert(if !e.swf_hash.is_empty() {
            e.swf_hash.clone()
        } else if !e.fp_uuid.is_empty() {
            e.fp_uuid.clone()
        } else {
            normalize_title(&e.title)
        });
        players.insert(install_of(&e.id).unwrap_or(&e.id).to_string());
    }
    Some(ShareStats { mine: mine.len(), applied, total: index.len(), games: games.len(), players: players.len() })
}

/// The install a catalog id was shared from: its last part, 8 hex digits
/// (`<slug>-<game>-<install>`). `None` for an id without one.
fn install_of(id: &str) -> Option<&str> {
    let (_, last) = id.rsplit_once('-')?;
    (last.len() == 8 && last.bytes().all(|b| b.is_ascii_hexdigit())).then_some(last)
}

/// One of the player's shared profiles, as Réglages › Profil lists them.
pub struct MyShared {
    /// The game's name, as the library showed it when the profile was shared.
    pub title: std::string::String,
    /// The times it was applied (0 while the counters are not in).
    pub applied: u32,
}

/// The player's shared profiles, the most applied first, then by name. Empty
/// while the index is not in.
pub fn my_shared() -> std::vec::Vec<MyShared> {
    let index = ONLINE_INDEX.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    let counts = COUNTS.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    let mut out: std::vec::Vec<MyShared> = index
        .iter()
        .filter(|e| is_mine(&e.id))
        .map(|e| MyShared { title: e.title.clone(), applied: counts.get(&e.id).copied().unwrap_or(0) })
        .collect();
    out.sort_by(|a, b| {
        b.applied
            .cmp(&a.applied)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    out
}

#[derive(serde::Serialize)]
struct AppliedBody<'a> {
    id: &'a str,
}

/// Best-effort: bump a profile's "applied" count on the relay (#20, Phase 3).
/// Fire-and-forget — failures (offline, counter unconfigured) are ignored. Call
/// from a hoisted flow; the POST blocks for the round-trip.
pub fn record_applied(id: &str) {
    // A copy from one of the player's own games is not a catalog profile.
    if is_local(id) || is_copy_row(id) {
        return;
    }
    let body = match serde_json::to_string(&AppliedBody { id }) {
        Ok(b) => b,
        Err(_) => return,
    };
    let _ = crate::net::post_json(&worker_url("/applied"), &body, 4096);
}

/// Apply `profile` to `basename`'s keymap sidecar (non-destructive: backs up a
/// hand-made keymap first). Tags the result `source = "community:<id>"`.
pub fn apply(basename: &str, profile: &Profile) -> bool {
    // Combos (issue #57) travel with the profile now (empty for pre-#57 entries,
    // so applying them clears combos — still non-destructive: apply_keymap backs
    // up the user's whole sidecar first).
    let km = profile.to_keymap();
    let ok = crate::keymap::apply_keymap(basename, &km);
    // Cursor speed lives in its own `.cursor` file. Apply the profile's if set
    // (>= 0); leave the game's own untouched when the profile carries none (-1).
    // The `_from_profile` variant: the plain one ends in `mark_controls_touched`,
    // which would rewrite the `community:<id>` tag `apply_keymap` just set back to
    // "user" and make this install claim someone else's profile as its own work.
    if ok && profile.cursor_speed >= 0 {
        crate::keymap::set_cursor_speed_from_profile(basename, profile.cursor_speed);
    }
    ok
}

// ── Sharing (reuses the bug-report relay, issue #20) ────────────────────────

#[derive(serde::Serialize)]
struct SharePayload<'a> {
    /// Tells the relay Worker this is a profile share (auto-pushed), not a
    /// bug/suggestion (which open issues).
    kind: &'a str,
    app_version: &'a str,
    lang: &'a str,
    title: &'a str,
    fp_uuid: &'a str,
    swf_hash: &'a str,
    /// Per-install dedup suffix (see `install_id`): lets several people share
    /// the same game without overwriting each other, while letting THIS install
    /// update its own profile on a re-share.
    install_id: &'a str,
    /// Optional display nickname (see `author_name`): shown next to the profile in
    /// the picker so several profiles for one game are distinguishable.
    author: &'a str,
    /// Secret owner token (see `owner_token`). Empty on the very first share; the
    /// relay then claims this install and returns a freshly-minted token. Required
    /// to update or delete this profile afterwards.
    owner_token: &'a str,
    bindings: &'a BTreeMap<std::string::String, std::string::String>,
    bindings_p2: &'a BTreeMap<std::string::String, std::string::String>,
    // Per-modifier combo layers (issue #57) + per-game cursor speed, so a shared
    // profile carries the WHOLE control setup. The relay Worker must store these too
    // (worker.js) — a client-only change would be dropped there.
    combo_layers: &'a BTreeMap<std::string::String, BTreeMap<std::string::String, std::string::String>>,
    combo_layers_p2: &'a BTreeMap<std::string::String, BTreeMap<std::string::String, std::string::String>>,
    // Players 3 and 4 (issue #128): the relay Worker must store these too.
    bindings_p3: &'a BTreeMap<std::string::String, std::string::String>,
    bindings_p4: &'a BTreeMap<std::string::String, std::string::String>,
    combo_layers_p3: &'a BTreeMap<std::string::String, BTreeMap<std::string::String, std::string::String>>,
    combo_layers_p4: &'a BTreeMap<std::string::String, BTreeMap<std::string::String, std::string::String>>,
    cursor_speed: i32,
    /// Per-game pointer-visibility toggle (default true). The relay Worker must
    /// store this too (worker.js) or a shared "cursor hidden" profile reverts to
    /// shown for everyone else.
    show_cursor: bool,
}

/// Submit the player's current controls for a game as a community profile.
/// Goes through the SAME relay + endpoint as bug reports (no login, token stays
/// server-side), but the Worker AUTO-PUSHES it straight onto the
/// `community-profiles` branch (no manual curation). Returns a localized error
/// on failure.
/// Returns the catalog `id` the Worker assigned on success, so the caller can
/// tag the local keymap as "this is now catalog profile <id>" (blocks pointless
/// re-shares + marks it active in the picker).
pub fn share(
    title: &str,
    fp_uuid: &str,
    swf_hash: &str,
    km: &Keymap,
    cursor_speed: i32,
) -> Result<std::string::String, std::string::String> {
    // Drop a trailing ".swf" so the catalog stores/shows "Super Mario 63", not
    // "Super Mario 63.swf" — keeps titles (and the worker-derived id) clean and
    // lets new shares fuzzy-match older clean-titled entries for the same game.
    let title = if title.to_ascii_lowercase().ends_with(".swf") {
        title[..title.len() - 4].trim_end()
    } else {
        title
    };
    let install = install_id();
    let author = author_name();
    let token = owner_token(); // empty on the first share; the relay mints one
    let payload = SharePayload {
        kind: "profile",
        app_version: crate::bugreport::APP_VERSION,
        lang: crate::loc::current().code(),
        title,
        fp_uuid,
        swf_hash,
        install_id: &install,
        author: &author,
        owner_token: &token,
        bindings: &km.bindings,
        bindings_p2: &km.bindings_p2,
        combo_layers: &km.combo_layers,
        combo_layers_p2: &km.combo_layers_p2,
        bindings_p3: &km.bindings_p3,
        bindings_p4: &km.bindings_p4,
        combo_layers_p3: &km.combo_layers_p3,
        combo_layers_p4: &km.combo_layers_p4,
        cursor_speed,
        show_cursor: km.show_cursor,
    };
    let body = serde_json::to_string(&payload)
        .map_err(|e| std::format!("encode failed: {}", e))?;
    crate::net::log(&std::format!("profiles: sharing '{}' ({} bytes)\n", title, body.len()));
    let resp = crate::net::post_json(crate::bugreport::BUG_REPORT_ENDPOINT, &body, 16 * 1024)?;
    // Parse the Worker's { ok, id, token, error }. Previously we treated any HTTP
    // response as success — a worker-side failure (e.g. token can't write) then
    // showed a false "shared OK". Now an `ok:false` surfaces the real error.
    #[derive(serde::Deserialize)]
    struct ShareResp {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        id: std::string::String,
        /// Owner token (#20): present on the first share for this install (and on
        /// re-claims). Persist it so later updates/deletes can authenticate.
        #[serde(default)]
        token: std::string::String,
        #[serde(default)]
        error: std::string::String,
    }
    let parsed: ShareResp = std::string::String::from_utf8(resp)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(ShareResp {
            ok: false,
            id: std::string::String::new(),
            token: std::string::String::new(),
            error: std::string::String::new(),
        });
    if parsed.ok {
        if !parsed.token.is_empty() {
            set_owner_token(&parsed.token);
        }
        Ok(parsed.id)
    } else {
        Err(if parsed.error.is_empty() {
            crate::loc_ui::ui().profile_share_failed.to_string()
        } else {
            parsed.error
        })
    }
}

/// Ask the relay to REMOVE one of our own shared profiles (#20). Ownership is
/// proved server-side by the install's secret owner token (plus the id carrying
/// our install suffix), so this can only ever delete profiles we shared. Returns
/// a localized error string on failure. Call from a hoisted flow — the HTTPS POST
/// blocks for the round-trip.
pub fn delete(id: &str) -> Result<(), std::string::String> {
    let install = install_id();
    let token = owner_token();
    if token.is_empty() {
        // No token on this device → we never shared from here (or the SD was
        // reset). Nothing we can prove ownership of.
        return Err(crate::loc::s().profile_del_not_mine.to_string());
    }
    #[derive(serde::Serialize)]
    struct DeletePayload<'a> {
        kind: &'a str,
        id: &'a str,
        install_id: &'a str,
        owner_token: &'a str,
    }
    let payload = DeletePayload {
        kind: "profile_delete",
        id,
        install_id: &install,
        owner_token: &token,
    };
    let body = serde_json::to_string(&payload).map_err(|e| std::format!("encode failed: {}", e))?;
    crate::net::log(&std::format!("profiles: deleting '{}'\n", id));
    let resp = crate::net::post_json(crate::bugreport::BUG_REPORT_ENDPOINT, &body, 4096)?;
    #[derive(serde::Deserialize)]
    struct DelResp {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        error: std::string::String,
    }
    let parsed: DelResp = std::string::String::from_utf8(resp)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(DelResp { ok: false, error: std::string::String::new() });
    if parsed.ok {
        // Drop the cached catalog so the picker stops showing the deleted profile.
        invalidate_online_cache();
        Ok(())
    } else {
        Err(if parsed.error.is_empty() {
            crate::loc_ui::ui().profile_delete_failed.to_string()
        } else {
            parsed.error
        })
    }
}
