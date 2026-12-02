# FlashNX: technical guide

**FlashNX** is a homebrew Flash player for the Nintendo Switch (`.nro`). It runs AS1/AS2 `.swf` games and much of AS3 straight from the SD card.

**Powered by [Ruffle](https://github.com/ruffle-rs/ruffle)** (Apache-2.0 / MIT). Ruffle's Rust core (SWF parsing, the AVM1 and AVM2 virtual machines) is compiled for the Switch and runs natively, and FlashNX wires a Switch stack onto it: its own OpenGL backend (switch-mesa), a compiler from AVM2 bytecode to ARM code (the JIT, see [patches/README.md](patches/README.md)), an audren audio backend, SD storage, the launcher and its HOME-menu tiles, the in-game controls editor, a native libnx exception handler, a patched fork of jpeg-decoder for newlib. What a game needs from Flash itself is Ruffle's work: see [ruffle.rs/compatibility](https://ruffle.rs/compatibility).

> **About the name**: the local folder and older scripts still say `flash-for-switch`, the project's first name, and the Rust crate is `ruffle_switch` (`libruffle_switch.a`). **FlashNX** is the name everywhere the player sees it: the UI, the `.nacp`, the `.nro` and the SD folder (`sdmc:/flashnx/`).

> This document is a reference for building, testing and contributing, not a log: the history is in `git log` and the [CHANGELOG](CHANGELOG.md).

## Architecture decision

**Chosen option: switch-mesa (OpenGL)**, rather than dawn-switch (WebGPU):
- switch-mesa is mature (`dkp-pacman -S switch-mesa`), used in production by ScummVM, PPSSPP, RetroArch.
- dawn-switch is a 1-commit POC, depends on NVK Switch that is not publicly sourced.
- wgpu's GL backend *"only seems to work under a Mesa context"*, and switch-mesa **is** a Mesa context.

**Hybrid C++/Rust** strategy (Ruffle requires `std`, not `no_std` → newlib via devkitPro):

```
cpp/ (devkitPro)  →  rust staticlib (Ruffle + backends)  →  switch-mesa GL  →  GPU Tegra X1
```

## Project structure

```
flash-for-switch/
├── cpp/                          # the libnx program (devkitPro)
│   ├── Makefile                  # devkitPro switch template + APP_TITLE/AUTHOR/VERSION + --icon/--nacp + optional --romfsdir
│   ├── romfs/                    # absent by default; one .swf here = self-contained single-game .nro (#106)
│   ├── src/
│   │   ├── main.cpp              # libnx init + Ruffle worker thread + applet loop + input
│   │   ├── pad_read.cpp          # controllers read like libnx's padUpdate, a lone Joy-Con turned upright (#128)
│   │   ├── usb_input.cpp         # USB keyboard and mouse (#154)
│   │   ├── gl_context.cpp        # EGL/GL via switch-mesa, EGL_STENCIL_SIZE=8
│   │   ├── audio.cpp             # libnx audren wrapper + worker thread + synthesised interface sounds
│   │   ├── exception.cpp         # native __libnx_exception_handler (symbolizable crash log)
│   │   ├── swf_picker.cpp        # SD scan via opendir/readdir (works around the Horizon read_dir bug)
│   │   ├── net.cpp               # swkbd prompts + HTTPS (libcurl): sync GET/POST, async downloads, HEAD size
│   │   ├── nsp.cpp               # HOME-menu tiles: builds the three NCAs and installs them via ncm/ns
│   │   ├── updater.cpp           # FlashNX updating itself (the C++ half of rust/src/updater.rs)
│   │   ├── save_writer.cpp       # game saves written off the game thread
│   │   ├── flashnx_jit.c         # code memory for the AVM2 JIT
│   │   ├── flashnx_heap.c        # the heap: big blocks at the top, everything else at the bottom
│   │   ├── flashnx_bigheap.c     #   (+ the bookkeeping of the big blocks)
│   │   ├── sqlite_flashnx.c      # read-only SQLite for Happy Wheels' level server (#130)
│   │   ├── sqlite_vfs.c          #   (+ its only file system)
│   │   ├── prof.cpp              # sampling profiler, off unless sdmc:/switch/FlashNX/prof.on exists
│   │   ├── input.cpp             # empty placeholder
│   │   └── ruffle_bridge.cpp     # ruffle_log_cstr + getrandom + sysconf stubs + svcGetInfo RAM + clocks
│   ├── include/                  # ruffle_bridge.h, pad_read.h, usb_input.h, flashnx_bigheap.h
│   └── third_party/              # built in: gme (chip music), libdrm_nouveau (modified), sqlite
├── forwarder/                    # the program a HOME-menu tile runs: nx-hbloader (ISC) pointed at FlashNX
│   ├── forwarder.json            # NPDM for npdmtool; the program ID here is a placeholder, rewritten per tile
│   └── source/main.c             # the only change from upstream: which NRO to load, and with which argument
├── rust/                         # the Rust staticlib: Ruffle + FlashNX's backends and launcher
│   ├── Cargo.toml                # crate-type = ["staticlib"], ruffle_core features [audio, mp3, nellymoser, default_font, flashnx_jit] + jpeg-decoder patch
│   ├── rust-toolchain.toml       # nightly-x86_64-pc-windows-gnu + rust-src
│   ├── .cargo/config.toml        # target aarch64-nintendo-switch-freestanding + rustflags
│   └── src/
│       ├── lib.rs                # FFI exports + PlayerBuilder + SWF loader + input handlers + tick/render profiling
│       ├── library.rs            # the launcher: state, input and flows (tabs, game options, folders, bug report...)
│       ├── library/              # its Settings tab, the game options panel, the missing-covers sweep, the update flow
│       ├── menu.rs               # Controls and cursor pages (pause and launcher) + the controls editor
│       ├── pause_values.rs       # the values the pause changes, armed by A
│       ├── keymap.rs             # JSON keymap (sidecar + default + fallback) + per-game prefs + mutation API
│       ├── profiles.rs           # community control profiles (#20)
│       ├── sources/              # Flashpoint search, shelves and discovery, GameZIP downloads, web-address import
│       ├── covers.rs             # covers: sidecar/cache/default resolution + PNG/JPEG decode + Flashpoint fetch
│       ├── favorites.rs          # favourites (favorites.json)
│       ├── tags.rs               # folders (tags.json)
│       ├── playtime.rs           # play time and last played (playtime.json)
│       ├── net.rs                # HTTPS transport over cpp/src/net.cpp + the embedded CA bundle
│       ├── bugreport.rs          # in-app bug report / suggestion, POSTed to the relay in tools/bug-report-worker
│       ├── updater.rs            # FlashNX updating itself, without waiting for the Homebrew App Store
│       ├── translate.rs          # a Flashpoint description in the interface's language
│       ├── whats_new.rs          # Settings › What's new, in the nine languages
│       ├── clock_auto.rs         # OVERCLOCK: AUTO
│       ├── usb_keys.rs           # USB keyboard keys to Flash keys (#154)
│       ├── gme.rs                # game-music-emu, run natively in place of the CrossBridge libgme a game carries
│       ├── loc.rs                # UI localization (9 languages) + settings.json persistence
│       ├── loc_ui.rs             # strings of the screens rebuilt on the interface kit (9 languages)
│       ├── sfx.rs                # which interface sound a press deserves, read from the screen before and after it
│       ├── sd.rs                 # SD-card durability helper
│       ├── heapprof.rs           # heap profiler (a dev tool)
│       ├── ffi/gl.rs             # OpenGL FFI subset (hand-written, no bindgen) + glReadPixels/PACK_ALIGNMENT
│       └── backend/
│           ├── render.rs         # SwitchRenderBackend : atlas + UV wrap + GlStateCache + mega-arena +
│           │                     #   stencil masking INCR/DECR + filters + blend modes + drawTriangles (uvt) +
│           │                     #   FilterTexturePool TTL + render_offscreen/resolve_sync_handle (BitmapData.draw) + UI overlays
│           ├── render/kit/       # interface bricks: console fonts + button glyphs (text.rs), SDF shapes (shapes.rs),
│           │                     #   cover rule (cover.rs), windows (window.rs), scrolling list + Row (list.rs),
│           │                     #   row controls, chips, help box (controls.rs), side panels + cascade (sheet.rs),
│           │                     #   a panel's rows in any rectangle (pane.rs),
│           │                     #   Lucide icon font subset (icons.rs + icons.ttf, built by scripts/make_icon_font.py), theme.rs
│           ├── render/pages/     # whole screens drawn from the kit: settings, importer, flashpoint, game options, windows
│           ├── context3d.rs      # Stage3D on the GL backend (#88)
│           ├── glyphs.rs         # CJK / Unicode glyph atlas
│           ├── audio.rs          # SwitchAudioBackend (port CpalAudioBackend → libnx audren)
│           ├── storage.rs        # SwitchStorageBackend (.sol files flat beside the game)
│           ├── navigator.rs      # SidecarNavigator : multi-file games, serves sibling SWFs from <game>.files/
│           ├── ui.rs             # SwitchUiBackend : the virtual-keyboard hook, the rest is NullUiBackend
│           ├── hwserver.rs       # Happy Wheels' level server, answered from the game's own database (#130)
│           ├── clubpenguin.rs    # Puffle Launch, DJ3000 and Pufflescape keep their saves (#134)
│           ├── crazypenguin.rs   # Crazy Penguin Catapult keeps its progress
│           ├── tracing.rs        # Routes Ruffle's tracing events to nxlink stdout
│           └── log.rs            # SwitchLogBackend → ruffle_log_cstr
├── patches/
│   ├── README.md                 # what our Ruffle changes and why, and how to re-apply it
│   ├── ruffle-local.diff         # the full snapshot of the local changes to third_party/ruffle
│   ├── 0001-mario63-zero-scale-hit-test.patch  # Fix Toad castle #6906
│   ├── 0002-pixelbender-shaderjob-run-noop.patch  # PixelBender games don't crash
│   └── 0003-amf-cycle-serialize-crash.patch  # No crash on cyclic SharedObject save
├── third_party/
│   ├── ruffle/                   # git submodule, with the local changes above
│   └── jpeg-decoder-switchfork/  # vendored jpeg-decoder-0.3.2, select_worker → Immediate forced
├── tools/bug-report-worker/      # the Cloudflare Worker that turns in-app reports into GitHub issues
├── assets/                       # icon.jpg, banner.png, flashpoint.png, cacert.pem, screenshots/
└── scripts/                      # build.sh (+ build.ps1, setup-env), make_standalone.py, patch-rust-src.sh, profiler reports
```

**Interface.** Every launcher and pause screen draws through the kit in `backend/render/kit/`: text in the console's shared fonts (`pl`: Standard, NintendoExt for the button glyphs, Chinese Simplified on demand), rasterised at the size it is shown into a per-renderer atlas; rounded panels, rings and shadows from one SDF shader; icons from a Lucide subset compiled into the binary. Colours, sizes and radii live in `kit/theme.rs`. A new screen goes in `render/pages/` and is built from `kit_scroll_rows` / `Row`, `draw_modal_frame`, `draw_confirm`, `Sheet` and `kit_hints*` rather than drawing its own rows; new strings go in `loc_ui.rs`, in all nine languages. The hand-drawn 5x7 font remains only as the fallback when the console fonts cannot be loaded.

A row is a `Row` (`kit/list.rs`): an icon, a label, a control on the right (`Ctrl` in `kit/controls.rs`: a value to read, a value stepped once its row is armed, a choice with every option on show, a switch), and a chevron when A opens another page, or a keyboard when A brings up the Switch keyboard. The chevron is the promise that A goes somewhere; a row without either acts where it is. A choice or a number changes only once A has armed its row: Left and Right then move it (live, in game), A keeps it, B puts back exactly what was there, Up and Down keep it and move on; a switch flips on A, and Left and Right change nothing on a row that is not armed. The armed control is outlined in gold with an arrow on each side (`kit_ctrl_parts`); in game the armed row lives in `pause_values.rs`, in the launcher in `library::Armed`. This answers the classic complaint about console menus, settings changed by a stick pushed slightly sideways on the way down a list (a RetroArch user asking for "button activation everywhere": forums.libretro.com/t/request-friendlier-settings-management/4680; one consistent interaction model, Xbox Accessibility Guidelines 112 and 114). The menu loops also keep each stick and the d-pad to one axis at a time (dominant-axis latch, `nav_filter` in `main.cpp`). Lists wrap on a fresh press and stop under a held direction (`list_step_wrap`).

A side panel is a `Sheet` (`kit/sheet.rs`), described as data and drawn by `kit_sheet_at`: a caption with the path, the title, status chips, the rows in sections, a help box for the focused row, the hints. A Sheet lists every help it can show (`helps`), so its help box is sized once for the page and never moves with the cursor, and a game's name in its title (`title_is_name`) is cut in the middle, where episodes of a series differ. The in-game pause is one at the left edge (`with_pause_sheet` in `render.rs`); a game's options in the launcher are one at the right edge (`library/options_panel.rs`). A row with a chevron opens its page beside the panel rather than over it: the panel folds to a column of icons with the branch marked, the page is uncovered next to it, and B folds it back (`kit_cascade_on`). The pages shared by both doors are built once: Controls and cursor, the shared profiles and the before / after tables in `menu.rs` (`with_touches_view`, `with_profiles_view`, `with_diff_view`), Screen in `render.rs` (`with_screen_view`, from a `ScreenView`; only its zoom differs, the framing mode in game, presets armed by A in the launcher).

**Turned games.** When the picture is turned a quarter (`rotation_swaps_axes`), everything drawn over the game is drawn in the game's logical viewport, which is then portrait (720 x 1280). Every in-game surface reads `self.dimensions` and has a layout of its own for it rather than the landscape one squeezed: the controls editor puts the controller over its rows, the key picker stacks the numpad under the main block (`keymap::keyboard_slot`, shared by drawing, touch and navigation), the zoom legend splits over several plates, and the pause panels hug their content.

The Settings tab is laid out like the console's own System Settings (`library/settings_tab.rs` for its sections, input and flows, `render/pages/settings.rs` for its bricks): the sections in a column on the left, the open section's settings in a pane beside it, changed where they are shown. The game defaults are a panel's rows drawn in that pane (`kit_pane_rows`); a deeper level (the games folder browser, a bug report's game list) opens inside the pane with its path above it, and only questions and the controls editor sit on top of the page.

Video = Ruffle's software decoder (`ruffle_video_software`). **UI** = `SwitchUiBackend`: the virtual-keyboard hook, everything else delegated to `NullUiBackend`. **Audio** = `SwitchAudioBackend`. **Storage** = `SwitchStorageBackend`. **Navigator** = `SidecarNavigator`: for multi-file games it resolves relative loads (`loadMovie` / `GetURL` into `_levelN`) against the movie URL and reads the sibling SWF from `<game>.files/` on the SD card; the spawned loader futures are pumped once per frame by a `NullExecutor` kept in `State` (after the player lock is released, since they re-lock the player). Genuine network fetches stay rejected.

### Assets embedded in the `.nro`

| Asset | Format | Dimensions | Usage |
|---|---|---|---|
| `assets/icon.jpg` | JPEG baseline sRGB | 256×256 | `.nro` icon picked up by hbmenu / Sphaira via `elf2nro --icon=` ([cpp/Makefile](cpp/Makefile)). |
| `assets/banner.png` | PNG RGBA | 720×144 (5:1 ratio) | Logo in the launcher's top bar: embedded via `include_bytes!` in [rust/src/library.rs](rust/src/library.rs), decoded with the `png` crate at boot, uploaded once as a GL texture (`upload_rgba_texture`). |
| `assets/cacert.pem` | PEM | | Mozilla CA bundle for libcurl HTTPS (Flashpoint, archive.org, updates, bug reports), embedded via `include_bytes!` in [rust/src/net.rs](rust/src/net.rs) and written to `sdmc:/switch/FlashNX/cacert.pem` on first boot. |
| `assets/flashpoint.png` | PNG RGBA | 128 px | The Flashpoint Archive's logo (CC BY 4.0), on the importer's search button, shelf titles and results page. |

`assets/screenshots/` is only used by the README, not embedded in the `.nro`.

## Self-contained build: ship one game as its own `.nro` (#106)

A `.nro` whose RomFS holds a `.swf` boots that game directly: no library, no SD
card scan, the game is on screen as soon as Ruffle is up. It is the same code
path a Sphaira forwarder takes, with the game read from `romfs:/` instead of the
card. There are two ways to make one.

### Without building anything: `scripts/make_standalone.py`

```bash
python scripts/make_standalone.py FlashNX.nro MyGame.swf --name "My Game" --author "Me" --icon cover.png
```

It takes `FlashNX.nro` as released (1.9.0 or later), keeps its program part
byte for byte and writes a new asset section after it (the format is on
[switchbrew](https://switchbrew.org/wiki/NRO)): the picture as the icon, laid out
like FlashNX's tiles (cropped to the square only when that cuts at most 15 % of
it, otherwise whole over a blurred, darkened copy of itself), FlashNX's NACP with
the new name, author and version, and a RomFS holding the game. Its output is
byte for byte what `elf2nro --icon --nacp --romfsdir` makes from the same files
(checked against devkitPro's `elf2nro` and `build_romfs`, multi-file trees,
accents and spaces included), and it reads the result back the way libnx does
before keeping it. A `<game>.files` folder next to the `.swf` goes in as the
companions (a Flashpoint GameZIP unpacked as is, `content.json` beside
`content/`, works too: only what is under `content/` goes in, `<host>/<path>`,
the way FlashNX lays it out), and so does a Flashpoint game's `<game>.swf.base`:
its original address, which FlashNX runs the game under. Without it a game whose
files are filed by website finds none of them, and saves apart from the same game
played in FlashNX. Names do not always match, so both can be given by hand:
`--files FOLDER`, and `--address` with the file that holds the address or the
address itself. Without `--name` the app takes the real title FlashNX keeps in
`<game>.swf.meta.json`, else the file's name. Python's standard library is all it
needs; Pillow lets the picture be any size or format, without it the picture must
be a 256x256 JPEG. The window offers to add Pillow ("Add Pillow" under the
preview, `add_pillow`: pip for the Python running the script, usable at once
without a restart), so nobody has to type a command. Given `latest` instead of a path, it first downloads the latest
release's `FlashNX.nro` from GitHub, next to itself (`scripts/*.nro` is
git-ignored), so a creator only needs the script. The picture can also be a web
address (a Google Images result link points at the picture it shows, and its
`data:` thumbnails work too).

Run without arguments (or double-clicked), it opens a window in two steps, beside
a preview of the app as the Homebrew Menu will list it (FlashNX's logo above it,
"Change the picture..." under it: a file, a web address, or FlashNX's icon). Step
1 is the game: until one is chosen, the place to drop it, with a "Choose the
game..." button and what to bring from the card; then its name and a line for
each thing that goes in with it, found beside it or picked by hand, each with its
link: its companion files (another folder, or none), its Flashpoint address (a
file, typed, or none), and about how big the app will be (`game_report`, worked
out off the window's thread). A line turns red when something will go wrong: the
game's files are filed by website and it has no address, the app will not fit on
a FAT32 card, the file is not there. Step 2 is the name, author and version, which
stop at what the NACP holds (511, 255 and 15 bytes of UTF-8) and take Ctrl+Z and
Ctrl+Y. The cover is found too, named as FlashNX looks for it (`<game>.png`/`.jpg`,
`<game>.swf.png`/`.jpg`, then the one FlashNX downloaded,
`covers/<game>.swf.cover.png`), never over a picture chosen. At the bottom: the
FlashNX the app is made with (by default the newest found, next to the script,
where it runs, then `cpp/FlashNX.nro` in a checkout), "Download the latest",
"Another file...", then what is going on. The window keeps its width: the steps'
column is fixed, and every line wraps a little under its room. It used to lay
every input out as a field of its own, seven of them with four Browse buttons.

On Windows the window takes drops anywhere, with nothing to install, and its first
step lights up under a drag: a `.swf`, its companion folder, its `.swf.base`, a
picture, a `FlashNX.nro`, or a picture dragged straight from a web page. Tk has no
drag and drop of its own, and the simple `WM_DROPFILES` only carries files that
exist on disk, so the script registers an OLE `IDropTarget` through `ctypes`
(`windows_drop`), the interface browsers drag with: Explorer's `CF_HDROP` gives the
files, and for a picture from a page the `<img src>` of the HTML the browser hands
over (the URL may be the link around it), else the URL itself. Elsewhere, drops
work only if the `tkinterdnd2` package is installed.

It names the file and its folder without spaces (`My_Game.nro` in
`sdmc:/switch/My_Game/`): a HOME Menu forwarder made with Sphaira does not start
an `.nro` whose path has a space in it ("the software was closed because an
error occurred", before the app even runs; Sphaira's `owo.cpp` passes the path
unquoted). The Homebrew Menu and Sphaira show the app's name, not the file's.

An app stays on the FlashNX it was made from. To move it to a newer one,
`--update` takes the app itself, without the game's files:

```bash
python scripts/make_standalone.py latest --update My_Game.nro
```

It keeps the app's icon, NACP and RomFS as they are and puts the new
`FlashNX.nro`'s program part in front of them, then reads the result back like a
new app (in place unless `-o` says otherwise; "Update an app..." in the window).
Saves and settings live on the SD card under the game's file name, so they carry
over. The RomFS holds a small `.flashnx.json` (`{"flashnx": "x.y.z"}`, hidden from
FlashNX, which only looks for `.swf` files at the root) recording the FlashNX
version the app was made from: an update to the same version or an older one is
refused. An app without it (made before it existed) is updated whatever its
version.

A game of any size goes through without being held in memory: the files are
copied a 4 MB chunk at a time, read back the same way, and an update copies the
game out of the old app the same way (a 96 MB game used to take 288 MB of RAM to
make and 480 MB to update, 8 MB now). Both passes report a percentage, in the
window's status line and, for a game over 64 MB, on the command line. An app
over 4 GB is written all the same, with a note: FAT32, the format the homebrew
guides recommend for the card, cannot hold a file that big, while libnx reads a
RomFS with 64-bit offsets, so it runs from an exFAT card.

`scripts/test_make_standalone.py` checks all of this. Most of it runs anywhere,
on a small FlashNX.nro it makes up: the app carries the game file for file, an
update in place keeps it and replaces the program part, the version checks,
a cut file refused, the memory a 96 MB game takes (measured with `tracemalloc`).
Two tests compare with devkitPro byte for byte and are skipped without it: the
RomFS against `build_romfs`, and the whole `.nro` against `elf2nro` (that one
also needs a build, `cpp/FlashNX.elf` and `cpp/FlashNX.nro`).

```bash
python scripts/test_make_standalone.py
```

### From source: `cpp/romfs/`

A `.swf` dropped into **`cpp/romfs/`** is built into the binary.

```bash
mkdir -p cpp/romfs
cp ~/games/MyGame.swf cpp/romfs/     # exactly one .swf at the root
./scripts/build.sh                   # cpp/FlashNX.nro now embeds it
```

`cpp/romfs/` is absent from a fresh clone and git-ignored, so the normal build is
unaffected: the Makefile only adds `--romfsdir=` to the `elf2nro` line when that
folder exists **and** holds something.

To make it look like its own app rather than a copy of FlashNX, edit the identity
block at the top of [cpp/Makefile](cpp/Makefile): `TARGET` (the output file
name), `APP_TITLE`, `APP_AUTHOR`, `APP_VERSION`, `ICON`.

Multi-file games work: put the companions in `cpp/romfs/<name>.files/`, exactly
the layout the `SidecarNavigator` already expects on the SD card.

What to know before shipping one:

- **The file name is the identity.** Per-game controls, display mode, zoom,
  cursor speed and play time are filed on the SD card under the SWF's basename
  (`sdmc:/flashnx/<name>.prefs`, `<name>.keymap.json`, ...), never inside the
  RomFS, which is read-only. Two self-contained apps built from files with the
  same name would share those files on one console, so give the game a name of
  its own. That is also why the boot code scans `romfs:/` instead of expecting a
  fixed `game.swf`.
- **Global settings are read, never written.** UI language and the game
  defaults of Settings come from FlashNX's own `settings.json` (read at boot by
  `ruffle_loc_init`, as for a forwarder), and the app has no library and no
  Settings tab to write it from, so it cannot undo the player's choices. Without
  FlashNX on the card it starts from the defaults. A player who changes
  FlashNX's defaults, or a later FlashNX that writes that file differently, can
  therefore change how the game starts. What the app does write is the game's
  own: its saves, its play time, and the controls and
  display choices made from its pause, all filed under the `.swf` name.
- **It stays on the FlashNX version it was made from.** Later fixes reach it
  only when it is made again from a newer `FlashNX.nro`.
- **Opened from the Album** (applet mode, a small part of the memory), it says
  so and how to start it with all of it (hold R while starting a game, then pick
  it in the Homebrew Menu), instead of running out of memory. Apps made from
  1.9.0 still open the library there, which can crash.
- **A launch argument still wins.** A `.swf` passed on the command line (a
  Sphaira forwarder) overrides the embedded game, which is a cheap way to test
  another file against the build without rebuilding it.
- **Quit game exits to the HOME menu**, since there is no library to return to.
- **The Sphaira `.swf` association is not registered** by a self-contained build:
  it can only play the game it carries.
- **Size.** The SWF is stored uncompressed, so the `.nro` grows by roughly the
  size of the game on top of the ~21 MB player. It is read out of the `.nro`
  file at load time, not held in memory before that, so RAM use matches reading
  the same game off the card.
- **Swapping the game re-runs `elf2nro` on its own.** With a RomFS configured the
  Makefile drops the `.nro` before recursing, because neither the `.elf` nor any
  `.o` changes when you replace the `.swf` and make would otherwise report
  nothing to do while shipping the old game.

## HOME-menu tiles

A tile is a real installed title, not an entry in a homebrew launcher. `cpp/src/nsp.cpp`
builds three NCAs and hands them to `ncm`, then adds an application record through `ns`,
which is what the home screen actually reads.

- **program**: two sections. An ExeFS, built by `forwarder/` and embedded with `bin2s` by
  `scripts/build.sh`, and a RomFS holding the game's path. The binary is the same for
  every tile and holds no game path: it reads its own program ID and passes
  `sdmc:/switch/FlashNX/tiles/<id>.cfg` to FlashNX, which reads the `.swf` path out of
  that file. Argv is re-split on spaces by the homebrew ABI and game names have spaces in
  them; a program ID never does.
- **control**: a RomFS with `control.nacp` (the name) and the cover as a 256x256 JPEG.
- **meta**: a PFS0 with the `.cnmt` listing the other two.

Five things cost a whole debugging session each. They share one symptom, which is why:
the install succeeds, the tile appears with its name and its cover, and launching it does
nothing at all -- no process is ever created, so there is no crash report either.

**The program NCA needs a RomFS, not just an ExeFS.** Both working forwarders on hand
carry one (Sphaira: ExeFS + RomFS; hacBrewPack's: ExeFS + RomFS + logo). The logo really
is optional -- hacBrewPack documents `--nologo`.

**`forwarder.json` descends from `hbl.json`, and HBL runs as an applet.** It therefore
declares `"application_type": 2` (Applet). An installed application needs **1**. In the
built NPDM this is the `MiscParams` capability.

**An IVFC hash layer is declared at its padded size**, `0x4000`, not at the size of the
hashes it holds, and the master hash covers that whole padded block. The data layer keeps
its real size. The bytes are identical either way, so anything reading them back the way
they were written agrees with itself -- the console does not.

**The CNMT exists in two shapes.** The one inside the meta NCA has a 0x20 header, carries
a hash per content, and does not list the meta NCA itself; its content records are a 0x20
hash followed by an `NcmContentInfo`, so `attr` is at 0x35 and `content_type` at 0x36. The
one handed to `ncmContentMetaDatabaseSet` has a 0x8 header, no hashes, does list the meta
NCA, and has those fields one byte earlier.

**The NACP is read before the process is created.** `rating_age` set to 0xFF everywhere
means "rated nowhere", which parental control has nothing to compare against. `logo_type`,
`logo_handling`, `seed_for_pseudo_device_id` and `local_communication_id` are all copied
from a forwarder the console accepts rather than reasoned about.

Program IDs use the `0x05` prefix, which is what Sphaira uses today. DBI warns that such an
ID "belongs to an add-on"; that warning also fires on forwarders that launch perfectly, so
it is not a lead.

### Known limitation: quitting shows an error

Closing a game from a tile returns to the HOME menu, but the console shows "the software
was closed because an error occurred" first. This is the long-standing complaint about NSP
forwarders generally. The cause is structural: nx-hbloader has a hand-written `__appInit`
that never opens an applet session, because it is normally loaded by an applet that
already owns one. A tile IS the application, so once FlashNX closes its own session on the
way out, the process briefly exists holding none.

Sphaira's forwarder does not have the problem: its loader is a plain libnx program, which
opens a session at startup. Simply opening one in `forwarder/` does not work -- the loader
and FlashNX each link their own libnx, so FlashNX then asks for a second session in the
same process and fails to start at all. Replacing nx-hbloader with a minimal loader would
hit the same wall. Whatever Sphaira's 20 KB loader does, it is not that, and finding out
means disassembling it.

### Checking the output without installing it

Create `sdmc:/switch/FlashNX/nsp_dump.on`. Installing a tile then also writes
`sdmc:/switch/FlashNX/tiles/<id>.nsp`, before anything touches the console's storage, so
the file exists even when the install that follows fails. Copy it off and run `hactool`
over it: an independent implementation reading the same bytes is the point, which is why
there is no home-grown verifier here. It also installs with any other tool, which
separates "the file is wrong" from "this console would not take it".

The faster move, when a tile misbehaves, is to dump a forwarder that works (DBI, "dump to
SD card") and compare the two files field by field. Every one of the five above was found
that way, and none of them by reasoning about the format.

## Build & netload

```bash
# 1. BUILD (from Git Bash, at the repo root)
./scripts/build.sh            # release: LTO=full, ~3 min, official .nro
./scripts/build.sh --dev      # release-dev: LTO=thin + codegen-units=16, ~30 s rebuild
#   Equivalents: `make` (= build.sh) / `make dev` (= build.sh --dev) /
#   `scripts\build.ps1 [--dev]` from PowerShell. All delegate to build.sh.

# 2. NETLOAD (Switch: Homebrew Menu → Y to switch to netloader)
nxlink -s -p FlashNX/FlashNX.nro cpp/FlashNX.nro
#   The netloader does NOT run from RAM: it WRITES the received .nro to the SD
#   card under the hbmenu root (sdmc:/switch) and runs it from there. Without
#   `-p`, nxlink sends just the basename → it lands as sdmc:/switch/FlashNX.nro
#   (loose) and overwrites any installed copy there. `-p FlashNX/FlashNX.nro`
#   saves it to sdmc:/switch/FlashNX/FlashNX.nro (next to its config dir).
#   `-s` keeps the terminal attached to the Switch's stdout.
```

> `scripts/build.sh` is **the only supported build path**. Do not call
> `cargo build --target aarch64-unknown-linux-gnu` (wrong target → libc
> `target_env=gnu` failure). The correct target (`aarch64-nintendo-switch-freestanding`,
> tier-3, build-std) is provided by `rust/.cargo/config.toml`; build.sh runs
> `cargo build` without `--target`. The root `Makefile` and `build.ps1` are just
> thin wrappers around build.sh.

> The `-s` flag of `nxlink` keeps the terminal attached to the Switch's stdout:
> that's where the perf heartbeat (`f1234: fps=… tick=…ms
> render=…ms …`) and the `SLOW f…` lines from the slow-frame detector show up (see
> [rust/src/lib.rs](rust/src/lib.rs) `render_frame_with_dt`).

The script orchestrates:
1. `cargo build --release` (or `--profile release-dev`) on the Rust side (target `aarch64-nintendo-switch-freestanding`, std-via-newlib, build-std nightly) → `rust/target/.../libruffle_switch.a`.
2. `make` on the C++ side launched **inside devkitPro's MSYS2 bash** (so that `switch_rules` resolves the paths) → links against `libruffle_switch.a` + libnx + libEGL/libGLESv2 → `cpp/FlashNX.nro`.

The Makefile has `libruffle_switch.a` as an explicit dependency of the `.elf`, so any Rust change triggers the C++ relink automatically (no more manual `make clean`). The `release-dev` profile is selected via the `RUST_PROFILE` env var that `build.sh --dev` exports.

## Testing on Switch

1. Copy `.swf` files to **`sdmc:/flashnx/`**, or to the folder chosen in Settings › Library › Games folder (the legacy `sdmc:/ruffle/` is still scanned). At boot the `.nro` opens the launcher; the bottom of each screen shows what the buttons do. A game that cannot be read is replaced by a 43-byte embedded SWF (a red stage), with the path that failed written over it: the `.nro` never refuses to boot.
2. Switch in **netloader** mode: Homebrew Menu, then `Y`.
3. PC: `nxlink -s -p FlashNX/FlashNX.nro cpp/FlashNX.nro`.

**In-game controls** (the default map, `keymap::FALLBACK_BINDINGS`; the pause menu changes it for each game):

| Switch | Flash |
|---|---|
| A | Space (main jump) |
| B | Z (alt jump) |
| X | X (run/dive) |
| Y | Shift (alt run) |
| Left stick / D-pad | Arrows |
| **Right stick** | **Mouse cursor** (visible crosshair) |
| **ZR** or **touchscreen** | **Mouse click** |
| ZL | Right click |
| R, SR | Enter ("Press Start") |
| L, SL | Escape |
| Plus | P (standard pause key) |
| **Minus** | **Opens the pause menu** |

In the pause menu: D-pad **or either stick** to navigate (a held direction scrolls and stops at the ends; a fresh Up on the first row goes to the last), **A** acts on a row or arms a setting (Left and Right then change it, live, **A** keeps it, **B** puts back what was there), **B** goes back a level, **Minus** resumes the game from any page. **Quit game** returns to the launcher, **Restart game** reloads the SWF from scratch (the `.sol` saves stay), **Controls and cursor** opens the controls page and its editor.

## Key customization

Two ways; the in-game editor is by far the simplest.

### The in-game editor (recommended)

From the pause menu (**Minus** in game) or from a game's options in the library (**+** on its cover), open **Controls and cursor**, then **Edit controls**. The editor draws the controller with one row per button beside it (under it when the game is turned), and lights the selected button in both places. **A** on a row opens a PC keyboard: any of the 88 Flash keys, a mouse click, the Switch keyboard, or nothing. **X** goes from player 1 to player 4 and back, **Y** opens the console's controller screen, **L** and **R** switch between the Normal layer and the four combo layers (hold ZL, ZR, L or R in game), **ZR** opens the shared profiles, **B** goes back.

Players 2 to 4 (issues #40 and #128) are controllers No2 to No4, each with its own map in the same file (`bindings_p2` to `bindings_p4`, `combo_layers_p2` to `combo_layers_p4`); a profile shared before players 3 and 4 existed reads as their defaults. Only player 1's `-` is the pause: for players 2 to 4 it is a button like any other, with its own row. A Joy-Con given to a player alone is held on its side, and the console reports it as if upright: `cpp/src/pad_read.cpp` reads the pads like libnx's `padUpdate` and turns each lone Joy-Con first (the same tables as devkitPro's SDL and RetroArch): its four face buttons become A B X Y by their place, its stick and push the left stick's, while SL, SR and its small button (- or +) stay what they are, except player 1's + on a right Joy-Con in game, which is its `-` and opens the pause (the launcher, with no pause, keeps it +, Options). The controls editor draws the controller each player holds (`keymap::PadLayout`, read through `flashnx_player_pad_kind`): the Pro controller, or the Joy-Con on its side with only its rows, its four buttons named by place with the font's round triangle buttons; the cursor stays on the same button when the controller changes (`menu::sync_pad_slots`). In menus (the launcher, the pause) a lone Joy-Con's SL / SR are L / R and its trigger is ZL or ZR (`PAD_FLAG_MENU`, `pad_lone_menu`), to page tabs and layers, walk HOME's shelves and open the shared profiles; in the game that trigger sits on a bit of its own (`PAD_LONE_ZL` / `PAD_LONE_ZR`) that no binding reads, as the editor shows no row for it. A map with no SL or SR takes its own L and R for them when it is loaded (`keymap::merge_defaults_into`), the defaults only when it has no L or R either, and a shared profile is previewed the same way. Player 1 on a lone Joy-Con pushes the stick in to switch it to the cursor, where A clicks, the cursor then drawn in gold; when the push has a key of the player's own, a short push sends it and a push held half a second switches. The controller screen is libnx's `hidLaShowControllerSupport`, for four players.

Each binding applies at once (no need to RESTART) and is saved to **`sdmc:/flashnx/<basename>.keymap.json`**, per game, without touching the global default (Settings › Game defaults › Controls edits that one).

### Manual JSON editing (power users)

The `.nro` reads / writes JSON files on the SD card.

**Lookup hierarchy** (first hit wins):
1. `sdmc:/flashnx/<basename>.keymap.json`: per-game override
2. `sdmc:/ruffle/<basename>.keymap.json`: legacy backward-compat
3. `sdmc:/flashnx/keymap_default.json`: global default chosen by you
4. `sdmc:/ruffle/keymap_default.json`: legacy
5. Hardcoded fallback in the `.nro`: the table above

On first boot, if no `keymap_default.json` exists anywhere, the `.nro` writes it to `sdmc:/flashnx/keymap_default.json` with the hardcoded fallback.

**Schema** (example):
```json
{
  "version": 1,
  "bindings": {
    "A": "Space", "B": "Z", "X": "X", "Y": "Shift",
    "L": "Escape", "R": "Enter", "Plus": "P",
    "Up": "Up", "Down": "Down", "Left": "Left", "Right": "Right",
    "StickLUp": "Up", "StickLDown": "Down", "StickLLeft": "Left", "StickLRight": "Right"
  }
}
```

**Switch buttons**: `A`, `B`, `X`, `Y`, `L`, `R`, `ZL`, `ZR`, `Plus`, `SL`, `SR`, `Up`/`Down`/`Left`/`Right` (D-pad), `StickLUp`/`StickLDown`/`StickLLeft`/`StickLRight`, `StickRUp`/`StickRDown`/`StickRLeft`/`StickRRight` (binding any of these turns the right stick from the cursor into keys), `StickLPress`/`StickRPress`. A value is a Flash key name, `Left click` or `Right click`. Buttons not listed are unbound. Player 1's `Minus` is reserved for the pause menu.

## Display name (Rename)

To rename a game **without touching the `.swf` file** (saves and controls stay attached to it):

1. In the library, open the game's options (**+**), then **Rename**.
2. The Switch keyboard opens with the current name: edit it.
3. Confirming writes `<basename>.meta.json` beside the game, with `{"display_name": "..."}`. An empty name deletes that file, and the game goes back to its file name.

The library reads this sidecar on every SD scan. It is a display alias only (the Steam / ScummVM / iTunes pattern): the `.sol` saves, the controls and the SharedObject URLs (`http://flashforswitch.local/<basename>`) keep the file name.

## SD card layout

Everything lives **flat** in the games folder, `sdmc:/flashnx/` unless Settings › Library › Games folder moved it (the choice itself is kept in `sdmc:/switch/FlashNX/games_dir`):

```
sdmc:/flashnx/
├── Super_Mario_63_2010.swf                           ← the game itself
├── Super_Mario_63_2010.png                           ← its cover, when one was put there
├── Super_Mario_63_2010.swf.keymap.json               ← per-game controls
├── Super_Mario_63_2010.swf.prefs                     ← per-game display mode, zoom, cursor speed
├── Super_Mario_63_2010.swf.meta.json                 ← display_name (rename)
├── Super_Mario_63_2010.swf.<8 hex>.<SaveName>.sol    ← a save (flat)
├── Garfield's Scary Scavenger Hunt.files/            ← companion SWFs for a multi-file game (loaded on demand)
│   ├── top.swf
│   └── scavengerhunttitle.swf, books.swf, ...
├── covers/                                           ← covers fetched from Flashpoint
├── keymap_default.json                               ← default controls (Settings › Game defaults)
├── settings.json                                     ← language and the other settings
├── favorites.json, tags.json, playtime.json          ← favourites, folders, play time
└── ...
```

The **Settings** tab holds the global choices: the default controls (`keymap_default.json`, with the same editor as in game), the language (auto-detected from the console's on first boot, see [rust/src/loc.rs](rust/src/loc.rs)), the games folder and the rest of `settings.json`.

**Backward-compat**: files in the old `sdmc:/ruffle/` are detected and used (scan + read-fallback). Saves in the old nested tree `sdmc:/ruffle/saves/<host>/<basename>/<sol>.sol` are read and then automatically migrated to the flat path on the next save.

**Multi-file games** (companion `<game>.files/` folder): a game that loads other SWFs (`loadMovie` / `GetURL` into `_levelN`) reads them from `sdmc:/flashnx/<game-stem>.files/`. For `Foo.swf` that is `Foo.files/`, and a relative load of `top.swf` resolves to `Foo.files/top.swf`. Per-game (not flat) so two games can each ship their own `top.swf` without colliding. Sourcing the companions for a Flashpoint game: they are often NOT in the GameZIP, which may hold only the main SWF. The full set lives in the Legacy htdocs, served public at `https://infinity.unstable.life/Flashpoint/Legacy/htdocs/<host>/<path>/<file>`. **Auto-fetched on download**: `gamezip::fetch_siblings` (called from `finish_gamezip`) does this automatically when a game is downloaded via the Flashpoint search (X), so no manual step is needed for that path. It derives the htdocs base from the GameZIP entry path, scans the main SWF for `.swf` references, fetches each into `.files/`, and follows companions breadth-first (a companion that loads further SWFs is scanned too). Manual placement is only needed for games added another way (URL import, hand-copied). See [rust/src/backend/navigator.rs](rust/src/backend/navigator.rs) and [rust/src/sources/gamezip.rs](rust/src/sources/gamezip.rs).

**System files** (in the homebrew folder):
- `sdmc:/switch/FlashNX/cacert.pem`: Mozilla CA bundle for HTTPS
- `sdmc:/switch/FlashNX/distant_history.json`: the addresses typed in the web-address import
- `sdmc:/switch/FlashNX/tiles/`: one `<id>.cfg` per HOME-menu tile, holding the game's path
- `sdmc:/switch/ruffle-crash.log`: replay of the last native crash (seen at the next boot via nxlink)

## Known limitations

For playing AS1/AS2 SWFs it is functionally near-complete. What is left:

### Rendering (backend)

| Missing | Impact |
|---|---|
| **Filters** GradientGlow / GradientBevel / Convolution | Dropped (passthrough). Done: ColorMatrix / Blur / Glow / DropShadow / Bevel / DisplacementMap. |
| **Blend modes** Alpha / Erase (need layer tracking) | Drawn as Normal. The others are done, inside a `BitmapData.draw` too. |
| **Filter perf in menu transitions** (N FBO passes/frame) | Hiccups on heavily filtered menus (Mario 63). Bounded by budget/frame + pool TTL. Real fix = batching the passes. |
| **PixelBender** (AS3 `Shader` / `ShaderFilter` / `ShaderJob`) | No GL execution (wgpu-only upstream). Degrades gracefully: `compile_pixelbender_shader` returns a parsed-shader handle so AVM2 construction succeeds, the renderer skips `Filter::ShaderFilter`, `ShaderJob` no-ops (patch 0002). The effect is absent but the game runs (e.g. The Terminal). |
| **Stage3D** beyond what Starling uses | [rust/src/backend/context3d.rs](rust/src/backend/context3d.rs) runs a back buffer, buffers, textures, AGAL programs (translated to GLSL), blending, scissor and `drawTriangles`; cube maps, mip levels, anti-aliasing and multiple render targets are not there. |

### Ruffle core (out of our scope)

- **Perf of heavy games**: what is left is mostly script execution. AS3 is compiled to native ARM code (a baseline JIT, see `patches/README.md`), AS2 still runs in Ruffle's interpreter, and the pause menu's OVERCLOCK (AUTO by default) raises the CPU when a game falls behind. Two known walls: physics-heavy AS3 (Box2D) is bound by memory accesses to Ruffle's objects, and games that draw into a BitmapData and read it back every frame pay a GPU round trip (Super Bowser World).

### Platform / distribution

- **Savestate**: knowingly skipped. Ruffle does not expose a `Player::serialize()` (the state is a `gc-arena` graph). A real savestate = a ~2-week upstream effort. The native `.sol` saves work.
- **HOME-menu tiles** are installed titles and need signature patches. Like any forwarder, they look like games to Nintendo: safest on emuNAND.

## Constraints / facts to keep in mind

- **JIT memory**: the AVM2 JIT gets its code memory from libnx's `jitCreate` and needs the CodeMemory type, which hbloader provides on Mesosphère ([cpp/src/flashnx_jit.c](cpp/src/flashnx_jit.c)). Without it the JIT stays off and AS3 runs in Ruffle's interpreter, like AS1/AS2 always do.
- **Ruffle deps**: `cpal`/`reqwest`/`tokio`/`wgpu` are **not** in `ruffle_core`, only in `ruffle_desktop` → nothing to neutralize. `flate2` workspace default = `miniz_oxide` (pure Rust). Everything links directly.
- **libnx FFI used**:
  - HID: `padConfigureInput`/`padInitializeDefault`/`padUpdate`/`padGetButtonsDown/Up`/`padGetStickPos`/`hidInitializeTouchScreen`/`hidGetTouchScreenStates` (in `cpp/src/main.cpp`; the pads themselves are read by `cpp/src/pad_read.cpp`)
  - Applet: `appletMainLoop`, `nwindowGetDefault`, `appletSetCpuBoostMode`, and `appletHook` (in `main.cpp` and `ruffle_bridge.cpp`).
  - Socket: `socketInitializeDefault`, `nxlinkStdio` (network stdout)
  - FS: `sdmc:/...` auto-mounted by the libnx crt0 → `std::fs::read` works from Rust (except `read_dir` which is buggy, hence the C++ `opendir`/`readdir` scan)
  - Thread: `threadCreate`/`threadStart`/`threadWaitForExit`/`threadClose` (GL worker + audio worker)
  - System: `svcGetInfo` (RAM via `ruffle_query_ram`), `armGetSystemTick` (real dt pacing)
  - Audio: `audrenInitialize`/`audrvCreate`/`audrvVoiceInit`/`audrvVoiceAddWaveBuf`/`audrvUpdate`/… (cf. [cpp/src/audio.cpp](cpp/src/audio.cpp))
- **Bindgen**: not used. FFI hand-written in `rust/src/ffi/gl.rs` (GL 4.3 core subset) and `cpp/src/ruffle_bridge.cpp`.
- **Architecture pattern**: ScummVM `backends/platform/sdl/switch/` (OSystem → OSystem_SDL → OSystem_Switch separation). Adapted here: `RenderBackend` trait (from Ruffle) + thin `SwitchRenderBackend` impl.

## Toolchain

- **devkitPro** in `C:\devkitPro\` with packages `switch-dev`, `switch-mesa`, `switch-curl`, `switch-mbedtls`, `switch-zlib` (the libraries `cpp/Makefile` links).
- **Rust**: toolchain pinned via `rust/rust-toolchain.toml` → `nightly-x86_64-pc-windows-gnu` + `rust-src` (GNU host required: MSVC breaks the build scripts without Visual Studio Build Tools).
- **MinGW-w64** via `scoop install mingw`, for `dlltool.exe` which Rust nightly GNU ships in a buggy state. `scripts/build.sh` adds `~/scoop/apps/mingw/current/bin` to the PATH before `cargo build`.
- **`third_party/jpeg-decoder-switchfork/`**: patched fork of `jpeg-decoder` 0.3.2 (`select_worker` always returns `Immediate`), referenced via `[patch.crates-io]` in `rust/Cargo.toml`. Without it, JPEGs > 128×128 px spawn a `std::thread` that crashes the newlib pthread shim.

### rust-src patches to re-apply after each `rustup update`

> **Shortcut**: `bash scripts/patch-rust-src.sh` re-applies both patches below (idempotent, safe to re-run) and runs `cargo clean` if anything changed. Run it after any `rustup update` / toolchain reinstall, then `bash scripts/build.sh`.

**Patch 1**: `…\nightly-x86_64-pc-windows-gnu\lib\rustlib\src\rust\library\std\build.rs`: add after the line `|| (target_vendor == "nintendo" && target_env == "newlib")`:

```rust
|| (target_vendor == "nintendo" && target_os == "horizon")
```

Without it, stdlib compiles in `restricted_std` mode → all the std crates from crates.io (memchr, num-traits, thiserror…) refuse to compile.

**Patch 2**: `…\nightly-x86_64-pc-windows-gnu\lib\rustlib\src\rust\library\std\src\hash\random.rs`: wrap the body of `RandomState::new()` in a cfg-switch:

```rust
pub fn new() -> RandomState {
    #[cfg(target_os = "horizon")]
    {
        use crate::sync::atomic::{AtomicU64, Ordering};
        static K0: AtomicU64 = AtomicU64::new(0x9E3779B97F4A7C15);
        let k0 = K0.fetch_add(1, Ordering::Relaxed);
        return RandomState { k0, k1: 0x517CC1B727220A95 };
    }
    #[cfg(not(target_os = "horizon"))]
    {
        // ... original code (thread_local) ...
    }
}
```

Without it, `HashMap::new()` then `.insert()` crashes on hardware (the lazy stdlib thread_local with per-function init crashes on our target). Hash-flooding DoS not relevant for a Flash player.

**Environment gotchas**:
- Avast Web Shield (HTTPS scanning) intercepts pacman/pkg.devkitpro.org by injecting its root CA → disable HTTPS scanning before `pacman -Sy`.
- Avast CyberCapture flags the cargo build scripts compiled to `.exe` → add an exception on the project folder.
- The chocolatey `make` doesn't handle devkitPro MSYS-style paths → `scripts/build.sh` delegates to `/c/devkitPro/msys2/usr/bin/bash -lc 'make'`.
- Target `aarch64-nintendo-switch-freestanding` = tier-3 → no pre-built rust-std → `-Z build-std` → nightly required.

## Hardware

- Atmosphère-modded Switch.
- nxlink for network stdout (debug) + netloader (push `.nro` over WiFi).
- SD: copy the `.nro` to `sdmc:/switch/FlashNX/FlashNX.nro` for SD mode (not required if netloading).
- SWFs looked up first in `sdmc:/flashnx/` (see "Testing on Switch").

## References

- Ruffle: https://github.com/ruffle-rs/ruffle (`render/src/backend.rs` for the trait to impl)
- aarch64-switch-rs: https://github.com/aarch64-switch-rs/{nx,cargo-nx}
- libnx docs: https://switchbrew.github.io/libnx/
- ScummVM Switch (pattern reference): `backends/platform/sdl/switch/`
- GBAtemp Switch homebrew dev: https://gbatemp.net/forums/switch-homebrew-development.300/
