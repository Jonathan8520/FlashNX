# Ruffle patches (third_party/ruffle)

Local patches applied to the `third_party/ruffle/` submodule. Must be
re-applied after any `git submodule update --remote`.

## Application

```bash
# From the project root:
cd third_party/ruffle
for p in ../../patches/*.patch; do
    git apply "$p"
done
```

## List

### 0001-mario63-zero-scale-hit-test.patch

**Fixes the missing Toad castle in Mario 63 (issue #6906).**

Adds a zero-determinant matrix guard in `hit_test_bounds` and
`hit_test_shape` of `core/src/display_object.rs`. Without this patch, Mario 63
treats a zero-scale placeholder MC of the castle as "hittable", which
breaks the logic chain: Toad NPC not instantiated, Mario floating in
the void, progression blocked.

To be submitted as an upstream PR to revive and close #6906 for good.
The patch is also useful to any other Ruffle frontend (Web, desktop): it matches Adobe Flash Player.

### 0002-pixelbender-shaderjob-run-noop.patch

**Keep PixelBender games alive when the renderer can't run shaders.**

The Switch GL backend (like Ruffle's webgl backend) does not implement
PixelBender. Our `compile_pixelbender_shader` returns a handle that just
carries the parsed shader (see `rust/src/backend/render.rs`), so AVM2
`Shader` / `ShaderData` / `ShaderFilter` construction succeeds and games
keep their input and frame logic. `run_pixelbender_shader` still fails, so
this patch turns `ShaderJob.start`'s `.expect("Failed to run shader")` into
a warn + no-op (the job leaves its target untouched) instead of aborting
the app. The renderer already skips `Filter::ShaderFilter`, so the only
visible difference is the absent shader effect. Validated on The Terminal
(failsafegames): enemies, shooting and the pause menu work; before, the
game built a `ShaderFilter` every frame in its enterFrame/click handlers,
so a hard error there silently broke all input.

### 0003-amf-cycle-serialize-crash.patch

**Stop the AMF serializer crashing/freezing on a cyclic SharedObject.**

`serialize_value` (`core/src/avm2/amf.rs`) fills its reference table
(`object_table`) only AFTER recursing into an object, so a SharedObject with a
circular reference recurses forever: a stack overflow (crash) for a simple
cycle, or exponential re-serialization (hang) for a branching one. This patch
detects cycles up front (a thread-local set of the objects currently on the
serialization stack, keyed by `as_ptr`) and returns `None` for a back-reference
instead of recursing, plus a depth backstop for pathological acyclic nesting.
The `.sol` save drops the cyclic back-pointer (slightly lossy) but is finite and
valid. Validated on Hemp Tycoon, which crashed when planting (it flushes a
cyclic save on every action): the game now plays and saves. Upstream master
still has no guard (checked 2026-06).

### Not carried as numbered patches

`ruffle-local.diff` is the full snapshot of `third_party/ruffle` and is the
only complete record. Several fixes live there without a numbered patch,
because their file already carries unrelated local changes that a standalone
`.patch` would duplicate. The notable ones:

**`core/src/character.rs`: decoded-bitmap budget, and `decode_or_stand_in`.**

The budget refuses a bitmap once the movie's decoded-bitmap allowance is
spent, so a huge SWF loses sprites instead of the process losing its heap.
`reset_bitmap_cache` re-sizes it per movie; FlashNX calls it from
`ensure_swf_loaded` on both the cached and uncached paths (a RESTART that
skipped it left the counter full and refused nearly every bitmap: 5163
refusals on Super Smash Flash 2, against 45 once fixed).

The budget subtracts the movie's own size, a proxy for heap pressure. For a
movie of 100 MB or more that proxy is what refuses, not the heap, so past the
budget such a movie keeps decoding while newlib can still hand out one 512 MB
block (`heap_has_room`, which calls `malloc` directly so a failed probe does
not set off FlashNX's allocator retry path). New Super Smash Flash (397 MB)
went from 219 refused images, its stage backgrounds among them, drawn white,
to none: heap peak 2.52 GB of 3.1 through fights, about 6 s more loading.
Smaller movies are untouched on purpose: Super Smash Flash 2 (1 MB) also
fills its large budget and enters a fight with about 98 MB of margin.

`decode_or_stand_in` exists because decoding allocates width x height x 4
bytes and is therefore among the first things to fail on an exhausted heap,
while three upstream call sites unwrap it: `library.rs`
(`instantiate_display_object`), `avm2/globals/flash/display/bitmap_data.rs`
(`fill_bitmap_data_from_symbol`) and `avm1/globals/bitmap_data.rs`. All three
now take a 1x1 transparent stand-in instead of killing the process. The
stand-in is deliberate and `None` is not an option: `clone_sprite` in
`avm1/globals/movie_clip.rs` unwraps that `Option`, so returning `None` would
merely move the panic to `duplicateMovieClip`.

**`core/src/bitmap/operations.rs`: backport of upstream ruffle#23870.**

`hit_test_point` treats an `alpha_threshold` of 0 as 1, as Flash does. With 0,
a fully transparent pixel counted as a hit, so Super Smash Flash 2's
collision bitmaps (vector terrain drawn into BitmapData, then point-tested)
were solid over their whole bounding box: characters stood on air beside the
drawn ledges (ruffle#19253, fixed upstream on 2026-06-21, after our base).

**`core/src/avm1/activation.rs`: a removed clip's reference names no clip,
and SetTarget2 by path.**

`resolve_target_display_object` returns `None` for a `MovieClip` value whose
clip no longer exists. Such a reference reads as `""`, and with `allow_empty`
an empty path is the start clip, which right after `removeMovieClip(this)` is
`_root`. Electricman 2 ends every fight with `removeMovieClip(this);
unloadMovie(this);` from clips at positive depths, so it unloaded the whole
movie: black screen instead of the results (ruffle#23193, still open
upstream). ruffle#22221 caused it: before, `unloadMovie` turned a dead
reference into a bare object, which named nothing. The check covers every
caller with `allow_empty` (`unloadMovie`, `loadMovie`, `MovieClipLoader`,
`removeMovieClip`, `getProperty`/`setProperty`, `startDrag`,
`duplicateMovieClip`). The `swapDepths: Invalid target` warnings the game
prints by the hundred are unrelated: it swaps with `_root.bounder`, which
never exists.

Same file, backport of upstream `9f4bd1014` (2026-06-12, after our base):
`SetTarget2` (`tellTarget` with an expression) resolves the clip's path
instead of keeping the object, as Flash does when two clips share a name; the
gnash test `opcode_guard_test2` passes and is no longer a known failure.
Electricman 2 targets `_root.em` this way while two clips are named `em`.

**`core/src/local_connection.rs`: a game from the SD card is on `localhost`.**

FlashNX runs a SWF from the SD card under the made-up host
`flashforswitch.local`, and `LocalConnection.domain` answered that host. A
local file answers `localhost` in Flash, and many sitelocks accept it for
their authors' own tests. Super Smash Flash 2 Portable (the official
`SSF2Portable.swf`) authorizes `localhost`, `127.0.0.1`, its AIR app id and
its own sites, and showed "Looks like you're trying to play SSF2 on an
unofficial website" for anything else (FlashNX #112). It now loads its
`data/` from `SSF2Portable.files/` and plays. Games from Flashpoint keep
their original host and are unaffected.

**`display_object.rs`, `display_object/movie_clip.rs`: masks drawn and
picked as in Flash Player.** Stick War's mission screen is a clip layer: the
sprite holding the START button masks the art behind it. Two upstream bugs
met there. Drawn as a mask, an object now skips the bitmap cache and so its
filters: Flash Player uses a mask's filters only when the maskee is cached
as a bitmap too (kjarosh, ruffle#15103), and Ruffle has no bitmap masks, so
the START button's drop shadow (button-record filters, applied since
ruffle#11891) stenciled a black rectangle (ruffle#12115). And in AVM1 a
clip layer's own buttons now take clicks when nothing above them was hit, so
START starts the battle (ruffle#5126, open since 2021); the masked-hit rule
is untouched (a masked object wins inside its mask, is refused outside it),
which is what the 2021 attempt (ruffle#5247, reverted in #5471 over
Steppenwolf) lost. Marker `maskfix.off`. FlashNX #80.

**Experiment switches (`graphic.rs`, `player.rs`), read from FlashNX markers.**
`set_lazy_shapes(false)` (`lazyshape.off`) registers static shapes at preload
as upstream does; `set_bitmap_cache(false)` (`bitmapcache.off`) ignores
cacheAsBitmap in the main render. Defaults unchanged. They ruled out both
paths for the SSF2 invisible floors before the upstream ticket was found.

**`core/src/frame_lifecycle.rs`, `display_object.rs`, `orphan_manager.rs`,
`display_object/movie_clip.rs`: inner gotos skip unchanged orphans.**

Follow-up: an orphan mark epoch (`ORPHAN_MARK_EPOCH`, bumped whenever a tree
other than the stage's gets marked or an object joins the orphan list).
After a frame-script pass that cleaned every dirty orphan with no mark
arriving meanwhile, gotos skip iterating the orphan list altogether until
the epoch moves (the list itself, ~800 weak references iterated twice per
goto, was 7.7 % + 1.8 % of an SSF2 level 3 frame). Full suite: 3351 passed,
the same two known failures.

Every AVM2 goto (no-op ones included, on purpose: Flash shows their side
effects) runs a nested construct + frame-script pass over the stage and over
the whole tree of every orphan. Super Smash Flash 2 keeps ~600-800 orphans
and fires 4 000 to 36 000 gotos per 300 frames in a fight: that walk was 54 %
of a fight frame, and fights slowed down one after the other (upstream
ruffle#24509, open, is the same wall on desktop). A `LIFECYCLE_DIRTY` flag now
sits on the top of each display tree: set by `mark_lifecycle_dirty` when
something in it changes frame (`run_frame_internal`, `run_goto`,
`set_current_frame`), gains a parent-child link (`set_parent`), queues a frame
script or a goto, loads a movie, or joins the orphan list; cleared just
before that orphan's frame scripts run. An inner goto skips the orphans whose
flag is clear: for them both walks were no-ops. Normal frames still walk
every orphan, and so does every inner goto with FlashNX's `gotoskip.off`
marker. Ruffle's own suite (host build, GNU toolchain): 1059 AVM2 and 702
AVM1 tests pass; the two failures are `stage3d_rotating_cube` (no GPU in the
harness) and `movieclip_hittest` (patch 0001, deliberate). On SSF2: 99.8 % of
orphan walks skipped, first fight loads in 6.4 s instead of 12.6-16.6 and
runs at 45-60 fps instead of 9-23.

**`core/src/display_object/graphic.rs`: static shapes registered on first
draw.**

Upstream registers every DefineShape with the renderer while the movie
preloads, which decodes and uploads every bitmap its fills use, whether the
shape is ever shown or not. Measured on Super Smash Flash 2 (`atlasIdle:`
lines): 79 of 81 atlases (1 049 MB) held images never drawn once, and still
553 MB after menus and a whole fight. The first `render_self` now registers
it, through the same `context.library` the re-tessellation path already
used (since #137, at the scale it is drawn at: see the next entry). Morph
shapes, glyphs and drawings were already lazy. Result on SSF2:
1-3 atlases in the menus instead of 81, 21 (281 MB) after three fights
instead of 88 (1 193 MB), no bitmap refused, heap 1.6-2.1 GB instead of 3.0.
Super Mario 63 unchanged to the eye, 60 fps, a few 40-58 ms frames where new
areas first appear.

**`core/src/tessellation_cache.rs`, `display_object/graphic.rs`,
`display_object/morph_shape.rs`, `drawing.rs`: shapes tessellated at the
scale they are drawn at (FlashNX #137).**

Ruffle's tessellator gives a stroke at least one pixel at the scale it is
given, and upstream (ruffle#23011) re-tessellates a `Graphic` when it is
drawn twice as big or as small as its cached meshes, through
`register_shape_with_scale`. The FlashNX GL backend did not implement that
method, so the default one tessellated at 1: a hairline in an icon drawn at
half size came out half a pixel wide and, with no MSAA in the GL backend,
vanished or broke into dashes (the net of the goals in Sports Heads:
Football). The backend now implements it, and FlashNX's `strokescale.off`
marker tessellates at 1 again. Drawings and morph shapes, which upstream
still tessellates at 1 (wgpu's MSAA hides it there), now go through the same
`TessellationCache` and the shared `render_scale`, and the drawing's
scale-1 handle is kept for glyphs only. A `Graphic` no longer registers a
scale-1 handle before its scaled one either: lazily registered, that handle
was a second copy of every shape drawn, meshes and gradient textures,
since the first scaled lookup always misses. Only `lazyshape.off` still
registers it, at preload, as upstream does. On the console: the nets are
back, and Papa Louie 3 peaked at 17 + 8 MB of shape arena against the
32 + 15 MB its earlier sessions had recorded, at its usual speed.

**`core/src/drawing.rs`, `display_object/movie_clip.rs`,
`display_object/stage.rs`: a sprite's drawing that cannot reach the screen
is left out (FlashNX #139).**

Upstream leaves out off-screen shapes, text fields, bitmaps and video, and
static text since ruffle#24944 (after our base), by comparing their world
bounds with the stage's `view_bounds`. The drawing of a sprite or movie clip
(the Graphics API) is never checked, so a Happy Wheels level, thousands of
sprites drawn by code, sent every one of them to the GPU every frame.
`Drawing::reaches_screen` now runs the same test before
`MovieClip::render_self` draws it, in viewport space, on the transform the
draw itself uses: no walk up the parents. In f64, because
`Matrix * Rectangle<Twips>` wraps far-off corners around i32. Margin: 2 px,
plus the widest stroke that keeps its width whatever the scale. Drawing into
a bitmap, cacheAsBitmap and filters keep everything (`is_offscreen`), as
upstream. FlashNX's `spritecull.off` marker draws them all again; a `cull:`
line counts both every 300 frames.

On the console, Happy Wheels' featured level "$1000 TRIP" at 1785 MHz, A/B
in one session (240-frame windows): 83 to 97 % of the sprite drawings were
off screen; draw calls 3 509 -> 324, render 15.9 -> 6.8 ms, frame 47.3 ->
39.8 ms (medians). Nothing missing or late at the edges of the screen. Full
suite: 4071 passed, the two known failures.

**Same files, `display_object.rs`: such a sprite left out whole
(`flashnx_leaf_off_screen`), `leafcull.off` to compare.** Skipping the
drawing still left ~2 us a sprite of walk: `render_base` pushed its
transform (matrix and color transform products), read its blend mode, bitmap
cache and masks, and walked its empty children through a `RenderIter` (an
`Rc` of their list). `render_base` now leaves out, first thing, a sprite
with no children whose drawing misses the screen through its parent's
transform times its own (`Drawing::leaf_off_screen`, f64), when nothing else
draws or changes how it draws: normal blend, no scrollRect, mask, opaque
background or bitmap cache (and so no filter). The bounds test comes before
the children count, which reads one more allocation. The `cull:` line counts
these apart. A/B on "$1000 TRIP", same session: render -0.58 ms a frame
(11 pairs of neighbouring windows, standard error 0.08 ms); the walk's own
time 4.6 -> 3.2 ms in the profile, the rest of it being reading each sprite
at all (depth, visibility, `pre_render`). Nothing missing at the edges.
Full suite: 4071 passed, the two known failures. Tried with it and taken
out: the callee's flags and parameter kinds kept in its `Method` for
`fast_call`, and a return of a value of the declared type without
`coerce_to_type`: nothing measurable (their reads went 0.32 -> 0.16 ms).

**`core/src/display_object/movie_clip.rs`, `core/src/context.rs`: the
movie's own script timeout.**

Upstream reads the `ScriptLimits` tag's timeout and drops it, so every movie
is cut at 15 s. Flash honours it. Super Smash Flash 2 asks for 60 s, and its
fight-loading frame runs 14.8 to 15.6 s on the Switch: killed just short, a
black screen on entering every fight (ruffle#24726 is the same wall on
desktop, labelled as a performance issue). The update context now holds a
reference to the Player's timeout instead of a copy, and the tag raises it:
never below the 15 s default, capped at 60 s since the timeout is the only
bound on how long a stuck script freezes the console, largest value seen
wins so a SWF loaded later cannot lower it.

**`core/src/player.rs`: GC and frame-pacing probes.**

`flashnx_gc_probe` publishes, per host frame, the number of SWF frames the
tick actually ran, the collector phase, the arena's total allocation and the
microseconds spent inside the collector. Added to settle whether a periodic
28-frame stall was the collector or frame catch-up; it was neither, it was
newlib's `free`. Diagnostic only, and a candidate for removal once the
allocator work is finished.

**`core/src/avm1/object_reference.rs` + `display_object/movie_clip.rs`: the
clip-reference cache.**

Every time a MovieClip lands on the AVM1 stack (a register or `this` pushed,
a GetMember or GetVariable result), `MovieClipReference::try_from_stage_object`
rebuilt the clip's dotted path string, re-split it and allocated a new
reference, all of it garbage for the collector. Upstream master still does.
Each MovieClip now keeps the last reference built for it, reused while a
64-bit fingerprint of its path (the names up the parent chain, then the root's
level) is unchanged, while it was built for this very clip (`MovieClipData` is
cloned by `instantiate`), and while it still holds its weak link to the clip:
one that fell back to walking its path is never handed out again. Sharing a
reference is invisible because `Value` compares them by path, never by
pointer. On Super Mario 63's world 8 it took the frame from 57 to 37 ms and the
collector from 8.4 to 0.8 ms (A/B in one session, 2026-09-23). FlashNX turns
it off only for an `mcref.off` marker on the SD card.

**`core/src/player.rs`, `avm1/activation.rs`, `avm2/activation.rs`: the pause
inside a computing frame; `backend/navigator.rs`: loads one at a time.**

A script can hold one frame for up to 60 s (the timeout a movie may ask for),
and FlashNX draws its pause between frames: `-` did nothing for that long
(Super Mario Bros. Crossover's preloader, 2026-10-15). `set_script_hook`
installs a function called where the timeout is checked (every 2,000 AVM1
actions, every 10,000 AVM2 ops, compiled code included) with how long the
frame has run and the renderer. FlashNX opens its pause there while the
script waits, as Flash Player put its "script is running slowly" dialog at
the same place. The hook answers whether to stop the script, as the timeout
would (Quit, Restart), and how long it held it, added to `update_start` so
the timeout does not count the pause. `NullExecutor::run_until` runs the
loader futures one completed future at a time and stops between two when
asked: Dragon City loads some thirty files in a row there, and a pause asked
meanwhile now opens between two of them. With no hook set, and with `run`,
everything behaves as upstream.

**`core/src/avm2/globals/array.rs`, `avm2/value.rs`: `sortOn` on one field,
`join` of one element, number formatting.**

Measured on 3D Mario Racing (2026-10-15, `as3prof`), a software 3D engine
that sorts its ~1 500 triangles by depth every frame and whose obfuscated
code writes `x - [y]`, which turns `[y]` into a number through `join`
~4 500 times a frame. `sortOn` with a single field now reads each
element's field once, on first use, instead of twice per comparison, which
is what avmplus does (ArrayClass.cpp: "pre-get our field values so we can
just do a regular sort"); the comparison is unchanged and a null element
raises its error at the same comparison. `join` of zero or one element
returns that element's string without the list, the joined copy and a
second string. `Value::coerce_to_string` computes the rounded precision
only in the exponent branch that uses it (two `powf` per number before).
The race went from 83.5 to 75.4 ms of AS3 per frame (medians at 1785 MHz,
two sessions); the Array, Number and Vector tests pass.

**`core/src/avm2/activation_jit.rs`: helper counts, behind `flashnx_instr`.**

The `jit:` line of measuring builds ends with `helpers N [...]`: how many
times compiled code ran each op kind through its interpreter helper since
the last report, the 14 most frequent by name. Read it with what a helper
costs, ~15-20 ns: 3D Mario Racing ran ~230 000 a frame (2026-10-15), and
making mixed int/Number arithmetic, Divide and Negate native removed
~57 000 of them for 1-3 ms of a 77 ms frame, in the noise, so that change
was taken out again. A game whose compiled code is slow is slow from the
volume of its ops and their memory traffic, not from its helpers.

**`core/src/frame_lifecycle.rs`, `display_object/movie_clip.rs`: no inner
frame after an AVM1 goto.**

Every explicit goto ran `run_inner_goto_frame`, which constructs the frame
of every orphan and of the stage, broadcasts `frameConstructed` and
`exitFrame`, runs AS3 frame scripts and fires LoaderInfo events: all of it
AVM2. AVM1 clips are exempt from frame construction, have no frame scripts
of that kind and are never orphans, but `run_frame_scripts` still walked
the whole tree, and our clean-subtree skip never applies to AVM1 objects
(they have no AVM2 object, so they always count as unfinished). Upstream
already leaves the inner frame out of AVM1 no-op gotos (`no_op_goto`); now
`explicit_goto_runs_inner_frame` leaves it out of every goto on an AVM1
clip. Madness: Project Nexus (issue #109, 2026-10-15) redresses each
character with ~40 `gotoAndStop` and a few `nextFrame` a frame: the walk was
82 % of its goto time, ~117 us a goto and up to 259 us in a crowded fight,
up to 12.7 ms a frame, growing with the number of characters twice over. At
1785 MHz and ~50 000 actions a frame, AVM1 went from 31-33 to 26.6 ms a frame
and a goto from 115 to ~20 us. The AVM1 tests pass (702, the known
`movieclip_hittest` failure aside), the AVM2 ones too (1064,
`stage3d_rotating_cube` aside). Upstream issues #24509 (Restaurant City)
and #23876 (Peacekeeper) are the AS3 side of the same walk. FlashNX's
`avm1goto.off` marker puts the inner frame back.

The measuring build (`flashnx_instr`) also counts gotos (`FLASHNX_GOTO`:
runs, rewinds, frames stepped through, PlaceObject tags decoded, time, time
in the inner frame) and, with FlashNX's `avm1names.on` marker, the exclusive
time of CallMethod by method name and GetMember by property name, which is
what found this.

**`display_object/movie_clip.rs`: an unloaded clip does not run its load
event again (upstream #4024).**

`transform_to_unloaded_state` swaps the clip's movie for an empty one through
`replace_with_movie`, which resets the clip's flags, `INITIALIZED` with them,
so the next frame dispatched `ClipEvent::Load` again: `onClipEvent(load)` and
`onLoad` ran a second time after `unloadMovie()`, where Flash runs them once.
A load handler that unloads its own clip then unloaded it every frame. Combat
Tournament Legends (issue #123, 2026-10-15) places every fighter on the stage
and has each one not picked do `this.unloadMovie()` in its load handler: 7
clips unloaded per frame, each round leaving a new empty movie behind (and,
for the fighters whose handler starts with `_root.attachMovie("SoundDistance",
...)`, one more clip on `_root`), and a fight went from 60
to 5 fps in about a minute and a half. `transform_to_unloaded_state` now puts
the flag back when the clip had already run its load event. A real movie
loaded into a clip still runs it: the loader replaces the movie on its own
path, not this one. The fight then held ~36 fps at 1785 MHz, with 7 unloads
in all and ~12 live movies instead of thousands.

**Same file, `frame_lifecycle.rs`: an unloaded clip gets no enterFrame
(upstream #19434).**

Flash stops `onClipEvent(enterFrame)` and `onEnterFrame` on a clip emptied by
`unloadMovie()`; Ruffle kept sending them to the empty clip. The fighters of
Combat Tournament Legends that unload themselves had been given an
`onEnterFrame` with the whole fighter logic by their frame 1 script (it runs
after the load handler, on the emptied clip): seven ghost fighters thinking
every frame, 85 % of the fight's ActionScript (10.5 million actions per 240
frames, 1.5 million without them), and `GoToLabel 'run' not found` warnings
from their gotos into a movie with no frames. A new `MovieClipFlags::UNLOADED`
(the flags go from `u8` to `u16`) is set by `transform_to_unloaded_state` and
cleared by `replace_with_movie`, so a movie loaded into the clip afterwards,
or still loading into it (a preloader's `onClipEvent(enterFrame)` on the
container), gets its events as before; while it is set, `run_frame_avm1`
sends no enterFrame. The fight now runs at full speed at 1785 MHz (19.9 ms of
work a frame against 27) and stays at full speed when AUTO brings the clock
back to 1020 MHz. On by default; FlashNX's `unloadedframe.off` marker sends
the events again, and the `gotos:` line counts the ones withheld. Upstream
#21683 (nothing can be attached to an unloaded clip) is not addressed.

**Same file: `goto MISSED` said three times for a frame the movie never
had.** The line stays for a clip still loading (the case it exists for); a
goto past the end of a fully loaded clip is the movie's own harmless bug, and
Combat Tournament Legends sends one to its HUD every frame (2000 lines in 90
seconds, enough to push everything else out of a bug report's log).

The measuring build also counts, on the `census:` line, the movies each
`SwfMovie` constructor made since boot and the clips emptied since the last
line, by path (`FLASHNX_EMPTIED`), which is what found this.

**`core/src/avm1/activation.rs`, `display_object/container.rs`: AVM1
profiling, behind the `flashnx_instr` feature.**

Per-action exclusive time and count (a called function's body is charged to
its own actions), decode time, and child-by-name lookups. Compiled out of
release builds; the Switch dev build prints the hottest actions every 240
frames. It is what found the cache above.

**`core/src/frame_lifecycle.rs`, `display_object/movie_clip.rs`: a SWFv9
goto's objects are constructed before the target frame's script (FlashNX
#133, upstream ruffle#23532, also ruffle#15039).**

Since ruffle#21572 (`28997d3`, in our base), a SWFv9 goto run outside a frame
script (from a constructor, an event handler) places the target frame's
objects without constructing them, and the target frame's script then runs
before any construction pass: `numChildren` counts them, `getChildAt` returns
null. Raze 2's `Menu` constructor does `menfr.gotoAndStop("Login")`, whose
frame script calls `Menu(parent).init()`, which reads the children's names:
#1009 and a loading screen for ever. Flash constructs those objects after the
goto returns and before that script (outputs generated under Flash in
`avm2/swf_9_goto_in_construct_frame` and `timeline/swf_9_event_goto_frame_script`).

`run_inner_goto_frame`'s SWFv9 path sets `MovieClipFlags::GOTO_CONSTRUCT_PENDING`;
`construct_frame` clears it; `run_local_frame_scripts` runs `construct_frame`
first when the flag is still set and a frame script is really about to run.
Nothing is constructed inside the goto itself, so what #21572 fixed stays
fixed (`avm2/swf_9_goto_in_enter_frame` passes). Narrow on purpose: a clip
with no script on the target frame still constructs at the next pass.

Two new tests (`avm2/swf_9_goto_in_constructor_children` and `_scripted`, the
repro attached to ruffle#23532); `timeline/swf_9_event_goto_frame_script`
(Chowder: Bookin' Cook) now passes and loses its `known_failure`. Full suite:
4069 passed, the 3 failures that were already there (`avm1/movieclip_hittest`,
`avm2/stage3d_rotating_cube`, `from_avmplus/mops/mops_basics` timing out under
load), none new. Raze 2 (the Flashpoint copy, which is the unpatched one) run
headless through the test harness with `AGI.swf` served: `#1009 at
Menu/init()` before, its menu class started and no script error after. The
ordering in the new tests' `output.txt` is inferred from those Flash outputs,
not generated under Flash.

**`core/src/display_object.rs`, `display_object/movie_clip.rs`,
`avm2/globals/flash/display/display_object.rs`: in SWF 9, an object made from
ActionScript skips its first enterFrame alone (FlashNX #138).**

An object constructed from ActionScript skips its next enterFrame
(`initialize_for_allocator`), and since upstream `6bf17158c` (2023, Jacksmith)
`MovieClip::enter_frame` passes the skip on to every child, so a clip its
timeline placed stays on frame 1 one frame longer and runs its frame 1 script
then. That holds in SWF 10+ (`avm2/avm2_catchup_dobj`, version 43), not in
SWF 9. Powerpuff Girls Z: Super Mix Z (SWF 9) builds its interface in a click
handler, `new` Sprite layers then `new gui`, and calls `play()` on the gui's
`numbers` countdown, whose frame 1 script is `stop()` and frame 73 dispatches
the event that starts the level. Here `numbers` stayed on frame 1, its `stop()`
ran after the `play()`, no bubble ever came, in FlashNX and on ruffle.rs alike.

Measured on Flash Player 32 (the debug projector, traces in `flashlog.txt`,
game instrumented with FFDec): `numbers` is on frame 2 at the first enterFrame
after the click and its frame 1 script never runs at start, with the `play()`
and without it; a 35-frame clip made with `new` in the same handler is on
frame 1, then 2: the object skips, its timeline children do not. Neither the
goto in between (no script ran in it, frame 1 at every step) nor the `play()`
explains it. Shumway's SWF9 model would have stalled the same way.

`DisplayObjectFlags::SKIP_ENTER_FRAME_SELF_ONLY`, set with the skip by
`set_skip_next_enter_frame_self_only()` when `swf_version() <= 9`, and cleared
by any other `set_skip_next_enter_frame` (a goto's skip, a parent's, the end of
the skip): `enter_frame` then walks the children as on any frame. SWF 10+,
SWF 9 gotos and `LoaderDisplay` keep passing the skip down, nothing measured
says otherwise. Full suite: 4071 passed, the 2 failures already there
(`avm1/movieclip_hittest`, `avm2/stage3d_rotating_cube`). On the console the
countdown runs and level 1 plays at 60 fps.

**`core/src/loader.rs`, `avm2/object/loaderinfo_object.rs`: the URL of an
ActionScript 3 movie loaded with `Loader.loadBytes` (FlashNX #130, backport of
upstream ruffle#24025, `09efa268d`, plus the effect of `f8509a30f`).**

Flash Player gives such a movie the loading SWF's URL followed by
"/[[DYNAMIC]]/<n>"; our base gave it "file:///". Happy Wheels' preloader
decrypts the game and loads it with `loadBytes`, and the game only starts
when `root.loaderInfo.url` contains "totaljerkface.com": with "file:///" it
stopped after the preloader. AS3 movies only (`flashnx_is_as3`, read from
their FileAttributes tag without inflating the whole movie twice): an AS2
movie's SharedObjects are stored under its own URL (avm1 shared_object.rs),
so an AS2 game unwrapped by an AS3 loader would lose its saves, while AS3
ones go under the root movie's URL. `loaderinfo_object.rs` recognised a
loadBytes movie by "file:///" to send it no httpStatus; it now also
recognises "/[[DYNAMIC]]/" (upstream stores the fact on `SwfMovie`, a
signature change everywhere). `LoaderLoadBytesTest` now passes (upstream's
test change taken); `LoaderLoadBytesTest2` stays a known failure, its
70-byte loadee not being AS3.

**`core/src/avm2/activation_jit.rs`: `lookupswitch` is compiled.**

A method with a `switch` was rejected whole by the JIT. Stencyl games write
their behaviours as switches: The Little Who had 121 methods interpreted, 93
of them for this alone, and a profile put the interpreter at 57 % of its
frames. The compiled code pops the index the way `lookup_switch` reads it
(`as_i32`, helper `h_switch`), then compares it with each case in table order
(`cmp w0, #k`, `b.eq`); anything else, a negative index included, goes to the
default. A backward case or default polls the timeout first, like any
backward branch. Every case and the default are branch targets (the stack
cache is written back) and successors in the depth walk; a switch of 4096
cases or more is still rejected (12-bit compare). On the console: 121 -> 30
rejected methods (28 try/catch, and two that pass the switch but exceed
1 MB of code, `bad branch`, interpreted as before), no deopt, no script
error in a session of play.

**`core/common/src/flashnx_matryoshka.rs`, `tag_utils.rs`, `lib.rs`: movies
packed with apparat's Matryoshka are unpacked natively (FlashNX #136).**

Matryoshka is a small AS3 movie that LZMA-decodes the real game, embedded as
the `DefineBinaryData` bound to `MatryoshkaContent_byteArrayAsset`, with a
decoder written in ActionScript (`apparat.lzma.LZMADecoder`), then
`loadBytes` it. Ruffle does not finish that decoder within the script time
limit, on PC either (ruffle#16026, Super Mario Bros. Crossover; ruffle#20355,
Glorg). `SwfMovie::from_data` now returns the decoded game in place of the
wrapper, so it covers the movie launched (Glorg) as well as one loaded by
another movie (Super Mario Bros. Crossover's Flex preloader loads it with
`loadBytes`). Detection reads tag headers only, in AS3 movies only: a
SymbolClass link with that exact name, bound to a binary that starts like an
LZMA-alone stream. The result must start with FWS, CWS or ZWS; otherwise the
wrapper runs as before. The decoder follows LzmaSpec.cpp (LZMA SDK) with the
whole output as its dictionary, sizes from the stream header only: on PC
0.75 s for SMBC's 42.7 MB (lzma-rs 1.2 s, and Ruffle's `lzma` feature stays
off), output identical to liblzma's for both games, truncated and corrupted
payloads refused. On the console: 1.9 s for SMBC, 0.87 s for Glorg, which
then plays at full speed (v2.0.2 stopped its script after 60 s and it stayed
on its "decrunching" screen for good). SMBC gets past its loading screen and stops later,
on the speed of its FlasCC-compiled music emulator (libgme): about 130 s of
ActionScript to record its sound effects at startup, cut by the 60 s limit.
(That last reading was wrong: see the next entry. The profile put 81 % of
that startup in the XML parser, not in libgme.)

**`core/common/src/xml.rs`: XML entities found in one pass (FlashNX #136,
upstream ruffle#21623).**

`avm1_unescape` / `avm2_unescape` found the entities with the expressions
`&[^;&]*;` / `&[^;]*;` on regress, a backtracking engine: on a text with many
'&' and no ';' after them, every '&' ran its `[^;]*` to the end of the text
and backtracked all the way. Super Mario Bros. Crossover parses three level
files at startup, 7.75 MB of map text with 320 000 '&'
(`groundBlock&&HideOnDifficulties=easynormal`) and no ';': 81 % of the
console's samples of its startup were there. `next_entity` finds the same
spans in one linear scan ('&' and ';' are ASCII, so byte positions are
character boundaries): on a PC, 65.8 s with the expression, 7.8 ms now, same
output. A unit test compares both on every string of up to 7 characters over
`& ; a é` (21 844 strings, both modes); the `xml` (99) and `e4x` (177)
regression tests pass.

**`core/src/bitmap/bitmap_data.rs`, `player.rs`: the BitmapData pressure
rule forces a full collection only after the bytes grew (FlashNX #136).**

Past half the BitmapData budget, `update` ran a full collection instead of
paying the incremental debt (New Super Bowser World's strips). A game whose
bitmaps are simply alive past it got one on every `update`, freeing nothing:
Super Mario Bros. Crossover keeps ~350 MB of them (4 400 bitmaps), ~1 s of
collection per frame, 1 fps on its title screen. Now only when the live bytes
grew by 32 MB since the last full collection or since their lowest point
(New Super Bowser World climbed by 20-70 MB steps); a full collection over
200 ms says so in the log. SMBC: 60 fps, with a full collection of ~1 s every
40-60 s, each freeing ~30 MB of bitmaps it dropped.

**Same files: the collector gets time between frames when dead bitmaps pile
up, and the pacing only changes between cycles (FlashNX #136).**

Those full collections were SMBC's stalls: 5 of 0.5-0.86 s in 3.3 minutes of
play. The sampling profile of one (`--require collect_full`): 73 % sweeping
(walking every object, freeing ~600 000 dead blocks), 25 % marking. gc-arena's
debt only grows with the bytes of GC objects allocated, pixels are not one, and
SMBC allocates few objects: its cycle crawled at ~0.1 ms a frame and never
ended before the bitmaps grew by 32 MB. Flash Player counted the pixels as
allocation work for its incremental collector (MMgc `SignalDependentAllocation`);
gc-arena removed its own external allocation as too hard to pace (gc-arena #139,
June 2026), hence a time budget instead of a debt per pixel byte.

- `bitmapdata_assist_budget_us`: past 12 MB of growth since the last cycle (and
  half the budget, as before), the collector gets 0.5 ms per host frame, rising
  to 4 ms at 32 MB, where the full collection stays as the safety net.
  `Player::assist_collect` adds 16 KB of artificial debt at a time and pays it
  with `collect_debt` (so finalization is unchanged) until the frame's GC time
  reaches the budget or the cycle ends; a sleeping collector is woken by adding
  steps until some debt is owed. Every cycle end notes the base. Log:
  `cycle helped to its end, X ms over N updates, bitmaps A -> B MB`, and the
  full collection says how much help came before it. `gcassist.off` marker.
- `gc_pacing` is applied only while the collector sleeps. gc-arena prices all
  the work of the cycle in progress with the current factors, so switching to
  `GC_TIGHT_PACING` (0.7x) when the arena crossed 256 MB mid-cycle added ~36 MB
  of debt at once (SMBC swept 72 MB in a 353 ms frame), and switching back left
  the collector idle for ~120 frames. The full collections used to keep SMBC's
  arena under 256 MB, which hid it; any game around that size (SSF2) had it.

SMBC on hardware, 4 minutes alternating its NES and SNES music: no GC pause
over 80 ms during play. What is left (two full collections, two pauses of
0.12-0.27 s) falls in loading frames that already took 0.6-1.1 s: bitmaps that
jump by 24-35 MB at once (level start, NES/SNES switch) pass 32 MB in one go.

**`core/src/avm2/flashnx_gme.rs`, `class.rs`, `method.rs`, `traits.rs`:
CrossBridge's libgme runs natively (FlashNX #136).**

Super Mario Bros. Crossover makes its music and records its sound effects with
game-music-emu compiled to ActionScript by CrossBridge (Adobe's `sample.libgme`),
driven through one facade class, `libgme`, whose static methods each call the
compiled C. With the SNES music, each `sampleData` handler emulated 186 ms of
sound in ~60 ms at 1785 MHz: a frame of 60-70 ms every ~11 frames, 53 fps
median. FlashNX links game-music-emu 0.6.5 (`cpp/third_party/gme`, LGPL) and
registers its C API (`set_api`, from `rust/src/gme.rs`). `Class::load_abc_traits`
hands every class's traits to `native_traits`, which only touches the static
side of a public `libgme` with a `gme_new_emu`: each method that takes or makes
an emulator becomes `Method::flashnx_native_twin` (`MethodKind::Native` with the
same ABC signature, so arguments are coerced as declared), through
`Trait::flashnx_with_method`. The `int` the game holds is a handle into a native
table, never a domain-memory pointer, so every facade method taking one is
replaced, the few that need CrossBridge's allocator or file system with a neutral
answer. Data still crosses domain memory: `gme_load_data` reads the file the game
copied there, `gme_play_float` (the game's addition: `Music_Emu::play`, then each
sample times 1/32768 as an f32) writes where the compiled wrapper wrote.
`gmenative.off` marker; `gme: native play` line every 256 calls.

On hardware: 38 facade functions replaced, a 186 ms pass of music costs 0.6-0.7 ms
with the NES emulator and 2-4 ms with the SNES one; SNES level 1 at 60 fps median
(53 before) with no periodic stall, the loading screen that records the sound
effects ~16 -> ~8 s. Jonathan: the music sounds the same, except perhaps the first
tick of the end-of-level timer, a little louder.

**`core/src/frame_lifecycle.rs`, `player.rs`: full frames take their dirty
orphans from the queue; counters for the orphan list and mouse picks (FlashNX
#136).**

Super Mario Bros. Crossover's level 2 ran at 23-54 fps at 1785 MHz, with
17-23 ms of `tick` a frame. The sampling profile: 29 % in `update_mouse_state`
-> `run_mouse_pick` (FlashNX side, below), 16 % in `each_orphan_obj`, 14 % of it
the walk itself (the game keeps up to 17 000 orphans: clips it removed and
keeps). With clean subtrees skipped, a full frame's construct and frame-script
passes only ever run on dirty orphans; they now take them from the queue the
inner gotos use (`for_each_dirty_orphan`, same objects, same order, constructed
ones queued again for the script pass) instead of walking the list. Every place
that dirties the top of an orphan tree queues it (`mark_lifecycle_dirty`,
`settle_lifecycle_dirty`, `Avm2Button::run_frame_scripts`, `add_orphan_obj`),
which the inner gotos already relied on. `frameorphans.off` marker. The `gotos:`
line now gives `orphan list up to N` and `mouse picks N`.

FlashNX side (`rust/src/lib.rs`, `cpp/src/main.cpp`): Ruffle's `mouse_in_stage`
starts true and only the desktop and web frontends drive it, so Ruffle walked the
whole display tree for what was under a mouse at (0, 0) after every `update`.
The pointer is now off the stage until it is used (stick, touch, gyro, click);
centring it at start and re-sending its position after a framing change
(`ruffle_place_mouse`) do not count. `pointeridle.off` marker.

On hardware, level 2: 0 mouse picks, 48-58 fps with the console staying at
1020 MHz (19 ms a frame on average, against 26-27 ms at 1785 MHz before);
level 1 at 60 fps at 1020 MHz. Ruffle AVM2 suite: 1067 pass, only
`stage3d_rotating_cube` fails, as before. Left: the enterFrame pass still walks
every orphan (~11 %), and `cleanup_dead_orphans` (~4 %).

**`core/src/display_object.rs`, `orphan_manager.rs`, `frame_lifecycle.rs`,
`display_object/movie_clip.rs`: the enter pass of a full frame takes its orphans
from a queue too.**

Quiet orphans (`ENTER_QUIET`) are passed over by the enter pass, so only those
that may not be quiet need a visit. They go in a second queue
(`queue_enter_orphan`): a quiet orphan only stops being quiet through
`mark_lifecycle_dirty` or `mark_enter_needed`, which now queue its top; a new
orphan, not quiet yet, is queued by `add_orphan_obj`; `MovieClip::replace_movie`
resets the flags and plays again, so it calls `mark_enter_needed`. The pass takes
the queue once (the list walk took a snapshot: an orphan queued meanwhile is
visited next frame, as the walk would have left it), visits in list order
(`resolve_listed`), and queues again each one still not quiet after its visit
(`quiet_after_enter`). Behind `frameorphans.off` as well; the walk path drains
the queue. Ruffle AVM2 suite unchanged (1067, `orphan_movie*` included).

FlashNX side: the pointer leaves the stage again after 5 s without a move or a
click (never while a button is held), silently: no `MouseLeave`, which some
games pause on. A touch of the stick had put it back for the rest of the game,
and with it 12 % of level 2's frames.

On hardware, level 2 at 1020 MHz: 50-62 fps (median ~57), 17.6 ms a frame of
which 14 % waits for the display; no orphan walk and no mouse pick left in the
profile, which is now the game's ActionScript (~32 %) and drawing (~38 %).

**`core/src/avm2/globals/flash/media/sound.rs`, `avm2/object/sound_object.rs`,
`backend/audio.rs`, `backend/audio/mixer.rs`, `context.rs`: `SampleDataEvent`
(backport of upstream PR ruffle#24762, closed unmerged).**

A Sound played with no audio loaded is fed by its `sampleData` listener: a
first event from `play`, the next ones from `AudioManager::update_sounds`
while fewer than 8192 frames are queued, a block under 2048 frames ending it,
in the mixer as a `DynamicSoundStream`. Taken from the PR, which was compared
against Flash Player (its `sound_sample_data` test is added and passes, minus
the `[[compilers]]` section our harness does not know), with four changes:
the `AudioBackend` methods have defaults (backends without a mixer play
nothing), the floats are read in the ByteArray's own byte order, a Sound
already `Generated` plays again the same way, and the stream goes through
`make_resampler` like every other one (the PR played the 44.1 kHz frames as
they were: 8.8 % too fast on the console's 48 kHz output). Super Mario Bros.
Crossover plays all its music this way, through one Sound per player: with
`New` alone, the title music played and every level was silent.

Its music comes from libgme compiled by FlasCC (371 SPC, 30 NSF, 20 GBS files
in the SWF), emulated as it plays. NES music keeps 60 fps; SNES music does
not: `Spc_Dsp::run` is half of those frames, all of it compiled code (no
helper left), and each 8192-frame block takes 150-200 ms, so the game runs at
~22 fps with gaps in the music. A refill threshold of 16384 was tried: the
emulator being no faster than real time there, the queue never got above it
and every frame paid a block (5 fps). Back to 8192.

**`core/src/avm2/activation_jit.rs`, `avm2/bytearray.rs`,
`avm2/object/bytearray_object.rs`, `avm2/domain.rs`: compiled code for
CrossBridge (FlasCC / Alchemy) code, `jitcb.off` to compare.**

- Domain memory inline (`li8/16/32`, `lf32/64`, `si8/16/32`, `sf32/64`): an
  int address in range of a view (`Ctx::dm_*`) that `h_dm` takes from the
  activation's domain memory, valid while `FLASHNX_BYTES_GEN` does not move.
  That counter moves on every `ByteArrayObject::storage_mut` (any write may
  move or resize the bytes, including FlashNX's copy on write of shared
  bytes) and when a domain's memory is replaced; taking a view moves it only
  when shared bytes had to be copied. Anything else is the op's helper.
- Int ops inline on two ints: `bitand/or/xor`, `lshift/rshift/urshift` (a
  `urshift` above int range is the helper's Number), `bitnot`, `coerce_u` of
  a non-negative int, `sxi1/8/16`; `setslot_coerce_i` of an int is
  `setslot_no_coerce`.
- `getscopeobject` below the scopes the prologue pushed from local 0
  (`getlocal0, dup, pushscope, pushscope`, CrossBridge's) reads local 0 when
  the method has no other scope op and never writes local 0 (what upstream's
  ruffle#24236 does in the optimizer).
- `fast_call` no longer refuses a method with a bound method on its receiver:
  `call_method_with_args` would call that bound method, bound from the same
  vtable entry to the same receiver with the same scope and superclass, which
  differs only as an `arguments` object's callee (refused anyway).
CrossBridge code takes the address of its functions (function pointers, C++
vtables), which binds them.

**Same file: backward branches poll the time limit once in 64.** Compiled
code called `h_timeout` on every backward branch (~2.5 % of SMBC's startup);
it now counts down in `Ctx::poll` and calls it once in `POLL_EVERY`, which
adds the 63 others to `actions_since_timeout_check`: the clock and the pause
are looked at as often as before.

**Same file: an int `add`, `subtract` or `multiply` that overflows makes its
Number inline** (the interpreter's: the ints as doubles, then the operation;
exact for the first two), and `sf32` / `sf64` of an int convert it inline
(`coerce_to_number`). At SMBC's startup the `jit:` line went from 1.05
billion helper calls to 96 million with the CrossBridge paths, then the
largest remaining were these (`Multiply` 19 M, `Sf64` 25 M).

**Same file, measuring: why `fast_call` took the slow path** (`slow [...]` on
the `jit:` line, with the callee of one call in 1024 of each kind) and the
name of every compiled method in the profiling build's `jitmap.txt`
(`<address> @ <method>` lines, which `jit_ops.py` skips; read by
`temp/perf-tools/jit_methods.py`, `jit_methods_frames.py`,
`jit_method_ops.py`). SMBC's slow calls are natives (27 M at startup, mostly
`ByteArray.position` and `readFloat`), not the bound methods.

**Same file: ints out of their `Value`s (`analyze`, `Typer`), `jitint.off`
to compare, `jitcheck.off` to stop checking.** Before a method is compiled, a
forward dataflow over its ops (types meeting at branch targets, to a
fixpoint) proves which stack slots and locals always hold a
`Value::Integer`: the results of ops that only push those, locals only ever
set to one, parameters declared `int`. Ops on them run on registers (x22-x28,
callee-saved, saved by the prologue of a method that uses them) with no tag
check, on a virtual operand stack that lives within a block: everything is
written back as the interpreter would hold it at branch targets, before an
untyped op and before any helper call.

- `add`, `subtract`, `multiply`, `urshift` whose only reader takes
  `ToInt32` / `ToUint32` of them (CrossBridge's `add` then `convert_i`,
  `li16`, `si8`...) are computed on 32 bits. Exact while the exact values
  stay under 2^53, where every double the interpreter computes is exact
  (bounds kept in bits per value); a product of two ints past it is rounded
  to a double as the interpreter rounds it (`smull`, `scvtf`, `fcvtzs`).
  Written back, such a value is the `Value::Integer` of its 32 bits, which
  its only reader takes the same.
- A comparison of two ints read by the next `iftrue` / `iffalse`: one `cmp`,
  one `b.cond`.
- Domain memory ops check the view once per block. Their errors, and a view
  that cannot be taken, go out of the way to the op's helper and then to the
  interpreter for the rest of the call (`h_deopt`, status 3).
- `check` (on for now) reads the tag of every int typed code takes from the
  frame; a wrong proof is counted on the `jit:` line (`ints ... wrong [...]`,
  by method and op) and its method interpreted.
- The profiling build's A/B now compares typed and untyped code (the second
  compilation keeps its ints in `Value`s, stack cache on).

PC test `typed_tests`: the analysis on CrossBridge-like code, and its code
written for `aarch64-none-elf-objdump`.

On the console, Super Mario Bros. Crossover with SNES music at 1785 MHz went
from 23 fps (medians; 2.1 s of script per 60 frames) to 54 fps (0.6 s), the
music without gaps; 60 % of the compiled ops are typed, no wrong proof
and no deopt there nor in nine other AS3 games (Happy Wheels, Papa Louie 3,
Super Meat Boy...). The first console run stopped SMBC at its start: a
`Local` entry left under the untyped code's stack cache read the local
again after the op, and `Enum()`'s `getlocal 4, kill 4, setproperty`
stored undefined. The untyped code now owns that entry (test
`local_killed_under_it`).

**Same file, `method.rs`, `stack.rs`, `activation.rs`: small callees copied
into their callers (FlashNX #139), `jitinline.off` to compare.** Box2DFlash
(Happy Wheels) makes ~25 000 calls a frame, ~40 % of them to bodies of a few
ops (`b2Math.b2Max`, `b2Min`, `b2Bound.IsLower`, `b2Vec2.SetV`). A call
through `fast_call` cost ~350 ns on the console, measured with the sampling
profiler (vtable, method, body and parameters read, a new `Activation`);
Flash Player's is ~6 ns (Jackson Dunstan's FP 11.2 measures, 10 million
calls in 54-70 ms). So the JIT copies the callee in place:
- Which method a `callmethod` reaches is known at run time only. While the
  caller is interpreted, `observe` notes the receiver's method at each site
  in the caller's `Method` (`flashnx_sites`, traced: the callee outlives the
  code that compares against it); a site that saw two methods stays a call.
  `run` keeps a method interpreted for up to 4 calls while some of its sites
  have not run yet.
- `splice` puts the callee after its `callmethod`, which becomes a guard
  (`h_guard`: the receiver's method at that vtable index is the one seen,
  the same test `call_method_with_args` makes; any other receiver makes the
  call and goes on after it). The callee's locals are the caller's stack
  slots where the receiver and the arguments already are, addressed as
  locals past the caller's own; its other locals are pushed undefined, its
  parameters coerced in place with the ops that do what `coerce_to_type`
  does, its returns coerced the same, the value left in the receiver's slot,
  the rest dropped, a jump to the op after the call. The frame grows by what
  that takes (`Method::flashnx_frame_extra`, read by `get_stack_frame`); a
  frame taken before (the call that compiled it) runs in the interpreter.
- Only ops whose result does not depend on the activation are copied
  (`copyable`), callees of at most 40 ops without loops, calls, `arguments`
  or handlers. An error in a copy is thrown the same, from the caller's frame.
- `shape`, `analyze` and `emit` know the guard's two ways out (the call's
  effect only on the way past the copy). The helpers read their op in the
  spliced list (`CodeInfo`, behind the code header); the interpreter takes
  over at the method's own op (`orig`), and leaving inside a copy, which
  only a wrong `effect` or int proof could do, is an error.
- The profiling build compiles such methods twice and its A/B runs either.

PC test `callee_copied`: depths on both ways out of each guard, returns
that drop what the callee left below them, a loop around a copied call.

On the console, Happy Wheels' "$1000 TRIP" at 1785 MHz, A/B in two sessions:
~400 sites copied in ~128 methods, ~25-30 % of the calls, guards missed
fewer than 1 in 1000; script time per frame -2.1 ms (median of 18 pairs of
neighbouring windows; -3.5 and -0.8 ms between regimes in each session).
No AS3 error, physics as before to the eye. Less than estimated: many callees
are native (`Math.*`), longer or hold an op not copied (the `jit:` line names
them). Left: a guard costs ~80 ns (the receiver, vtable and method reads
remain), the other calls ~13 % of the frame.

Then widened (2026-10-30): callees of up to 64 ops, and ops that read no
activation state either, `CallMethod` and `CallNative` (they run as calls,
their callees in their own activation), `GetScriptGlobals` (the op's script)
and properties by name (`Get/SetPropertyStatic/Fast`). The `jit:` line had
counted 76 sites refused for a call, 73 for script globals, 284 for size.
~1 530 sites in ~330 methods, about twice the copies run. These copies carry
a low bit in their expected method (`EXPECT_WIDE`) so the profiling build's
A/B can send them to the call (`set_jit_inline_wide`): on "$1000 TRIP" the
call path's own time went 3.6 -> 2.9 ms a frame (sampling profiler, by
regime); still refused: natives, `ConstructSlot`, `GetOuterScope` (the
callee's own scope, rightly).

**`render/src/utils.rs`: `DefineBitsLossless` RGB32 pixels swizzled as a
`u32` rotation.** `<[u8]>::rotate_left(1)` on each 4-byte pixel went through
`ptr_rotate`'s memmove: 3.8 s of SMBC's startup (4 400 bitmaps); its first
frame went from 8.4 s to 6.2 s. Same bytes (unit test against the old code,
both versions of the tag). Upstream still has it.

**Super Smash Flash 2, October 2026: memory and speed.** Measured on the
console over a dozen sessions; the full suite (host build, GNU toolchain)
passes 4063 tests with the same two known failures after each step. The
Switch side (allocator, renderer) is in FlashNX itself, not in this diff.

- `core/src/character.rs`, `library.rs`, `display_object/movie_clip.rs`:
  a bitmap tag that lies inside its movie keeps a slice of the movie's bytes
  (`BitmapBytes::Movie`) instead of a copy, and a JPEG1 tag shares the movie's
  `JPEGTables` (glued at decode time). Every image of a loaded SWF used to be
  held twice: 97 MB by the 4th Classic level.
- `render/src/backend.rs` (`register_bitmap_reloadable`, default = keep for
  ever), `core/src/character.rs` (`BitmapCharacter::bitmap_handle` passes a
  closure that decodes the tag again, `flashnx_bitmap_residency` keeps the
  decoded-bitmap budget in step): the renderer may drop the texture of a SWF
  image nothing has drawn for a while and rebuild it on the next draw.
- `core/src/bitmap/operations.rs`, `bitmap_data.rs`: backport of upstream
  ruffle#24490 (copyPixels by rows). `threshold` no longer marks the bitmap
  dirty when it changed no pixel, and a bitmap thresholded onto itself
  remembers the calls that matched nothing (`ThresholdMemo`, valid while the
  bitmap's new `generation` counter has not moved; every pixel write path bumps
  it). SSF2 recolours each fighter every frame with one `threshold` per palette
  colour: up to 93 % of 157 000 calls in 300 frames changed nothing.
- `core/src/avm2/activation.rs`, `op.rs`, `value.rs`,
  `optimizer/type_aware.rs`: backports of upstream ruffle#23840, #24211 and
  #24660 (integer fast paths, Vector methods called directly), and
  `resolve_parameters` builds native arguments in a `SmallVec` instead of a
  `Vec` per call (the cheap half of ruffle#24542).
- `core/src/avm2/globals/flash/system/System.as`, `system.rs`,
  `core/src/player.rs`: `System.gc()` runs a full collection after the update,
  at most once every 10 s (as in upstream PR #23897, still open). Past 256 MB
  of live arena the collector also sleeps less and works faster per allocated
  byte (`GC_TIGHT_PACING`): the garbage waiting for a cycle swung SSF2's arena
  from 300 to 450 MB in late levels.
- `core/src/display_object.rs`, `display_object/stage.rs`,
  `loader_display.rs`, `avm2_button.rs`, `frame_lifecycle.rs`: an inner goto
  also passes over every unchanged subtree of the stage (the
  `LIFECYCLE_DIRTY` flag now marks the whole ancestor chain and is settled
  bottom-up at the end of `run_frame_scripts`; buttons always stay dirty).
  `stageskip.off` marker to compare.
- `core/src/display_object.rs`, `orphan_manager.rs`, `frame_lifecycle.rs`:
  the dirty orphans are queued by address when marked and an inner goto runs
  only those, in orphan-list order (the list is indexed by address and push
  order), instead of iterating ~800 weak references twice per goto. The
  cleanup at the end of an inner goto only runs when an orphan that only a
  cleanup removes (one a RemoveObject tag orphaned) was added. `nextFrame`
  went from 74-131 us to 39-50 us a call in an SSF2 fight.
- `core/src/flashnx_as3prof.rs` (with `function::exec`): per-function AS3
  timing, exclusive and inclusive, printed every 300 frames when FlashNX's
  `as3prof.on` marker is present; one relaxed load per call otherwise.
  `core/src/flashnx_census.rs` (feature `flashnx_census`, off by default):
  live AVM2 objects per class.

**Super Smash Flash 2, October 2026, continued: what a long session holds.**
Classic mode used to die at the first level of a second run; it now runs about
three and a half Classic runs in a row (SSF2's own staff advised restarting
every 3 to 6 matches even on Flash Player: its hitbox caches are never
cleared). Heap profiles on the console (`--memprof` build) drove every step.

- `core/src/library.rs`, `character.rs`, `avm2/class.rs`, `avm2/domain.rs`,
  `avm2/object/loaderinfo_object.rs`, `display_object/*.rs`, `player.rs`: a
  movie a `Loader` unloads is no longer kept for good. Its library is
  released: no longer traced, and at the end of every marking phase
  (gc-arena's finalization) it is kept whole while anything outside it still
  uses the movie (its AVM2 domain, its root clip, or an instance of one of
  its symbols, which shares the symbol's `shared` data), and dropped
  otherwise, with its symbol classes and sounds. Finalization runs to a fixed
  point, since a kept library can make another one's anchors live. Every
  collection goes through `Player::collect_debt` / `collect_full`, so no
  sweep follows a marking that skipped it. Same model as upstream PRs #22908
  and #23071 (open), smaller. `moviefree.off` marker to compare.
- `core/src/avm2/vtable.rs`, `class.rs`, `property.rs`, `property_map.rs`:
  a class's resolved traits were built twice with the same inputs (for its
  `Class` and its `ClassObject`); the second vtable now shares the first's
  map. `PropertyMap` keeps one namespace inline per name instead of two
  (56 bytes an entry instead of 96). About 280 MB less on SSF2.
- `core/common/src/tag_utils.rs` (`SharedBytes`, `SwfMovie::from_shared_data`),
  `core/src/avm2/bytearray.rs`, `avm2/globals/flash/utils/byte_array.rs`,
  `avm2/globals/flash/display/loader.rs`, `loader.rs`: a ByteArray's bytes can
  be shared, copy on write, with another ByteArray they are written into
  whole (`writeBytes` into an empty one, from 64 KB) and with the movie
  `Loader.loadBytes` loads from them. An uncompressed movie keeps its tags in
  that buffer (checked byte for byte). SSF2 keeps every DAT file it downloads
  as a ByteArray and loads the SWF inside: 212 MB of ByteArrays next to
  224 MB of movies, the same bytes. `uncompress` / `compress` also take the
  result as the storage at its exact size (the old storage kept its capacity
  and doubled from there: ~1.85x the data).
- `core/src/backend/audio.rs`, `audio/mixer.rs`, `audio/decoders.rs`,
  `display_object/movie_clip.rs`: the mixer references an embedded sound in
  its movie instead of copying it (`SoundBytes`), and forgets the sounds of a
  dropped library (`AudioBackend::unregister_sound`, default no-op).
- `core/src/bitmap/bitmap_data.rs`, `character.rs`,
  `avm2/globals/flash/display/bitmap.rs`, `bitmap_data.rs`: Flash Player
  10.1's "BitmapData single reference". Every BitmapData made from a library
  bitmap shares its decoded pixels (`SharedPixels`, held weakly by the
  symbol) until one of them changes a pixel; every writer goes through
  `unshare`. A bitmap placed by a goto used to be inflated and copied each
  time (~9 % of a 14-second SSF2 loading frame).
- `core/src/avm2/regexp.rs`: compiled patterns are shared by source and flags
  (`g` excluded), up to 512 of them. A regex literal builds a new RegExp each
  time it runs, and each compiled its pattern again: ~21 % of the same frame,
  and every discarded RegExp held its program until the next collection,
  which cannot run in the middle of a script.
- `core/src/avm2/dynamic_map.rs`, `avm2/object/script_object.rs`: every AS3
  object carried an empty dynamic-property table (48 bytes) and an empty
  bound-method `Vec` (24 bytes). Both are now allocated on first use, and
  the enumeration indices are 32 bits: about 48 bytes less per object, of
  which SSF2 keeps 1.7 million.

FlashNX's side of the same work (not in this diff): `cpp/third_party/
libdrm_nouveau/nouveau.c` gives nvdrv 32 MB of transfer memory instead of
libnx's 8 MB (`__nx_nv_transfermem_size`; every nvmap handle is booked there,
and past ~4000 of them `nvMapCreate` fails with 0x235C whatever the size, which
froze SSF2 after 36 minutes with 5600 handles live) and caches pitch staging
BOs too; `rust/src/lib.rs` keeps dlmalloc's segments apart so that an empty one
can go back to the heap (none did in SSF2: a few long-lived blocks pin each); `rust/src/heapprof.rs` and `scripts/heapprof_report.py` are
the heap profiler.

**Frame rate, October 2026.** Measured with the sampling profiler on the
console, one change at a time, each with an SD-card marker to turn it off.

- `core/src/player.rs`: the time spent in `render` event handlers counts in
  the cost of the frame that asked for them (`stage.invalidate()`), so
  `max_frames_per_tick` (ruffle#3068: catch up only when it can be afforded)
  sees it. Super Smash Flash 2 runs its whole engine in a `render` handler,
  which Ruffle fires once per image drawn, not once per frame (ruffle#9339):
  frames measured at 10 ms for ~43 real ones made Ruffle run 2 or 3 of them
  per tick, moving the timelines on without the engine, while the frame
  counter read 30 for an engine stepping ~17 times a second. Now one frame
  runs per tick and each gets its `render` event, as Flash Player slows down
  rather than skipping images. Marker `rendercost.off`. The frame
  accumulator is also published (`flashnx_frame_accumulator_us`) so the FPS
  counter is not rounded to whole frames (it read x1.03 at times).
- `core/src/bitmap/operations.rs`: `threshold` onto itself at the same place
  writes only the matching pixels, in a loop chosen once per row for the
  operation (SSF2's palette recolouring, ~8 % of its heavy frames).
- `core/src/avm2/array.rs`: growing a dense array's length keeps it dense, up
  to 65536 slots. avmplus (`ArrayObject::setLength`) only moves `m_length`;
  here the holes are slots, so `new Array(n)` with n > 32 went sparse at once
  and for good, and every access became a `BTreeMap` search. Box2DFlash
  allocates its pools that way and new arrays on every step: Fireboy &
  Watergirl 2's heavy frames at the start of a level went from 97.5 to
  91-94 ms (median of the first 300, three sessions). The rest of that
  frame is the interpreter itself.

- `core/src/display_object.rs`, `frame_lifecycle.rs`, `movie_clip.rs`: full
  frames pass over unchanged subtrees too. Every frame walked the whole
  display list three times (enter, construct, frame scripts), and each visit
  is pointer chasing through separate allocations: Agent P Strikes Back spent
  ~70 % of its frames there for ~3 % of ActionScript (ruffle#23315, #22192
  and #23876 show the same profile on desktop; #23876 proposes a "fully
  constructed" flag). Construction and frame scripts now skip clean
  subtrees as inner gotos already did. `enter_frame` skips quiet ones
  (`ENTER_QUIET`: no clip playing, no frame-skip flag, no queued tag,
  nothing marked since the last visit), set from the bottom up by the visit
  and cleared up to the top by every mark, `play()` and the frame-skip flag.
  Agent P went from 14.5 to ~60 images a second. Marker `frameskip.off`.

- `core/src/avm2/activation_jit.rs` (new), `activation.rs`, `method.rs`,
  `stack.rs`, `object/script_object.rs`: **a baseline JIT for AVM2 bytecode**
  (feature `flashnx_jit`, AArch64, the Switch build only). Fireboy & Watergirl
  2 runs 2.65 million AVM2 ops a frame at ~57 cycles each; the interpreter pays
  one shared, badly predicted indirect branch per op and keeps its stack
  pointer in memory. On its second call a method is compiled: the stack depth
  of every op is known, so stack slots are fixed offsets from x19; locals,
  constants, `Pop`, `Dup`, `Swap` and branches are a few instructions; every
  other op calls `h_op::<K>`, one instantiation per op kind that runs the
  interpreter's own handler and checks the depth it left (a mismatch hands the
  method back to the interpreter at the next op, for good). Inline fast paths:
  `getslot` on objects, `iftrue`/`iffalse` on a `Bool`, `+ - *` and the
  comparisons when both operands are `Number`s or both `int`s (same results as
  the interpreter's fast paths, `int` overflow and NaN included), `IncrementI`,
  `DecrementI`, `CoerceI`, `CoerceD`. The layout they read (tags of `Value`,
  payload at byte 8, `Gc` box to object data, the slots' fat pointer) is
  measured on real values before use; an object type not checked takes the
  helper. Methods with `try`/`catch`, `lookupswitch` or `Timestamp` stay
  interpreted. Code memory: 16 MB from libnx's `jitCreate` (CodeMemory, which
  hbloader allows on Mesosphere), `cpp/src/flashnx_jit.c`, reused by each new
  game (`jit_reset`). Fireboy 2's light temple: 13.0 to 16.9 images a second
  (same session, 16 window pairs), no AS3 error in six other games. Marker
  `jit.off`; `jit:` line every 300 frames.
  Then, the way avmplus' JIT calls an early-bound method (`emitTypedCall`,
  `coerceArgs`, the callee's `_implGPR`): a compiled `callmethod` enters a
  compiled callee directly (`fast_call`: same vtable lookup, frame, activation
  fields, call stack and cleanup as `exec`, taken only when the callee has no
  `arguments`/rest, gets as many arguments as parameters and they already
  have their parameter's type, or only need `int` to `Number` or `undefined`
  to `null`); 99.7 % of Fireboy's calls, -3.3 ms a frame. `getproperty` with
  an int index on a dense `Array` has its own helper (no dynamic dispatch, no
  borrow counting, `ArrayObject::flashnx_storage_unguarded`). `setslot`
  without coercion stores in place when the object is not black for the GC
  (color bits of the box header, located on two fresh arrays and confirmed by
  gc-arena's allocation chaining); a black object takes the helper, whose
  `Gc::write` runs the barrier. All together: 13.0 to 18.5 images a second
  (-23 ms a frame, same session).
- `core/src/avm2/activation.rs`, `function.rs`, `stack.rs`: **a cheaper AVM2
  call path** (`set_fast_calls`). A bytecode activation keeps its method
  instead of cloning an `Arc<SwfMovie>` per call (two atomic loops on the
  Switch's ARMv8.0 cores, no LSE), the receiver check is left to debug builds,
  and a new frame clears only its locals (the verifier rejects any pop without
  a push of the same frame, so the operand part is never read stale). -2.8 ms a
  frame on Fireboy 2. Marker `fastcall.off`.
- `core/src/avm2/property_map.rs`, `domain.rs`: backport of upstream
  ruffle#23253 (merged 2026-07-10, after our base). When a subclass declares a
  field with the same local name as a private or internal field of its
  superclass, a bracket lookup (`this["field"]`) now finds the subclass's one
  first, as Flash Player 32 does: `PropertyMap::insert` puts a new entry at the
  front of its name's list, application domains keep the old order
  (`insert_at_end`). Our `scope.rs` still uses `insert_with_namespace`
  (removed upstream by 5087eca85), which already appends, the order the fix
  keeps for scope caches. A game whose dropdowns failed to build (error #1009
  in their constructor) had a dead main menu; it now starts. The fix's five
  `property_priority*` tests are in the snapshot and pass.
- `swf/src/avm1/read.rs`, `types.rs`, `core/src/avm1/activation.rs`: **AVM1
  pushes without their `Vec`**. Every `ActionPush` was decoded into a new
  `Vec` (`read_push`) and freed right after: an AS2 game that runs ~50,000
  pushes a frame spent ~14 % of it in the allocator for them.
  `Reader::flashnx_read_push` decodes into an uninitialized 16-slot buffer on
  the stack (same decoding, errors and length check as `read_action`; more
  values than that take the old path), then the values are pushed as before.
  The first version zeroed that buffer (384 bytes a push) and gained nothing;
  `MaybeUninit` did. -8 ms a frame (-10 %) on an AS2 game at 21 images a
  second (same session, profile split by A/B window). Marker `avm1push.off`.
- `core/src/flashnx_avm2ops.rs` (new): AVM2 opcode census (`avm2ops:` lines,
  feature `flashnx_opcount`, not in any default build: its pair table costs
  ~14 % of an AS3-bound frame).
- `core/src/player.rs`: **the collector sleeps longer on small heaps**
  (`gc_pacing`). gc-arena's default sleeps 0.5x the live heap whatever its
  size; Flash Player's own collector (MMgc `GCPolicyManager`) let a heap grow
  by a load factor that shrinks with its size (2.5x under 10 MB, 1.125x past
  300 MB). Under 32 MB of live arena the sleep is now 2x the live heap, under
  64 MB 1x, the default up to 256 MB and the tight pacing past it. The live
  size is the arena left when a cycle finishes, not the current total, which
  swings with the garbage of the cycle in progress. Happy Wheels (Box2D, a
  29-37 MB arena) had the collector awake in three frames out of four:
  collector 6.0 -> 4.8 ms a frame, the frame -2 ms (-3.5 to -4 %), arena peak
  73 -> 81 MB (in-session A/B, ~4,600 frames). What remains is dropping and
  freeing each dead object, which a longer sleep does not change. Marker
  `gcsmall.off`.
- `core/src/avm2/activation_jit.rs`: **a one-entry stack cache in compiled
  code** (`Tos`), after the virtual stack of SpiderMonkey's baseline compiler
  and Ertl's stack caching. A profile split by compiled op (the profiling
  build writes a `jitmap.txt` of where each op's code starts) put
  `GetLocal -> GetSlot` at 10 % of a Happy Wheels frame and
  `GetSlot -> GetSlot` at 6 %, partly loads waiting on the store just before
  them. The top of the operand stack can now stay a local (`GetLocal` emits
  nothing) or two registers (`GetSlot`'s result) until an op that knows about
  it consumes it (`GetSlot`, `SetSlotNoCoerce`, `SetLocal`, `StoreLocal`,
  `Pop`); every other op, helper call, branch and branch target sees it
  written back first, so the frame is what the interpreter would hold
  wherever anything else can read it. Compiled code per heavy frame: Happy
  Wheels 17.4 -> 16.4 ms, Fireboy 2 17.1 -> 12.8 ms (in-session A/B, the
  profiling build compiles every method twice and its windows alternate);
  8 AS3 games played, no deopt, nothing new in the logs. Most of what
  `GetSlot` still costs (~70 %) is cache misses on the object and on its
  separately allocated slots, which only a change of Ruffle's object layout
  would remove. Marker `jittos.off`.
- `core/src/avm2/activation_jit.rs`: **a branch that does not reach rejects the
  method.** `cbz`/`cbnz`/`b.cond` reach +-1 MB and `b` +-128 MB, and the
  branch patching masked the offset into its field without checking it. Every
  helper call is followed by a `cbnz` to the method's exit, at its end, so in a
  method of more than 1 MB of code the first early return jumped into
  whatever lay 1 MB away: haunt the house executed zeroed code memory while
  loading a level (InstrAbort). Such a method now counts as `bad branch` in
  the `jit:` line and is interpreted; the game plays through the level.
- `core/src/bitmap/turbulence.rs`, `operations.rs`: **`perlinNoise` does the
  per-call and per-point work once.** `turbulence` redid the stitching setup
  (four divisions, four roundings) for every pixel and every channel, and the
  lattice of a point for every channel, though neither depends on the channel.
  `TurbulenceSetup` is built once per call and `turbulence_channels` does all
  the channels of a point on one lattice. Same numbers bit for bit: the old
  `turbulence` is kept under `cfg(test)` and a test compares the two on 600
  random calls (seeds, sizes, frequencies, octaves, offsets, stitching,
  fractal sums, 1 to 4 channels); `avm1/bitmap_data_thorough/perlinNoise`
  passes. Happy Wheels makes two stage-sized, 10-octave gray-and-alpha calls
  while loading its menu: that frame went from 3.25 s to 2.74 s at 1020 MHz
  (the two calls ~2.2 -> ~1.7 s). Less than hoped: most of the time is the
  gradient half, done for each channel.

FlashNX's side (not in this diff), in `rust/src/backend/render.rs`:

- Shape vertices are written with an unsynchronized `glMapBufferRange`. The
  Switch's Mesa (devkitPro's 20.1) keeps every buffer in GART and maps it
  with `NOUVEAU_BO_WR`, which waits for the GPU to be done with the whole
  buffer, except for a range never written before. Once freed regions were
  reused, catmario spent 62 % of its heavy frames in that wait. Freed regions
  now go back to the arena only after a fence put behind the last command
  that could read them. Marker `unsyncvbo.off`.
- `render_offscreen` copies only the region a `BitmapData.draw` can change
  (the `bounds` Ruffle passes, plus two pixels), not the whole bitmap in and
  out of its temp for every draw: catmario's end of level 1 went from 24 to
  ~60 images a second. Marker `offbounds.off`.
- Offscreen temps are reused by best fit (up to 4x the area) and made in
  64-pixel steps, instead of matching sizes exactly: GPU-object creation
  spikes in SSF2 fell by about 60 %.

**`core/src/display_object/edit_text.rs`, `avm2/globals/flash/text/engine/`
(`TextLine.as`, `text_line.rs`, `text_block.rs`): an FTE `TextLine` has its
baseline on its origin (FlashNX #142), `ftebase.off` to compare.**

Our base draws a `TextLine` with an `EditText`, which draws its text from its
top: the first baseline sat `GUTTER + ascent` below the line's origin. The
Text Layout Framework places each line by its baseline (`createShapeY`:
`textLine.y = line.y + ascent`), so every TLF line came out one line too low
and was cut off by its container: Ben 10 Omniverse Collection's button labels
sat under their buttons, its titles were empty. Same diagnosis as ruffle#25105
(closed unmerged on 2026-11-05); upstream master still has it.

- `create_text_line` calls `EditText::flashnx_place_fte_baseline`, which moves
  the bounds up by `GUTTER + ascent` of the first laid-out line. It applies
  the pending `autosize_lazy_bounds` first: `relayout` always stores a copy of
  the bounds, autosize or not, and the next `x`/`y`/render put that copy
  (from before the shift) back.
- For an FTE line, `x`/`y` and their setters are the object's own position,
  not offset by the bounds as a `TextField`'s are; otherwise `set_y` undid
  the shift.
- `TextLine.ascent`/`descent` are native and read the first laid-out line
  (as upstream `39c0179b7`, on its own `TextLine` object), instead of 12 and
  3; `totalAscent`/`totalDescent` return them. `getBaselinePosition` answers
  `ascent`/`ideographicTop` with `-ascent`, `descent`/`ideographicBottom`
  with `descent`, `ideographicCenter` with the middle, `roman` with 0, where
  it always said 0: TLF's typographic ascent is `roman - ascent`.

Ruffle's `avm2/text` (13) and `avm2/edittext` (66) tests pass unchanged.
Validated on the console with Ben 10 Omniverse Collection (title, alien
select, instructions).

**`core/src/player.rs`: `Player::set_avm1_variable`, what a page's
`SetVariable` does (FlashNX #157).**

A browser lets the page's JavaScript set an AS2 variable of the movie
(`movie.SetVariable("_root.x", value)`); Ruffle has no such entry point.
This one sets `path` to a string from the root clip, as an ActionScript
`set` would (`Activation::from_nothing` + `set_variable`), and returns false
for an AS3 movie. FlashNX calls it between two frames for the
`javascript:` URLs whose `SetVariable` asks for the page's address or a
string (`navigator.rs`, `js_set_variables`). G Sensor (HILG, 2009) sits
behind the "uchinoko" lock of nuko.info, which asks
`javascript:void(window.document.hilgg.SetVariable('_root.urlcheck',
document.URL))` and, with no answer within three seconds, reads the page as
"unknown" and stops on its "this file cannot be played" message. Validated
on the console: the lock says "allowable address" and the game plays.

**`core/src/drawing.rs`, `avm2/globals/flash/display/graphics.rs`,
`render/src/shape_utils.rs`, `render/src/tessellator.rs`: the triangles of
`drawTriangles` go to the GPU as they are, textured by their `uvtData`
(FlashNX #158, after ruffle#24254), `tridirect.off` and `uvt.off` to
compare.**

Upstream writes each triangle into the current fill as a closed path (a move
and three lines), Lyon then cuts the whole fill, hundreds of triangles a frame
for a 3D engine, back into triangles, and `uvtData` is a stub: a bitmap fill
is mapped by its matrix instead. Police Car Drift (Alternativa3D 7.8) spent 10
to 13 ms of a race frame in Lyon, and its car and much of its scenery were
smeared white. The structure is that of ruffle#24254 (open, last updated
2026-11-26), with what the Flash Player 32 probes of its review measured
(SuchAFuriousDeath's `uvt-probes` branch):

- `graphics.rs`: `draw_triangles_direct` reads the vertices once and checks
  the arguments in Flash's order: no vertex, nothing at all; then #2004 for an
  odd number of coordinates, for `uvtData` that is not two or three numbers a
  vertex (checked even with no index), and for indices that are not whole
  triples. Indices stop at the first triple out of range, as upstream.
  `uvtData` becomes `(u * t, v * t, t)` a vertex. A value that is not finite
  spoils its whole triangle, as in Flash: a NaN or infinite t paints it with
  texel (0, 0), a u or v that is not finite is 0 on its three corners (such
  triangles get corners of their own, `homogeneous_texture_coords`).
- `Drawing::draw_triangles` keeps them as `DrawingPath::Triangles` (vertices,
  indices, texture coordinates). The bounds take in every vertex, used or not,
  even with nothing drawn; the current line strokes the edges of every
  triangle drawn and the pen does not move; a fill left open is closed and
  drawn before the triangles; `uvtData` with a solid or gradient fill draws
  nothing, strokes included. `hit_test` counts a point in any of them
  (`point_in_triangle`, from the PR).
- The tessellator hands `DrawPath::Triangles` over as they are: solid ones
  join the pending solid draw, a bitmap fill with `uvtData` becomes a draw of
  its own carrying them (`Draw::texture_coords`), its matrix the identity.
  Each triangle is drawn on its own, as Flash draws them: two that overlap are
  both drawn instead of cancelling under even-odd (the "winding behavior"
  stub).
- FlashNX's GL backend puts the texture coordinates where a vertex's colour
  goes (a bitmap fill's colour is always white), and its shape-bitmap shader
  divides by t per pixel (perspective), then puts u = 0 and u = 1 on the
  centres of the first and last texel, as Flash Player 32 does.
- Left out of the probes: the cases where Flash draws an open path twice
  around a `drawTriangles` call, a bitmap path drawn around uv triangles in
  the same fill (Flash paints it black), a gradient with no matrix (Flash
  scales it for triangles, upstream does not), and culling in screen space
  (upstream culls in the shape's own space too).
- `graphics_draw_triangles` (Ruffle's image test, a known failure upstream)
  compares with Flash Player's picture and passes: 996 outliers, all
  antialiasing, under the 1 100 allowed.
- The probes, run on the console against Flash Player's pictures: the uv and
  uvt mapping (`draw_triangles_uvt_bitmap`) matches cell for cell, texel
  centres, repeat, clamp, smoothing and perspective included; the order of
  drawing, the fills, the strokes and the bad t match but for the cases
  above. Two differences are FlashNX's own, not this change's: a translucent
  `BitmapData` in a bitmap fill comes out too dark (the atlas holds Ruffle's
  premultiplied pixels and the shader reads them straight), and overlapping
  translucent strokes of one line style are blended twice where Flash blends
  them once (upstream does the same).

On the console, Police Car Drift's car and scenery are textured in a race.
Render 13.6 -> 5.9 ms with the triangles out of Lyon (2026-11-29); the
textures cost nothing measurable (A/B in one session, 6.7 ms without, 6.5 ms
with).

**`render/src/tessellator.rs`: a fill that is one convex polygon of 3 or 4
corners is cut into triangles without Lyon, `fillfan.off` to compare.**

3D Mario Racing fills each of its ~1 200 triangles a frame with
`beginBitmapFill` and three `lineTo`, and Lyon tessellated each fill on its
own. `convex_polygon_of` takes the corners of a fill made of one move and
lines (the last one possibly back to the start, any move before or after),
three or four of them, every turn the same way round: such a polygon covers
the same pixels under either rule, and a fan of its corners is what Lyon would
make of it. A curve, a second sub-path, a repeated corner, no area, a concave
or crossed quadrilateral, and Lyon tessellates it as before. On the console,
the same race (A/B in one session): render 18.1 -> 15.0 ms. Together with
FlashNX writing a shape's draws to its buffers in one go (`render.rs`), 3D
Mario Racing's render went from 19.5 to 8.2 ms.

**`core/src/avm2/vtable.rs`, `avm2/object/class_object.rs`,
`avm2/activation.rs`: a superclass's fields read as zero until its
constructor is entered (FlashNX #159).**

Flash Player does not write a class's slot defaults when the object is
allocated: each class's constructor writes its own on entry, one class at a
time as `constructsuper` climbs the chain (Tamarin bug 576265, comment 18:
"base fields will still be zeros, due to interleaving"). Code a subclass
constructor runs before `super()` therefore sees the superclass's fields at
0, false or null. Ruffle allocates with every default written. Super Mario
Bros. Crossover's `NPC()` (Toad and the princess, in every castle) calls
`super(currentLabel)`, and the getter walks `LAB_VEC` down from
`_currentFrame`, declared `= 1`: at 0 the walk never starts, at 1 it reads
`LAB_VEC[1]` before the vector is made, Error #1009, and the castle stays
half-built.

Allocation is unchanged; only the window Flash shows is emulated.
`VTable::new_with_interface_properties` lists, for a game's class (not
playerglobal), its own slots typed int, uint, Number, Boolean or String whose
default is not that zero (`FlashnxDeferredDefaults::own`), and the same
slots of its superclasses (`ancestors_zero`). `ClassObject::call_init`, where
a construction starts, writes the superclasses' zeros; `super_init` (the
`constructsuper` op, JIT included) goes through `flashnx_call_super_init`,
which writes that class's declared values before running its constructor.
Slots typed `*`, `Object` or another class are left alone (Flash stores those
as atoms or pointers; what their zero reads as was not checked). Test
`avm2/slot_defaults_before_super` (compiled with FFDec from the
`property_priority` SWF), output written from the rule above, not from Flash
Player. Validated on the console: castles load.

**`core/src/display_object/movie_clip.rs`: a clip that masks another one
through `setMask` is never an AVM1 drop target (FlashNX #162).**

`_droptarget` comes from `run_mouse_pick(context, false)`, and
`MovieClip::mouse_pick_avm1` treated a clip that masks another one like any
other clip: with no button handler of its own, its shapes made it the hit.
AVM2's pick already refuses such a clip ("If we're masking another object,
we can't be hit"), and so does Gnash for Flash Player (a dynamic mask that
takes no mouse event is hit by no point). Curiously Strong All Night Long
masks its scene with a filled 618x385 rectangle drawn above it
(`room.clip.setMask(bgM)`): every item dropped on a person read
`_droptarget = /objModel/clipContain/bgM` and went back to the inventory, so
the game never left its first screen. With `!require_button_mode` (drop
targets, the context menu), such a clip and its children now give `None`,
unless the clip itself is in button mode; clicks are unchanged. Our pick into
clip layers (Stick War, #80) is now for clicks only as well: in Gnash a mask
layer is never a drop target either. Test `avm1/drag_drop_setmask`:
`drag_drop`'s SWF with a frame script (FFDec) that draws a cover over the
whole stage, above every target, and sets it as `drop1`'s mask; the expected
output is `drag_drop`'s, unchanged. Without the fix every drop reads
`/cover`. Behind `maskfix.off`.

**`core/src/loader.rs`, `core/src/player.rs`: an AVM1 `loadMovie` empties
its target before any timer runs (FlashNX #162).**

Upstream empties the target of a load (unload, delete its properties, enter
the initial loading movie) when the load's future is first polled. FlashNX
polls futures after `Player::tick`, and inside a tick `update_timers` runs
after the frames: a `setInterval` made by a frame script fires first, and
still sees the previous movie. Flash Player handles the load once the actions
that asked for it have run, before any timer. Curiously Strong All Night
Long loads each cut scene into one clip and polls a `pLoaded()` that the
scene defines on its first frame (`getBytesLoaded() >= getBytesTotal()`,
then `stop()`): the poll read the previous scene's, complete, played the
clip, and the new scene then stopped on its first frame for good, so the
game never got its turn back (Bubbles' gum, the first screen's way out).
`MovieLoader` keeps an AVM1 load's URL and a `flashnx_begun` flag; upstream's
emptying block moved unchanged to `MovieLoader::flashnx_begin`, which runs
once per load: from `LoadManager::flashnx_begin_pending_avm1`, called at the
start of `tick` and before `update_timers`, or from the future if it gets
there first. The start event (`onLoadStart`, AVM2 `open`) stays in the
future, next to the load's progress and completion: firing it early put
every `onLoadStart` of `avm1/mcl_loadclip` ahead of the first load's
completion. Test `avm1/loadmovie_interval_after_unload` (the
`loadmovie_var_persistence` SWFs, frame script compiled with FFDec): an
`onEnterFrame` loads `clip2.swf` over `clip1.swf` and a 10 ms interval reads
`clip1`'s variable; without the change it still reads `example value` (the
test harness shows the same race as FlashNX). Expected output written from
the rule, not measured on Flash Player 32. Marker `loadunload.off`.

**`core/src/bitmap/bitmap_data.rs`: a GPU readback goes into the BitmapData a
row at a time (2026-12-12).**

`copy_pixels_to_bitmapdata` (upstream's "TODO(mid): optimize this A LOT")
wrote every pixel through `set_pixel32_raw`, which bumps the generation and
checks the sharing each time. It now takes the pixels once
(`raw_pixels_mut`) and converts each row in a tight loop; the RGBA bytes are
already `Color`'s layout. Same pixels, one generation change instead of one
per pixel. Super Mario Bros. Crossover reads back every box it measures
(`MessageBox.getVisibleBounds`: draw into a new BitmapData, then
getColorBoundsRect), and the loop was 4.6 % of its slow frames in the Super
Mario World mode. Full Ruffle suite unchanged (4074 passed, the two known
failures).

**`core/src/display_object/bitmap.rs`: a bitmap the timeline places with no
BitmapData class keeps its image (2026-12-13).**

A bitmap character placed by the timeline of an AS3 movie gets its
`bitmapData` in `Bitmap::post_instantiation`, which runs the BitmapData class
with (1, 1), as Flash does for a linked subclass, whose constructor then loads
the symbol's pixels. With no subclass linked, that ran the plain constructor:
a blank 1x1 BitmapData, opaque white, and nothing on screen. Flash Player
gives such a bitmap the symbol's size and pixels, as Shumway does
(`Bitmap.applySymbol`, `constructClassFromSymbol` with BitmapData). Flash Pro
exports an unlinked bitmap as a shape with a bitmap fill, so this takes a Flex
`[Embed]` of a SWF symbol: none of the 4687 SWFs of Ruffle's suite has one,
Super Mario Bros. Crossover has 45 (its sprite sheets and animated
backgrounds). The game tiles each animated background by
`masterBmdClean.width * 2`: 2 px instead of 4096 for Super Mario Land 2's, so
the title screen built clips until the 60 s limit whenever that skin was drawn
for it (1 launch in 15: "LOADING 125/126", then a half-drawn title), and 1-4
in the Super Mario World skin kept 647 clips that swap their bitmaps every
280 ms (140 ms frames). All those backgrounds were blank. Such a bitmap now
takes the symbol's shared pixels (`SharedPixels`, what a linked subclass
gets), unless a Bitmap subclass's constructor set its own; a log line says so
the first time. Tests `avm2/flashnx_bitmap_timeline_unlinked` (Ruffle's
`bitmap_timeline` SWF with the bitmap's SymbolClass entry removed and a frame
script compiled with FFDec) and `avm2/flashnx_bitmap_timeline_linked` (the
same script, link kept); expected output written from the rule and Shumway,
not measured on Flash Player 32. SMBC's bitmaps take about 100 MB more after
its first collection (343 -> 444 MB): the backgrounds it now really draws.
Full Ruffle suite: 4076 passed, the two known failures.

**`core/src/avm1/activation.rs`, `avm2/activation.rs`, `context.rs`,
`player.rs`, `avm2/globals/flash/utils.rs`: the time a script was held is out
of its timeout and of getTimer() (2026-12-23).**

The HOME menu and sleep suspend the whole process wherever it is, in the middle
of a script too, and the console's clock goes on. Back from a minute in the
HOME menu, the next timeout check saw a frame that had "run" for longer than
the limit and ended the script (Fireboy and Watergirl 2, 2026-11-19; a probe
counting to 200 million was ended after 75 s in the HOME menu), and getTimer()
jumped by the whole stay, then back once the frontend hid the gap after the
frame. The script hook (`flashnx_script_hook`) is now asked before the timeout
is checked, and the time it answers was held (its pause, or the frontend
finding the process was suspended since its last call) is added to
`update_start` and to `start_time`, which `UpdateContext` now holds by
reference, as it does `max_execution_duration`, so getTimer() stays continuous
for the rest of the update and every one after it. The same probe, on the
console: suspended 77.7 s inside its frame, it counts to the end, and
getTimer() measures 26.7 s of a 104.4 s wall-clock frame. A pause opened inside
a computing frame is now out of getTimer() too, as every other pause is (#87).
Full Ruffle suite: 4076 passed, the two known failures.

### Tried and dropped (2026-10-08)

- **Keeping the textures of emptied dedicated atlases for reuse** (FlashNX
  side, `render.rs`). Super Bowser World makes ~5 ground strips of 1280x240 or
  1440x240 a frame, each a new texture, and drops them when the collector
  reclaims their BitmapData, ~100 at a time every few seconds. A pool of
  exact-size textures (reused 3 frames after parking at the earliest) reused
  ~15 % of them at 16 MB and ~70 % at 96 MB, but uploads only went from 10.2
  to 9.4 ms a frame (in-session A/B): making the texture was cheap, copying 6
  MB of pixels a frame into the GPU's layout is what costs. Not worth holding
  up to 96 MB that a game at the edge of its memory (SSF2) may need. What
  stayed: the `atlas: allocating` line is no longer printed for every strip
  (it was 1.4 % of the frame), and `evict:` counts the atlases made.

- **The AVM1 property-name hash kept in the string** (`AvmStringRepr` field,
  `PropertyMap` hashing a precomputed u64, as ruffle#3432 suggests). The
  hashing left the profile, but lookups only went from ~12.8 % to ~11 % of the
  frame: what remains is probing the table and comparing the characters, and
  the field cost 8 bytes on every string of every movie, AS3 included (Super
  Smash Flash 2 is short of memory). Not kept. NB: constant pool strings are
  interned (`action_constant_pool`), so a key and a query are often the same
  pointer: comparing addresses before characters was tried next, same day,
  in-session A/B: lookups 13.1 % -> 13.9 % of the frame (noise), timings
  equal. The cost is walking the table (hashing, probing, memory), not the
  string comparison. Not kept either.

### Tried and dropped (2026-10-06)

- **The small-object region at 1 GB instead of 512 MB.** SSF2 then ended with
  1023 MB there plus 656 MB in dlmalloc, against 511 + 856: a region chunk only
  serves its own size classes, so the small-block peak of a loading frame
  stayed reserved for good. Back to 512 MB.

### Tried and dropped (2026-09-24)

Measured with the sampling profiler (`cpp/src/prof.cpp`) in an in-session A/B
on Super Mario 63, 71 window pairs: 1.0 +- 0.9 ms, noise. Neither is in the
snapshot. Recorded so they are not tried again blind.

- **A child-name filter in `ChildContainer::get_name`** (a 256-bit bloom of the
  children's case-folded names, so a lookup for a name no child carries skips
  the scan). Killed by its invalidation: the rename epoch was global, and
  `set_default_instance_name` names every object a timeline places after
  attaching it, so every animated shape staled every filter several times a
  frame and the filter cost 2.5 % on its own. An epoch per parent (a counter in
  the parent's `DisplayObjectBase`, read by `child_by_name`, the only caller of
  `get_name`) would fix that, for about 0.8 ms at best.
- **A per-pick map of world bounds for `MovieClip::mouse_pick_avm1`** (one walk
  down per pick instead of one `world_bounds` per clip). Mario 63's tree is flat:
  filling the map cost as much as the calls it saved. Note that upstream master
  (`03fc070fa`, `hitArea`) has since removed that `world_bounds` check from the
  pick and calls `is_button_mode` on every clip instead, which allocates eight
  strings and runs seven property lookups each time: expect the pick to get
  slower, not faster, with the next Ruffle update.
