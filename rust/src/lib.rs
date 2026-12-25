//! flash-for-switch — Ruffle Flash player port to Nintendo Switch.
//!
//! Phase 0:    glClear red.
//! Phase 0.5:  GLSL triangle.
//! Phase 1.1:  stdlib via -Z build-std + 2 patches.
//! Phase 1.2:  ruffle_core links.
//! Phase 1.3:  full SwitchRenderBackend (shapes, bitmaps, lines, gradients,
//!             color transforms, masking).
//! Phase 1.4:  wire SwitchLogBackend and default Null backends for nav/ui/
//!             storage/audio/video into PlayerBuilder.
//! Phase 1.5:  build a real Player, tick + render each frame, and try to
//!             load `sdmc:/switch/ruffle/test.swf` if present.

#![feature(restricted_std)]

/// Counting global allocator (2026-08-25, periodic-spike hunt).
///
/// The GC phase probe showed Mario 63's castle spending ~48% of its wall clock
/// inside gc-arena's SWEEP, sweeping about 10 MB per cycle at an implausible
/// ~6 MB/s. A linear traversal cannot be that slow, so the suspicion is what
/// the traversal *calls*: `free()`. Nothing here defines an allocator, so Rust
/// hands every allocation to newlib's malloc, and newlib's is not fast.
///
/// This wrapper only counts — no clock is read per call, because two FFI reads
/// on every dealloc would cost more than the thing being measured. Pair the
/// per-frame dealloc count with the collector timing (`gcUs`) and the answer
/// falls out: 100k frees for 300 ms means ~3 us per free, which is newlib's
/// problem and therefore ours to fix; a low count means the cost is inside
/// gc-arena's own traversal, which is upstream's.
mod counting_alloc {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

    extern "C" {
        /// libdrm's buffer-object cache (cpp/third_party/libdrm_nouveau): empty
        /// it, and return the bytes given back to the heap.
        fn flashnx_boc_trim() -> u64;
        /// newlib's, wrapped by cpp/src/flashnx_heap.c.
        fn memalign(align: usize, size: usize) -> *mut core::ffi::c_void;
    }

    /// A page-aligned block. From 256 KB up, cpp/src/flashnx_heap.c serves it
    /// from the top of the heap, away from the small objects newlib keeps at
    /// the bottom: our big blocks, the region's chunks and dlmalloc's segments
    /// then share their holes with the GPU's buffers instead of being nibbled
    /// by small allocations (a 16 MB block was refused on ~95 MB of scattered
    /// free space, 2026-10-05). `free` gives it back like any other block.
    #[inline(always)]
    unsafe fn top_alloc(size: usize, align: usize) -> *mut u8 {
        unsafe { memalign(core::cmp::max(align, 4096), size) as *mut u8 }
    }

    /// Newlib refused a block. The GPU buffer-object cache parks up to 48 MB of
    /// freed textures in this same heap, and only libdrm's own allocations used
    /// to empty it when full, so a Rust allocation could abort with that memory
    /// sitting idle. Give it back and say whether a retry is worth it. Cold: it
    /// only ever runs on the way to what would otherwise be an abort.
    #[cold]
    #[inline(never)]
    fn reclaim_gpu_cache() -> bool {
        static LOGGED: AtomicUsize = AtomicUsize::new(0);
        let freed = unsafe { flashnx_boc_trim() };
        if LOGGED.fetch_add(1, Ordering::Relaxed) < 4 {
            // Constant strings: formatting would allocate, which is the one
            // thing that cannot be done here.
            let msg: &[u8] = if freed > 0 {
                b"alloc: heap exhausted, gave the GPU buffer-object cache back and retried\n\0"
            } else {
                b"alloc: heap exhausted, GPU buffer-object cache already empty\n\0"
            };
            unsafe { super::ruffle_log_cstr(msg.as_ptr() as *const _) };
        }
        freed > 0
    }

    /// `System.alloc` (or `top_alloc` for a big block), with one retry after
    /// `reclaim_gpu_cache`.
    #[inline(always)]
    unsafe fn sys_alloc(l: Layout) -> *mut u8 {
        let get = || unsafe {
            if l.size() >= BIG {
                top_alloc(l.size(), l.align())
            } else {
                System.alloc(l)
            }
        };
        let q = get();
        if q.is_null() && reclaim_gpu_cache() {
            get()
        } else {
            q
        }
    }

    pub static ALLOC_N: AtomicU64 = AtomicU64::new(0);
    pub static DEALLOC_N: AtomicU64 = AtomicU64::new(0);
    pub static ALLOC_TICKS: AtomicU64 = AtomicU64::new(0);
    pub static DEALLOC_TICKS: AtomicU64 = AtomicU64::new(0);
    /// Allocations served from the region rather than newlib.
    pub static SMALL_N: AtomicU64 = AtomicU64::new(0);

    /// The ARM generic timer, read inline. Deliberately NOT `ruffle_tick_now()`:
    /// that is an FFI call, and paying one on both sides of every allocation
    /// would cost more than the allocation being measured.
    ///
    /// It must be `cntpct_el0`, the PHYSICAL counter — exactly what libnx's
    /// `armGetSystemTick` reads. Horizon traps `cntvct_el0` from EL0: reading
    /// it aborts on the very first Rust allocation.
    ///
    /// No `nomem`/`pure`: this must stay a real side-effecting read so the two
    /// calls around an allocation cannot be merged into one.
    #[inline(always)]
    #[cfg(feature = "instr")]
    fn now() -> u64 {
        let t: u64;
        unsafe { core::arch::asm!("mrs {}, cntpct_el0", out(reg) t, options(nostack)) };
        t
    }

    /// Without the `instr` feature the clock is never read and every tally
    /// below compiles away, so a release build pays nothing per allocation.
    /// That matters: at ~50 000 allocations per frame, two counter reads and
    /// three atomics each were measured at 1 to 3 % of the frame.
    #[cfg(not(feature = "instr"))]
    #[inline(always)]
    fn now() -> u64 {
        0
    }

    /// Add to a diagnostic counter, or nothing at all in a release build.
    #[inline(always)]
    fn tally(c: &AtomicU64, v: u64) {
        #[cfg(feature = "instr")]
        c.fetch_add(v, Ordering::Relaxed);
        #[cfg(not(feature = "instr"))]
        let _ = (c, v);
    }

    // ─── Small-object cache in front of newlib ────────────────────────────
    //
    // Why: measured 2026-08-25, Mario 63's castle does 48 870 mallocs and
    // 43 705 frees PER FRAME, costing 63.7 ms of a 110 ms frame — 58% of the
    // wall clock. newlib's `free()` degrades from 0.13 us at rest to 1.22 us
    // during a GC sweep at identical call counts: dlmalloc coalescing walking
    // a fragmented free list. Caching small blocks took the castle from 9.1 to
    // 13.1 fps and removed all 119 frames over 150 ms.
    //
    // ONE fixed region, reserved once, carved with a bump pointer, with a
    // per-class free list on top. Blocks that do not fit in the region go to
    // newlib exactly as before.
    //
    // Two earlier designs failed, and both failures are the reason this one
    // looks the way it does:
    //
    //  * A global bump region that never released anything held 279 MB after
    //    Super Smash Flash 2, and still held it while a later, lighter game
    //    ran. Retention has to be bounded.
    //
    //  * Per-slab release with 64 KB slabs ALIGNED to 64 KB fixed retention
    //    but turned a 256-byte request into a 64 KB aligned request. On SSF2,
    //    which legitimately sits at 2.7 GB, newlib could no longer satisfy
    //    that while a plain malloc(256) still could — and the code then
    //    aborted instead of degrading. It crashed on entering a fight.
    //
    // Hence: reserve once, at the first small allocation, while memory is
    // still plentiful, and NEVER ask the system for a large block again. The
    // region is bounded, so retention is bounded by construction, with no list
    // surgery and no per-slab bookkeeping.
    //
    // The invariant that makes it safe is a RANGE TEST, not the layout:
    // `dealloc` asks "is this pointer inside the region?". A block served by
    // newlib because the region was full is recognised as newlib's and handed
    // back to newlib. That is what lets the fallback exist at all — the
    // previous design could not fall back without corrupting memory.

    const GRAN: usize = 16;
    const CLASSES: usize = 16;
    const MAX_SMALL: usize = GRAN * CLASSES; // 256
    /// The cache GROWS. It reserves nothing up front and takes another chunk
    /// only when the previous one is used up.
    ///
    /// A fixed 32 MB region was tried and it was a regression, measured on
    /// Super Smash Flash 2: capped, the region saturated at once, the hit rate
    /// collapsed from 93% to 12%, `malloc` went from 0.16 to 0.43 us, and the
    /// heap share of the frame doubled. The game then died at 2894 MB where an
    /// uncapped cache had carried it to 3038 MB.
    ///
    /// The lesson is that those megabytes are not overhead. They are memory
    /// the game needs for its small objects either way; serving them from a
    /// pool instead of newlib is also what stops 850 000 allocations per frame
    /// from churning newlib's free list into confetti. Starving the cache
    /// makes the heap WORSE, not better.
    ///
    /// So: grow on demand, pay nothing when unused, and stop at a ceiling that
    /// is generous rather than cautious.
    pub const CHUNK: usize = 32 * 1024 * 1024;
    // 512 MB ceiling. 32 (1 GB) was tried on 2026-10-06 and taken back: with it,
    // Super Smash Flash 2 ended with 1023 MB here plus 656 in dlmalloc, against
    // 511 + 856 with 16 chunks, ~300 MB more held for the same game. A chunk
    // only serves its own size classes, while dlmalloc's free space serves any
    // size: the small-block peak of a loading frame (where the collector cannot
    // run) stays reserved here for good, whereas past this ceiling it goes to
    // dlmalloc and the medium blocks reuse it afterwards.
    pub const MAX_CHUNKS: usize = 16;

    /// Size class for a layout, or `None` when newlib should handle it.
    /// Alignment above 16 goes to `System`: region blocks are only 16-aligned.
    #[inline(always)]
    fn class_of(l: Layout) -> Option<usize> {
        if l.align() > GRAN || l.size() == 0 || l.size() > MAX_SMALL {
            return None;
        }
        Some((l.size() + GRAN - 1) / GRAN - 1)
    }

    // ─── Medium blocks: dlmalloc 2.8 between Rust and newlib ──────────────
    //
    // Why: measured 2026-10-01 on Super Smash Flash 2. The region above fills
    // (16/16 chunks) during the first fight, and from then on every block that
    // is not a small one, or that the full region cannot take, is newlib's.
    // newlib's malloc is dlmalloc 2.6: `free` files every chunk of 512 bytes or
    // more into a SORTED bin by walking it, and so does every coalesced
    // neighbour. On a 2.8 GB heap holding a million objects that walk is the
    // whole cost: in the frame that loaded the 4th Classic level, 1 845 839
    // frees took 66.5 s (36 us each), 7.8 million took 22.9 s at the 3rd, and a
    // fight frame of the 3rd level spent 48 % of its 75 ms in the allocator.
    // Level loads stretched to 38 and 67 s, every level after the first lagged.
    //
    // dlmalloc 2.8 (the `dlmalloc` crate) keeps large chunks in bitwise tries,
    // so a free costs O(log n) however fragmented the heap is. It gets its
    // memory from newlib in segments of at least SEGMENT bytes, so newlib only
    // sees a few hundred large blocks next to Mesa's own allocations.
    //
    // Routing is a pure function of the Layout, like `class_of`: below BIG,
    // dlmalloc; from BIG up, newlib, as before (SWF data, decoded images,
    // vertex buffers: few blocks, short bins). A small block the region cannot
    // take (region full, alignment above 16) goes to dlmalloc as well, and
    // `dealloc`, finding it outside the region, sends it back there by the same
    // size test.
    //
    // dlmalloc keeps what is freed inside its segments and hands a segment back
    // to newlib only once it is entirely free. Memory freed by Rust is then
    // reusable by Rust's next medium blocks but not by the GPU, exactly like the
    // region's chunks; `dlMB=` on the heartbeat shows how much it holds.

    const BIG: usize = 256 * 1024;
    const SEGMENT: usize = 8 * 1024 * 1024;

    /// Bytes and count of the segments dlmalloc holds (`dlMB=`).
    pub static DL_SEG_BYTES: AtomicU64 = AtomicU64::new(0);
    pub static DL_SEGS: AtomicUsize = AtomicUsize::new(0);
    /// Bytes Rust holds in dlmalloc blocks right now (requested sizes, so a
    /// little under what the chunks take). Against DL_SEG_BYTES, it says how
    /// much of the segments is free space dlmalloc keeps for itself.
    pub static DL_INUSE: AtomicU64 = AtomicU64::new(0);
    /// Kill switch, the `dlmalloc.off` marker: medium blocks go to newlib as
    /// they did before. Only honoured until dlmalloc has served a block, since
    /// `dealloc` routes by size and a block must go back where it came from.
    static DL_OFF: AtomicBool = AtomicBool::new(false);
    static DL_USED: AtomicBool = AtomicBool::new(false);

    /// Returns false if dlmalloc has already served a block (switch refused).
    pub fn dl_force_off() -> bool {
        if DL_USED.load(Ordering::Relaxed) {
            return false;
        }
        DL_OFF.store(true, Ordering::Relaxed);
        true
    }

    /// dlmalloc's source of memory: newlib, in large blocks.
    struct Segments;

    unsafe impl dlmalloc::Allocator for Segments {
        fn alloc(&self, size: usize) -> (*mut u8, usize, u32) {
            // Big first: fewer blocks for newlib to keep, fewer segments for
            // dlmalloc to walk. Late in a heavy session no contiguous SEGMENT
            // may be left, so then exactly what was asked, then the same after
            // giving the GPU cache back.
            let mut want = core::cmp::max(size, SEGMENT);
            let mut p = unsafe { top_alloc(want, 4096) };
            if p.is_null() && want != size {
                want = size;
                p = unsafe { top_alloc(want, 4096) };
            }
            if p.is_null() && reclaim_gpu_cache() {
                p = unsafe { top_alloc(want, 4096) };
            }
            if p.is_null() {
                return (core::ptr::null_mut(), 0, 0);
            }
            DL_SEG_BYTES.fetch_add(want as u64, Ordering::Relaxed);
            DL_SEGS.fetch_add(1, Ordering::Relaxed);
            // A flag of its own for every segment. dlmalloc merges a new segment
            // into an existing one it touches when their flags are equal, and
            // the top region hands out blocks that touch: the segments became a
            // few giant ones, never wholly free, so never given back. When Super
            // Smash Flash 2 ran out (2026-10-05), dlmalloc held 1248 MB for
            // 560-700 MB of blocks, 392 MB of it taken in one loading frame.
            // Apart, a segment goes back to the top region as soon as it empties
            // (dlmalloc's own release checks, and `dl_trim`).
            static NEXT_FLAG: AtomicUsize = AtomicUsize::new(0);
            let flag = (NEXT_FLAG.fetch_add(1, Ordering::Relaxed) & 0x3FFF_FFFF) as u32;
            (p, want, flag)
        }

        fn remap(&self, _ptr: *mut u8, _old: usize, _new: usize, _can_move: bool) -> *mut u8 {
            core::ptr::null_mut()
        }

        /// newlib cannot shrink a block in place.
        fn free_part(&self, _ptr: *mut u8, _old: usize, _new: usize) -> bool {
            false
        }

        fn free(&self, ptr: *mut u8, size: usize) -> bool {
            unsafe { System.dealloc(ptr, Layout::from_size_align_unchecked(size, GRAN)) };
            DL_SEG_BYTES.fetch_sub(size as u64, Ordering::Relaxed);
            DL_SEGS.fetch_sub(1, Ordering::Relaxed);
            true
        }

        /// True so that wholly free segments go back to newlib (dlmalloc asks
        /// this before `free` as well as before `free_part`).
        fn can_release_part(&self, _flags: u32) -> bool {
            true
        }

        fn allocates_zeros(&self) -> bool {
            false
        }

        fn page_size(&self) -> usize {
            4096
        }
    }

    struct Dl(core::cell::UnsafeCell<dlmalloc::Dlmalloc<Segments>>);
    // Only touched under DL_LOCK.
    unsafe impl Sync for Dl {}
    static DL: Dl = Dl(core::cell::UnsafeCell::new(dlmalloc::Dlmalloc::new_with_allocator(Segments)));
    static DL_LOCK: AtomicBool = AtomicBool::new(false);

    #[inline(always)]
    fn dl_lock() {
        while DL_LOCK
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
    }

    /// Whether a block of this layout, outside the region, is dlmalloc's.
    #[inline(always)]
    fn is_dl(l: Layout) -> bool {
        l.size() < BIG && !DL_OFF.load(Ordering::Relaxed)
    }

    /// The layout-free entry points on purpose: the sized ones `assert!` the
    /// size against the chunk header, and a panic inside the global allocator
    /// would allocate to format its message and spin on the lock it holds.
    #[inline(always)]
    unsafe fn dl_alloc(l: Layout) -> *mut u8 {
        DL_USED.store(true, Ordering::Relaxed);
        dl_lock();
        let dl = unsafe { &mut *DL.0.get() };
        let p = if l.align() <= GRAN {
            unsafe { dl.c_malloc(l.size()) }
        } else {
            unsafe { dl.c_memalign(l.align(), l.size()) }
        };
        DL_LOCK.store(false, Ordering::Release);
        if !p.is_null() {
            DL_INUSE.fetch_add(l.size() as u64, Ordering::Relaxed);
        }
        p
    }

    /// Hands dlmalloc's wholly free segments back to the top region. dlmalloc
    /// does it by itself every few thousand frees of large chunks; this is the
    /// safety net, every 300 frames and after a game. Bytes given back.
    pub fn dl_trim() -> u64 {
        if !DL_USED.load(Ordering::Relaxed) {
            return 0;
        }
        let before = DL_SEG_BYTES.load(Ordering::Relaxed);
        dl_lock();
        unsafe { (*DL.0.get()).trim(0) };
        DL_LOCK.store(false, Ordering::Release);
        before.saturating_sub(DL_SEG_BYTES.load(Ordering::Relaxed))
    }

    #[inline(always)]
    unsafe fn dl_free(p: *mut u8) {
        dl_lock();
        unsafe { (*DL.0.get()).c_free(p) };
        DL_LOCK.store(false, Ordering::Release);
    }

    /// Only for alignment <= 16, where `c_realloc` keeps the guarantee.
    #[inline(always)]
    unsafe fn dl_realloc(p: *mut u8, n: usize) -> *mut u8 {
        dl_lock();
        let q = unsafe { (*DL.0.get()).c_realloc(p, n) };
        DL_LOCK.store(false, Ordering::Release);
        q
    }

    /// Everything outside the region: dlmalloc below BIG, newlib from BIG up.
    #[inline(always)]
    unsafe fn outside_alloc(l: Layout) -> *mut u8 {
        if is_dl(l) {
            unsafe { dl_alloc(l) }
        } else {
            unsafe { sys_alloc(l) }
        }
    }

    static LOCK: AtomicBool = AtomicBool::new(false);
    static HEADS: [AtomicUsize; CLASSES] = [const { AtomicUsize::new(0) }; CLASSES];
    /// The chunks we own, appended under LOCK and never moved or released.
    /// `NCHUNKS` is published with Release AFTER its bounds are stored, and
    /// read with Acquire, so a concurrent `dealloc` can never see a chunk
    /// count that outruns the bounds it would read.
    static CH_BASE: [AtomicUsize; MAX_CHUNKS] = [const { AtomicUsize::new(0) }; MAX_CHUNKS];
    static CH_END: [AtomicUsize; MAX_CHUNKS] = [const { AtomicUsize::new(0) }; MAX_CHUNKS];
    pub static NCHUNKS: AtomicUsize = AtomicUsize::new(0);
    /// Bump pointer inside the newest chunk.
    static BUMP: AtomicUsize = AtomicUsize::new(0);
    static BUMP_END: AtomicUsize = AtomicUsize::new(0);
    /// Bytes handed out of the region and not returned, reported as `slabMB`.
    pub static SLAB_BYTES: AtomicU64 = AtomicU64::new(0);
    /// Kill switch, set from C++ at boot when `sdmc:/switch/FlashNX/noalloc.on`
    /// exists — before the worker thread starts, so before any Rust allocation.
    /// With it on, the region is never reserved and every block goes to newlib:
    /// byte for byte the behaviour that predates this module, for A/B testing a
    /// game against it. Safe to flip at any time in principle, because
    /// `dealloc` decides by ADDRESS: blocks already carved keep being returned
    /// to the region, blocks served afterwards go back to newlib.
    pub static FORCE_OFF: AtomicBool = AtomicBool::new(false);
    /// Set once the region has failed to grow, so the diagnostic is printed a
    /// single time and also stays readable from a bug report.
    pub static GREW_FAILED: AtomicBool = AtomicBool::new(false);

    // ─── Per-chunk census, instrumentation only ──────────────────────────
    //
    // Chunks are never released, so a session that ran one heavy game keeps
    // holding what that game needed. Three 1.8.0 reports measured it: slabMB
    // 23 / 97 / 301 against a heap of 194 / 292 / 482 MB at the moment the
    // launcher rebuilds its renderer, i.e. the same 162 MB of launcher once
    // whole 32 MB chunks are subtracted.
    //
    // Giving those chunks back is only worth its risk if they are EMPTY at
    // that moment, and no existing counter can say whether they are: one live
    // block pins its whole 32 MB, and the launcher does hold long-lived small
    // objects. So count, and only count. Nothing here decides anything, and a
    // release build compiles all of it away — the pop path would otherwise pay
    // a `chunk_of` scan it does not pay today, on the ~93 % of allocations the
    // free list serves.
    #[cfg(feature = "instr")]
    static LIVE: [AtomicUsize; MAX_CHUNKS] = [const { AtomicUsize::new(0) }; MAX_CHUNKS];
    #[cfg(feature = "instr")]
    static CARVED: [AtomicUsize; MAX_CHUNKS] = [const { AtomicUsize::new(0) }; MAX_CHUNKS];

    /// One block handed out of chunk `i`. `carved` separates a block cut fresh
    /// from the bump from one popped off a free list, because only the first
    /// grew the chunk's footprint.
    #[inline(always)]
    fn census_out(i: usize, carved: bool) {
        #[cfg(feature = "instr")]
        {
            LIVE[i].fetch_add(1, Ordering::Relaxed);
            if carved {
                CARVED[i].fetch_add(1, Ordering::Relaxed);
            }
        }
        #[cfg(not(feature = "instr"))]
        let _ = (i, carved);
    }

    /// One block back on chunk `i`'s free list.
    #[inline(always)]
    fn census_back(i: usize) {
        #[cfg(feature = "instr")]
        LIVE[i].fetch_sub(1, Ordering::Relaxed);
        #[cfg(not(feature = "instr"))]
        let _ = i;
    }

    /// `(chunks, live, carved)` for the census line, in blocks.
    ///
    /// Reads plain atomics, takes no lock and allocates nothing, on purpose:
    /// `grow` already records why anything inside this module that allocates
    /// deadlocks, so the formatting and the logging happen in the caller. The
    /// one caller is a teardown point where nothing else is allocating, so an
    /// unlocked read is a consistent read there.
    pub fn census() -> (usize, [usize; MAX_CHUNKS], [usize; MAX_CHUNKS]) {
        let n = NCHUNKS.load(Ordering::Acquire);
        #[allow(unused_mut)]
        let mut live = [0usize; MAX_CHUNKS];
        #[allow(unused_mut)]
        let mut carved = [0usize; MAX_CHUNKS];
        #[cfg(feature = "instr")]
        for i in 0..n {
            live[i] = LIVE[i].load(Ordering::Relaxed);
            carved[i] = CARVED[i].load(Ordering::Relaxed);
        }
        (n, live, carved)
    }

    #[inline(always)]
    fn lock() {
        while LOCK
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
    }
    #[inline(always)]
    fn unlock() {
        LOCK.store(false, Ordering::Release);
    }

    /// Take another chunk. Called under LOCK when the bump pointer runs out.
    /// Returns false when the ceiling is reached, the kill switch is on, or
    /// the system refuses — in every case the caller falls through to newlib,
    /// which is exactly the behaviour that predates this module.
    fn grow() -> bool {
        if FORCE_OFF.load(Ordering::Relaxed) {
            return false;
        }
        let n = NCHUNKS.load(Ordering::Relaxed);
        if n >= MAX_CHUNKS {
            return false;
        }
        let p = unsafe { top_alloc(CHUNK, 4096) };
        if p.is_null() {
            // Loudly, once. This is the cache's one silent failure mode and it
            // is expensive: measured on Super Smash Flash 2, the fight-loading
            // frame served 96% of its 853 000 allocations from the region when
            // a chunk was available and 15% when one was not, which is a 16x
            // difference in allocator cost on the same work — and the run that
            // could not grow is the run that died. Without this line the only
            // symptom is a framerate that collapses for no visible reason.
            //
            // Note what it means: the system could not find 32 MB CONTIGUOUS,
            // not that it is out of memory. A run has died on a 256-byte
            // request at 2761 MB while another lived at 3038.
            // Raise a flag and nothing else. Logging here would be a deadlock:
            // `grow` runs while holding LOCK, and the log helper allocates, so
            // it would re-enter `alloc` and spin on the lock it already holds.
            // The heartbeat prints it, outside the lock, with the size.
            GREW_FAILED.store(true, Ordering::Relaxed);
            return false;
        }
        let base = p as usize;
        CH_BASE[n].store(base, Ordering::Relaxed);
        CH_END[n].store(base + CHUNK, Ordering::Relaxed);
        // Bounds first, count last: see the note on NCHUNKS.
        NCHUNKS.store(n + 1, Ordering::Release);
        BUMP.store(base, Ordering::Relaxed);
        BUMP_END.store(base + CHUNK, Ordering::Relaxed);
        true
    }

    /// Which of our chunks `p` was carved from, or `None` for a block newlib
    /// served. Scans newest first, because the newest chunk is where the live
    /// blocks are concentrated. At most `MAX_CHUNKS` pairs of comparisons on
    /// data that stays in L1, and it does not care what the layout says —
    /// which is what lets blocks that newlib served (ceiling reached) be
    /// handed back to newlib correctly.
    ///
    /// It returns the index rather than a bool because the census needs to
    /// attribute the block to a chunk, and the scan that answers "ours?"
    /// already knows which one. In a release build the index is dropped and
    /// this is the same code it has always been.
    #[inline(always)]
    fn chunk_of(p: *mut u8) -> Option<usize> {
        let a = p as usize;
        let n = NCHUNKS.load(Ordering::Acquire);
        let mut i = n;
        while i > 0 {
            i -= 1;
            if a >= CH_BASE[i].load(Ordering::Relaxed) && a < CH_END[i].load(Ordering::Relaxed) {
                return Some(i);
            }
        }
        None
    }

    /// The question `realloc` asks, which does not care which chunk.
    #[inline(always)]
    fn in_region(p: *mut u8) -> bool {
        chunk_of(p).is_some()
    }

    pub struct Counting;

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let t0 = now();
            // A block popped off a free list, remembered so the census can
            // attribute it AFTER the timing window closes.
            //
            // The list does not record which chunk a block came from, so the
            // census has to scan for it, and the free list serves the large
            // majority of allocations (96 % on SSF2's fight-loading frame).
            // Scanning inside the window charged that to `malloc` and quietly
            // broke the one measurement this project has tuned against for
            // months: the µs-per-malloc figures that found the 58 %-of-frame
            // wall are only comparable between builds if the meter measures the
            // same work. It is instr-only either way, so this costs a release
            // build nothing.
            #[cfg(feature = "instr")]
            let mut popped: *mut u8 = core::ptr::null_mut();
            let p = match class_of(l) {
                Some(c) => {
                    lock();
                    let head = HEADS[c].load(Ordering::Relaxed) as *mut u8;
                    let p = if !head.is_null() {
                        #[cfg(feature = "instr")]
                        {
                            popped = head;
                        }
                        // Pop. The freed block's first 8 bytes hold the link.
                        let next = unsafe { *(head as *mut *mut u8) };
                        HEADS[c].store(next as usize, Ordering::Relaxed);
                        tally(&SMALL_N, 1);
                        head
                    } else {
                        let want = (c + 1) * GRAN;
                        let mut b = BUMP.load(Ordering::Relaxed);
                        if b == 0 || b + want > BUMP_END.load(Ordering::Relaxed) {
                            // Current chunk exhausted (or none yet).
                            if grow() {
                                b = BUMP.load(Ordering::Relaxed);
                            } else {
                                b = 0;
                            }
                        }
                        if b != 0 {
                            BUMP.store(b + want, Ordering::Relaxed);
                            SLAB_BYTES.fetch_add(want as u64, Ordering::Relaxed);
                            tally(&SMALL_N, 1);
                            // The bump only ever carves from the newest chunk,
                            // so the index needs no lookup. `b != 0` means one
                            // exists, so the subtraction cannot underflow; it
                            // saturates anyway rather than risk a panic inside
                            // the allocator, which would abort while holding
                            // LOCK and hang every other thread.
                            census_out(
                                NCHUNKS.load(Ordering::Relaxed).saturating_sub(1),
                                true,
                            );
                            b as *mut u8
                        } else {
                            // Ceiling reached, or the system refused a chunk.
                            // Newlib serves it; `dealloc`'s range test will
                            // send it back to newlib. No abort, no corruption.
                            core::ptr::null_mut()
                        }
                    };
                    unlock();
                    if p.is_null() {
                        unsafe { outside_alloc(l) }
                    } else {
                        p
                    }
                }
                None => unsafe { outside_alloc(l) },
            };
            tally(&ALLOC_TICKS, now().wrapping_sub(t0));
            tally(&ALLOC_N, 1);
            // Outside the window, and outside LOCK: `chunk_of` only reads
            // atomics, and `NCHUNKS` only ever grows, so a chunk that held this
            // pointer a moment ago still holds it.
            #[cfg(feature = "instr")]
            if !popped.is_null() {
                if let Some(i) = chunk_of(popped) {
                    census_out(i, false);
                }
            }
            #[cfg(feature = "heapprof")]
            crate::heapprof::on_alloc(p, l.size());
            p
        }

        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            #[cfg(feature = "heapprof")]
            crate::heapprof::on_free(p);
            let t0 = now();
            if let Some(chunk) = chunk_of(p) {
                // Only region blocks come back here, and they were allocated
                // with this same layout, so the class is the one they were
                // carved for.
                let c = match class_of(l) {
                    Some(c) => c,
                    // Cannot happen: nothing outside a small class is ever
                    // carved from the region. Leak the block rather than
                    // corrupt a list if it somehow does.
                    None => {
                        tally(&DEALLOC_TICKS, now().wrapping_sub(t0));
                        tally(&DEALLOC_N, 1);
                        return;
                    }
                };
                lock();
                unsafe { *(p as *mut *mut u8) = HEADS[c].load(Ordering::Relaxed) as *mut u8 };
                HEADS[c].store(p as usize, Ordering::Relaxed);
                // Note what the `None` arm above does NOT do: a block that
                // leaks there is never credited back, so its chunk keeps
                // counting it as live forever. That is the direction an
                // accounting bug has to fail in — a chunk that looks occupied
                // is 32 MB kept, a chunk that wrongly looks empty is memory
                // handed back under a live pointer.
                census_back(chunk);
                unlock();
            } else if is_dl(l) {
                unsafe { dl_free(p) };
                DL_INUSE.fetch_sub(l.size() as u64, Ordering::Relaxed);
            } else {
                unsafe { System.dealloc(p, l) };
            }
            tally(&DEALLOC_TICKS, now().wrapping_sub(t0));
            tally(&DEALLOC_N, 1);
        }

        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            let new_l = unsafe { Layout::from_size_align_unchecked(n, l.align()) };
            // `System.realloc` is only valid when BOTH ends are newlib's, and
            // `dl_realloc` when both are dlmalloc's. The old end is decided by
            // where the pointer lives and its size, the new one by whether the
            // region could serve it at all and its size.
            let outside = !in_region(p) && class_of(new_l).is_none();
            if outside && is_dl(l) && is_dl(new_l) && l.align() <= GRAN {
                let t0 = now();
                let q = unsafe { dl_realloc(p, n) };
                if !q.is_null() {
                    DL_INUSE.fetch_add(n as u64, Ordering::Relaxed);
                    DL_INUSE.fetch_sub(l.size() as u64, Ordering::Relaxed);
                    #[cfg(feature = "heapprof")]
                    {
                        crate::heapprof::on_free(p);
                        crate::heapprof::on_alloc(q, n);
                    }
                }
                tally(&ALLOC_TICKS, now().wrapping_sub(t0));
                tally(&ALLOC_N, 1);
                q
            } else if outside && !is_dl(l) && !is_dl(new_l) {
                let t0 = now();
                let mut q = unsafe { System.realloc(p, l, n) };
                // A failed realloc leaves the old block intact, so the retry
                // after giving the GPU cache back is safe.
                if q.is_null() && reclaim_gpu_cache() {
                    q = unsafe { System.realloc(p, l, n) };
                }
                #[cfg(feature = "heapprof")]
                if !q.is_null() {
                    crate::heapprof::on_free(p);
                    crate::heapprof::on_alloc(q, n);
                }
                tally(&ALLOC_TICKS, now().wrapping_sub(t0));
                tally(&ALLOC_N, 1);
                q
            } else {
                // No counters here: alloc/dealloc below tally themselves.
                let q = unsafe { self.alloc(new_l) };
                if !q.is_null() {
                    unsafe {
                        core::ptr::copy_nonoverlapping(p, q, core::cmp::min(l.size(), n));
                        self.dealloc(p, l);
                    }
                }
                q
            }
        }
    }
}

#[global_allocator]
static GLOBAL: counting_alloc::Counting = counting_alloc::Counting;

/// Total bytes held in slabs by the small-object cache.
pub(crate) fn slab_bytes() -> u64 {
    counting_alloc::SLAB_BYTES.load(std::sync::atomic::Ordering::Relaxed)
}

/// The small-object cache's per-chunk state, as one log line.
///
/// It exists because the retention finding was INFERRED, not measured: three
/// 1.8.0 reports gave slabMB 23 / 97 / 301 against a heap of 194 / 292 / 482 MB
/// at the renderer rebuild, and rounding slabMB up to whole 32 MB chunks left
/// the same 162 MB of launcher every time. That inference has a hole — slabMB
/// is read from the last in-game heartbeat and the heap from after teardown, so
/// the chunk count it implies is a LOWER bound. This prints the count instead
/// of implying it, so nobody has to redo that arithmetic.
///
/// The number it exists for is the one no report can contain: how many chunks
/// hold ZERO live blocks. A chunk with one live block pins its whole 32 MB, so
/// that count is the entire value of ever releasing anything, and live blocks
/// on chunk 0 are expected — the launcher's own long-lived small objects were
/// carved at boot, out of the first chunk.
pub(crate) fn log_alloc_census(when: &str) {
    let (n, live, carved) = counting_alloc::census();
    let mb = counting_alloc::CHUNK / (1024 * 1024);
    let mut s = std::format!(
        "alloc census ({}): {} chunks, {} MB held, slab {} MB",
        when,
        n,
        n * mb,
        slab_bytes() / (1024 * 1024),
    );
    #[cfg(feature = "instr")]
    {
        let mut empty = 0usize;
        let mut live_total = 0usize;
        let mut per = std::string::String::new();
        for i in 0..n {
            live_total += live[i];
            if live[i] == 0 {
                empty += 1;
            }
            per.push_str(&std::format!(" {}:{}/{}", i, live[i], carved[i]));
        }
        // "no live blocks", NOT "reclaimable". A chunk nobody is holding a block
        // from is still threaded by every block ever freed out of it, since the
        // per-class free lists interleave nodes from all chunks; and the newest
        // chunk additionally carries the live bump pointer. Freeing one on the
        // strength of this number would leave `HEADS` pointing into returned
        // memory, which is the corruption the census exists to help avoid, so
        // the line must not name a figure that invites it.
        s.push_str(&std::format!(
            ", {} chunk(s) with no live block ({} MB, NOT directly reclaimable), \
             {} live blocks | live/carved{}",
            empty,
            empty * mb,
            live_total,
            per,
        ));
    }
    #[cfg(not(feature = "instr"))]
    let _ = (live, carved);
    s.push('\n');
    log_str(&s);
}

/// Chunks the cache has taken from newlib, and the ceiling it can take.
///
/// 32 MB each and never released, so this is heap the game will not get back
/// and `slab_bytes` does not describe: the cache can be holding 192 MB while
/// having handed out 40, and a report that only carries `slabMB` leaves that
/// difference unattributed.
///
/// The ceiling travels with the count because reaching it is a failure mode of
/// its own, and a silent one. `!STARVED` fires when the system REFUSES a chunk;
/// at `MAX_CHUNKS` the cache stops asking, every new small block goes to newlib
/// at newlib's price, and `grow` sets no flag on that path.
///
/// Relaxed: the count is read to be printed, never to index `CH_BASE` — the
/// Acquire load in `in_region` is what the bounds need, and this is not it.
pub(crate) fn slab_chunks() -> (usize, usize) {
    (
        counting_alloc::NCHUNKS.load(std::sync::atomic::Ordering::Relaxed),
        counting_alloc::MAX_CHUNKS,
    )
}

/// True once the small-object region has failed to obtain another 32 MB chunk.
///
/// This is NOT "out of memory" on its own: it means no CONTIGUOUS 32 MB was
/// available. A run has died on a 256-byte request at 2761 MB of heap while
/// another lived at 3038, so the wall is the largest usable block and not the
/// total.
///
/// It matters because the fallback is expensive and otherwise invisible.
/// Measured on Super Smash Flash 2's fight-loading frame: 96% of its 853 000
/// allocations served from the region when a chunk was available, 15% when it
/// was not, i.e. sixteen times the allocator cost on identical work — and the
/// run that could not grow is the run that died. Before this flag existed the
/// only symptom was a framerate collapsing for no stated reason.
pub(crate) fn region_grow_failed() -> bool {
    counting_alloc::GREW_FAILED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Allocations, frees, and the system ticks spent inside each, since process
/// start. The `SLOW` line publishes the per-frame deltas.
pub(crate) fn alloc_counters() -> (u64, u64, u64, u64, u64) {
    use std::sync::atomic::Ordering;
    (
        counting_alloc::ALLOC_N.load(Ordering::Relaxed),
        counting_alloc::DEALLOC_N.load(Ordering::Relaxed),
        counting_alloc::ALLOC_TICKS.load(Ordering::Relaxed),
        counting_alloc::DEALLOC_TICKS.load(Ordering::Relaxed),
        counting_alloc::SMALL_N.load(Ordering::Relaxed),
    )
}

mod backend;
mod bugreport;
mod clock_auto;
/// Who holds the live memory, by call stack (`build.sh --memprof` only).
#[cfg(feature = "heapprof")]
pub(crate) mod heapprof;
mod covers;
mod favorites;
mod gme;
mod ffi;
mod kbd_fallback;
mod keymap;
mod library;
mod loc;
mod loc_ui;
mod sfx;
mod menu;
mod net;
mod pause_values;
mod player;
mod playtime;
mod profiles;
mod sd;
mod sources;
mod tags;
mod translate;
mod updater;
mod usb_keys;
mod whats_new;

use core::ffi::{c_char, c_int};
use std::sync::{Arc, Mutex};

use ruffle_core::backend::navigator::NullExecutor;
use ruffle_core::events::{
    KeyDescriptor, KeyLocation, LogicalKey, MouseButton, NamedKey, PhysicalKey, PlayerEvent,
    TextControlCode,
};
use ruffle_core::tag_utils::SwfMovie;
use ruffle_core::config::Letterbox;
use ruffle_core::{FloatDuration, Player, PlayerBuilder, StageAlign, StageScaleMode};
use ruffle_core::external::{ExternalInterfaceProvider, Value as ExtValue};
use ruffle_core::context::UpdateContext;
use ruffle_render::backend::RenderBackend;

use backend::audio::SwitchAudioBackend;
use backend::log::SwitchLogBackend;
use backend::navigator::SidecarNavigator;
use backend::render::SwitchRenderBackend;
use backend::storage::SwitchStorageBackend;
use backend::tracing::SwitchTracingSubscriber;
use backend::ui::SwitchUiBackend;

extern "C" {
    fn ruffle_log_cstr(msg: *const c_char);
    /// The card writer every other file goes through (cpp/src/swf_picker.cpp).
    fn swf_picker_write_file(path: *const c_char, data: *const u8, len: u32) -> c_int;
    fn ruffle_query_ram(used_out: *mut u64, total_out: *mut u64) -> c_int;
    /// Writes `msg` to `sdmc:/switch/ruffle-crash.log` AND nxlink stdout, then
    /// sleeps ~150 ms so the TCP buffer drains before abort() races us. Used
    /// only from the panic hook.
    fn ruffle_crash_dump(msg: *const c_char);
    /// Monotonic system tick counter (armGetSystemTick). Used to profile
    /// tick() vs render() time per frame.
    fn ruffle_tick_now() -> u64;
    /// System tick frequency in Hz (~19.2 MHz on Switch).
    fn ruffle_tick_freq() -> u64;
}

/// Per-frame tick/render time accumulators. Cleared by the render backend's
/// heartbeat code once per 60 frames. Stored as system-tick counts (not
/// ns/us) so we don't lose precision on each frame's addition.
pub(crate) static TICK_TICKS_ACCUM: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
pub(crate) static RENDER_TICKS_ACCUM: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
/// Worst single-frame tick / render time within the current heartbeat window
/// (system-tick counts). A periodic 1-frame stall (e.g. an HUD text updating
/// once/sec) is invisible in the window AVERAGE but shows up here as a spike.
pub(crate) static TICK_TICKS_MAX: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
pub(crate) static RENDER_TICKS_MAX: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);


/// Snapshot of process RAM in bytes (used, total). Returns (0,0) if the
/// underlying svcGetInfo call fails.
pub(crate) fn query_ram() -> (u64, u64) {
    let mut used = 0u64;
    let mut total = 0u64;
    let rc = unsafe { ruffle_query_ram(&mut used as *mut _, &mut total as *mut _) };
    if rc == 0 { (used, total) } else { (0, 0) }
}

struct State {
    player: Arc<Mutex<Player>>,
    /// Drives loader futures spawned by the SidecarNavigator (multi-file games:
    /// loadMovie / GetURL-into-_levelN). Pumped once per frame in
    /// `render_frame_with_dt`, AFTER the player lock is dropped — the futures
    /// re-lock the player to install the loaded movie, so running them under
    /// our own guard would deadlock. The navigator holds a spawner into this
    /// pool; an empty pool's `run()` is a cheap no-op.
    executor: NullExecutor,
    /// Last reported cursor position in screen pixels. We track it so we can
    /// (a) overlay a visible crosshair after `Player::render()`, and (b) send
    /// it as the click position when `ruffle_handle_mouse_button` fires
    /// without a preceding move (e.g. touch tap).
    cursor_x: f32,
    cursor_y: f32,
    /// The STAGE point under that pointer, which is a different thing as soon as
    /// the free zoom is on (issue #101): the pair above says where to DRAW the
    /// crosshair, this one says what it is pointing AT. Equal at 100%.
    ///
    /// Two fields rather than one because the pointer lives in screen space --
    /// the stick moves it in physical pixels -- while the game only ever hears
    /// about stage coordinates. Collapsing them would either park the crosshair
    /// somewhere the stick did not put it, or hand the game a click from a place
    /// nothing was clicked.
    cursor_stage_x: f32,
    cursor_stage_y: f32,
    /// Last reported mouse-button state (left only for now). Used purely to
    /// tint the cursor overlay so the user gets feedback on click.
    cursor_clicked: bool,
}

static mut STATE: Option<State> = None;

/// INTERNAL render resolutions — MUST match UI_VIEWPORT_* / GAME_VIEWPORT_* in
/// cpp/src/main.cpp, which resizes the window surface at each transition
/// (`gl_context_resize`) so the display scaler upscales to the panel.
///
/// The UI renders at panel size (it is cheap, and it is text and thin lines where
/// upscaling looks bad). GAMES render lower: they are the real load, and the heavy
/// ones are fill-bound, so shrinking the surface shrinks the main pass AND every
/// full-stage offscreen temp — blend groups, alpha masks, cacheAsBitmap. See the
/// long comment at the C++ constants for the measurements.
const UI_VIEWPORT_W: u32 = 1280;
const UI_VIEWPORT_H: u32 = 720;
// Game viewport. Currently equal to the UI/panel size — see the long comment at
// GAME_VIEWPORT_* in cpp/src/main.cpp for why a global reduction was reverted.
const VIEWPORT_W: u32 = 1280;
const VIEWPORT_H: u32 = 720;

/// Candidate paths tried in order. We use a hardcoded list because
/// `std::fs::read_dir` on Horizon corrupts entry names — observed
/// 2026-05-24 on nightly stdlib: a 23-char filename came back missing its
/// first 2 bytes. Suspected dirent struct-layout mismatch between Rust's
/// Unix `dirent` model and devkitPro's newlib (alignment of d_reclen/d_type
/// vs d_name on aarch64). Until 1.5.c writes a libnx-direct file picker
/// (which avoids stdlib's dir reading entirely), we look for known names.
const SWF_CANDIDATES: &[&str] = &[
    "sdmc:/flashnx/test.swf",
    "sdmc:/flashnx/mario.swf",
    "sdmc:/ruffle/test.swf",
    "sdmc:/ruffle/mario.swf",
    "sdmc:/ruffle/Super_Mario_63_2010.swf",
    "sdmc:/switch/flashnx/test.swf",
    "sdmc:/switch/ruffle/test.swf",
];

/// Path supplied at runtime by `ruffle_set_swf_path` — the library UI calls
/// it with the path the user picked. Mutex<Option<String>> rather than
/// OnceLock so the user can come back to the library (via the pause menu's
/// QUITTER entry now wired to "back to library" not "exit .nro") and pick
/// a different game — second set replaces first.
static OVERRIDE_SWF_PATH: Mutex<Option<std::string::String>> = Mutex::new(None);

/// The real SD path of the SWF most recently loaded by
/// `find_and_load_swf_uncached` (override or candidate). `ensure_swf_loaded`
/// only keeps the synthetic `http://flashforswitch.local/<basename>` URL, but
/// the sidecar NavigatorBackend needs the actual on-disk directory to find a
/// multi-file game's sibling SWFs. Set on each successful read.
static LAST_SWF_REAL_PATH: Mutex<Option<std::string::String>> = Mutex::new(None);

/// On-SD path of the SWF currently loaded (the actual file, not the movie URL).
/// Lets the in-game profiles sub-menu (#20 Option 1) hash the running game for
/// catalog matching without a library entry. None before the first load.
pub(crate) fn last_swf_real_path() -> Option<std::string::String> {
    LAST_SWF_REAL_PATH.lock().ok().and_then(|g| g.clone())
}

/// Raw SWF bytes + synthesized URL. Populated by the first successful
/// `find_and_load_swf` and reused on every subsequent `ruffle_init` for the
/// SAME game (pause-menu REDEMARRER path) to avoid re-reading 15 MB from
/// SD after newlib heap fragments.
///
/// **Why the cache exists**: Mario 63 is 15.3 MB. The first `std::fs::read`
/// succeeds on a fresh heap, but after several minutes of play the heap
/// fragments (gc_arena does a lot of small allocs that scatter free
/// blocks). When we drop the Player on restart, the big SwfMovie chunk
/// frees but the heap can't satisfy another 15+ MB contiguous request —
/// `read_to_end` reports `OutOfMemory`. Caching avoids re-reading.
///
/// **Why Mutex<Option<>> not OnceLock**: back-to-library can pick a
/// DIFFERENT game from last session. We `ruffle_library_reset` the cache
/// before re-scanning so the new pick gets read fresh from SD. (Same-game
/// REDEMARRER still hits the cache because we DON'T reset between
/// REDEMARRER cycles — only between back-to-library cycles.)
static CACHED_SWF: Mutex<Option<(std::vec::Vec<u8>, std::string::String)>> =
    Mutex::new(None);

/// Called from C++ (cpp/src/swf_picker.cpp) before `ruffle_init`. Copies the
/// path into a Rust-owned String. Idempotent — only the first call sticks.
/// Returns 0 on success, non-zero on malformed input.
#[no_mangle]
pub extern "C" fn ruffle_set_swf_path(path: *const c_char) -> c_int {
    if path.is_null() {
        return -1;
    }
    // SAFETY: caller (swf_picker.cpp) passes a NUL-terminated C string. We
    // copy immediately so the caller's buffer can be freed.
    let s = unsafe { core::ffi::CStr::from_ptr(path) };
    let Ok(string) = s.to_str() else {
        return -2;
    };
    if let Ok(mut g) = OVERRIDE_SWF_PATH.lock() {
        *g = Some(std::string::String::from(string));
    }
    // Forwarder launch (main.cpp passes a `.swf` as argv) skips the library UI,
    // so `note_played` never runs and the pause modal's game-name subtitle would
    // be blank. If nothing has set the active game yet, derive it from this path
    // so the subtitle shows the right title. No-op on a normal library launch —
    // the library already set the active game before calling here.
    if crate::library::active_display_name().is_none() {
        crate::library::note_played_from_path(string);
    }
    0
}

/// Embedded fallback: a 43-byte SWF that just sets a red stage background.
/// Pulled from the upstream ruffle tree as a known-good reproducible target
/// when no `.swf` is found on the SD card.
/// The game asked for that could not be read, when the fallback SWF is what is
/// running instead: a notice is drawn over it (`draw_load_failed`) rather than
/// leaving a plain red screen that says nothing.
static LOAD_FAILED: Mutex<Option<std::string::String>> = Mutex::new(None);

fn load_failed() -> Option<std::string::String> {
    LOAD_FAILED.lock().ok().and_then(|g| g.clone())
}

const EMBEDDED_FALLBACK_SWF: &[u8] =
    include_bytes!("../../third_party/ruffle/swf/tests/swfs/SimpleRedBackground.swf");

/// Format an ExternalInterface `Value` compactly for logging (so a hardware
/// capture shows the exact Flash->JS call contract a game expects).
fn fmt_ext_value(v: &ExtValue) -> std::string::String {
    match v {
        ExtValue::Undefined => std::string::String::from("undefined"),
        ExtValue::Null => std::string::String::from("null"),
        ExtValue::Bool(b) => std::format!("{}", b),
        ExtValue::Number(n) => std::format!("{}", n),
        ExtValue::String(s) => std::format!("{:?}", s),
        ExtValue::Object(m) => {
            let inner: std::vec::Vec<std::string::String> =
                m.iter().map(|(k, val)| std::format!("{}:{}", k, fmt_ext_value(val))).collect();
            std::format!("{{{}}}", inner.join(","))
        }
        ExtValue::List(l) => {
            let inner: std::vec::Vec<std::string::String> = l.iter().map(fmt_ext_value).collect();
            std::format!("[{}]", inner.join(","))
        }
    }
}

/// An ExternalInterface provider that emulates the browser "container" a Flash
/// game expects on the other side of `ExternalInterface.call(...)`. Wiring ANY
/// provider makes `ExternalInterface.available` return true — which is itself
/// load-bearing: Disney/Yamago minigames (Agent P Strikes Back, Gravity Falls…)
/// take a DIFFERENT init path when they think they're inside their JS container
/// (`disneygames-iframe.js`) vs. standalone (where they fall back to an
/// unpublished dev API and dead-end on a blue stage).
///
/// For now this LOGS every call + every callback the game registers (the exact
/// contract we need to emulate) and returns best-effort benign values so the
/// game's API is more likely to init offline: the game's own page for
/// domain/site-lock queries (a Disney URL for Disney's games), `true` for
/// readiness/registration probes, `null` otherwise. Once a
/// hardware capture shows the real message protocol, the responses here become
/// the actual container emulation (config, site-lock OK, LSO-backed saves).
struct ContainerInterface;

/// A movie the hosting page put in place of the one playing (#140, #141).
///
/// Some sites are several SWFs that their page swaps in JavaScript. Alien
/// Unlock and Alien Unlock 2 (Cartoon Network, numuki.com) open on a menu,
/// `launcher.swf` behind `preloader.swf`; picking a mission calls the page's
/// `playMission(id)`, whose `loadGame()` REPLACES the embedded movie with the
/// mission's own SWF, and the mission's end screens call `navigateToMissions()`
/// to put the menu back. A browser builds a new plugin for each, so FlashNX
/// builds a new player, as the pause's Restart does, on the movie asked for.
#[derive(Clone)]
struct PageNav {
    swf_url: std::string::String,
    params: std::vec::Vec<(std::string::String, std::string::String)>,
}

/// What the page of the game being played says about swapping movies, read
/// when the game starts on its own movie and kept while the page swaps.
struct PageCtx {
    /// URL of the page's directory, with its trailing `/`.
    base: std::string::String,
    /// The movie the page embeds first, and the FlashVars it passes it.
    entry_url: std::string::String,
    vars: std::vec::Vec<(std::string::String, std::string::String)>,
    /// `loadGame(missionID)` of the page's script: the SWF of each mission
    /// it names, and the one for any other.
    missions: std::vec::Vec<(std::string::String, std::string::String)>,
    default_mission: Option<std::string::String>,
}

static PAGE_CTX: Mutex<Option<PageCtx>> = Mutex::new(None);

/// The address of the page the game is played from, as `window.location.href`
/// gives it: site locks ask for it and refuse to start anywhere else (#152,
/// Futurama Saw Game only plays under `http://www.inkagames.com` or
/// `http://www.patajuegos.com`, and showed its "more games at inkagames.com"
/// screen instead). Looked up the first time a game asks, never at launch:
/// most games never do.
enum EiPage {
    /// No game started yet.
    Unset,
    /// The game's tree and movie address, not searched yet.
    Pending(std::path::PathBuf, std::string::String),
    Known(std::string::String),
}
static EI_PAGE: Mutex<EiPage> = Mutex::new(EiPage::Unset);
/// What every location query was answered with before #152, and still is for
/// Disney's games: Agent P's lock passes on it (`733aaa4`).
const EI_DISNEY_PAGE: &str = "http://play.lol.disney.com/";

/// The page's address, found once per game. A movie on a Disney host, or one
/// with no web address (a loose SWF), keeps the old answer.
fn ei_page_url() -> std::string::String {
    let Ok(mut g) = EI_PAGE.lock() else {
        return std::string::String::from(EI_DISNEY_PAGE);
    };
    let found = match &*g {
        EiPage::Known(u) => return u.clone(),
        EiPage::Unset => return std::string::String::from(EI_DISNEY_PAGE),
        EiPage::Pending(dir, movie) => {
            let web = movie.starts_with("http://") || movie.starts_with("https://");
            if !web || movie.to_ascii_lowercase().contains("disney") {
                std::string::String::from(EI_DISNEY_PAGE)
            } else {
                page_url_for(dir, movie).unwrap_or_else(|| movie.clone())
            }
        }
    };
    log_str(&std::format!("EI page: {}\n", found));
    *g = EiPage::Known(found.clone());
    found
}

/// The page that embeds the movie, from the game's Flashpoint tree. The page
/// is often on another host than the movie (Futurama Saw Game: the movie on
/// `www.inkagames.info`, its page on `www.inkagames.com`), so every host is
/// searched, the movie's own first, a few folders deep. Bounded: a big tree
/// (SSF2) costs at most 64 folder listings, once.
fn page_url_for(sidecar_dir: &std::path::Path, movie_url: &str) -> Option<std::string::String> {
    let rest = movie_url.split_once("://")?.1.split(['?', '#']).next()?;
    let mut segs: std::vec::Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    let swf_name = segs.pop()?.to_ascii_lowercase();
    let movie_host = segs.first().map(|h| h.to_ascii_lowercase()).unwrap_or_default();
    let root = sidecar_dir.to_string_lossy().into_owned();
    let mut hosts = crate::library::list_dirs_all(&root);
    hosts.sort_by_key(|h| !h.eq_ignore_ascii_case(&movie_host));
    let mut dirs_left = 64usize;
    for host in hosts {
        let mut queue: std::vec::Vec<(std::string::String, usize)> = std::vec![(host, 0)];
        let mut i = 0;
        while i < queue.len() && dirs_left > 0 {
            let (rel, depth) = queue[i].clone();
            i += 1;
            dirs_left -= 1;
            let abs = std::format!("{}/{}", root, rel);
            for name in crate::library::list_files_top(&abs) {
                let lower = name.to_ascii_lowercase();
                if !(lower.ends_with(".html") || lower.ends_with(".htm")) {
                    continue;
                }
                let path = std::format!("{}/{}", abs, name);
                let Some(b) = crate::sources::gamezip::read_file_bounded(&path, 256 * 1024) else {
                    continue;
                };
                if std::string::String::from_utf8_lossy(&b).to_ascii_lowercase().contains(&swf_name) {
                    return Some(std::format!("http://{}/{}", rel, name));
                }
            }
            if depth < 4 {
                for d in crate::library::list_dirs_all(&abs) {
                    queue.push((std::format!("{}/{}", rel, d), depth + 1));
                }
            }
        }
    }
    None
}

/// Asked for by the movie, built at the top of the next frame (C++,
/// `ruffle_page_nav_follow`): never from inside the call that asked.
static PAGE_NAV_PENDING: Mutex<Option<PageNav>> = Mutex::new(None);
/// The movie the current player was built for, when the page swapped it.
static PAGE_NAV_CURRENT: Mutex<Option<PageNav>> = Mutex::new(None);

/// The string after `key`, `=`, and an opening quote, up to the closing one:
/// `gameFile = "mission6.swf"` gives `mission6.swf`. None when `key` is
/// followed by anything else (`gameFile += gameVersion`).
fn js_assigned_string(text: &str, key: &str) -> Option<(usize, std::string::String)> {
    let mut from = 0;
    while let Some(rel) = text[from..].find(key) {
        let at = from + rel + key.len();
        from = at;
        let rest = text[at..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let body = &rest[1..];
        let end = body.find(q)?;
        return Some((at, body[..end].to_string()));
    }
    None
}

/// Read `loadGame()` out of the page's own scripts: which SWF each mission
/// is, the way Alien Unlock's `switch (missionID)` says (`mission06` is
/// `mission6.swf`, any other `mission.swf`), or Alien Unlock 2's single
/// `gameFile = "missions.swf"`. Only a page whose script also has
/// `navigateToMissions()` is this kind of site.
fn page_ctx_for(html: &[u8], base: &str, sidecar_dir: &std::path::Path, entry_url: &str) -> Option<PageCtx> {
    let page = std::string::String::from_utf8_lossy(html);
    let host_path = base.strip_prefix("http://").or_else(|| base.strip_prefix("https://"))?;
    // The page's local scripts: `src="js/content.js?v2"`.
    let mut from = 0;
    while let Some(rel) = page[from..].find("src=") {
        let at = from + rel + 4;
        from = at;
        let rest = &page[at..];
        let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let Some(end) = rest[1..].find(q) else { continue };
        let src = &rest[1..1 + end];
        let src = src.split(['?', '#']).next().unwrap_or(src);
        if src.contains("://") || src.starts_with('/') || !src.to_ascii_lowercase().ends_with(".js") {
            continue;
        }
        let mut path = sidecar_dir.to_path_buf();
        for s in host_path.split('/').chain(src.split('/')).filter(|s| !s.is_empty() && *s != "." && *s != "..") {
            path.push(s);
        }
        let Some(js) = crate::sources::gamezip::read_file_bounded(&path.to_string_lossy(), 256 * 1024) else {
            continue;
        };
        let js = std::string::String::from_utf8_lossy(&js).into_owned();
        let (Some(start), true) = (js.find("function loadGame("), js.contains("function navigateToMissions(")) else {
            continue;
        };
        // The function's body: up to the next top-level function, without its
        // commented-out lines (`// gameFile = "gameharness.swf"`).
        let tail = &js[start..];
        let end = tail[1..].find("\nfunction ").map(|e| e + 1).unwrap_or(tail.len());
        let body: std::string::String = tail[..end]
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<std::vec::Vec<_>>()
            .join("\n");
        let mut missions = std::vec::Vec::new();
        let mut cursor = 0;
        while let Some(rel) = body[cursor..].find("case ") {
            let at = cursor + rel + 5;
            cursor = at;
            let rest = body[at..].trim_start();
            let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
            let Some(end) = rest[1..].find(q) else { continue };
            let id = rest[1..1 + end].to_string();
            if let Some((_, file)) = js_assigned_string(&body[at..], "gameFile") {
                missions.push((id, file));
            }
        }
        let default_mission = match body.find("default:") {
            Some(d) => js_assigned_string(&body[d..], "gameFile").map(|(_, f)| f),
            None if missions.is_empty() => js_assigned_string(&body, "gameFile").map(|(_, f)| f),
            None => None,
        };
        log_str(&std::format!(
            "page: {} swaps its movie: missions {:?}, other {:?}\n",
            src, missions, default_mission
        ));
        return Some(PageCtx {
            base: base.to_string(),
            entry_url: entry_url.to_string(),
            vars: crate::sources::gamezip::flashvars_from_html(html),
            missions,
            default_mission,
        });
    }
    None
}

/// The page's answer to `playMission(id)` and `navigateToMissions()`, queued
/// for the next frame. False when the game's page does not swap movies.
fn page_nav_request(lname: &str, args: &[ExtValue]) -> bool {
    let Ok(ctx) = PAGE_CTX.lock() else { return false };
    let Some(ctx) = ctx.as_ref() else { return false };
    let var = |k: &str| ctx.vars.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
    let nav = if lname == "playmission" {
        let Some(ExtValue::String(id)) = args.first() else { return false };
        let file = ctx
            .missions
            .iter()
            .find(|(m, _)| m == id)
            .map(|(_, f)| f.clone())
            .or_else(|| ctx.default_mission.clone());
        let Some(file) = file else { return false };
        // `loadGame()`'s FlashVars: the page's locale and the mission.
        let locale = var("string_locale").or_else(|| var("locale")).unwrap_or_default();
        PageNav {
            swf_url: std::format!("{}{}", ctx.base, file),
            params: std::vec![
                (std::string::String::from("locale"), locale),
                (std::string::String::from("missionID"), id.clone()),
            ],
        }
    } else {
        // `loadContent("MISSIONSELECT", "false")`: the page's own movie and
        // FlashVars, opened on the mission select.
        let params = ctx
            .vars
            .iter()
            .map(|(k, v)| {
                let v = if k.eq_ignore_ascii_case("string_startSection") {
                    std::string::String::from("MISSIONSELECT")
                } else if k.eq_ignore_ascii_case("string_initialLoad") {
                    std::string::String::from("false")
                } else {
                    v.clone()
                };
                (k.clone(), v)
            })
            .collect();
        PageNav { swf_url: ctx.entry_url.clone(), params }
    };
    log_str(&std::format!("page: next movie {} {:?}\n", nav.swf_url, nav.params));
    if let Ok(mut p) = PAGE_NAV_PENDING.lock() {
        *p = Some(nav);
    }
    true
}

/// Callbacks the movie has registered for its container to call, lowercased.
static EI_CALLBACKS: Mutex<std::vec::Vec<std::string::String>> = Mutex::new(std::vec::Vec::new());
/// Container callbacks waiting to be made on the next frame, with the argument
/// the page would have passed (see `call_method`).
static EI_PENDING: Mutex<std::vec::Vec<(std::string::String, Option<std::string::String>)>> =
    Mutex::new(std::vec::Vec::new());

/// Queue a container callback, if the movie registered one by that name.
fn queue_container_callback(wanted: &str, arg: Option<&str>) {
    let known: std::vec::Vec<std::string::String> =
        EI_CALLBACKS.lock().map(|s| s.clone()).unwrap_or_default();
    // Match without case, call with the spelling the movie registered: Ruffle
    // looks these up case-sensitively.
    let Some(actual) = known.iter().find(|k| k.eq_ignore_ascii_case(wanted)) else {
        return;
    };
    if let Ok(mut q) = EI_PENDING.lock() {
        q.push((actual.clone(), arg.map(std::string::String::from)));
    }
}

impl ExternalInterfaceProvider for ContainerInterface {
    fn call_method(&self, _context: &mut UpdateContext<'_>, name: &str, args: &[ExtValue]) -> ExtValue {
        let args_str: std::vec::Vec<std::string::String> = args.iter().map(fmt_ext_value).collect();
        log_str(&std::format!("EI call: {}({})\n", name, args_str.join(", ")));
        let lname = name.to_ascii_lowercase();
        // gaforflash (Google Analytics for Flash) and similar libraries call
        // `ExternalInterface.call(<a raw JS <script> blob>)`, expecting the browser
        // to EVAL it and hand back a JS OBJECT (e.g. `{host, language, …}`) they then
        // read `.host` on. We can't run JS; the scalar-String answers below would make
        // them do `.host` on a String → AVM2 #1069, aborting the movie's construction
        // on a black stage (Pursuit of Hat 2, whose Preloader spins up a GATracker at
        // init). A real absent container makes `ExternalInterface.call` return null,
        // which these libs treat as "JS unavailable" and skip. A genuine container
        // query (the Disney message bus / site-lock) is always a short method name,
        // never a `<script>` blob — so bail to Null the moment the "name" is JS code.
        if lname.contains("<script") || name.contains('\n') {
            return ExtValue::Null;
        }
        // The page swaps the movie (see `PageNav`): a mission, or back to the
        // mission select. Nothing to answer, the page's functions return none.
        if (lname == "playmission" || lname == "navigatetomissions") && page_nav_request(&lname, args) {
            return ExtValue::Null;
        }
        // Disney minigame message bus: `disneyGamesSendMessage(<type>, …)`, where
        // the message type is the first arg and the game reads the return value
        // synchronously. Without a container answer the game reads volume as 0 and
        // renders muted (in-game volume toggle stuck off). Answer the audio probes.
        if lname.contains("sendmessage") {
            if let Some(ExtValue::String(msg)) = args.first() {
                let m = msg.to_ascii_lowercase();
                if m.contains("getvolume") {
                    return ExtValue::Number(1.0); // full (SoundTransform.volume is 0..1)
                }
                if m.contains("mute") {
                    return ExtValue::Bool(false); // not muted
                }
                if m.contains("pause") {
                    return ExtValue::Bool(false);
                }
            }
            return ExtValue::Null;
        }
        // Portal games (PopCap's Peggle, #100) do not start themselves: the SWF
        // tells the hosting page it is ready, and the page's JavaScript then
        // calls BACK into the movie — `onSessionStart`, then `onGameStart` — to
        // take it off its loading screen. With no page, the game finishes
        // loading, parks its content off-stage (measured: `clip_game` at x=542
        // for a 542-wide stage) and waits for ever behind a full-screen
        // preloader. Nobody had ever played the other half of this dialogue.
        //
        // Queued rather than called here: we are inside a call FROM the movie,
        // and re-entering ActionScript from an ExternalInterface handler is a
        // good way to corrupt an AVM already in flight. The frame loop drains it.
        // The dialogue runs in two beats, and each answer belongs to its own.
        // Answering both at the first beat is what threw #1006 in the bundled ad
        // API: `onGameStart` was called before the game had a level to start.
        if lname == "setswfisready" || lname == "swfisready" {
            queue_container_callback("onSessionStart", None);
        }
        // "Level built, mode 0, start level 0" — the page replies by starting the
        // game. No argument: the movie's own calls carry XML payloads, but the
        // handler on the other side takes none, and says so
        // (ArgumentError #1063, "Expected 0, got 1").
        if lname == "gameready" {
            queue_container_callback("onGameStart", None);
        }
        if lname.contains("domain")
            || lname.contains("location")
            || lname.contains("url")
            || lname.contains("referrer")
            || lname.contains("host")
        {
            // The page the game is played from (#152). `location.hostname` and
            // `document.domain` give its host alone; Disney's answer is kept
            // word for word, as its lock was passed with it.
            let page = ei_page_url();
            let host_only = lname.contains("hostname") || lname.contains("domain") || lname.contains("location.host");
            if host_only && page != EI_DISNEY_PAGE {
                let host = page.split_once("://").map(|(_, r)| r).unwrap_or(&page);
                let host = host.split('/').next().unwrap_or(host);
                ExtValue::String(std::string::String::from(host))
            } else {
                ExtValue::String(page)
            }
        } else if lname.contains("available")
            || lname.contains("isready")
            || lname.contains("ready")
            || lname.contains("init")
            || lname.contains("register")
        {
            ExtValue::Bool(true)
        } else {
            ExtValue::Null
        }
    }

    fn on_callback_available(&self, name: &str) {
        // Callbacks the game exposes TO the container (ExternalInterface.addCallback).
        // Logging these reveals the JS->Flash half of the bridge.
        log_str(&std::format!("EI callback registered by game: {}\n", name));
        // Kept VERBATIM: Ruffle looks callbacks up case-sensitively, so the name
        // we call back with has to be the one the movie registered — `onGameStart`,
        // not `ongamestart`, which it answers with "unknown internal interface".
        if let Ok(mut seen) = EI_CALLBACKS.lock() {
            seen.push(std::string::String::from(name));
        }
    }

    fn get_id(&self) -> Option<std::string::String> {
        None
    }
}

#[no_mangle]
pub extern "C" fn ruffle_init() -> c_int {
    // Pipe panics through nxlink so we don't die silently. `panic = "abort"`
    // means the hook fires once, then we're done — but at least the message
    // makes it out. We snapshot RAM at the moment of the crash too: lets us
    // distinguish a logic bug (Mario 63 unimplemented filter etc) from a
    // genuine OOM kill where the headroom collapsed in the last few frames.
    std::panic::set_hook(std::boxed::Box::new(|info| {
        let (used, total) = query_ram();
        let location = info
            .location()
            .map(|l| std::format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| std::string::String::from("<unknown>"));
        // Try to recover a string message (str or String); ignore anything
        // else (e.g. a custom panic payload).
        let payload = info.payload();
        let payload_msg = if let Some(s) = payload.downcast_ref::<&'static str>() {
            *s
        } else if let Some(s) = payload.downcast_ref::<std::string::String>() {
            s.as_str()
        } else {
            "<non-string panic payload>"
        };
        let free_mb = total.saturating_sub(used) / (1024 * 1024);
        let used_mb = used / (1024 * 1024);
        let total_mb = total / (1024 * 1024);
        let msg = std::format!(
            "\n=== PANIC ===\nat {}\nmsg: {}\nram: used={}MB total={}MB free={}MB\n=============\n",
            location, payload_msg, used_mb, total_mb, free_mb,
        );
        let mut bytes = msg.into_bytes();
        bytes.push(0);
        // Use crash_dump (file + stdout + 150 ms sleep) so the message
        // survives the imminent abort() — plain ruffle_log_cstr previously
        // got swallowed by the kernel TCP buffer when the process died
        // before nxlink finished sending.
        unsafe { ruffle_crash_dump(bytes.as_ptr() as *const c_char) };
        // Hand the CPU clock back before the abort. `panic = "abort"` means
        // nothing else downstream will get the chance, and closing a clkrst
        // session demonstrably does not release the rate on its own.
        crate::backend::render::apply_power_mode(0);
    }));

    log_str(&std::format!("phase 1.5: ruffle_init starting\n"));

    let _ = tracing::subscriber::set_global_default(SwitchTracingSubscriber::new());
    log(b"ruffle_init: tracing subscriber installed (INFO level)\n\0");
    // Say it out loud, because otherwise the zeros look like measurements.
    #[cfg(not(feature = "instr"))]
    log(b"alloc: instrumentation compiled out, alloc=/free=/%sm read zero\n\0");

    // Before the renderer, because the viewport below is chosen from it.
    crate::backend::render::set_game_rotation(pending_rotation());
    // The scaling mode the player is about to be built with, for the pause to
    // read back; and nothing armed in it from the game before.
    DISPLAY_LIVE.store(pending_display_mode(), std::sync::atomic::Ordering::Relaxed);
    pause_values::forget();
    // The framing this game was left with. Re-clamped by `set_game_zoom`, which
    // is what keeps a framing saved at 400% from throwing the picture off the
    // screen if the percentage were ever read back smaller.
    {
        let (z, ox, oy) = pending_zoom();
        crate::backend::render::set_game_zoom(z, ox, oy, VIEWPORT_W as f32, VIEWPORT_H as f32);
    }
    // The game's path sizes the shape arenas from what it used last time.
    let game_path = OVERRIDE_SWF_PATH.lock().ok().and_then(|g| g.clone());
    let renderer = match SwitchRenderBackend::new(VIEWPORT_W, VIEWPORT_H, game_path.as_deref()) {
        Some(r) => r,
        None => {
            log(b"ruffle_init: SwitchRenderBackend::new failed\n\0");
            return -1;
        }
    };
    log(b"ruffle_init: renderer constructed\n\0");

    // SharedObject persistence — flat layout next to the .swf files
    // (Phase 3.4 / 2026-05-26 nuit revision). New saves go to
    // `sdmc:/flashnx/<basename>.<sol_name>.sol`; legacy saves under
    // `sdmc:/ruffle/saves/<host>/<basename>/<sol_name>.sol` (or the
    // brief intermediate `sdmc:/flashnx/saves/...`) are still read via
    // the backend's read-fallback path.
    // Follows the player's games folder (#79): a save belongs beside the game
    // it came from. Hardcoding the default here meant a moved library kept
    // writing its `.sol` files back into the old folder, so the games lived in
    // one place and their progress in another.
    let flat_root = std::path::PathBuf::from(crate::library::primary_root());
    let legacy_root = std::path::PathBuf::from("sdmc:/ruffle/saves");
    let storage = SwitchStorageBackend::new(flat_root, legacy_root);

    let mut builder = PlayerBuilder::new()
        .with_boxed_renderer(std::boxed::Box::new(renderer) as std::boxed::Box<dyn RenderBackend>)
        .with_audio(SwitchAudioBackend::new())
        // Software video decoder (#89). Ruffle's own, pure Rust: without it the
        // player gets the null backend and every embedded video renders as
        // nothing at all, which is the white scene the report describes.
        .with_video(ruffle_video_software::backend::SoftwareVideoBackend::new())
        .with_log(SwitchLogBackend::new())
        // Ruffle stops a script that has run 15 s in one frame, where Flash
        // Player asked whether to. The Switch runs ActionScript several times
        // slower than Flash Player did, and the biggest Happy Wheels levels
        // need about 23 s to load (15.5 s, then 7.5 s): cut at 15, they stayed
        // on a blue screen (#130). 60 s is the most a movie may ask for itself
        // (ScriptLimits), and `-` opens the pause inside a running script from
        // 0.5 s on, so a stuck one can still be left.
        .with_max_execution_duration(core::time::Duration::from_secs(60))
        .with_storage(std::boxed::Box::new(storage))
        // Custom UI backend: its only job over NullUiBackend is to forward
        // Ruffle's open/close-virtual-keyboard hooks (fired when an editable
        // TextField gains/loses focus) to an atomic the C++ loop polls, so we
        // can raise the Switch software keyboard for in-game text entry.
        .with_ui(SwitchUiBackend::new())
        .with_autoplay(true)
        // Report emulated Flash Player version 99 instead of Ruffle's
        // default 32. Ruffle builds `$version`/`getVersion()` as
        // "<plat> <player_version>,0,0,0", and a whole class of ~2008-era
        // games sniff the version with a broken single-character read:
        //   ver = Number($version.charAt(4)); if (ver < 7) showError();
        // charAt(4) is the FIRST digit of the major, so anything with a
        // two-digit major (10+, and Ruffle's 32) yields "1"/"3" < 7 and
        // trips a bogus "Flash Player 7 Required" splash (issue #64,
        // uncle-sam.swf — fails on real Flash 10+ and ruffle.rs too). A
        // major of 99 gives charAt(4)="9" (>=7, satisfies the single-char
        // checks) while 99 >= any real numeric `major >= N` gate, so it
        // pleases both broken and correct sniffers. 99 is the max value
        // that keeps the first digit at 9 (255 -> "2" would re-break them).
        // Safe globally: every internal player_version comparison in Ruffle
        // core (`< 7`, `<= 10`, `>= 18`) puts 99 on the same side as the
        // old default 32, so nothing but the reported string changes.
        .with_player_version(Some(99))
        // Portrait viewport while the picture is turned, so Ruffle LAYS THE STAGE
        // OUT for the shape the player will actually see. Turning the finished
        // landscape picture instead would show a sideways letterbox with the game
        // still using a third of the screen, which is the very problem #78 is
        // about. The framebuffer stays landscape; the renderer maps one onto the
        // other.
        //
        // In screen pixels, denser on a TV (#144): see `ruffle_viewport`.
        .with_viewport_dimensions(
            ruffle_viewport().width,
            ruffle_viewport().height,
            ruffle_viewport().scale_factor,
        )
        // Stage scaling, chosen by the user in REGLAGES > AFFICHAGE (issues
        // #65, #69, #74: three players in three languages asking to lose the
        // black bars). ShowAll stays the default, which is what Flash does:
        // aspect preserved, bars where the SWF does not reach 16:9.
        //   ExactFit fills by distorting, and is reached FIRST because it is the
        //   only mode that still shows the whole game.
        //   NoBorder fills keeping the aspect and crops the overflow: nothing is
        //   deformed, but up to a quarter of a 4:3 game's height goes off screen.
        // `force=true` in EVERY mode, for two reasons: the user's choice must
        // win over a SWF that sets `Stage.scaleMode` itself, and it is what
        // blocks `noScale` (the failure mode that left small SWFs rendering at
        // native size in the top-left corner — observed 2026-05-26 on Super
        // Mario World Flash 480x320 and Flappy Bird 500x700). Trade-off, same
        // as before: a SWF with its own responsive layout runs as a fixed-size
        // canvas. The corner-rect failure mode was much worse than that.
        .with_scale_mode(
            match pending_display_mode() {
                1 => StageScaleMode::ExactFit,
                2 => StageScaleMode::NoBorder,
                _ => StageScaleMode::ShowAll,
            },
            true,
        )
        // Force the empty StageAlign — Flash default = centered. SWFs
        // (e.g. Mario Forever Flash, observed 2026-05-26) sometimes set
        // `Stage.align = "L"` via AS to stick rendering to the left
        // edge, which gives an awful "game crammed in the left half of
        // the screen with empty space on the right" look on our 16:9
        // viewport. `force=true` blocks the SWF from changing it.
        .with_align(StageAlign::empty(), true)
        // Force `Letterbox::On` — draws black bars around the SWF stage
        // rect ALWAYS (not just in fullscreen mode, which is the
        // `Fullscreen` default). Without this, off-stage content drawn
        // outside the SWF's declared bounds bleeds into the viewport —
        // observed 2026-05-26 on Flappy Bird where the off-screen
        // pipes / sprite-pool entities were visible left/right of the
        // playable area. Letterboxing clips the rendering to the stage
        // rect, giving us black bars + a clean playable zone.
        .with_letterbox(Letterbox::On);
    crate::net::log(&std::format!(
        "ruffle_init: audio + storage backends constructed (scale_mode={} + align=centered + letterbox=On all forced)\n",
        match pending_display_mode() {
            1 => "ExactFit",
            2 => "NoBorder",
            _ => "ShowAll",
        },
    ));

    // Look for a SWF on the SD card. First call populates `CACHED_SWF` so
    // subsequent ruffle_init invocations (e.g. menu REDEMARRER) skip the
    // expensive `std::fs::read` — see CACHED_SWF docs for the OOM reason.
    let (movie_bytes, source_label) = match ensure_swf_loaded() {
        Some(t) => {
            if let Ok(mut g) = LOAD_FAILED.lock() {
                *g = None;
            }
            t
        }
        None => {
            log(b"ruffle_init: no SWF available, using embedded fallback\n\0");
            // Say it on screen, over the fallback's red: the path that was asked
            // for (a HOME icon naming a moved game, a file removed over FTP, a
            // game too big for the memory left).
            if let Ok(mut g) = LOAD_FAILED.lock() {
                let asked = OVERRIDE_SWF_PATH.lock().ok().and_then(|p| p.clone()).unwrap_or_default();
                *g = Some(asked);
            }
            (
                EMBEDDED_FALLBACK_SWF.to_vec(),
                std::string::String::from("http://flashforswitch.local/SimpleRedBackground.swf"),
            )
        }
    };

    // Load the user's keymap (sidecar → default → hardcoded fallback). Uses
    // the SWF basename to find a per-game sidecar like
    // `sdmc:/ruffle/Super_Mario_63_2010.swf.keymap.json`. Idempotent across
    // restarts so REDEMARRER doesn't reload a different keymap mid-session,
    // but re-initialises when back-to-library picks a different game.
    // Key the keymap by the on-SD FILE name (what the library OPTIONS > TOUCHES
    // editor uses), NOT the movie URL `source_label`: a downloaded game carries
    // a `<file>.base` sidecar whose launchCommand URL filename differs from the
    // SD filename, so deriving the basename from `source_label` made the in-game
    // and library TOUCHES editors load DIFFERENT keymap files (their controls
    // didn't match). LAST_SWF_REAL_PATH holds the actual SD path that was loaded.
    let keymap_basename = LAST_SWF_REAL_PATH
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .and_then(|p| p.rsplit(['/', '\\']).next().map(std::string::String::from))
        .unwrap_or_else(|| {
            source_label
                .rsplit('/')
                .next()
                .unwrap_or("unknown.swf")
                .to_string()
        });
    // Open this game's log window. The ring is global and a session can hold
    // several games, so a bug report has to know WHICH game its log describes —
    // otherwise reporting the first of five games played would attach the last
    // one's log under the first one's name.
    crate::bugreport::begin_game_log(&keymap_basename);
    // One unmistakable line where a session begins, because the tail is read top
    // to bottom by someone who was not there. #109 opened on a heartbeat
    // ("f3420: ...") with nothing saying whether that frame count belonged to
    // this run, to the run before REDEMARRER, or to the launcher afterwards —
    // and a number that could mean three things means none of them. Emitted
    // right after `begin_game_log`, which has just reset the ring, so it is the
    // first line of the window it names; `ruffle_shutdown` closes it.
    let restarted = RESTARTING.swap(false, std::sync::atomic::Ordering::Relaxed);
    log_str(&std::format!(
        "=== SESSION START: {} ({}) ===\n",
        keymap_basename,
        if restarted { "REDEMARRER, frame counters restart at 0" } else { "launch" },
    ));
    keymap::init_for_swf(&keymap_basename); // P1 + P2 bindings (issue #40) from one file
    // This game's screen filter, now that the active basename is known. Set on
    // EVERY launch, including back to 0, so a filtered game never leaves its
    // filter behind for the next one.
    crate::backend::render::set_screen_filter(keymap::screen_filter());
    // Same for the FPS counter (#111), set on EVERY launch including back to
    // off: the flag lives in an atomic that outlives the game that set it, so a
    // game with the counter on would otherwise hand it to the next one, whose
    // own preference says no.
    crate::backend::render::set_fps_counter(keymap::fps_counter() == 1);
    // Same for the antialiasing switch (#148), same reason.
    crate::backend::render::set_antialias(keymap::antialias() == 1);
    // Same for the texture sampling (issue #108), same reason, and early enough
    // to be safe whichever way the GL side resolves it: nothing has been
    // uploaded yet at this point in the launch, so even a sampling decided at
    // texture-creation time sees the right value for the first bitmap.
    crate::backend::render::set_pixel_filter(keymap::pixel_filter());
    // A new movie invalidates the nominal frame rate the counter divides by, and
    // this is the only moment that is true. `set_fps_counter` must NOT clear it:
    // it also runs from the ECRAN row, where the pause loop never ticks, so
    // clearing there left the counter with nothing to draw.
    crate::backend::render::clear_fps_nominal();
    // Same scope: "was a raise refused" is a question about THIS game, and the
    // answer travels in its bug reports.
    crate::backend::render::clear_overclock_refused_ever();
    // Same for the power mode, and for the same reason it is set on EVERY
    // launch including back to 0: one game asking for a raised clock must never
    // leave the next one running raised. The way back down also happens on the
    // way out of a game (flashnx_clocks_restore in main.cpp), so this is the
    // second of two guards, not the only one. AUTO starts at the stock clock
    // (`clock_auto::apply_setting`).
    crate::clock_auto::begin_game();
    crate::clock_auto::apply_setting(keymap::power_mode());
    // The gyroscope cursor (#119) follows the game too.
    keymap::refresh_gyro();

    // Sidecar dir is needed BEFORE the movie is built (the HTML container's
    // FlashVars live in the tree, see below) and again after, for the navigator.
    let real_path = LAST_SWF_REAL_PATH
        .lock()
        .ok()
        .and_then(|g| g.clone());
    let sidecar_dir = sidecar_dir_for(real_path.as_deref());
    log_str(&std::format!(
        "ruffle_init: sidecar dir = {}\n",
        sidecar_dir.display()
    ));

    // HTML-wrapped game? Its container page carries both the FlashVars (below)
    // and the base every relative load must resolve against (the navigator).
    // The page swapped its movie (#140, #141, see `PageNav`): this player is
    // built for the one it asked for, read from the game's own tree. The game
    // stays the same game: its saves, keys and settings follow the file the
    // player picked, not the movie.
    let nav = PAGE_NAV_CURRENT.lock().ok().and_then(|g| g.clone());
    let (movie_bytes, source_label) = match nav.as_ref() {
        Some(n) if n.swf_url != source_label => {
            let rest = n
                .swf_url
                .split_once("://")
                .map(|(_, r)| r)
                .unwrap_or(&n.swf_url)
                .split(['?', '#'])
                .next()
                .unwrap_or("");
            let mut path = sidecar_dir.clone();
            for s in rest.split('/').filter(|s| !s.is_empty() && *s != "." && *s != "..") {
                path.push(s);
            }
            match crate::sources::gamezip::read_file_bounded(&path.to_string_lossy(), 256 * 1024 * 1024) {
                Some(b) => {
                    log_str(&std::format!("ruffle_init: page movie {} ({} bytes)\n", path.display(), b.len()));
                    (b, n.swf_url.clone())
                }
                None => {
                    log_str(&std::format!("ruffle_init: page movie {} missing, playing the game's own\n", path.display()));
                    (movie_bytes, source_label)
                }
            }
        }
        _ => (movie_bytes, source_label),
    };

    let container = container_html_for(&sidecar_dir, &source_label);
    // Read what the page does when the game starts on its own movie, and keep
    // it while the page swaps others in.
    if nav.is_none() {
        let ctx = container
            .as_ref()
            .and_then(|(html, base)| page_ctx_for(html, base, &sidecar_dir, &source_label));
        if let Ok(mut g) = PAGE_CTX.lock() {
            *g = ctx;
        }
        // Its address too, kept while the page swaps movies (#152).
        if let Ok(mut g) = EI_PAGE.lock() {
            *g = EiPage::Pending(sidecar_dir.clone(), source_label.clone());
        }
    }

    // A Club Penguin minigame that saved through the Club Penguin client:
    // given one, and its save switched back on (#134, Puffle Launch). Any
    // other movie is played as it is.
    let movie_bytes = crate::backend::clubpenguin::prepare(&source_label, &movie_bytes).unwrap_or(movie_bytes);
    // Crazy Penguin Catapult: its copy never saved; decrypted from its
    // MochiCrypt wrapper and given a save (crazypenguin.rs).
    let movie_bytes = crate::backend::crazypenguin::prepare(&source_label, &movie_bytes).unwrap_or(movie_bytes);
    match SwfMovie::from_data(&movie_bytes, source_label.clone(), None) {
        Ok(mut movie) => {
            log_str(&std::format!(
                "ruffle_init: SwfMovie parsed (version={}, dims={}x{}, frames={}, url={})\n",
                movie.version(),
                movie.width().to_pixels(),
                movie.height().to_pixels(),
                movie.num_frames(),
                movie.url(),
            ));
            // The screen filter spaces its scanlines on the GAME's own vertical
            // resolution, not the screen's: at one line per screen pixel the
            // pattern is finer than the eye resolves and reads as a flat dimming.
            crate::backend::render::set_stage_height(movie.height().to_pixels() as u32);
            // TEST (Agent P): the Disney minigame engine, in production mode
            // (see the Capabilities.playerType="PlugIn" change), reads FlashVars
            // that the browser container `disneygames-iframe.js` normally injects
            // to know where its API + configs live. Without them init() does
            // Loader.load(null) -> Error #2007. Synthesize them from the movie URL
            // (host-pathed layout the SidecarNavigator serves). Gated to Agent P.
            // `Capabilities.playerType` is a PER-GAME choice for the Disney
            // shells (see the note in Ruffle's `capabilities.rs`): Agent P needs
            // "PlugIn" or it launches an unpublished dev harness, while Tron
            // Uprising needs the default "StandAlone" or it takes the online
            // branch and dies dereferencing `api.dataStorageService` offline.
            // Opt in only the game that needs it.
            ruffle_core::set_plugin_player_type(
                source_label.contains("phf_spl_act_agentpstrikesback"),
            );
            if source_label.contains("phf_spl_act_agentpstrikesback") {
                let host_root = source_label
                    .splitn(4, '/')
                    .take(3)
                    .collect::<std::vec::Vec<_>>()
                    .join("/");
                let game_dir = source_label
                    .rsplit_once('/')
                    .map(|(d, _)| d.to_string())
                    .unwrap_or_else(|| source_label.clone());
                let gc = std::format!("{}/v1/game_container", host_root);
                let params: std::vec::Vec<(std::string::String, std::string::String)> = std::vec![
                    (std::string::String::from("id"), std::string::String::from("1864911")),
                    (std::string::String::from("game"), std::string::String::from("1864911")),
                    (std::string::String::from("gameDivId"), std::string::String::from("DisneyGame")),
                    (std::string::String::from("fileUrl"), source_label.clone()),
                    (std::string::String::from("type"), std::string::String::from("AS3")),
                    (std::string::String::from("gameConfigUrl"), std::format!("{}/game_config.xml", game_dir)),
                    (std::string::String::from("apiUrl"), std::format!("{}/swf/as3MinigameApi_2_5_6.swf", gc)),
                    (std::string::String::from("apiConfigUrl"), std::format!("{}/xml/minigameAPIConfig.xml", gc)),
                ];
                log_str(&std::format!("ruffle_init: injected Disney FlashVars: {:?}\n", params));
                movie.append_parameters(params);
            } else if let Some(n) = nav.as_ref() {
                // A movie the page swapped in gets the FlashVars the page gave
                // it, not the ones of the page's first movie.
                log_str(&std::format!("ruffle_init: page FlashVars: {:?}\n", n.params));
                movie.append_parameters(n.params.clone());
            } else if let Some((html, _)) = container.as_ref() {
                // Generic HTML-wrapped game: the container page carries the
                // FlashVars literally, so read them off it instead of hardcoding
                // another game. Without them a loader SWF has no idea what to
                // load and sits on its splash forever (Dragon City / DCLoader).
                // Relative values need no rewriting here: the navigator resolves
                // them against the same page (see `with_document_base`).
                let mut vars = crate::sources::gamezip::flashvars_from_html(html);
                if vars.is_empty() {
                    // No FlashVars: this may still be a DISNEY container, which
                    // declares a JS `config` object that `disneygames-iframe.js`
                    // turns into the parameters in the browser. Read that object
                    // and build the same parameters ourselves. Without them the
                    // game's `loadConfig()` reaches `Loader.load(null)` and dies
                    // on TypeError #2007 before the first frame (Tron Uprising:
                    // Escape from Argon City).
                    let cfg = crate::sources::gamezip::disney_config_from_html(html);
                    if !cfg.is_empty() {
                        log_str(&std::format!(
                            "ruffle_init: Disney container config: {:?}\n",
                            cfg
                        ));
                        vars = crate::sources::gamezip::synthesize_disney_params(
                            &cfg,
                            &source_label,
                        );
                    }
                }
                if vars.is_empty() {
                    log_str("ruffle_init: container HTML found but carries no FlashVars\n");
                } else {
                    log_str(&std::format!(
                        "ruffle_init: injected {} FlashVars from container HTML: {:?}\n",
                        vars.len(),
                        vars
                    ));
                    movie.append_parameters(vars);
                }
            }
            // Load behaviour stays Ruffle's default (Streaming).
            //
            // It was briefly forced to `Delayed` for every movie under 64 MB, to
            // fix Learn to Fly 2 (#76). It worked, but the price was far too high:
            // a movie that sees itself fully loaded the moment it starts finishes
            // EVERY game's preloader instantly, so the loading screen an author
            // wrote -- often the only art on the first screen, and sometimes the
            // thing that gates the intro -- never plays anywhere. Fixing one game
            // by silently removing a stage from all of them is not a trade worth
            // making.
            //
            // The underlying problem is ours and narrower than the load mode: our
            // sidecar requests FAIL IN ZERO MILLISECONDS, so a failure callback is
            // delivered in the same host frame as the tick that started it, before
            // the root timeline has advanced past frame 1. A real server takes
            // ~100 ms, by which time the root is past frame 3 and the game's own
            // guard skips the `gotoAndStop(2)` that strands us. Giving failed
            // requests a plausible latency would fix #76 without touching how any
            // movie loads. See the issue before trying `Delayed` again.
            builder = builder.with_movie(movie);
        }
        Err(e) => {
            log_str(&std::format!(
                "ruffle_init: SwfMovie::from_data failed: {}\n",
                e
            ));
        }
    }

    // Multi-file SWF support: wire a sidecar NavigatorBackend so relative
    // loads (loadMovie / GetURL into _levelN) resolve to sibling files on the
    // SD card. `source_label` is the synthetic movie URL relative loads are
    // resolved against; `sidecar_dir` is `<game-dir>/<game-stem>.files`, derived
    // from the real on-disk path. `executor` (kept in State) drives the loader
    // futures the navigator spawns — pumped once per frame in render_frame_with_dt.
    let executor = NullExecutor::new();
    // Fresh executor, fresh parked-failure list: a delayed failure left over from
    // the previously played game must never wake into this one (#76).
    crate::backend::navigator::reset_parked_failures();
    let mut navigator =
        SidecarNavigator::new(executor.spawner(), source_label.clone(), sidecar_dir);
    if let Some((_, page_base)) = container.as_ref() {
        // Flash resolves relative URLs against the embedding DOCUMENT, not the
        // SWF. Only differs for HTML-wrapped games, where the movie sits in a
        // subdirectory of its page (Dragon City: page `.../dragoncity/`, movie
        // `.../dragoncity/flash/`) — without this every `assets/...` request
        // gained a spurious `flash/` and missed.
        log_str(&std::format!(
            "ruffle_init: navigator resolves relative loads against {}\n",
            page_base
        ));
        navigator = navigator.with_document_base(page_base.clone());
    }
    builder = builder.with_navigator(navigator);

    // Emulate the browser "container" side of ExternalInterface. This both LOGS
    // the Flash<->JS call contract (so we can see exactly what a container-based
    // game like Agent P Strikes Back asks for) and, by existing, makes
    // `ExternalInterface.available` return true — which changes how Disney/Yamago
    // minigames bootstrap their minigame API. Harmless for ordinary games (they
    // never call ExternalInterface).
    builder = builder.with_external_interface(std::boxed::Box::new(ContainerInterface));

    // `sdmc:/switch/FlashNX/mcref.off` turns off the AVM1 clip-reference cache
    // (FLASHNX_MCREF_CACHE in our Ruffle's avm1/object_reference.rs), to check
    // whether an AS2 game misbehaves because of it, on the same binary. An
    // experiment, never a default. Read at every launch, so removing the file
    // turns the cache back on for the next game.
    // The pause opened inside a frame the game is still computing
    // (`script_hook`). Set once, the first time a game starts; a choice left
    // over from the last game is dropped.
    ruffle_core::set_script_hook(script_hook);
    FROZEN_REQUEST.store(0, std::sync::atomic::Ordering::Relaxed);
    let mcref_cache = !backend::render::marker_present("mcref.off");
    ruffle_core::flashnx_set_mcref_cache(mcref_cache);
    if !mcref_cache {
        log(b"mcref: mcref.off present -> AVM1 clip-reference cache DISABLED\n\0");
    }
    // `sdmc:/switch/FlashNX/gotoskip.off`: inner gotos walk every orphan again,
    // as upstream does (see `run_inner_goto_frame` in our Ruffle). Same kind of
    // experiment switch as mcref.off.
    // `sdmc:/switch/FlashNX/moviefree.off`: SWFs unloaded by a Loader are kept
    // for good again, as upstream does (see `Library::release_movie` in our
    // Ruffle). Same kind of experiment switch as mcref.off.
    let movie_free = !backend::render::marker_present("moviefree.off");
    ruffle_core::set_movie_free(movie_free);
    if !movie_free {
        log(b"moviefree: moviefree.off present -> unloaded SWFs are kept for good\n\0");
    }
    let goto_skip = !backend::render::marker_present("gotoskip.off");
    ruffle_core::set_orphan_skip(goto_skip);
    if !goto_skip {
        log(b"gotos: gotoskip.off present -> inner gotos walk every orphan\n\0");
    }
    // `sdmc:/switch/FlashNX/frameorphans.off`: full frames walk the whole
    // orphan list to construct and script the dirty ones, instead of taking
    // them from the queue the inner gotos use (`set_frame_orphan_queue`).
    let frame_orphans = !backend::render::marker_present("frameorphans.off");
    ruffle_core::set_frame_orphan_queue(frame_orphans);
    if !frame_orphans {
        log(b"gotos: frameorphans.off present -> full frames walk every orphan\n\0");
    }
    // `sdmc:/switch/FlashNX/ftebase.off`: an FTE TextLine draws its text from
    // its top, one line too low, as upstream (#142).
    let fte_base = !backend::render::marker_present("ftebase.off");
    ruffle_core::set_fte_baseline(fte_base);
    if !fte_base {
        log(b"text: ftebase.off present -> FTE lines drawn from their top\n\0");
    }
    // `sdmc:/switch/FlashNX/tridirect.off`: the triangles of drawTriangles go
    // through Lyon's tessellation again and their uvtData is ignored, as
    // upstream (#158).
    let tri_direct = !backend::render::marker_present("tridirect.off");
    ruffle_core::set_triangles_direct(tri_direct);
    if !tri_direct {
        log(b"shapes: tridirect.off present -> drawTriangles tessellated by Lyon, uvtData ignored\n\0");
    }
    // `sdmc:/switch/FlashNX/uvt.off`: drawTriangles' uvtData is ignored, the
    // bitmap's matrix maps it, as before #158 (the car of Police Car Drift
    // white again), to compare.
    let tri_uvt = !backend::render::marker_present("uvt.off");
    ruffle_core::set_triangles_uvt(tri_uvt);
    if !tri_uvt {
        log(b"shapes: uvt.off present -> drawTriangles' uvtData ignored\n\0");
    }
    // `sdmc:/switch/FlashNX/unpremult.off`: Ruffle's premultiplied pixels go
    // into the atlas as they come, as before (translucent bitmaps too dark).
    let unpremult = !backend::render::marker_present("unpremult.off");
    backend::render::set_atlas_unpremult(unpremult);
    if !unpremult {
        log(b"bitmaps: unpremult.off present -> atlas keeps premultiplied pixels\n\0");
    }
    // `sdmc:/switch/FlashNX/fillfan.off`: a fill that is one convex polygon
    // of 3 or 4 corners goes through Lyon again, as upstream.
    let fill_fan = !backend::render::marker_present("fillfan.off");
    ruffle_render::tessellator::set_simple_fills_direct(fill_fan);
    if !fill_fan {
        log(b"shapes: fillfan.off present -> every fill tessellated by Lyon\n\0");
    }
    // `sdmc:/switch/FlashNX/spritecull.off`: a sprite's drawing is drawn even
    // when it cannot reach the screen, as upstream (#139).
    let sprite_cull = !backend::render::marker_present("spritecull.off");
    ruffle_core::set_sprite_cull(sprite_cull);
    if !sprite_cull {
        log(b"cull: spritecull.off present -> off-screen sprite drawings are drawn\n\0");
    }
    // `sdmc:/switch/FlashNX/leafcull.off`: a sprite with only an off-screen
    // drawing still pushes its transform and walks its children (#139).
    let leaf_cull = !backend::render::marker_present("leafcull.off");
    ruffle_core::set_leaf_cull(leaf_cull);
    if !leaf_cull {
        log(b"cull: leafcull.off present -> off-screen sprites walked\n\0");
    }
    // `sdmc:/switch/FlashNX/avm1goto.off`: an AS2 gotoAndStop/nextFrame runs
    // the AS3 inner frame again, as upstream does (see
    // `explicit_goto_runs_inner_frame` in our Ruffle). Same kind of switch.
    // `sdmc:/switch/FlashNX/avm1names.on` (measuring builds): the `avm1ops:`
    // report also lists CallMethod by method name and GetMember by property
    // name. Off by default, it slows every GetMember down.
    let avm1_names = backend::render::marker_present("avm1names.on");
    ruffle_core::flashnx_set_avm1_named(avm1_names);
    if avm1_names {
        log(b"avm1ops: avm1names.on present -> per-name CallMethod/GetMember tables\n\0");
    }
    let avm1_goto = !backend::render::marker_present("avm1goto.off");
    ruffle_core::set_avm1_inner_goto_skip(avm1_goto);
    if !avm1_goto {
        log(b"gotos: avm1goto.off present -> AVM1 gotos run the inner frame\n\0");
    }
    // `sdmc:/switch/FlashNX/unloadedframe.off`: a clip emptied by unloadMovie()
    // gets its enterFrame events again, as upstream does (see
    // `unloaded_clip_gets_enter_frame` in our Ruffle). Same kind of switch.
    let unloaded_quiet = !backend::render::marker_present("unloadedframe.off");
    ruffle_core::set_avm1_unloaded_quiet(unloaded_quiet);
    if !unloaded_quiet {
        log(b"gotos: unloadedframe.off present -> unloaded clips keep their enterFrame\n\0");
    }
    // `sdmc:/switch/FlashNX/offbounds.off`: BitmapData.draw copies the whole
    // bitmap in and out of its temp again (see `render_offscreen` in
    // render.rs). Same kind of experiment switch.
    let off_bounds = !backend::render::marker_present("offbounds.off");
    backend::render::set_offscreen_bounds(off_bounds);
    if !off_bounds {
        log(b"offscreen: offbounds.off present -> draws copy the whole bitmap\n\0");
    }
    // `sdmc:/switch/FlashNX/unsyncvbo.off`: shapes written into the arenas
    // with glBufferSubData again, waiting for the GPU (see
    // `BufferArena::upload` in render.rs). Same kind of experiment switch.
    let unsync_vbo = !backend::render::marker_present("unsyncvbo.off");
    backend::render::set_unsync_arena(unsync_vbo);
    if !unsync_vbo {
        log(b"arena: unsyncvbo.off present -> shape uploads wait for the GPU\n\0");
    }
    // `sdmc:/switch/FlashNX/rendercost.off`: catch-up decided from the frames'
    // own cost again, without the `render` handlers they ask for, as upstream
    // does (see `Player::render` in our Ruffle). Same kind of experiment switch.
    let render_cost = !backend::render::marker_present("rendercost.off");
    ruffle_core::set_render_cost(render_cost);
    if !render_cost {
        log(b"frames: rendercost.off present -> render handlers left out of catch-up\n\0");
    }
    // `sdmc:/switch/FlashNX/asyncsave.off`: saves written in the frame that
    // makes them, as before `save_writer.cpp`.
    let async_saves = !backend::render::marker_present("asyncsave.off");
    crate::backend::storage::set_async_saves(async_saves);
    if !async_saves {
        log(b"storage: asyncsave.off present -> saves written on the game thread\n\0");
    }
    // `sdmc:/switch/FlashNX/trackmirror.off`: no Playtomic in the tracker list,
    // and no memory of mirror misses (`backend::navigator`).
    let track_mirror = !backend::render::marker_present("trackmirror.off");
    crate::backend::navigator::set_mirror_guards(track_mirror);
    if !track_mirror {
        log(b"navigator: trackmirror.off present -> Playtomic and repeat misses go to the mirror\n\0");
    }
    // `sdmc:/switch/FlashNX/wayback.off`: a file the Flashpoint mirror lacks is
    // not asked of the Wayback Machine (`backend::navigator`, #165).
    let wayback = !backend::render::marker_present("wayback.off");
    crate::backend::navigator::set_wayback(wayback);
    if !wayback {
        log(b"navigator: wayback.off present -> files the mirror lacks are not asked of the Wayback Machine\n\0");
    }
    // `sdmc:/switch/FlashNX/maskfix.off`: masks as upstream Ruffle draws and
    // picks them (filters kept in a mask, no clicks inside a clip layer).
    let mask_fixes = !backend::render::marker_present("maskfix.off");
    ruffle_core::set_flashnx_mask_fixes(mask_fixes);
    if !mask_fixes {
        log(b"masks: maskfix.off present -> upstream mask drawing and picking\n\0");
    }
    // `sdmc:/switch/FlashNX/loadunload.off`: an AVM1 loadMovie empties its
    // target clip only when FlashNX polls the load after the tick, as before
    // #162 (a timer of the same tick then still sees the previous movie).
    // `sdmc:/switch/FlashNX/vsyncsnap.off`: the movie gets the measured time
    // between host frames, jitter included (`snap_to_vsync`).
    let vsync_snap = !backend::render::marker_present("vsyncsnap.off");
    VSYNC_SNAP.store(vsync_snap, core::sync::atomic::Ordering::Relaxed);
    if !vsync_snap {
        log(b"cadence: vsyncsnap.off present -> raw frame times\n\0");
    }
    // `sdmc:/switch/FlashNX/burst.off`: on AUTO, a long frame stays at the
    // stock clock, as before (`clock_auto::burst_begin`).
    let burst = !backend::render::marker_present("burst.off");
    crate::clock_auto::set_burst(burst);
    if !burst {
        log(b"clocks: burst.off present -> long frames stay at the stock clock\n\0");
    }
    let early_unload = !backend::render::marker_present("loadunload.off");
    ruffle_core::loader::set_flashnx_early_unload(early_unload);
    if !early_unload {
        log(b"loader: loadunload.off present -> AVM1 targets emptied after the tick\n\0");
    }
    // `sdmc:/switch/FlashNX/gcsmall.off`: the collector sleeps 0.5x the live
    // heap whatever its size, as upstream (`set_gc_small_pacing` in our Ruffle).
    let gc_small = !backend::render::marker_present("gcsmall.off");
    ruffle_core::set_gc_small_pacing(gc_small);
    if !gc_small {
        log(b"gc: gcsmall.off present -> default pacing on small heaps\n\0");
    }
    // `sdmc:/switch/FlashNX/gcassist.off`: dead bitmaps get no collector time
    // between frames, only the full collection once they grew by 32 MB
    // (`bitmapdata_assist_budget_us` in our Ruffle).
    let gc_assist = !backend::render::marker_present("gcassist.off");
    ruffle_core::bitmap::bitmap_data::set_bitmapdata_gc_assist(gc_assist);
    if !gc_assist {
        log(b"gc: gcassist.off present -> full collections only for dead bitmaps\n\0");
    }
    // `sdmc:/switch/FlashNX/gmenative.off`: a game's CrossBridge libgme runs as
    // it ships, compiled to ActionScript (see gme.rs and `flashnx_gme` in our
    // Ruffle).
    // `sdmc:/switch/FlashNX/busyspinner.off`: a frame computing for seconds
    // shows nothing turning (see `busy_frame`).
    let busy_spinner = !backend::render::marker_present("busyspinner.off");
    BUSY_SPINNER.store(busy_spinner, core::sync::atomic::Ordering::Relaxed);
    if !busy_spinner {
        log(b"busy: busyspinner.off present -> no spinner over a computing frame\n\0");
    }
    let gme_native = !backend::render::marker_present("gmenative.off");
    gme::install(gme_native);
    if !gme_native {
        log(b"gme: gmenative.off present -> CrossBridge libgme runs as ActionScript\n\0");
    }
    // `sdmc:/switch/FlashNX/fastcall.off`: upstream's AVM2 call path (an Arc
    // clone per call, the receiver check, the whole new frame cleared), see
    // `set_fast_calls` in our Ruffle.
    let fast_calls = !backend::render::marker_present("fastcall.off");
    ruffle_core::set_fast_calls(fast_calls);
    if !fast_calls {
        log(b"calls: fastcall.off present -> upstream AVM2 call path\n\0");
    }
    // `sdmc:/switch/FlashNX/avm1push.off`: AVM1 pushes decoded into a Vec.
    let fast_push = !backend::render::marker_present("avm1push.off");
    ruffle_core::set_avm1_fast_push(fast_push);
    if !fast_push {
        log(b"avm1: avm1push.off present -> pushes decoded into a Vec\n\0");
    }
    // `sdmc:/switch/FlashNX/jit.off`: AVM2 bytecode stays interpreted.
    let jit = !backend::render::marker_present("jit.off");
    ruffle_core::set_jit(jit);
    // The previous game's player is gone: so is all the code compiled for it.
    ruffle_core::jit_reset();
    if !jit {
        log(b"jit: jit.off present -> AVM2 bytecode interpreted\n\0");
    }
    // `sdmc:/switch/FlashNX/jittos.off`: compiled code writes every op's
    // result to the frame, as before the stack cache (`set_jit_tos_cache`).
    let jit_tos = !backend::render::marker_present("jittos.off");
    ruffle_core::set_jit_tos_cache(jit_tos);
    if !jit_tos {
        log(b"jit: jittos.off present -> no stack cache in compiled code\n\0");
    }
    // `sdmc:/switch/FlashNX/jitcb.off`: compiled code without its paths for
    // CrossBridge code (inline domain memory and int ops, scopes of `this`,
    // direct calls to bound methods), see `set_jit_crossbridge`.
    let jit_cb = !backend::render::marker_present("jitcb.off");
    ruffle_core::set_jit_crossbridge(jit_cb);
    if !jit_cb {
        log(b"jit: jitcb.off present -> no CrossBridge paths in compiled code\n\0");
    }
    // `sdmc:/switch/FlashNX/jitint.off`: compiled code keeps every int in its
    // `Value`, tag checked at each op, as before typed ints (`set_jit_ints`).
    let jit_ints = !backend::render::marker_present("jitint.off");
    ruffle_core::set_jit_ints(jit_ints);
    if !jit_ints {
        log(b"jit: jitint.off present -> no typed ints in compiled code\n\0");
    }
    // `sdmc:/switch/FlashNX/jitcheck.off`: typed code trusts its proofs
    // without checking the tag of each int it reads (`set_jit_check`).
    let jit_check = !backend::render::marker_present("jitcheck.off");
    ruffle_core::set_jit_check(jit_check);
    if !jit_check {
        log(b"jit: jitcheck.off present -> typed ints not checked\n\0");
    }
    // `sdmc:/switch/FlashNX/jitinline.off`: every `callmethod` of compiled
    // code is a call, small callees included (`set_jit_inline`).
    let jit_inline = !backend::render::marker_present("jitinline.off");
    ruffle_core::set_jit_inline(jit_inline);
    if !jit_inline {
        log(b"jit: jitinline.off present -> no callee copied into its caller\n\0");
    }
    // `sdmc:/switch/FlashNX/frameskip.off`: every frame walks the whole display
    // list again in enterFrame, frame construction and frame scripts (see
    // `set_full_frame_skip` in our Ruffle). Same kind of experiment switch.
    let frame_skip = !backend::render::marker_present("frameskip.off");
    ruffle_core::set_full_frame_skip(frame_skip);
    if !frame_skip {
        log(b"frames: frameskip.off present -> full frames walk the whole display list\n\0");
    }
    // `sdmc:/switch/FlashNX/stageskip.off`: inner gotos walk the whole stage
    // again instead of passing over its unchanged subtrees (the orphan skip
    // above is separate). Same kind of experiment switch.
    let stage_skip = !backend::render::marker_present("stageskip.off");
    ruffle_core::set_stage_skip(stage_skip);
    if !stage_skip {
        log(b"gotos: stageskip.off present -> inner gotos walk the whole stage\n\0");
    }
    // `sdmc:/switch/FlashNX/lazyshape.off`: static shapes are registered while
    // the movie preloads, as upstream does, instead of on first draw. Same kind
    // of experiment switch, to tell whether a missing graphic comes from it.
    let lazy_shapes = !backend::render::marker_present("lazyshape.off");
    ruffle_core::set_lazy_shapes(lazy_shapes);
    if !lazy_shapes {
        log(b"shapes: lazyshape.off present -> shapes registered at preload\n\0");
    }
    // `sdmc:/switch/FlashNX/bitmapcache.off`: cacheAsBitmap ignored, every
    // object drawn directly. To tell whether a misplaced graphic comes from the
    // cached-bitmap path.
    let bitmap_cache = !backend::render::marker_present("bitmapcache.off");
    ruffle_core::set_bitmap_cache(bitmap_cache);
    if !bitmap_cache {
        log(b"render: bitmapcache.off present -> cacheAsBitmap ignored\n\0");
    }
    // `sdmc:/switch/FlashNX/as3prof.on`: time every ActionScript 3 function
    // the game runs (exclusive/inclusive ms, calls), printed as `as3prof:`
    // lines every 300 frames. A measurement switch, off by default.
    let as3prof = backend::render::marker_present("as3prof.on");
    ruffle_core::set_as3_profiler(as3prof);
    if as3prof {
        log(b"as3prof: as3prof.on present -> per-function AS3 timing ON\n\0");
    }

    log(b"ruffle_init: calling PlayerBuilder::build()\n\0");
    let player = builder.build();
    log(b"ruffle_init: PlayerBuilder::build() returned\n\0");
    // The pointer is off the stage until it is used, as a desktop mouse is
    // until it enters the window (`set_mouse_in_stage`, which Ruffle's desktop
    // and web frontends drive and which starts true). On the stage, Ruffle
    // walks the whole display tree for what is under it after every `update`:
    // Super Mario Bros. Crossover's level 2, played with the controller, spent
    // 29 % of its frames picking at (0, 0) (2026-10-24). The first move of the
    // cursor (stick, touch, gyro) or the first click puts it on the stage.
    // `sdmc:/switch/FlashNX/pointeridle.off`: on the stage from the start.
    let pointer_idle = !backend::render::marker_present("pointeridle.off");
    POINTER_IDLE.store(pointer_idle, core::sync::atomic::Ordering::Relaxed);
    POINTER_ON_STAGE.store(false, core::sync::atomic::Ordering::Relaxed);
    if pointer_idle {
        if let Ok(mut p) = player.lock() {
            p.set_mouse_in_stage(false);
        }
    } else {
        log(b"mouse: pointeridle.off present -> the pointer is on the stage from the start\n\0");
    }

    unsafe {
        STATE = Some(State {
            player,
            executor,
            cursor_x: VIEWPORT_W as f32 * 0.5,
            cursor_y: VIEWPORT_H as f32 * 0.5,
            cursor_stage_x: VIEWPORT_W as f32 * 0.5,
            cursor_stage_y: VIEWPORT_H as f32 * 0.5,
            cursor_clicked: false,
        });
    }
    0
}

/// Find the HTML container page of an HTML-wrapped game, inside its sidecar
/// tree, and return its bytes.
///
/// Flashpoint curates some games with `launchCommand` pointing at an
/// `index.html` (Disney minigames, Dragon City...). Extraction resolves the real
/// entry SWF out of that page, but the page ALSO holds the FlashVars the movie
/// needs, so we come back for it at play time. The tree mirrors the URL layout,
/// so the page sits at or above the entry SWF's own directory: for
/// `http://host/static/dragoncity/flash/DCLoader.swf` it is
/// `<game>.files/host/static/dragoncity/index.html`, one level up.
///
/// Reading it at PLAY time (rather than stashing it at download time) means
/// games already installed are covered too, with no re-download.
/// Returns the page bytes AND the URL of the directory holding it (with a
/// trailing `/`), which is the base relative FlashVars must resolve against.
fn container_html_for(
    sidecar_dir: &std::path::Path,
    movie_url: &str,
) -> Option<(std::vec::Vec<u8>, std::string::String)> {
    let rest = movie_url
        .strip_prefix("http://")
        .or_else(|| movie_url.strip_prefix("https://"))?;
    let rest = rest.split(['?', '#']).next()?;
    // Host + path segments, minus the entry SWF's own filename.
    let mut segs: std::vec::Vec<&str> = rest
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".." && *s != ".")
        .collect();
    let swf_name = segs.pop()?.to_ascii_lowercase(); // -> the SWF's directory
    // Walk up from the SWF's directory looking for the container page.
    for _ in 0..4 {
        let mut dir = sidecar_dir.to_path_buf();
        for s in &segs {
            dir.push(s);
        }
        let mut cand = dir.join("index.html");
        let mut bytes =
            crate::sources::gamezip::read_file_bounded(&cand.to_string_lossy(), 256 * 1024);
        // Not every page is an `index.html`: Flashpoint launches many games
        // through a page named after them (Alien Unlock 2's
        // `alien-unlock-2.html`, #140/#141), and that page carries the
        // FlashVars just the same. Take the page of this directory that embeds
        // the movie by name; another page beside it may embed something else.
        if bytes.is_none() {
            for name in crate::library::list_files_top(&dir.to_string_lossy()) {
                let lower = name.to_ascii_lowercase();
                if !(lower.ends_with(".html") || lower.ends_with(".htm")) {
                    continue;
                }
                let path = dir.join(&name);
                let Some(b) =
                    crate::sources::gamezip::read_file_bounded(&path.to_string_lossy(), 256 * 1024)
                else {
                    continue;
                };
                if std::string::String::from_utf8_lossy(&b).to_ascii_lowercase().contains(&swf_name) {
                    cand = path;
                    bytes = Some(b);
                    break;
                }
            }
        }
        if let Some(b) = bytes {
            let base = std::format!("http://{}/", segs.join("/"));
            log_str(&std::format!(
                "ruffle_init: container HTML = {} ({} bytes, base {})\n",
                cand.display(),
                b.len(),
                base
            ));
            return Some((b, base));
        }
        if segs.pop().is_none() {
            break;
        }
    }
    None
}


/// Per-game sidecar directory for a multi-file game's sibling SWFs:
/// `<game-dir>/<game-stem>.files`. E.g. `sdmc:/flashnx/Foo.swf` ->
/// `sdmc:/flashnx/Foo.files`. Falls back to a shared dir if the real path is
/// unknown (embedded fallback SWF). Per-game (not flat) so two games can each
/// ship their own `top.swf` without colliding. `pub(crate)` so the download
/// flow (library.rs) writes companions to the SAME dir the navigator reads.
pub(crate) fn sidecar_dir_for(real_path: Option<&str>) -> std::path::PathBuf {
    use std::path::PathBuf;
    match real_path {
        Some(p) => {
            let pb = PathBuf::from(p);
            let parent = pb
                .parent()
                .map(|x| x.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("sdmc:/flashnx"));
            let stem = pb.file_stem().and_then(|s| s.to_str()).unwrap_or("game");
            parent.join(std::format!("{}.files", stem))
        }
        None => PathBuf::from("sdmc:/flashnx/_shared.files"),
    }
}

/// Return the cached `(bytes, url)`, loading from disk on the first call
/// for the current cache slot. Subsequent calls (post-REDEMARRER) clone
/// the cached bytes without touching the SD — see `CACHED_SWF` docs for
/// why that matters. The cache is cleared by `ruffle_library_reset` so
/// back-to-library pick of a different game gets fresh bytes.
///
/// Returns None when no SWF candidate read succeeds at all; the caller
/// then falls back to the embedded red SWF.
fn ensure_swf_loaded() -> Option<(std::vec::Vec<u8>, std::string::String)> {
    if let Ok(g) = CACHED_SWF.lock() {
        if let Some(cached) = g.as_ref() {
            // The budget reset lives at the bottom of this function, on the
            // path that reads from the card — so REDEMARRER, which returns
            // here instead, never reset it. The counter is process-global, so
            // the restarted movie started already full and refused nearly
            // every bitmap: measured on Super Smash Flash 2, 5163 refusals,
            // 9 atlases instead of 84 and 852 bitmaps instead of 4947, which
            // is the extreme form of the missing-sprite report. Reset here too.
            ruffle_core::reset_bitmap_cache(cached.0.len() as u64);
            // ~15 MB clone — measured at ~30 ms on Switch CPU. Acceptable
            // overhead for the back-to-library use case; pause-menu
            // REDEMARRER still benefits from skipping the SD read.
            return Some(cached.clone());
        }
    }
    let (bytes, path) = find_and_load_swf_uncached()?;
    // Transparently unwrap 4399-style "loadBytes the real game" wrappers
    // (see `maybe_unwrap_embedded_game`). Done before caching so REDEMARRER /
    // back-to-library reuse the inner game bytes and skip re-parsing the shell.
    let bytes = match maybe_unwrap_embedded_game(&bytes) {
        Some(inner) => inner,
        None => bytes,
    };
    log_str(&std::format!(
        "ruffle_init: loaded {} bytes from {}\n",
        bytes.len(),
        path,
    ));
    // Size the decoded-bitmap budget against THIS movie and clear the previous
    // game's accounting. The counter is process-global, so without the reset a
    // second launch starts already "full" and refuses nearly every bitmap
    // (observed on Super Smash Flash 2: white sprites, varying run to run).
    ruffle_core::reset_bitmap_cache(bytes.len() as u64);
    // Ruffle's URL parser rejects "sdmc" as an IDN, so we synthesize an
    // http URL keyed by the basename. Stable across restarts → SharedObject
    // paths stay the same.
    let basename = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("movie.swf");
    // Host-pathed Flashpoint games ship a `<game>.swf.base` sidecar holding the
    // original launchCommand URL (e.g. http://static.nickjr.com/.../game.swf).
    // Use it as the movie URL so relative loads (configuration.xml, data/*.xml,
    // assets/**/*.swf) resolve to `<host>/<path>` — exactly the layout the
    // host-aware SidecarNavigator + the extracted `.files/<host>/<path>` tree
    // expect. Without it the SWF runs under the flat `flashforswitch.local`
    // base and every relative asset 404s (Super Brawl 2 stuck on a loader,
    // 2026-06-14). Falls back to the synthetic URL for direct/single-file games.
    let base_path = std::format!("{}.base", path);
    let url = crate::sources::gamezip::read_file_bounded(&base_path, 4096)
        .and_then(|b| std::string::String::from_utf8(b).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .unwrap_or_else(|| std::format!("http://flashforswitch.local/{}", basename));
    let url = local_address_for_site_lock(url, &bytes);
    log_str(&std::format!("ruffle_init: movie base url = {}\n", url));
    let entry = (bytes, url);
    // Skip the restart cache for very large SWFs. The cache holds a SECOND full
    // copy of the movie (Ruffle's SwfMovie already owns its own decompressed
    // copy) purely to make pause-menu REDEMARRER skip the SD re-read. For an
    // ordinary game (Mario 63 = 15 MB) that second copy is cheap and worth it,
    // but a bitmap-heavy giant like Sonic RPG Ep.10 (284 MB uncompressed) plus
    // its ~1.6 GB of decoded atlases already crowds the ~3.2 GB title heap;
    // holding the redundant 284 MB tips it into OOM mid-load. For these we drop
    // the cache and let REDEMARRER re-read from SD (the pre-cache behaviour, and
    // only a risk for this rare class of game). `read_swf_file_bounded` is now
    // pre-sized so that re-read is as OOM-safe as we can make it.
    const CACHE_MAX: usize = 100 * 1024 * 1024;
    if entry.0.len() <= CACHE_MAX {
        if let Ok(mut g) = CACHED_SWF.lock() {
            *g = Some(entry.clone());
        }
    } else {
        log_str(&std::format!(
            "ruffle_init: SWF is {} bytes (> {} MB), skipping restart cache to save heap\n",
            entry.0.len(),
            CACHE_MAX / (1024 * 1024),
        ));
    }
    Some(entry)
}

/// Games whose site lock also lets them run from the disk, known by their exact
/// file: (size on the card, uncompressed size declared in the SWF header).
///
/// Such a lock reads the movie's address (`_url`) and goes on only when it
/// starts with `file`, contains `localhost` or names the game's own site. The
/// Flash projector gives a game opened from the disk a `file:///` address, so
/// the lock passes there; our synthetic `http://flashforswitch.local/` address
/// does not, and neither does the page address ruffle.rs/demo gives a dropped
/// file. For these games only, `?localhost` goes on the end of the address:
/// the lock sees a local game, as in Flash, and nothing else moves, since Flash
/// and Ruffle leave the query out of a SharedObject's path (the saves stay
/// where they were) and out of relative loads (the navigator compares host and
/// path). Judged on Flash Player 32 (debug projector) with the game's own
/// check: served from `http://127.0.0.1` the stage never ends; from the disk,
/// or with `?localhost` on that same address, it ends.
const LOCAL_SITE_LOCKS: &[(usize, u32)] = &[
    // Reva's Adventure EX (EX.swf, #84): stage 9 ends only when `_url` starts
    // with "file", contains "localhost" or "www.mhhf.com". The check runs on
    // the one frame after the third boxer falls; failed, the stage never ends.
    // A later stage, on the same test, stops the game on a screen whose only
    // button goes back to the title (where the game also sends copies hosted
    // on the 17yy portal).
    (17_628_685, 28_435_282),
];

/// `url` with `?localhost` for a game of `LOCAL_SITE_LOCKS` that runs under the
/// synthetic address (no `.base`); `url` untouched for every other movie.
fn local_address_for_site_lock(url: std::string::String, swf: &[u8]) -> std::string::String {
    if !url.starts_with("http://flashforswitch.local/") {
        return url;
    }
    let Some(declared) = swf.get(4..8).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) else {
        return url;
    };
    if LOCAL_SITE_LOCKS
        .iter()
        .any(|&(size, full)| swf.len() == size && declared == full)
    {
        log_str("ruffle_init: this game's site lock accepts a local game: address marked localhost\n");
        return url + "?localhost";
    }
    url
}

/// Some Chinese game-portal SWFs are a tiny AS3 shell whose only job is to
/// `Loader.loadBytes()` the real game, which ships embedded as a
/// `DefineBinaryData` blob and is bound to a class name ending in
/// `…_gamefile` via `SymbolClass` (e.g. 4399's `prefor.System4399Manager`
/// wrapper, class `L4399Main_gamefile`).
///
/// Our AVM2 doesn't yet instantiate that loadBytes'd child's document class,
/// so the wrapper renders a frozen near-empty stage — observed on
/// `catmario.swf` (Cat Mario / Syobon Action): root advances thousands of
/// frames but only ~5 shapes ever register, giving the user a "red screen".
///
/// Detect that exact shape and transparently swap in the inner game SWF,
/// bypassing the loadBytes path entirely. Returns `Some(inner_bytes)` when an
/// embedded game SWF is found; `None` leaves ordinary SWFs untouched. The
/// `…gamefile` SymbolClass marker is specific enough that a normal standalone
/// game won't false-positive.
fn maybe_unwrap_embedded_game(bytes: &[u8]) -> Option<std::vec::Vec<u8>> {
    let buf = swf::decompress_swf(bytes).ok()?;
    let parsed = swf::parse_swf(&buf).ok()?;

    // 1. Find the character id that SymbolClass marks as the game payload.
    let mut game_id: Option<swf::CharacterId> = None;
    for tag in &parsed.tags {
        if let swf::Tag::SymbolClass(links) = tag {
            for link in links {
                if link
                    .class_name
                    .to_str_lossy(swf::UTF_8)
                    .to_ascii_lowercase()
                    .contains("gamefile")
                {
                    game_id = Some(link.id);
                }
            }
        }
    }
    let game_id = game_id?;

    // 2. Pull the matching DefineBinaryData and confirm it's itself an SWF
    //    (FWS uncompressed / CWS zlib / ZWS lzma).
    for tag in &parsed.tags {
        if let swf::Tag::DefineBinaryData(bin) = tag {
            let is_swf = bin.data.len() > 8
                && {
                    let sig = &bin.data[0..3];
                    sig == b"FWS" || sig == b"CWS" || sig == b"ZWS"
                };
            if bin.id == game_id && is_swf {
                log_str(&std::format!(
                    "unwrap: portal wrapper detected — loading embedded game directly (id={}, {} bytes)\n",
                    game_id,
                    bin.data.len(),
                ));
                return Some(bin.data.to_vec());
            }
        }
    }
    None
}

/// Read a SWF file into a `Vec`, bounded by `MAX`, using a chunked read loop.
/// NEVER use `std::fs::read` / `read_to_end` here: on Horizon the newlib glue
/// returns a spurious `OutOfMemory` on the single big read once the heap has
/// fragmented after a long play session. That is issues #62/#63: play one game
/// for a while, launch a DIFFERENT one (which clears `CACHED_SWF` and forces a
/// fresh disk read), this read failed -> `ensure_swf_loaded` returned `None` ->
/// the embedded red fallback SWF was shown. Same mitigation the cover / storage
/// / keymap loaders use (`covers::read_file_bounded` etc.).
///
/// We pre-size the buffer to the true on-disk length (via `seek`, since
/// `std::fs::metadata` is unreliable on Horizon — see gamezip.rs) so the chunked
/// read never grows the `Vec` by doubling; doubling up to hundreds of MB briefly
/// holds ~2x the final size and OOMs on a fragmented heap. That matters for the
/// rare pathologically large game: Sonic RPG Ep.10 is a 284 MB *uncompressed*
/// (FWS) SWF, which also drove the cap up from 64 MB to 320 MB. `try_reserve_exact`
/// fails gracefully (-> None -> caller logs) instead of aborting the process when
/// the heap can't satisfy the allocation. `MAX` still bounds a mistaken multi-GB
/// file (ordinary games are ~15 MB, e.g. Mario 63).
///
/// 1 GiB since #116: New Super Smash Flash is a 416 MB FWS SWF (v8, AS2). It ran
/// on the releases that read with `std::fs::read`, and every cap since (64 MB in
/// v1.5.1, 320 MB after) turned it away before Ruffle ever saw it: the red
/// fallback screen, reported as "doesn't boot anymore". Loading it costs about
/// twice its size at peak (this buffer, then Ruffle's own copy), which the ~2.3 GB
/// left once the renderer is up can hold. The reservation above is what guards
/// the heap; this cap is only there against a file that is not a game.
fn read_swf_file_bounded(path: &str) -> Option<std::vec::Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    const MAX: usize = 1024 * 1024 * 1024;
    let mut f = std::fs::File::open(path).ok()?;
    let mut data: std::vec::Vec<u8> = std::vec::Vec::new();
    // Pre-reserve the exact on-disk size so the read below never reallocates.
    // Reject oversize files up front; fall back to a growing read if `seek`
    // is somehow unavailable for this file.
    if let Ok(end) = f.seek(SeekFrom::End(0)) {
        let size = end as usize;
        // Said out loud: the caller can only report the file as unreadable, and
        // "unreadable" is how #116 hid a size cap for two releases.
        if size > MAX {
            log_str(&std::format!(
                "swf: {} is {} MB, over the {} MB cap\n",
                path,
                size / (1024 * 1024),
                MAX / (1024 * 1024),
            ));
            return None;
        }
        f.seek(SeekFrom::Start(0)).ok()?;
        if data.try_reserve_exact(size).is_err() {
            log_str(&std::format!(
                "swf: {} is {} MB and the heap cannot hold it in one block\n",
                path,
                size / (1024 * 1024),
            ));
            return None;
        }
    }
    let mut buf = [0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                if data.len() > MAX {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    Some(data)
}

/// Try the runtime override path (set by C++ via `ruffle_set_swf_path`)
/// first, then fall back to `SWF_CANDIDATES`. Returns the first file we
/// can successfully read.
/// Stage-scaling mode of the game we are ABOUT to launch, read from its
/// `<basename>.display` sidecar. Uses `OVERRIDE_SWF_PATH`, which C++ fills when
/// the user picks a game, because the player is built before the movie is read:
/// `LAST_SWF_REAL_PATH` and the keymap's active basename are both still empty at
/// that point. No override (candidate scan, forwarder without a path) → 0, the
/// letterboxed default.
/// Rotation of the game we are ABOUT to launch, read the same way and for the
/// same reason as `pending_display_mode`: the viewport has to be chosen before
/// the movie is read, and at that moment the keymap's active basename is still
/// empty. Reading it from the keymap instead silently gave 0 for every launch,
/// so neither the per-game value nor the global default was ever applied -- only
/// the live cycle in the pause menu worked.
fn pending_rotation() -> u8 {
    OVERRIDE_SWF_PATH
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .and_then(|p| p.rsplit(['/', '\\']).next().map(std::string::String::from))
        .map(|b| keymap::rotation_for(&b))
        .unwrap_or_else(crate::loc::default_rotation)
}

/// The zoom + framing the game was left with, from its `.prefs` (issue #101).
/// Same shape as `pending_rotation`: the basename is only known through the
/// override path at this point in the launch.
fn pending_zoom() -> (u16, i32, i32) {
    let base = OVERRIDE_SWF_PATH
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .and_then(|p| p.rsplit(['/', '\\']).next().map(std::string::String::from));
    match base {
        Some(b) => {
            let (ox, oy) = keymap::zoom_pan_for(&b);
            (keymap::zoom_for(&b), ox, oy)
        }
        None => (100, 0, 0),
    }
}

fn pending_display_mode() -> u8 {
    OVERRIDE_SWF_PATH
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .and_then(|p| p.rsplit(['/', '\\']).next().map(std::string::String::from))
        .map(|b| keymap::display_mode_for(&b))
        .unwrap_or(0)
}

fn find_and_load_swf_uncached() -> Option<(std::vec::Vec<u8>, std::string::String)> {
    // Snapshot the override path so we don't hold the lock across the
    // (slow) file read.
    let override_path: Option<std::string::String> = OVERRIDE_SWF_PATH
        .lock()
        .ok()
        .and_then(|g| g.clone());
    if let Some(path) = override_path {
        match read_swf_file_bounded(&path) {
            Some(bytes) => {
                log_str(&std::format!("scan: using override path {}\n", path));
                if let Ok(mut g) = LAST_SWF_REAL_PATH.lock() {
                    *g = Some(path.clone());
                }
                return Some((bytes, path));
            }
            None => {
                // TERMINAL. Falling through to the candidate list here meant the
                // user picked one game and another one BOOTED -- with its
                // controls, its saves and its sidecar tree, because
                // LAST_SWF_REAL_PATH binds all three -- while the library banked
                // the playtime against the game they actually chose, and
                // ruffle_init still returned 0 so nothing said a word. Most
                // reachable through the HOME forwarder, whose argv is accepted
                // without checking the file exists, and games really do get
                // deleted.
                log_str(&std::format!(
                    "scan: override path {} unreadable - refusing to substitute another game\n",
                    path,
                ));
                return None;
            }
        }
    }
    // Only when NO override was set: the app was opened without a chosen game.
    for path in SWF_CANDIDATES {
        match read_swf_file_bounded(path) {
            Some(bytes) => {
                if let Ok(mut g) = LAST_SWF_REAL_PATH.lock() {
                    *g = Some(std::string::String::from(*path));
                }
                return Some((bytes, std::string::String::from(*path)));
            }
            None => {
                log_str(&std::format!("scan: {} not found or unreadable\n", path));
            }
        }
    }
    None
}

#[no_mangle]
pub extern "C" fn ruffle_render_frame() {
    // Back-compat entry: fall back to 1/60 if the C++ side didn't measure
    // elapsed time itself. New main.cpp uses ruffle_render_frame_dt instead.
    render_frame_with_dt(FloatDuration::from_secs(1.0 / 60.0));
}

#[no_mangle]
pub extern "C" fn ruffle_render_frame_dt(dt_us: u64) {
    use core::sync::atomic::Ordering::Relaxed;
    let mut dt_ms = dt_us as f64 / 1000.0;
    if VSYNC_SNAP.load(Relaxed) && AB_REGIME.load(Relaxed) == 1 {
        dt_ms = snap_to_vsync(dt_ms);
    }
    render_frame_with_dt(FloatDuration::from_millis(dt_ms));
}

/// `dt` handed to the movie as whole display refreshes (`snap_to_vsync`). On
/// unless FlashNX finds `vsyncsnap.off`; in the profiling build, every other
/// 240-frame window (`ruffle_ab_regime`).
static VSYNC_SNAP: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);

/// A host frame lasts a whole number of display refreshes, give or take the
/// clock's jitter. Handed to the frame accumulator as it is, that jitter
/// decides, frame after frame, whether a 30 fps movie's frame is due on this
/// refresh or the next: Super Mario Bros. Crossover showed frames for 1
/// refresh then 3 instead of 2 and 2, a judder the FPS counter cannot see
/// (it counts frames, not when they reach the screen). Ruffle's own players
/// have it too (ruffle#22758: The Binding of Isaac, smooth only under an
/// external frame limiter). Within 1.5 ms of a whole number of refreshes, the
/// movie gets exactly that many; anything else (a real stall) goes through.
fn snap_to_vsync(dt_ms: f64) -> f64 {
    const VSYNC_MS: f64 = 1000.0 / 60.0;
    const TOLERANCE_MS: f64 = 1.5;
    let k = (dt_ms / VSYNC_MS).round();
    if (1.0..=6.0).contains(&k) && (dt_ms - k * VSYNC_MS).abs() < TOLERANCE_MS {
        k * VSYNC_MS
    } else {
        dt_ms
    }
}

/// How long each new movie frame stayed on screen, in display refreshes,
/// counted after every swap that showed one (main.cpp). A 30 fps movie should
/// show every frame for 2 refreshes; 1 and 3 mixed is judder, and frames run
/// two in one host frame (caught up) were never shown at all. Logged every
/// 600 frames, split by the profiling build's A/B windows.
struct Cadence {
    last_tick: u64,
    hist: [[u32; 6]; 2],
    caught: [u32; 2],
    frames: u32,
}

static CADENCE: std::sync::Mutex<Cadence> =
    std::sync::Mutex::new(Cadence { last_tick: 0, hist: [[0; 6]; 2], caught: [0; 2], frames: 0 });

#[no_mangle]
pub extern "C" fn ruffle_cadence_after_swap() {
    use core::sync::atomic::Ordering::Relaxed;
    let frames = ruffle_core::flashnx_gc_probe().0;
    if frames == 0 {
        return;
    }
    let now = unsafe { ruffle_tick_now() };
    let freq = unsafe { ruffle_tick_freq() }.max(1);
    let Ok(mut c) = CADENCE.lock() else { return };
    let w = AB_REGIME.load(Relaxed).min(1) as usize;
    let last = c.last_tick;
    c.last_tick = now;
    if last != 0 {
        let ms = now.saturating_sub(last) as f64 * 1000.0 / freq as f64;
        // Longer is a pause or a load, not a frame on screen.
        if ms < 200.0 {
            let k = ((ms / (1000.0 / 60.0)).round() as usize).clamp(1, 5);
            c.hist[w][k] += 1;
        }
    }
    if frames > 1 {
        c.caught[w] += frames - 1;
    }
    c.frames += frames;
    if c.frames >= 600 {
        let line = |w: usize, c: &Cadence| {
            std::format!(
                "1r={} 2r={} 3r={} 4r={} 5+r={} caught up {}",
                c.hist[w][1], c.hist[w][2], c.hist[w][3], c.hist[w][4], c.hist[w][5], c.caught[w]
            )
        };
        let snap = VSYNC_SNAP.load(Relaxed);
        if c.hist[0].iter().sum::<u32>() + c.caught[0] > 0 {
            log_str(&std::format!(
                "cadence: last {} frames shown for N refreshes | snapped: {} | raw dt: {}\n",
                c.frames,
                line(1, &c),
                line(0, &c)
            ));
        } else {
            log_str(&std::format!(
                "cadence: last {} frames shown for N refreshes ({}): {}\n",
                c.frames,
                if snap { "snapped" } else { "raw dt" },
                line(1, &c)
            ));
        }
        c.hist = [[0; 6]; 2];
        c.caught = [0; 2];
        c.frames = 0;
    }
}

/// How long one SWF frame lasts, in microseconds, clamped to a sane band.
///
/// The touch path (#87) uses it to hold a tap's click back until the movie has
/// actually run a frame with the new cursor position: at 24 fps under a 60 Hz
/// host loop, "one host frame later" is not enough — most host frames run no
/// SWF frame at all. Clamped so a movie declaring an absurd frame rate can't
/// make taps feel broken either way.
#[no_mangle]
pub extern "C" fn ruffle_frame_interval_us() -> u64 {
    const DEFAULT: u64 = 33_333;
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return DEFAULT,
        }
    };
    let fps = match state.player.lock() {
        Ok(p) => p.frame_rate(),
        Err(_) => return DEFAULT,
    };
    if fps <= 0.0 || !fps.is_finite() {
        return DEFAULT;
    }
    ((1_000_000.0 / fps) as u64).clamp(16_000, 60_000)
}

/// Two levels of the display list, one line each: what is on stage, where, and
/// whether it is visible. Printed once a few seconds into a game, so a "black
/// screen" report carries the answer with it.
#[no_mangle]
pub extern "C" fn ruffle_dump_stage_children() {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    if let Ok(mut p) = state.player.lock() {
        log_str("---- stage ----\n");
        p.dump_stage_children();
    }
}

/// Every AVM1 variable the movie holds, two levels deep.
///
/// A stuck level is a condition that never becomes true, and the terms of that
/// condition are ordinary variables. Printing them is the difference between
/// guessing and reading: on a game that would not finish its ninth stage, the
/// clear check was `enemy.hp <= 0 && enemy2.hp <= 0 && enemy3.hp <= 0`, and in
/// SWF 8 an `undefined` term makes that false for ever.
#[no_mangle]
pub extern "C" fn ruffle_dump_root_vars() {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    if let Ok(mut p) = state.player.lock() {
        p.dump_root_vars();
    }
}

/// Regime of the profiling build's in-session A/B (cpp/src/main.cpp, 240-frame
/// windows): 1 = the optimizations under test on, 0 = off. Printed as `ab=` on
/// the SLOW line, and stamped on every profiler sample. Never changes in any
/// other build, where those optimizations keep their defaults.
pub(crate) static AB_REGIME: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);

/// Profiling build only: the hook of its in-session A/B. main.cpp calls it
/// every frame with the regime of the current 240-frame window, and the sampler
/// stamps each sample with it, so one session gives both the gain and where the
/// time went (`scripts/prof_report.py --regime`). Put here whatever should
/// differ between the two windows; empty, both windows run the same code.
///
/// What it has switched: the libdrm BO cache's limits and slack (kept,
/// `flashnx_boc_set_limits`), and a child-name filter and a mouse-pick bounds
/// map in our Ruffle (dropped, see patches/README.md), all 2026-09-24.
#[no_mangle]
pub extern "C" fn ruffle_ab_regime(regime: i32) {
    use core::sync::atomic::Ordering::Relaxed;
    AB_REGIME.store((regime != 0) as u64, Relaxed);
    // 2026-12-01: a shape's draws written to the arenas in one region and one
    // map each (`set_batch_upload`) make the call in window 0 (3D Mario
    // Racing). Measured before with this switch: fills of one convex polygon
    // of 3 or 4 corners cut without Lyon (`set_simple_fills_direct`, render
    // 18.1 -> 15.0 ms on 3D Mario Racing), drawTriangles' uvtData
    // (`set_triangles_uvt`, render 6.7 / 6.5 ms on Police Car Drift: free),
    // the copies of callees with calls, script globals or properties by name,
    // or of 41 to 64 ops (`set_jit_inline_wide`, #139),
    // off-screen sprites left out whole (`set_leaf_cull`, -0.6 ms of render
    // on Happy Wheels), the callee's flags read once (`set_jit_call_meta`,
    // nothing measurable, taken out), small callees copied into
    // their callers (`set_jit_ab`, -2.1 ms on Happy Wheels), off-screen
    // sprite drawings left out (`set_sprite_cull`, render 15.9 -> 6.8 ms),
    // typed ints in the JIT (nothing on Happy Wheels), the JIT's stack
    // cache, the collector's longer sleep on small heaps
    // (`set_gc_small_pacing`, -2 ms a frame on Happy Wheels), AVM1 pushes
    // decoded without their Vec (`set_avm1_fast_push`, -10 % on an AS2 game),
    // the AVM2 JIT (`set_jit`, -17.5 ms a frame on Fireboy 2), direct calls
    // between compiled methods (`set_jit_direct_calls`, -3.3 ms), the cheaper
    // call path (`set_fast_calls`, -2.8 ms), the shape draws written in one
    // region (`set_batch_upload`, kept on).
    //
    // 2026-12-12: the movie's dt snapped to whole display refreshes in window
    // 1 (`snap_to_vsync`, read straight from `AB_REGIME`), raw in window 0;
    // the `cadence:` line shows both.
    backend::render::set_batch_upload(true);
    // Only this build calls here: keep the JIT's op address map, written to
    // the card when the game ends (`ruffle_shutdown`), so the profile can
    // name the ops behind its samples in compiled code.
    ruffle_core::set_jit_map(true);
}

/// Hide `us` microseconds of wall clock from the movie (#87).
///
/// Frames only advance on the `dt` we hand to `tick()`, but `getTimer()` reads
/// the real clock, so every interval where we stop ticking — pause menu,
/// in-game keyboard, HOME menu — comes back as a jump for any game that drives
/// its simulation from `getTimer()` deltas. The C++ side measures the gap and
/// hands it here, so the resumed frame sees the clock it left off on.
#[no_mangle]
pub extern "C" fn ruffle_skip_paused_time(us: u64) {
    if us == 0 {
        return;
    }
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    // The FPS counter's window has to be dropped for the same reason and at the
    // same moment (#111): every resume path in main.cpp funnels through here, so
    // this is the one place that knows a stretch of wall clock went by with no
    // frames in it. Left open, the first window after a menu would divide the
    // frames of half a second by the length of the whole pause.
    crate::backend::render::fps_window_reset();
    // And the telemetry window, for the same reason but a worse consequence: a
    // bug report keeps the SLOWEST heartbeat of the session, so a window that
    // straddles a HOME-menu press would latch a fabricated frame rate as the
    // headline number of every report filed afterwards.
    crate::backend::render::heartbeat_window_reset();
    // And OVERCLOCK: AUTO's, which would read the pause as a game at 0x speed
    // and raise the clock for it.
    crate::clock_auto::window_reset();
    if let Ok(mut p) = state.player.lock() {
        p.skip_paused_time(core::time::Duration::from_micros(us));
    }
}

/// AVM1 name of an action code, for the instr build's hot-action dump.
#[cfg(feature = "instr")]
fn avm1_op_name(op: usize) -> &'static str {
    match op {
        0x00 => "End", 0x04 => "NextFrame", 0x05 => "PrevFrame", 0x06 => "Play", 0x07 => "Stop",
        0x0A => "Add", 0x0B => "Subtract", 0x0C => "Multiply", 0x0D => "Divide", 0x0E => "Equals",
        0x0F => "Less", 0x10 => "And", 0x11 => "Or", 0x12 => "Not", 0x13 => "StringEquals",
        0x14 => "StringLength", 0x15 => "StringExtract", 0x17 => "Pop", 0x18 => "ToInteger",
        0x1C => "GetVariable", 0x1D => "SetVariable", 0x20 => "SetTarget2", 0x21 => "StringAdd",
        0x22 => "GetProperty", 0x23 => "SetProperty", 0x24 => "CloneSprite", 0x25 => "RemoveSprite",
        0x26 => "Trace", 0x2A => "Throw", 0x2B => "CastOp", 0x30 => "RandomNumber", 0x34 => "GetTime",
        0x3A => "Delete", 0x3B => "Delete2", 0x3C => "DefineLocal", 0x3D => "CallFunction",
        0x3E => "Return", 0x3F => "Modulo", 0x40 => "NewObject", 0x41 => "DefineLocal2",
        0x42 => "InitArray", 0x43 => "InitObject", 0x44 => "TypeOf", 0x45 => "TargetPath",
        0x46 => "Enumerate", 0x47 => "Add2", 0x48 => "Less2", 0x49 => "Equals2", 0x4A => "ToNumber",
        0x4B => "ToString", 0x4C => "PushDuplicate", 0x4D => "StackSwap", 0x4E => "GetMember",
        0x4F => "SetMember", 0x50 => "Increment", 0x51 => "Decrement", 0x52 => "CallMethod",
        0x53 => "NewMethod", 0x54 => "InstanceOf", 0x55 => "Enumerate2", 0x60 => "BitAnd",
        0x61 => "BitOr", 0x62 => "BitXor", 0x63 => "BitLShift", 0x64 => "BitRShift",
        0x65 => "BitURShift", 0x66 => "StrictEquals", 0x67 => "Greater", 0x68 => "StringGreater",
        0x69 => "Extends", 0x81 => "GotoFrame", 0x83 => "GetUrl", 0x87 => "StoreRegister",
        0x88 => "ConstantPool", 0x8B => "SetTarget", 0x8C => "GotoLabel", 0x8E => "DefineFunction2",
        0x8F => "Try", 0x94 => "With", 0x96 => "Push", 0x99 => "Jump", 0x9A => "GetUrl2",
        0x9B => "DefineFunction", 0x9D => "If", 0x9E => "Call", 0x9F => "GotoFrame2",
        _ => "?",
    }
}

/// instr build only (2026-09-23): every 240 frames, the AVM1 actions that cost
/// the most EXCLUSIVE time since the last dump (a called function's body is
/// charged to its own actions, not to the call), and what child-by-name lookups
/// cost. Answers where the ~860 ns an action goes, which nothing had measured.
/// It is what found the clip-reference cache (Push and GetMember rebuilding a
/// path string per clip), and where to look for the next lever.
#[cfg(feature = "instr")]
fn dump_avm1_hot_ops() {
    thread_local! {
        static PREV: core::cell::RefCell<([u64; 256], [u64; 256], (u64, u64, u64))> =
            const { core::cell::RefCell::new(([0; 256], [0; 256], (0, 0, 0))) };
        static PREV_GOTO: core::cell::Cell<[u64; 7]> = const { core::cell::Cell::new([0; 7]) };
    }
    let (ticks, counts) = ruffle_core::flashnx_avm1_ops();
    let gn = ruffle_core::flashnx_getname_probe();
    let named = ruffle_core::flashnx_avm1_named_take(15);
    let goto = ruffle_core::flashnx_goto_probe();
    let freq = unsafe { ruffle_tick_freq() }.max(1);
    let us = |t: u64| t.saturating_mul(1_000_000) / freq;
    PREV.with(|prev| {
        let mut prev = prev.borrow_mut();
        let mut rows: std::vec::Vec<(u64, u64, usize)> = (0..256)
            .map(|i| (ticks[i].wrapping_sub(prev.0[i]), counts[i].wrapping_sub(prev.1[i]), i))
            .filter(|r| r.1 > 0)
            .collect();
        let total: u64 = rows.iter().map(|r| r.0).sum();
        let actions: u64 = rows.iter().map(|r| r.1).sum();
        rows.sort_by(|a, b| b.0.cmp(&a.0));
        let mut out = std::format!(
            "avm1ops: last 240 frames, mcref={}, {} actions, {} us exclusive\n",
            if ruffle_core::flashnx_mcref_probe().0 { "on" } else { "off" },
            actions, us(total),
        );
        for &(t, c, i) in rows.iter().take(15) {
            out.push_str(&std::format!(
                "avm1op 0x{:02X} {:<15} n={:<8} us={:<8} ns/op={:<6} share={}%\n",
                i, avm1_op_name(i), c, us(t),
                t.saturating_mul(1_000_000_000) / freq / c.max(1),
                t.saturating_mul(100) / total.max(1),
            ));
        }
        let (calls, scanned, gt) =
            (gn.0.wrapping_sub(prev.2.0), gn.1.wrapping_sub(prev.2.1), gn.2.wrapping_sub(prev.2.2));
        out.push_str(&std::format!(
            "getname: calls={} scanned={} avg={} us={} ns/call={}\n",
            calls, scanned, scanned / calls.max(1), us(gt),
            gt.saturating_mul(1_000_000_000) / freq / calls.max(1),
        ));
        // Issue #109 (2026-10-15): which methods and properties those are,
        // and what timeline gotos cost (Madness redresses every character
        // with ~40 gotoAndStop a frame).
        for (tag, rows) in ["call", "get"].iter().zip(named.iter()) {
            for (name, [n, t, clip]) in rows {
                out.push_str(&std::format!(
                    "avm1{} {:<22} n={:<8} us={:<8} ns/op={:<6} on_clip={}\n",
                    tag, name, n, us(*t),
                    t.saturating_mul(1_000_000_000) / freq / n.max(&1),
                    clip,
                ));
            }
        }
        let pg = PREV_GOTO.with(|p| p.replace(goto));
        let d: std::vec::Vec<u64> = (0..7).map(|i| goto[i].wrapping_sub(pg[i])).collect();
        out.push_str(&std::format!(
            "gotos: runs={} implicit={} rewinds={} frames={} places={} us={} ns/run={} inner_us={}\n",
            d[0], d[5], d[1], d[2], d[3], us(d[4]),
            d[4].saturating_mul(1_000_000_000) / freq / d[0].max(1),
            us(d[6]),
        ));
        log_str(&out);
        prev.0 = ticks;
        prev.1 = counts;
        prev.2 = gn;
    });
}

fn render_frame_with_dt(dt: FloatDuration) {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };

    let mut player = match state.player.lock() {
        Ok(p) => p,
        Err(_) => return,
    };
    // The pointer leaves the stage again after POINTER_IDLE_S without a move
    // or a click (see `ruffle_init`), silently: no MOUSE_LEAVE, which some
    // games pause on; what it hovers stays hovered. A nudge of the stick or a
    // touch had put it back for the rest of the game, and the search for what
    // is under it with it (Super Mario Bros. Crossover's level 2: 12 % of its
    // frames again, 2026-10-24). Never while a button is held.
    if POINTER_ON_STAGE.load(core::sync::atomic::Ordering::Relaxed) && !state.cursor_clicked {
        let now = unsafe { ruffle_tick_now() };
        let idle = now.wrapping_sub(POINTER_LAST_USE.load(core::sync::atomic::Ordering::Relaxed));
        if idle > POINTER_IDLE_S * unsafe { ruffle_tick_freq() } {
            player.set_mouse_in_stage(false);
            POINTER_ON_STAGE.store(false, core::sync::atomic::Ordering::Relaxed);
        }
    }
    // Profile tick (AVM1 advance + game logic + filter cache) vs render
    // (our backend dispatch: shape/bitmap/gradient draws to GL) so the
    // heartbeat in render.rs can show the breakdown — tells us whether
    // CPU (AVM) or GPU (draws) is the perf bottleneck in any given scene.
    // Play the container's half of the ExternalInterface dialogue, outside any
    // call from the movie (#100).
    let pending: std::vec::Vec<(std::string::String, Option<std::string::String>)> =
        match EI_PENDING.lock() {
            Ok(mut q) if !q.is_empty() => q.drain(..).collect(),
            _ => std::vec::Vec::new(),
        };
    for (name, arg) in pending {
        log_str(&std::format!(
            "EI container -> movie: {}({})\n",
            name,
            arg.as_deref().unwrap_or(""),
        ));
        let args: std::vec::Vec<ExtValue> = match arg {
            Some(a) => std::vec![ExtValue::String(a)],
            None => std::vec::Vec::new(),
        };
        player.call_internal_interface(&name, args);
    }
    // The page's answers to the `javascript:` URLs that ask it to set a
    // variable of the movie (#157), between two frames, as a browser's
    // JavaScript does.
    for (path, value) in backend::navigator::take_page_set_variables() {
        let done = player.set_avm1_variable(&path, &value);
        log_str(&std::format!(
            "page: SetVariable('{}', \"{}\") {}\n",
            path,
            value,
            if done { "set" } else { "not set (no AS2 root)" }
        ));
    }
    use std::sync::atomic::Ordering;
    #[cfg(feature = "instr")]
    {
        static DUMP_N: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
        if DUMP_N.fetch_add(1, Ordering::Relaxed) % 240 == 239 {
            dump_avm1_hot_ops();
        }
    }
    let t0 = unsafe { ruffle_tick_now() };
    player.tick(dt);
    let t1 = unsafe { ruffle_tick_now() };
    // A script held inside this tick (the pause opened in it, the console
    // suspending FlashNX under it: `script_hook`) is out of getTimer() and of
    // the timeout. Out of the frame's measures too, or the FPS counter, the
    // heartbeat a bug report keeps and OVERCLOCK: AUTO would read a frame
    // spent a minute in the HOME menu as a game at 0 fps.
    let held_reset = || {
        let held = HELD_FRAME_TICKS.swap(0, Ordering::Relaxed);
        if held > 0 {
            crate::backend::render::fps_window_reset();
            crate::backend::render::heartbeat_window_reset();
            crate::clock_auto::window_reset();
        }
        held
    };
    let held_tick = held_reset();
    // FPS counter (#111). Sampled here because this is the one place that holds
    // both halves of the answer: the tick that just ran, and the movie's own
    // declared rate. Sampled whether the counter is shown or not (a few relaxed
    // atomics a frame): the pause's speed chip reads it too, and the game a
    // player pauses to ask "why is this slow" is rarely one with the counter on.
    //
    // `flashnx_gc_probe().0` is how many SWF frames `Player::tick` actually
    // advanced -- the counter already published for the SLOW line. NOT the
    // frames we drew: those two agree only once a frame costs more than its
    // nominal duration, and counting ours would print "60 / 30" for a 30 fps
    // game keeping up perfectly under a 60 Hz host loop.
    //
    // `frame_rate()` is the same value the "Loaded SWF version ... @ N FPS" line
    // prints, re-read every frame rather than cached at load: AS3 can move it
    // with `Stage.frameRate`, and a counter measuring against a rate the movie
    // has stopped asking for would be quietly wrong.
    {
        let (swf_frames, _, _, _) = ruffle_core::flashnx_gc_probe();
        let nominal_x10 = (player.frame_rate() * 10.0) as u32;
        backend::render::fps_sample(
            swf_frames,
            nominal_x10,
            t1,
            ruffle_core::flashnx_frame_accumulator_us(),
        );
    }
    // Where the root timeline actually IS, once a second.
    //
    // A game that has gone quiet looks the same from the outside whatever the
    // reason: the frame counter keeps running, the scene keeps being drawn, and
    // the heartbeat's `tick` merely reads near zero. This says whether the root
    // is PARKED on a frame (a preloader waiting on something that will never
    // arrive, a menu with no script) or still advancing while its content does
    // nothing, which are different bugs with different owners. Costs one
    // `mutate_with` a second.
    {
        static LAST: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
        let n = LAST.fetch_add(1, Ordering::Relaxed);
        if n % 60 == 0 {
            let (cur, total) = player.mutate_with_update_context(|context| {
                let root = context.stage.root_clip();
                match root.and_then(|r| r.as_movie_clip()) {
                    Some(mc) => (mc.current_frame() as i32, mc.frames_loaded()),
                    None => (0, 0),
                }
            });
            log_str(&std::format!("root: frame {}/{}\n", cur, total));
        }
    }
    player.render();
    let t2 = unsafe { ruffle_tick_now() };
    // The render handlers run scripts too (`Event.RENDER`).
    let held_render = held_reset();
    let tick_dt = t1.saturating_sub(t0).saturating_sub(held_tick);
    let render_dt = t2.saturating_sub(t1).saturating_sub(held_render);
    TICK_TICKS_ACCUM.fetch_add(tick_dt, Ordering::Relaxed);
    RENDER_TICKS_ACCUM.fetch_add(render_dt, Ordering::Relaxed);
    TICK_TICKS_MAX.fetch_max(tick_dt, Ordering::Relaxed);
    RENDER_TICKS_MAX.fetch_max(render_dt, Ordering::Relaxed);
    // OVERCLOCK: a long frame raised for itself comes down, out of the
    // window; AUTO decides on the same two halves of the frame.
    clock_auto::burst_end();
    clock_auto::sample(t1, tick_dt, render_dt, player.frame_rate());

    // Slow-frame detector. A frame whose wall time (tick + render) blows the
    // FPS budget gets a one-line breakdown of what it did, so an FPS spike can
    // be attributed to its cause (offscreen filter passes, bitmap uploads,
    // shape tessellation, draw count, …) instead of being averaged away by the
    // 60-frame heartbeat. Fires only above threshold, so it stays silent during
    // smooth play and never floods nxlink — but catches every spike. 22 ms ≈
    // below 45 fps (a 60 fps frame is 16.7 ms).
    const SLOW_FRAME_US: u64 = 22_000;
    let tick_freq = unsafe { ruffle_tick_freq() };
    let slow_frame = if tick_freq > 0 {
        let total_us = (tick_dt.saturating_add(render_dt))
            .saturating_mul(1_000_000)
            / tick_freq;
        if total_us > SLOW_FRAME_US {
            let tick_us = (tick_dt.saturating_mul(1_000_000)) / tick_freq;
            let render_us = (render_dt.saturating_mul(1_000_000)) / tick_freq;
            Some((total_us, tick_us, render_us))
        } else {
            None
        }
    } else {
        None
    };

    // Overlay the cursor crosshair on top of whatever Ruffle drew. We pull
    // a `&mut SwitchRenderBackend` out of the Player by downcasting the
    // trait object — `RenderBackend: Any` so this is just a vtable check.
    // The per-game "show cursor" toggle (keymap) only hides this VISUAL — mouse
    // moves/clicks were already dispatched above, so pointer input still works.
    let cx = state.cursor_x;
    let cy = state.cursor_y;
    let clicked = state.cursor_clicked;
    let show_cursor = keymap::show_cursor();
    let renderer = player.renderer_mut();
    if let Some(backend) =
        <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer)
    {
        if let Some((total_us, tick_us, render_us)) = slow_frame {
            backend.log_slow_frame(total_us, tick_us, render_us);
        }
        // The game runs: the picture a pause kept is of no further use, nor
        // the one the busy spinner turned over (`busy_frame`).
        backend.pause_snapshot_release();
        BUSY_SHOWN.store(false, core::sync::atomic::Ordering::Relaxed);
        if let Some(asked) = load_failed() {
            backend.draw_load_failed(&asked);
        }
        let stick_cursor = stick_cursor_on();
        if show_cursor || stick_cursor {
            backend.draw_cursor_overlay(cx, cy, clicked, stick_cursor);
        }
        // After the pointer, so the two never argue over the same pixels if a
        // player parks the crosshair in the corner: the number wins, because it
        // is the thing being read.
        if backend::render::fps_counter_on() {
            backend.draw_fps_overlay(false);
        }
    }

    // Drive any loader futures the SidecarNavigator spawned this frame
    // (multi-file games: loadMovie / GetURL-into-_levelN). This MUST run with
    // the player lock released — the futures re-lock the player to install the
    // loaded movie, so pumping them under our own guard would deadlock.
    drop(player);
    // Release any fetch failure whose pretend round-trip has elapsed (#76),
    // BEFORE running the executor so it resolves in this same pass instead of
    // waiting another frame. The executor is `run_until_stalled`, which is why
    // the delay can't be built from a self-waking future — see
    // `backend::navigator::wake_due_failures`.
    crate::backend::navigator::wake_due_failures();
    // One load at a time, and none after a `-` the watch thread saw: the
    // loop then opens the pause, and the rest loads once it is closed. Dragon
    // City loads some thirty files in a row here, and the whole time `-` did
    // nothing (2026-10-15).
    extern "C" {
        fn flashnx_minus_pending() -> c_int;
    }
    // Past a second of loading, the busy spinner turns between two loads, as
    // over a frame that computes (`busy_frame`): the player is not locked
    // here, and the cursor stood still the whole time (Dragon City, some
    // thirty files in a row, 2026-10-25). One big file has no point to turn
    // it in, and the spinner waits for it.
    let drain_t0 = unsafe { ruffle_tick_now() };
    let busy_after = unsafe { ruffle_tick_freq() } * BUSY_AFTER_MS / 1000;
    let player_ref = state.player.clone();
    let mut spun = false;
    state.executor.run_until(|| {
        if unsafe { flashnx_minus_pending() } != 0 {
            return true;
        }
        if unsafe { ruffle_tick_now() }.saturating_sub(drain_t0) >= busy_after {
            if let Ok(mut p) = player_ref.try_lock() {
                busy_frame(p.renderer_mut());
                spun = true;
            }
        }
        false
    });
    // The loop shows what the screen buffer holds once this returns: the
    // finished frame alone, not a last turn of the spinner.
    if spun && BUSY_SHOWN.load(core::sync::atomic::Ordering::Relaxed) {
        if let Ok(mut p) = player_ref.try_lock() {
            if let Some(backend) =
                <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(p.renderer_mut())
            {
                backend.clear_ui_transform();
                backend.frozen_frame_begin();
            }
        }
    }
}

/// Redraw the current Player state WITHOUT advancing AVM/animation by a
/// time step — used while the pause modal is open so the frame behind the
/// modal stays frozen but doesn't go black (the back buffer would otherwise
/// be stale after a swap). Also redraws the cursor overlay so input still
/// visually responds while paused.
///
/// This one draws the game every frame, for the pages that change it live:
/// ÉCRAN previews each setting on it, the framing mode moves it.
#[no_mangle]
pub extern "C" fn ruffle_redraw_paused() {
    redraw_paused(false);
}

/// The same, for the pages of the pause that change nothing in the picture:
/// the main panel, TOUCHES et curseur and the closing slide. The game is drawn
/// once, kept, and put back every frame after (`pause_snapshot_*`). Every
/// paused frame used to cost a whole game render, so a heavy game paused as
/// slowly as it ran: Dragon City's pause at 6.7 fps (2026-10-14).
#[no_mangle]
pub extern "C" fn ruffle_redraw_paused_frozen() {
    redraw_paused(true);
}

/// Set when the kept picture may no longer be the game's: a fresh pause
/// (`ruffle_pause_opened`), or a page that draws the game live, whose changes
/// the next kept picture has to show.
static PAUSE_SNAP_STALE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

fn redraw_paused(freeze: bool) {
    use std::sync::atomic::Ordering::Relaxed;
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    let mut player = match state.player.lock() {
        Ok(p) => p,
        Err(_) => return,
    };
    let t0 = unsafe { ruffle_tick_now() };
    let stale = !freeze || PAUSE_SNAP_STALE.swap(false, Relaxed);
    if !freeze {
        PAUSE_SNAP_STALE.store(true, Relaxed);
    }
    let mut kept = false;
    if !stale {
        if let Some(backend) =
            <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(player.renderer_mut())
        {
            kept = backend.pause_snapshot_present();
        }
    }
    if !kept {
        player.render();
        if freeze {
            if let Some(backend) =
                <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(player.renderer_mut())
            {
                backend.pause_snapshot_capture();
            }
        }
    }
    pause_stats_note(t0, unsafe { ruffle_tick_now() }, kept);
    let cx = state.cursor_x;
    let cy = state.cursor_y;
    let clicked = state.cursor_clicked;
    let show_cursor = keymap::show_cursor();
    // The counter, but NOT while the framing mode owns the screen (issue #101).
    // What is being judged there is the picture itself -- `draw_zoom_overlay`
    // says in so many words that nothing is laid over it but its own two lines
    // -- and a counter in the corner is one more thing between the player and
    // the framing. On a turned picture the two boxes would also overlap
    // outright, the legend being centred on a 720-wide viewport.
    let framing = ZOOM_SNAPSHOT.lock().map(|s| s.is_some()).unwrap_or(false);
    let show_fps = !framing && backend::render::fps_counter_on();
    let renderer = player.renderer_mut();
    if let Some(backend) =
        <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer)
    {
        // No "could not be read" card here: this redraw is what is behind the
        // pause, and the card asks for exactly that (Minus). Under the panel
        // the two were half-visible dialogs, the card's alert and the start of
        // every line covered; the Quitter row's help says how to leave.
        //
        // Nor the pointer while framing, for the same reason as the counter: a
        // white cross on the picture whose framing is being judged.
        let stick_cursor = stick_cursor_on();
        if (show_cursor || stick_cursor) && !framing {
            backend.draw_cursor_overlay(cx, cy, clicked, stick_cursor);
        }
        // The reading freezes with the picture, which is right: no frame is
        // being run, so there is no new speed to report. It is also what gives
        // the ECRAN row its preview -- press A and the corner changes on this
        // game's own frame.
        if show_fps {
            backend.draw_fps_overlay(true);
        }
    }
}

/// Player 1 on a lone Joy-Con has switched its stick to the cursor (issue
/// #128, the stick's click in `main.cpp`): the cursor is drawn then, in gold,
/// even with the pointer hidden, so the stick's mode shows on screen.
static STICK_CURSOR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[no_mangle]
pub extern "C" fn ruffle_set_stick_cursor(on: c_int) {
    STICK_CURSOR.store(on != 0, std::sync::atomic::Ordering::Relaxed);
}

fn stick_cursor_on() -> bool {
    STICK_CURSOR.load(std::sync::atomic::Ordering::Relaxed)
}

/// The pause's own frame rate, which no other line gives: a paused frame runs
/// no tick, so the heartbeat reads `tick=0ms render=0ms`, and a kept picture
/// skips `submit_frame`, so no heartbeat fires at all. One line every 60
/// paused frames: the frame period (redraw to redraw, so the panel and the
/// swap are in it), how many of them drew the game, and what the redraw cost.
fn pause_stats_note(t0: u64, t1: u64, kept: bool) {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static LAST: AtomicU64 = AtomicU64::new(0);
    static N: AtomicU64 = AtomicU64::new(0);
    static PERIOD_SUM: AtomicU64 = AtomicU64::new(0);
    static PERIOD_MAX: AtomicU64 = AtomicU64::new(0);
    static DRAW_SUM: AtomicU64 = AtomicU64::new(0);
    static KEPT: AtomicU64 = AtomicU64::new(0);
    let freq = unsafe { ruffle_tick_freq() };
    if freq == 0 {
        return;
    }
    let last = LAST.swap(t0, Relaxed);
    let period = t0.saturating_sub(last);
    // The first paused frame, or the first after the game ran again: no
    // period to measure (a second without a paused frame means it ran).
    if last == 0 || period > freq {
        return;
    }
    let n = N.fetch_add(1, Relaxed) + 1;
    PERIOD_SUM.fetch_add(period, Relaxed);
    PERIOD_MAX.fetch_max(period, Relaxed);
    DRAW_SUM.fetch_add(t1.saturating_sub(t0), Relaxed);
    KEPT.fetch_add(kept as u64, Relaxed);
    if n < 60 {
        return;
    }
    let us = |t: u64| t.saturating_mul(1_000_000) / freq;
    let period_us = us(PERIOD_SUM.swap(0, Relaxed)) / n;
    let max_us = us(PERIOD_MAX.swap(0, Relaxed));
    let draw_us = us(DRAW_SUM.swap(0, Relaxed)) / n;
    let kept_n = KEPT.swap(0, Relaxed);
    N.store(0, Relaxed);
    let fps_x10 = if period_us > 0 { 10_000_000 / period_us } else { 0 };
    log_str(&std::format!(
        "pause: {} frames at {}.{} fps (frame {}.{} ms, worst {}.{} ms), game drawn {} times, picture kept {}, redraw {}.{} ms\n",
        n,
        fps_x10 / 10,
        fps_x10 % 10,
        period_us / 1000,
        (period_us % 1000) / 100,
        max_us / 1000,
        (max_us % 1000) / 100,
        n - kept_n,
        kept_n,
        draw_us / 1000,
        (draw_us % 1000) / 100,
    ));
}

/// What the pause opened inside a computing frame was left with, for the loop
/// once that frame ends (`ruffle_take_frozen_request`): 0 Resume or nothing,
/// 1 Quit, 2 Restart. Set, every script still running in the frame stops.
static FROZEN_REQUEST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[no_mangle]
pub extern "C" fn ruffle_take_frozen_request() -> c_int {
    FROZEN_REQUEST.swap(0, std::sync::atomic::Ordering::Relaxed) as c_int
}

/// The script hook comes every 2 000 AVM1 actions or 10 000 AVM2 ops, well
/// under a millisecond apart. Two calls a second apart had something else in
/// between: the console suspending FlashNX (HOME menu, sleep), which the watch
/// thread counts (`flashnx_take_suspended_ticks`), or one long native call.
const GAP_CHECK_US: u64 = 1_000_000;
/// Without the watch thread, a gap this long is taken for a suspension: nobody
/// comes back from the HOME menu sooner.
const SUSPENDED_AFTER_US: u64 = 3_000_000;
/// The tick the script hook last returned on, for that gap.
static HOOK_LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Ticks a script was held (the pause opened inside a frame, the console
/// suspending FlashNX under it) that Ruffle took out of the timeout and of
/// getTimer(). Twice, for the two that measure the time themselves: the
/// frame's own measures (`ruffle_render_frame_dt`), and the game loop, which
/// hides any long gap between two frames from getTimer() on its own
/// (`ruffle_take_held_ticks`).
static HELD_FRAME_TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static HELD_LOOP_TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The ticks a script was held since the last call (`HELD_LOOP_TICKS`), for
/// the game loop to take out of the time it measured between two frames.
/// Called, the answer dropped, where the loop restarts its clock with a new
/// Player.
#[no_mangle]
pub extern "C" fn ruffle_take_held_ticks() -> u64 {
    HELD_LOOP_TICKS.swap(0, std::sync::atomic::Ordering::Relaxed)
}

/// Ruffle asks this from inside a running script, where it checks the timeout
/// (`ruffle_core::set_script_hook`), with how long the frame has run.
///
/// The HOME menu and sleep suspend FlashNX wherever it is, in the middle of a
/// script too, and the console's clock goes on: back from almost two minutes
/// in the HOME menu, Fireboy and Watergirl 2's frame had "run" for 110 s and
/// the timeout ended its script (2026-11-19). What the watch thread counted as
/// suspended since the last call (`flashnx_take_suspended_ticks`) is held
/// time, like the pause's: neither the script's (its timeout, and the half
/// second, the spinner, the heap check below) nor the movie's (Ruffle takes it
/// out of getTimer() too).
fn script_hook(
    elapsed: core::time::Duration,
    renderer: &mut dyn ruffle_render::backend::RenderBackend,
) -> (bool, core::time::Duration) {
    use std::sync::atomic::Ordering::Relaxed;
    let freq = unsafe { ruffle_tick_freq() }.max(1);
    let now = unsafe { ruffle_tick_now() };
    // Since the last call in this update, or since the update began.
    let since_us = (now.saturating_sub(HOOK_LAST.load(Relaxed)).saturating_mul(1_000_000) / freq)
        .min(elapsed.as_micros() as u64);
    extern "C" {
        fn flashnx_take_suspended_ticks() -> u64;
    }
    let suspended_us = if since_us < GAP_CHECK_US {
        0
    } else {
        match unsafe { flashnx_take_suspended_ticks() } {
            u64::MAX if since_us >= SUSPENDED_AFTER_US => since_us,
            u64::MAX => 0,
            ticks => (ticks.saturating_mul(1_000_000) / freq).min(since_us),
        }
    };
    if suspended_us > 0 {
        log_str(&std::format!(
            "applet: FlashNX was suspended {} ms inside a frame (HOME menu or sleep), not counted as the script's time nor the game's\n",
            suspended_us / 1000
        ));
    } else if since_us >= SUSPENDED_AFTER_US {
        // One native call that long (a decoding, a big save written): the
        // script's own time, counted as before.
        log_str(&std::format!("script: {} ms in one call without a check\n", since_us / 1000));
    }
    let suspended = core::time::Duration::from_micros(suspended_us);
    let (stop, held) = script_hook_inner(elapsed.saturating_sub(suspended), renderer);
    // A HOME menu or sleep while the pause was open is in its time already.
    if !held.is_zero() {
        unsafe { flashnx_take_suspended_ticks() };
    }
    let held = held + suspended;
    HOOK_LAST.store(unsafe { ruffle_tick_now() }, Relaxed);
    // Ruffle takes it out of its clocks only when the script goes on.
    if !stop && !held.is_zero() {
        let ticks = (held.as_micros() as u64).saturating_mul(freq) / 1_000_000;
        HELD_FRAME_TICKS.fetch_add(ticks, Relaxed);
        HELD_LOOP_TICKS.fetch_add(ticks, Relaxed);
    }
    (stop, held)
}

/// The script hook proper (`script_hook`), with the time the console
/// suspended FlashNX already out of `elapsed`.
///
/// The game loop draws the pause between two frames, and a frame can last a
/// minute: a loading, a calculation, a preloader stuck in its work (Super
/// Mario Bros. Crossover, 50 s of white screen with `-` doing nothing,
/// 2026-10-15). Once a frame has run half a second, a `-` the watch thread saw
/// (`flashnx_take_minus_pressed`) opens the pause HERE, the script waiting,
/// which is what Flash Player did with its "a script is running slowly"
/// dialog. Resume lets it carry on where it was, and the time spent paused is
/// not counted toward its timeout; Quit and Restart stop it, as the timeout
/// would, then the loop does the rest once the frame ends.
fn script_hook_inner(
    elapsed: core::time::Duration,
    renderer: &mut dyn ruffle_render::backend::RenderBackend,
) -> (bool, core::time::Duration) {
    use std::sync::atomic::Ordering::Relaxed;
    extern "C" {
        fn flashnx_take_minus_pressed() -> c_int;
        fn flashnx_applet_ok() -> c_int;
        fn flashnx_exit_requested() -> c_int;
        fn flashnx_heap_stats(out: *mut u64);
        fn flashnx_clocks_reassert() -> c_int;
    }
    const ZERO: core::time::Duration = core::time::Duration::ZERO;
    if FROZEN_REQUEST.load(Relaxed) != 0 {
        return (true, ZERO);
    }
    // OVERCLOCK: AUTO raises the clock for the rest of a long frame.
    crate::clock_auto::burst_begin(elapsed);
    if elapsed < core::time::Duration::from_millis(500) {
        return (false, ZERO);
    }
    // HOME > Close while a frame computes (#134): the loop only reads the
    // console's messages between frames, and a frame can run for a minute
    // while the console gives FlashNX 15 s before ending it, saves unwritten.
    // Read them here, ten times a second at most, and stop the script as the
    // timeout would, so the loop ends the game properly.
    if unsafe { flashnx_exit_requested() } != 0 {
        return (true, ZERO);
    }
    {
        static LAST_POLL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let now = unsafe { ruffle_tick_now() };
        let tenth = unsafe { ruffle_tick_freq() } / 10;
        if now.saturating_sub(LAST_POLL.load(Relaxed)) >= tenth {
            LAST_POLL.store(now, Relaxed);
            if unsafe { flashnx_applet_ok() } == 0 {
                log_str(&std::format!(
                    "applet: closing asked inside a frame computing for {} ms, script stopped\n",
                    elapsed.as_millis()
                ));
                return (true, ZERO);
            }
            // The HOME menu and sleep take a raised clock back, and the game
            // loop puts it back every 30 frames (`flashnx_clocks_reassert`):
            // a frame that computes has no frames, so twice a second here, the
            // loop's own pace. Back from the HOME menu in the middle of a
            // loading, the rest of it ran at 1020 MHz (a probe's loop: 4.0
            // million turns a second after, 7.2 before), the focus hook's own
            // raise on the way back notwithstanding.
            static LAST_REASSERT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if now.saturating_sub(LAST_REASSERT.load(Relaxed)) >= tenth * 5 {
                LAST_REASSERT.store(now, Relaxed);
                unsafe { flashnx_clocks_reassert() };
            }
            // Past the 15 s after which Flash Player asked whether to stop a
            // script, one that is eating the heap is stopped as the timeout
            // would, before an allocation fails and takes FlashNX down with it.
            // The limit is 60 s now, for the loads that need it (Happy Wheels'
            // big levels), and a script meant never to end could run into the
            // end of memory first: DoSWF's guard in MARIO and YOSHI Fast Run, a
            // loop growing a string, had used all 2.3 GB at 40 s. The garbage
            // of a running script is only collected between frames.
            if elapsed >= core::time::Duration::from_secs(15) {
                let mut heap = [0u64; 8];
                unsafe { flashnx_heap_stats(heap.as_mut_ptr()) };
                // The biggest block the heap could still hand out.
                if heap[4] < 256 * 1024 * 1024 {
                    log_str(&std::format!(
                        "script: running for {} ms with {} MB left in one block, stopped before memory runs out\n",
                        elapsed.as_millis(),
                        heap[4] / (1024 * 1024)
                    ));
                    return (true, ZERO);
                }
            }
        }
    }
    if elapsed >= core::time::Duration::from_millis(BUSY_AFTER_MS) {
        busy_frame(renderer);
    }
    if unsafe { flashnx_take_minus_pressed() } == 0 {
        return (false, ZERO);
    }
    let Some(backend) = <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer) else {
        return (false, ZERO);
    };
    // Not at 1785 MHz for as long as the pause stays open; the next hook
    // after Resume raises it again.
    crate::clock_auto::burst_end();
    let t0 = unsafe { ruffle_tick_now() };
    let outcome = frozen_pause(backend, elapsed.as_millis() as u64);
    let freq = unsafe { ruffle_tick_freq() }.max(1);
    let held = core::time::Duration::from_micros(unsafe { ruffle_tick_now() }.saturating_sub(t0).saturating_mul(1_000_000) / freq);
    log_str(&std::format!(
        "pause: inside the frame, left with {} after {} ms\n",
        match outcome {
            1 => "Quit",
            2 => "Restart",
            3 => "the console closing FlashNX",
            _ => "Resume",
        },
        held.as_millis()
    ));
    match outcome {
        1 | 2 => {
            FROZEN_REQUEST.store(outcome, Relaxed);
            (true, held)
        }
        // HOME > Close: kept by flashnx_main_loop, the loop ends after the frame.
        3 => (true, held),
        _ => (false, held),
    }
}

/// A frame that has computed this long shows a spinner (`busy_frame`).
const BUSY_AFTER_MS: u64 = 1000;
/// On (default) or off (`busyspinner.off` marker).
static BUSY_SPINNER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// The screen holds the busy picture: the last finished frame was kept for it
/// (`pause_snapshot_capture`), and a pause opened meanwhile uses that one.
/// Cleared when a frame is drawn again.
static BUSY_SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static BUSY_LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// One picture of a frame the game is still computing (`script_hook`): the
/// last finished frame, kept, with a spinner turning in a corner, ten times a
/// second. A loading can hold a frame for many seconds with nothing moving,
/// not even the cursor (Super Mario Bros. Crossover: ~22 s of white screen),
/// and a player cannot tell it from a crash (Jonathan, 2026-10-25). Shown
/// without waiting for the vsync (`gl_context_swap_immediate`): the time is
/// the game's. Native work with no script running in it (decoding a big file,
/// a full collection) has no hook, and the spinner stops for that long.
fn busy_frame(renderer: &mut dyn ruffle_render::backend::RenderBackend) {
    use std::sync::atomic::Ordering::Relaxed;
    extern "C" {
        fn gl_context_swap_immediate();
    }
    if !BUSY_SPINNER.load(Relaxed) {
        return;
    }
    let now = unsafe { ruffle_tick_now() };
    if now.saturating_sub(BUSY_LAST.load(Relaxed)) < unsafe { ruffle_tick_freq() } / 10 {
        return;
    }
    BUSY_LAST.store(now, Relaxed);
    let Some(backend) = <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer) else {
        return;
    };
    if !BUSY_SHOWN.swap(true, Relaxed) {
        // What the screen holds now: the last frame the game finished.
        backend.pause_snapshot_capture();
    }
    backend.clear_ui_transform();
    backend.frozen_frame_begin();
    backend.draw_busy_spinner(now);
    backend.clear_ui_transform();
    unsafe { gl_context_swap_immediate() };
}

/// The pause inside a computing frame (`script_hook`), until it is left: 0
/// Resume, 1 Quit, 2 Restart, 3 the console closing FlashNX. The same panel as
/// the loop's, over the picture on screen when it opened; the rows that need
/// the game drawn again or changed under it (Touches et curseur, Écran,
/// Overclock) are dimmed and refuse A. Buttons only.
fn frozen_pause(backend: &mut SwitchRenderBackend, elapsed_ms: u64) -> u8 {
    use crate::sfx::{play, Sfx};
    use backend::render::MENU_ITEMS;
    extern "C" {
        fn flashnx_frozen_pad_reset();
        fn flashnx_frozen_pad_down() -> u32;
        fn flashnx_applet_ok() -> c_int;
        fn flashnx_take_minus_pressed() -> c_int;
        fn gl_context_swap();
    }
    log_str(&std::format!("pause: opened inside a frame computing for {} ms\n", elapsed_ms));
    let row = |name: &str| MENU_ITEMS.iter().position(|k| *k == name).unwrap_or(0);
    let (resume, restart, quit) = (row("REPRENDRE"), row("REDEMARRER"), row("QUITTER"));
    let rows = MENU_ITEMS.len();
    unsafe { flashnx_frozen_pad_reset() };
    // What the screen holds now: the last frame the game finished. Already
    // kept when the busy spinner shows, the spinner drawn over it on screen.
    if !BUSY_SHOWN.load(std::sync::atomic::Ordering::Relaxed) {
        backend.pause_snapshot_capture();
    }
    backend::render::set_pause_frozen(true);
    backend::render::modal_open_begin();
    backend::render::pause_reset();
    backend::render::set_ui_screen_kind(0);
    play(Sfx::Open);
    let mut sel = resume;
    let outcome = loop {
        if unsafe { flashnx_applet_ok() } == 0 {
            break 3;
        }
        let b = unsafe { flashnx_frozen_pad_down() };
        if b & 8 != 0 {
            sel = (sel + rows - 1) % rows;
            play(Sfx::Move);
        }
        if b & 16 != 0 {
            sel = (sel + 1) % rows;
            play(Sfx::Move);
        }
        if b & (2 | 4) != 0 {
            play(Sfx::Close);
            break 0;
        }
        if b & 1 != 0 {
            if sel == resume {
                play(Sfx::Close);
                break 0;
            } else if sel == restart {
                play(Sfx::Decide);
                break 2;
            } else if sel == quit {
                play(Sfx::Decide);
                break 1;
            }
            play(Sfx::Error);
        }
        frozen_pause_frame(backend, sel, false);
        unsafe { gl_context_swap() };
    };
    // Resume: the panel slides out over the kept picture, as the loop's pause.
    if outcome == 0 {
        backend::render::modal_close_begin();
        while unsafe { flashnx_applet_ok() } != 0 {
            let _ = unsafe { flashnx_frozen_pad_down() };
            if frozen_pause_frame(backend, sel, true) {
                break;
            }
            unsafe { gl_context_swap() };
        }
        // The slide's last frame still showed a strip of the panel at the left
        // edge, and the screen keeps it until the game finishes its frame,
        // seconds later on a loading: put the picture back alone.
        backend.clear_ui_transform();
        backend.frozen_frame_begin();
        unsafe { gl_context_swap() };
    }
    backend::render::set_pause_frozen(false);
    backend.clear_ui_transform();
    // The `-` or B that closed it is not a press for the game's loop.
    unsafe { flashnx_take_minus_pressed() };
    outcome
}

/// One frame of `frozen_pause`, not yet shown. True once the closing slide
/// has ended (nothing drawn then).
fn frozen_pause_frame(backend: &mut SwitchRenderBackend, sel: usize, closing: bool) -> bool {
    let now = unsafe { ruffle_tick_now() };
    let (scale, active, done) = backend::render::modal_scale_step(now);
    if closing && done {
        backend.clear_ui_transform();
        return true;
    }
    backend.frozen_frame_begin();
    if active {
        backend.set_ui_sheet_slide(scale);
    } else {
        backend.clear_ui_transform();
    }
    backend.draw_menu_overlay(sel);
    backend.clear_ui_transform();
    false
}

/// Frame of the last pause draw, of ANY of its panels.
///
/// Each panel used to keep its own, so going into ECRAN left the main panel's
/// stale and coming back played the opening slide again, as if the pause had
/// just been opened. One counter shared by every pause draw tells a real open
/// (nothing of the pause on screen the frame before) from a step inside it.
static LAST_PAUSE_FRAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

/// Record a pause draw on this frame; true when the pause was not on screen
/// the frame before (a fresh open).
fn pause_frame_mark(backend: &SwitchRenderBackend) -> bool {
    let f = backend.frame_count();
    let last = LAST_PAUSE_FRAME.swap(f, std::sync::atomic::Ordering::Relaxed);
    last == u32::MAX || f.wrapping_sub(last) > 1
}

/// Set when the game was started without the library (a HOME icon, a
/// forwarder, a game shipped as its own app): quitting it closes FlashNX
/// rather than going back to a library, and the pause says so.
static DIRECT_LAUNCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[no_mangle]
pub extern "C" fn ruffle_set_direct_launch(on: c_int) {
    DIRECT_LAUNCH.store(on != 0, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn direct_launch() -> bool {
    DIRECT_LAUNCH.load(std::sync::atomic::Ordering::Relaxed)
}

/// Touch tables of the pause's two panels (`set_ui_screen_kind`), so a tap is
/// only ever read against the panel that is up.
pub(crate) const UI_KIND_PAUSE: u32 = 60;
pub(crate) const UI_KIND_SCREEN: u32 = 61;

/// Draw the pause-menu overlay on top of whatever's already in the
/// framebuffer. `selected` indexes into `render::MENU_ITEMS`. C++ calls
/// this right after `ruffle_redraw_paused` so the menu sits on top of a
/// frozen game frame, then `gl_context_swap`s.
#[no_mangle]
pub extern "C" fn ruffle_draw_menu(selected: c_int) {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    let Ok(mut player) = state.player.lock() else {
        return;
    };
    let renderer = player.renderer_mut();
    if let Some(backend) =
        <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer)
    {
        let idx = selected.max(0) as usize;
        // Scale-in pop on open (v1.2.0): the pause menu is C++-owned and only
        // draws while paused, so a fresh open is "this draw does not directly
        // follow the previous one". The dim backdrop stays put
        // (fill_screen_dim); only the panel scales.
        //
        // Detected on the RENDER FRAME COUNTER, not wall clock. It used to compare
        // elapsed ticks against `freq / 8` — a hardcoded 125 ms, chosen as "a few
        // frames" at 60 fps. On a game slow enough that ONE frame exceeds 125 ms
        // (Dragon City sits near 6 fps = ~166 ms), every continuation frame looked
        // like a fresh open, so the pop restarted forever and the panel stayed
        // pinned at MODAL_OPEN_FROM. The counter advances once per game render
        // (`player.render()` -> `submit_frame`), so this is frame-rate
        // independent, and it also covers reopening after TOUCHES or after a
        // close drain, which take different C++ paths. A paused frame that puts
        // the kept picture back (`ruffle_redraw_paused_frozen`) does not advance
        // it, which reads as the same pause going on: it is.
        let now = unsafe { ruffle_tick_now() };
        if pause_frame_mark(backend) {
            // A fresh pause: the panel slides in alone, no sub-panel to fold
            // back from whatever a previous pause left open.
            backend::render::modal_open_begin();
            backend::render::pause_reset();
        }
        let (scale, active, _done) = backend::render::modal_scale_step(now);
        if active {
            backend.set_ui_sheet_slide(scale);
        } else {
            backend.clear_ui_transform();
        }
        // No touch table while the panel is moving: its rows are not where the
        // table would say.
        backend::render::set_ui_screen_kind(if active { 0 } else { UI_KIND_PAUSE });
        backend.draw_menu_overlay(idx);
        backend.clear_ui_transform();
    }
}

/// Draw the ECRAN sub-panel over the frozen game frame, beside the pause rail.
/// `selected` indexes `render::SCREEN_ITEMS`.
///
/// No pop of its own: it comes out from under the pause (`kit_cascade`), and
/// the pause's frame counter is shared, so coming back does not replay the
/// pause's opening either.
#[no_mangle]
pub extern "C" fn ruffle_draw_screen_menu(selected: c_int) {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    let Ok(mut player) = state.player.lock() else {
        return;
    };
    let renderer = player.renderer_mut();
    if let Some(backend) =
        <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer)
    {
        let idx = selected.max(0) as usize;
        pause_frame_mark(backend);
        backend.clear_ui_transform();
        backend::render::set_ui_screen_kind(UI_KIND_SCREEN);
        backend.draw_screen_menu(idx);
    }
}

/// Begin the pause-menu close pop (scale-out). C++ calls this on dismiss
/// (Resume / B / Minus), then keeps calling `ruffle_draw_menu_closing` until it
/// returns 1, so the menu shrinks away before the game resumes.
#[no_mangle]
pub extern "C" fn ruffle_menu_close_begin() {
    backend::render::modal_close_begin();
}

/// Draw the pause menu scaling OUT for one frame (over the frozen game the caller
/// re-rendered first). Returns 1 once the close pop has finished — the caller
/// then resumes the game — or 0 while still animating. The dim backdrop stays put
/// (fill_screen_dim); only the panel shrinks.
#[no_mangle]
pub extern "C" fn ruffle_draw_menu_closing(selected: c_int) -> c_int {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return 1,
        }
    };
    let Ok(mut player) = state.player.lock() else {
        return 1;
    };
    let renderer = player.renderer_mut();
    if let Some(backend) =
        <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer)
    {
        let now = unsafe { ruffle_tick_now() };
        pause_frame_mark(backend);
        backend::render::set_ui_screen_kind(0);
        let (scale, _active, close_done) = backend::render::modal_scale_step(now);
        if close_done {
            backend.clear_ui_transform();
            return 1;
        }
        backend.set_ui_sheet_slide(scale);
        let idx = selected.max(0) as usize;
        backend.draw_menu_overlay(idx);
        backend.clear_ui_transform();
        0
    } else {
        1
    }
}

/// The stage-scaling mode the running player shows (0 fit, 1 stretch, 2 fill),
/// mirrored for the pause: the player keeps it inside Ruffle, out of reach of
/// a panel drawn every frame, and the card's value is not it while ÉCRAN's row
/// is armed.
static DISPLAY_LIVE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub(crate) fn display_mode_shown() -> u8 {
    DISPLAY_LIVE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Show stage-scaling mode `mode` on the running player, without keeping it
/// (`pause_values` writes it once A keeps it). Applying it live is the point
/// of putting the row in the pause rather than in the library: the frozen
/// game frame is re-rendered behind the panel every frame, so the player sees
/// what each mode costs on THIS game before committing to it. Cropping is what
/// fill trades for the black bars, and how much it crops depends entirely on
/// the game's aspect ratio. Issues #65, #69, #74.
pub(crate) fn display_mode_live(mode: u8) {
    DISPLAY_LIVE.store(mode, std::sync::atomic::Ordering::Relaxed);
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    if let Ok(mut player) = state.player.lock() {
        // `respect_forced = false` inside, so this wins over the forced mode the
        // player was built with.
        player.set_scale_mode(match mode {
            1 => StageScaleMode::ExactFit,
            2 => StageScaleMode::NoBorder,
            _ => StageScaleMode::ShowAll,
        });
    }
}

/// The zoom + framing the ECRAN panel was showing when ZOOM was opened, so `B`
/// can put it back. `None` when the framing mode is not running.
static ZOOM_SNAPSHOT: std::sync::Mutex<Option<(u16, i32, i32)>> = std::sync::Mutex::new(None);

/// Enter the framing mode (issue #101): remember what to go back to.
#[no_mangle]
pub extern "C" fn ruffle_zoom_begin() {
    if let Ok(mut s) = ZOOM_SNAPSHOT.lock() {
        let (ox, oy) = backend::render::game_pan();
        *s = Some((backend::render::game_zoom_percent(), ox, oy));
    }
    // A press begun on ÉCRAN goes with the panel: the mode reads the finger
    // itself, and that press lifted after it would land as a tap on ÉCRAN.
    backend::render::row_touch_cancel();
}

/// Nudge the zoom by `d_percent` and the framing by `(dx, dy)` screen pixels.
/// Applied live, never persisted: the frozen frame behind is redrawn with it, so
/// the player is judging the real thing before committing.
#[no_mangle]
pub extern "C" fn ruffle_zoom_adjust(d_percent: c_int, dx: c_int, dy: c_int) {
    let cur = backend::render::game_zoom_percent() as i32;
    let next = (cur + d_percent).clamp(
        backend::render::ZOOM_MIN as i32,
        backend::render::ZOOM_MAX as i32,
    ) as u16;
    let (ox, oy) = backend::render::game_pan();
    backend::render::set_game_zoom(
        next,
        ox + dx,
        oy + dy,
        VIEWPORT_W as f32,
        VIEWPORT_H as f32,
    );
}

/// The live percentage, for the pinch: a two-finger spread has to change the
/// zoom IN PROPORTION to what it already is, or the same gesture would move it
/// by a fifth at 100% and by a twentieth at 500%.
#[no_mangle]
pub extern "C" fn ruffle_zoom_percent() -> c_int {
    backend::render::game_zoom_percent() as c_int
}

/// Back to an untouched picture. There is no other way to land exactly on 100%
/// once you have been nudging by one percent at a time.
#[no_mangle]
pub extern "C" fn ruffle_zoom_reset() {
    backend::render::set_game_zoom(100, 0, 0, VIEWPORT_W as f32, VIEWPORT_H as f32);
}

/// The zoom and its framing on the running picture, without keeping them: X on
/// ÉCRAN's zoom row puts the default back this way (`pause_values`).
pub(crate) fn zoom_live(percent: u16, ox: i32, oy: i32) {
    backend::render::set_game_zoom(percent, ox, oy, VIEWPORT_W as f32, VIEWPORT_H as f32);
}

/// `A` (or `-`, which then resumes the game): keep it, and write it to the
/// game's `.prefs` so it is there next launch.
///
/// Only when it changed, as every other value of the pause is kept: opened
/// just to look and left with A, an untouched framing was written as the
/// game's own, so its row lost "par défaut" and a later change of the default
/// zoom in Réglages no longer reached the game.
#[no_mangle]
pub extern "C" fn ruffle_zoom_commit() {
    let snap = ZOOM_SNAPSHOT.lock().ok().and_then(|mut s| s.take());
    let (ox, oy) = backend::render::game_pan();
    let percent = backend::render::game_zoom_percent();
    if snap == Some((percent, ox, oy)) {
        return;
    }
    keymap::set_zoom(percent, ox, oy);
    // The game has a zoom of its own now: its row stops saying "par défaut".
    pause_values::prefs_written();
}

/// `B`: put back what the panel was showing on the way in, and persist nothing.
#[no_mangle]
pub extern "C" fn ruffle_zoom_cancel() {
    let snap = ZOOM_SNAPSHOT.lock().ok().and_then(|mut s| s.take());
    if let Some((z, ox, oy)) = snap {
        backend::render::set_game_zoom(z, ox, oy, VIEWPORT_W as f32, VIEWPORT_H as f32);
    }
}

/// Draw the framing legend over the frozen frame. Separate from the panel draw
/// because in this mode there IS no panel: the picture is what is being judged.
#[no_mangle]
pub extern "C" fn ruffle_draw_zoom_overlay() {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    let mut player = match state.player.lock() {
        Ok(p) => p,
        Err(_) => return,
    };
    let percent = backend::render::game_zoom_percent();
    let renderer = player.renderer_mut();
    if let Some(backend) = <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer) {
        pause_frame_mark(backend);
        backend.draw_zoom_overlay(percent);
    }
}

/// Turn the running game's picture to `q` quarters, with the framing at `pan`,
/// without keeping either (`pause_values` writes them once A keeps them).
///
/// Unlike the display mode this cannot be applied to a running player alone: the
/// stage has to be LAID OUT for the new shape, so the logical viewport is
/// swapped as well. Ruffle recomputes its stage transform from it, the renderer
/// keeps the framebuffer landscape, and the paused frame behind the panel is
/// redrawn turned -- so the player sees the result before committing, exactly
/// like the display and filter rows. Issue #78.
///
/// The framing comes as `pan` because turning the picture re-frames it: a new
/// turn is shown centred while the magnification stays (issue #101), and the
/// turn it was armed on comes back with its own framing.
///
/// Not a shortcut: the quarter-turn swaps the LOGICAL viewport, which makes
/// Ruffle lay the stage out afresh. Flappy Bird fitted into 1280x720 is 514
/// wide and pillarboxed; into 720x1280 it is 720 wide and letterboxed. The
/// picture is a different size in a different place, so a framing offset
/// measured in screen pixels no longer points at what it was pointing at, and
/// no transform of that offset can recover it -- turning the vector a quarter
/// with it would only be a prettier guess. The magnification survives because
/// it answers a question about the GAME ("this is too small to read"), which
/// the turn does not change. The framing answers a question about the layout,
/// which it does.
pub(crate) fn rotation_live(q: u8, pan: (i32, i32)) {
    crate::backend::render::set_game_rotation(q);
    let z = crate::backend::render::game_zoom_percent();
    crate::backend::render::set_game_zoom(z, pan.0, pan.1, VIEWPORT_W as f32, VIEWPORT_H as f32);
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    if let Ok(mut player) = state.player.lock() {
        player.set_viewport_dimensions(ruffle_viewport());
    }
}

/// The viewport Ruffle composes the game for: the logical one (portrait while
/// the picture is turned) in screen pixels, with the density that maps one
/// onto the other as `scale_factor`.
///
/// On a TV the game is drawn at 1920x1080 (#144): 1.5 screen pixels to the
/// logical one, the way a HiDPI browser hands Ruffle its window. Ruffle then
/// fits the stage to the bigger picture, while a `noScale` stage and
/// `Capabilities.screenResolutionX` divide the density back out: a game lays
/// itself out exactly as in handheld and only gains the pixels.
fn ruffle_viewport() -> ruffle_render::backend::ViewportDimensions {
    let s = crate::backend::render::render_scale();
    let (w, h) = if crate::backend::render::rotation_swaps_axes() {
        (VIEWPORT_H, VIEWPORT_W)
    } else {
        (VIEWPORT_W, VIEWPORT_H)
    };
    ruffle_render::backend::ViewportDimensions {
        width: (w as f32 * s).round() as u32,
        height: (h as f32 * s).round() as u32,
        scale_factor: s as f64,
    }
}

/// The C++ loop drew the window surface at a new size (#144): `percent` is
/// screen pixels per logical pixel, 150 for 1920x1080 on a TV, 100 for
/// 1280x720. Called before a game's player is built, and again whenever the
/// console is docked or taken out of the dock during the game, in which case
/// the running player is laid out for the new screen at once.
#[no_mangle]
pub extern "C" fn ruffle_set_render_scale(percent: c_int) {
    crate::backend::render::set_render_scale_percent(percent.clamp(100, 300) as u16);
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    if let Ok(mut player) = state.player.lock() {
        player.set_viewport_dimensions(ruffle_viewport());
    }
}

/// The running game's gyroscope cursor mode (#119): `keymap::GYRO_OFF`,
/// `GYRO_MARBLE` or `GYRO_POINTER`. Read by the C++ loop every frame, so an
/// atomic, not the prefs file.
#[no_mangle]
pub extern "C" fn ruffle_gyro_mode() -> c_int {
    keymap::GYRO_MODE.load(core::sync::atomic::Ordering::Relaxed) as c_int
}

// ── The pause's value rows, for C++ (see `pause_values`) ──────────────────
//
// C++ routes the pause and ÉCRAN, so it asks here to arm a row, step it, keep
// it or put it back; the panels are drawn from the same state, so what is
// outlined is what moves. Rows are named by their panel's touch tag and their
// index, the way C++ already knows them.

/// The value row `row` of panel `kind`, if it is one: OVERCLOCK on the pause,
/// AFFICHAGE / ROTATION / PIXELS / FILTRE on ÉCRAN (ZOOM opens a mode, FPS is a
/// switch).
fn pause_value_of(kind: c_int, row: usize) -> Option<pause_values::PauseValue> {
    use pause_values::PauseValue as V;
    match pause_row_key(kind, row)? {
        "OVERCLOCK" => Some(V::Overclock),
        "AFFICHAGE" => Some(V::Display),
        "ROTATION" => Some(V::Rotation),
        "PIXELS" => Some(V::Pixels),
        "FILTRE" => Some(V::Filter),
        _ => None,
    }
}

/// The name of row `row` of panel `kind` (`render::MENU_ITEMS` /
/// `SCREEN_ITEMS`).
fn pause_row_key(kind: c_int, row: usize) -> Option<&'static str> {
    match kind as u32 {
        UI_KIND_PAUSE => backend::render::MENU_ITEMS.get(row).copied(),
        UI_KIND_SCREEN => backend::render::SCREEN_ITEMS.get(row).copied(),
        _ => None,
    }
}

/// A on a value row: arm it. 1 when `row` is one (0 for any other row).
#[no_mangle]
pub extern "C" fn ruffle_value_arm(kind: c_int, row: c_int) -> c_int {
    match pause_value_of(kind, row.max(0) as usize) {
        Some(v) => {
            pause_values::arm(v);
            1
        }
        None => 0,
    }
}

/// The pause just opened (`-` in game): a row left armed by a pause shut some
/// other way gives back what it changed, and the game's own keys are read
/// afresh for the "par défaut" notes. Called from C++, holding no lock: the
/// drawing side holds the player's, and putting a scaling mode back takes it.
#[no_mangle]
pub extern "C" fn ruffle_pause_opened() {
    // The game ran since the last pause: whatever picture that one kept is old.
    PAUSE_SNAP_STALE.store(true, std::sync::atomic::Ordering::Relaxed);
    pause_values::pause_opened();
    // No press carried over from a page the last pause left half touched.
    backend::render::row_touch_cancel();
}

/// 1 while a row of the pause's pages is armed.
#[no_mangle]
pub extern "C" fn ruffle_value_armed() -> c_int {
    pause_values::armed().is_some() as c_int
}

/// Left (`dir` < 0) or Right on the armed row: 1 moved, 0 at an end, -1 the
/// console refused it.
#[no_mangle]
pub extern "C" fn ruffle_value_step(dir: c_int) -> c_int {
    pause_values::step(dir)
}

/// Keep the armed value (written now). 1 when a row was armed.
#[no_mangle]
pub extern "C" fn ruffle_value_confirm() -> c_int {
    pause_values::confirm() as c_int
}

/// Put back the value from before A. 1 when a row was armed.
#[no_mangle]
pub extern "C" fn ruffle_value_cancel() -> c_int {
    pause_values::cancel() as c_int
}

/// A on a switch row (ÉCRAN's antialiasing and FPS counter): flipped and
/// kept. 1 when `row` is one.
#[no_mangle]
pub extern "C" fn ruffle_value_toggle(kind: c_int, row: c_int) -> c_int {
    match pause_row_key(kind, row.max(0) as usize) {
        Some("AA") => {
            pause_values::confirm();
            pause_values::toggle_aa();
            1
        }
        Some("FPS") => {
            pause_values::confirm();
            pause_values::toggle_fps();
            1
        }
        _ => 0,
    }
}

/// X on a row: the game drops its own value and follows Réglages again. 1 when
/// it had one.
#[no_mangle]
pub extern "C" fn ruffle_value_reset(kind: c_int, row: c_int) -> c_int {
    match pause_row_key(kind, row.max(0) as usize) {
        Some(key) => pause_values::reset_default(key) as c_int,
        None => 0,
    }
}

/// Set by `ruffle_restart`, consumed by the SESSION START marker in
/// `ruffle_init`.
///
/// A REDEMARRER opens a brand new log window exactly like a launch does —
/// `begin_game_log` resets the ring either way — and the window it closes is
/// archived under the same basename, where `log_for` never looks again because
/// the live one wins. So the marker is the only trace a restart happened, and
/// without this flag it would call the restart a launch and leave a reader
/// reading a 40-second frame count as the whole session's.
static RESTARTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Drop the current Player + renderer (Ruffle owns the SwitchRenderBackend,
/// so its Drop frees VAOs/VBOs/atlases/programs) and re-run `ruffle_init`
/// to load the SWF afresh. The C++-managed GL context stays alive across
/// this call. Used by the pause menu's "REDEMARRER" entry. Returns 0 on
/// success, non-zero on init failure.
#[no_mangle]
pub extern "C" fn ruffle_restart() -> c_int {
    // Restart is the page reloaded: the game's own first movie again, not the
    // one its page last swapped in (#140, #141).
    if let Ok(mut g) = PAGE_NAV_CURRENT.lock() {
        *g = None;
    }
    if let Ok(mut g) = PAGE_NAV_PENDING.lock() {
        *g = None;
    }
    rebuild_player()
}

/// The page asked for another movie during the last frame (see `PageNav`):
/// build the player for it, as Restart builds one. Called by the C++ loop at
/// the top of each frame. 0 = nothing asked, 1 = the new movie is playing,
/// -1 = the new player could not be built.
#[no_mangle]
pub extern "C" fn ruffle_page_nav_follow() -> c_int {
    let Some(nav) = PAGE_NAV_PENDING.lock().ok().and_then(|mut g| g.take()) else {
        return 0;
    };
    log_str(&std::format!("page: swapping in {}\n", nav.swf_url));
    if let Ok(mut g) = PAGE_NAV_CURRENT.lock() {
        *g = Some(nav);
    }
    if rebuild_player() == 0 { 1 } else { -1 }
}

fn rebuild_player() -> c_int {
    log(b"ruffle_restart: tearing down current Player\n\0");
    unsafe {
        STATE = None;
    }
    // Its last saves are on the card before the new player reads them.
    crate::backend::storage::drain_saves();
    log(b"ruffle_restart: re-initialising\n\0");
    RESTARTING.store(true, std::sync::atomic::Ordering::Relaxed);
    let rc = ruffle_init();
    // An init that failed early (no renderer, no SWF) returned before the marker
    // that consumes this, and a flag left standing would label the NEXT game's
    // launch a restart it never made. Clearing unconditionally is safe: on the
    // success path the marker has already taken it.
    RESTARTING.store(false, std::sync::atomic::Ordering::Relaxed);
    rc
}

/// Look up the Flash key bound to a Switch button by NAME (e.g. "A",
/// "StickLLeft"). Called from C++ once per binding at boot to fill its
/// runtime BINDINGS array. Returns the matching SK_* code, or `SK_NONE` if
/// the button is unbound in the active keymap. The name must be one of the
/// values listed in `keymap::FALLBACK_BINDINGS` (case sensitive). Caller
/// passes a NUL-terminated UTF-8 C string.
#[no_mangle]
pub extern "C" fn ruffle_keymap_lookup(name: *const c_char) -> c_int {
    if name.is_null() {
        return SK_NONE;
    }
    // SAFETY: caller guarantees NUL-terminated UTF-8.
    let s = unsafe { core::ffi::CStr::from_ptr(name) };
    let Ok(button) = s.to_str() else {
        return SK_NONE;
    };
    keymap::lookup(button).unwrap_or(SK_NONE)
}

/// [`ruffle_keymap_lookup`] for player `player` (issues #40, #128; 1 to
/// `keymap::MAX_PLAYERS`): resolve a button of that player's controller to its
/// Flash `SK_*` code through that player's keymap.
#[no_mangle]
pub extern "C" fn ruffle_keymap_lookup_player(player: c_int, name: *const c_char) -> c_int {
    if name.is_null() {
        return SK_NONE;
    }
    // SAFETY: caller guarantees NUL-terminated UTF-8.
    let s = unsafe { core::ffi::CStr::from_ptr(name) };
    let Ok(button) = s.to_str() else {
        return SK_NONE;
    };
    keymap::lookup_player(player as u8, button).unwrap_or(SK_NONE)
}

/// Map a C++ modifier code (1=ZL, 2=ZR, 3=L, 4=R) to its name, or "" if invalid.
fn combo_mod_name(code: c_int) -> &'static str {
    match code {
        1 => "ZL",
        2 => "ZR",
        3 => "L",
        4 => "R",
        _ => "",
    }
}

/// Combo-layer (issue #57, per-modifier) resolution: the key `name` sends while
/// `mod_code` (1=ZL,2=ZR,3=L,4=R) is held on controller 1. `SK_NONE` = no override
/// for that button → C++ falls through to the base key.
#[no_mangle]
pub extern "C" fn ruffle_keymap_lookup_combo(mod_code: c_int, name: *const c_char) -> c_int {
    if name.is_null() {
        return SK_NONE;
    }
    // SAFETY: caller guarantees NUL-terminated UTF-8.
    let s = unsafe { core::ffi::CStr::from_ptr(name) };
    let Ok(button) = s.to_str() else {
        return SK_NONE;
    };
    keymap::lookup_combo(combo_mod_name(mod_code), button).unwrap_or(SK_NONE)
}

/// [`ruffle_keymap_lookup_combo`] for player `player` (1 to `keymap::MAX_PLAYERS`).
#[no_mangle]
pub extern "C" fn ruffle_keymap_lookup_combo_player(player: c_int, mod_code: c_int, name: *const c_char) -> c_int {
    if name.is_null() {
        return SK_NONE;
    }
    // SAFETY: caller guarantees NUL-terminated UTF-8.
    let s = unsafe { core::ffi::CStr::from_ptr(name) };
    let Ok(button) = s.to_str() else {
        return SK_NONE;
    };
    keymap::lookup_combo_player(player as u8, combo_mod_name(mod_code), button).unwrap_or(SK_NONE)
}

/// 1 when `mod_code`'s combo layer is active (has a binding) for P1 → C++ treats
/// that shoulder as a modifier; 0 otherwise.
#[no_mangle]
pub extern "C" fn ruffle_keymap_combo_active(mod_code: c_int) -> c_int {
    keymap::combo_active(combo_mod_name(mod_code)) as c_int
}

/// [`ruffle_keymap_combo_active`] for player `player` (1 to `keymap::MAX_PLAYERS`).
#[no_mangle]
pub extern "C" fn ruffle_keymap_combo_active_player(player: c_int, mod_code: c_int) -> c_int {
    keymap::combo_active_player(player as u8, combo_mod_name(mod_code)) as c_int
}

/// Per-game cursor-speed preset index for the active keymap, or -1 if unset.
/// C++ reads this at game launch to restore a speed saved for THIS game.
#[no_mangle]
pub extern "C" fn ruffle_keymap_cursor_speed() -> c_int {
    keymap::cursor_speed()
}

/// Persist the active game's cursor-speed preset into its keymap, so pointer
/// speed is per-game: called through `ruffle_cursor_speed_set` when the speed
/// row's armed value is kept in game. `idx < 0` clears it.
#[no_mangle]
pub extern "C" fn ruffle_keymap_set_cursor_speed(idx: c_int) {
    keymap::set_cursor_speed(idx);
}

// ── TOUCHES sub-screen FFI ────────────────────────────────────────────────
//
// Thin wrappers over `menu::*`. C++ owns the pause-main modal (Reprendre /
// Touches / Redemarrer / Quitter); when the user picks "Touches", it calls
// `ruffle_touches_open` and from then on forwards joycon down-edges via
// `ruffle_touches_input` until `ruffle_touches_active` returns 0 again
// (user pressed B to back out). Each frame, C++ calls `ruffle_touches_draw`
// over the frozen-game backdrop, then `ruffle_touches_consume_dirty` to
// know whether to refresh its runtime BINDINGS table.

#[no_mangle]
pub extern "C" fn ruffle_touches_open() {
    // In-game, the pause TOUCHES entry now opens the sub-menu (#20 Option 1):
    // edit / apply / share / revert / cursor speed. The library opens the editor
    // directly via `menu::open`. No pop: the page comes out beside the pause as
    // a cascade (`ruffle_touches_draw` draws sheets without one), and arming the
    // window timeline here only made a quick B replay the whole pause's opening.
    menu::open_submenu();
}

/// Last in-game TOUCHES screen kind drawn (0 = none), so `ruffle_touches_draw`
/// fires the scale-in pop only on the frame a sub-screen first appears — the
/// in-game mirror of `library`'s LAST_MODAL_KIND. Reset on close so reopening
/// always pops fresh.
static LAST_TOUCHES_KIND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[no_mangle]
pub extern "C" fn ruffle_touches_close() {
    menu::close();
    LAST_TOUCHES_KIND.store(0, std::sync::atomic::Ordering::Relaxed);
}

#[no_mangle]
pub extern "C" fn ruffle_touches_active() -> c_int {
    if menu::is_active() { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn ruffle_touches_input(button_name: *const c_char) -> c_int {
    if button_name.is_null() {
        return 0;
    }
    let s = unsafe { core::ffi::CStr::from_ptr(button_name) };
    let Ok(b) = s.to_str() else { return 0 };
    if menu::input(b) { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn ruffle_touches_consume_dirty() -> c_int {
    if menu::consume_dirty() { 1 } else { 0 }
}

/// Render the active TOUCHES screen on top of whatever's already in the
/// framebuffer. No-op when the sub-screen is inactive. Caller should call
/// `ruffle_redraw_paused` first so a frozen game frame sits underneath.
#[no_mangle]
pub extern "C" fn ruffle_touches_draw() {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    let Ok(mut player) = state.player.lock() else { return };
    let renderer = player.renderer_mut();
    if let Some(backend) =
        <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer)
    {
        // Scale-in pop. Re-triggered on EVERY sub-screen transition (Menu ->
        // List -> Dropdown -> Profiles -> Preview ...), mirroring the on-cover
        // modals (library::render's modal_kind tracking) — without this, only the
        // first entry popped and every sub-screen snapped in. The dim backdrop
        // stays put (fill_screen_dim); only the panel scales.
        let now = unsafe { ruffle_tick_now() };
        pause_frame_mark(backend);
        let kind = menu::screen_kind();
        let last = LAST_TOUCHES_KIND.swap(kind, std::sync::atomic::Ordering::Relaxed);
        // The sub-menu and the profile flows are pages of the pause sheet: one
        // replaces the last in place, the way moving between rows does. Only
        // the editor's window pops, on the way in: its key picker opens in the
        // same window, and re-popping all of it after every key was noise.
        let sheet = menu::screen_is_sheet();
        if kind != 0 && kind != last && !sheet && !menu::same_window(kind, last) {
            backend::render::modal_open_begin();
        }
        let (scale, active, _done) = backend::render::modal_scale_step(now);
        let active = active && !sheet;
        if active {
            backend.set_ui_modal_scale(scale);
        } else {
            backend.clear_ui_transform();
        }
        // Tag the touch tables the panels below are about to publish. Same 70-89
        // band the library uses for these screens, so one routing rule covers
        // both entrances to the editor. Zero while the panel is scaling: the rows
        // are drawn somewhere other than where the table says they are.
        backend::render::set_ui_screen_kind(if active || kind == 0 { 0 } else { 70 + kind as u32 });
        // The deferred profile flow ran before the frame (`ruffle_touches_drive`).
        menu::draw_page(backend, now);
        backend.clear_ui_transform();
    }
}

/// Run the pause's deferred profile request (fetching, applying, sharing or
/// deleting a profile) before the frame is drawn, while no lock is held, so
/// that its wait can draw frames (`pause_wait_frame`): the loading card's
/// spinner turns, as the launcher's does, where the whole pause stood still
/// for as long as the request took. C++ calls it each frame of the TOUCHES
/// pages, before `ruffle_redraw_paused`; it does nothing when no request is
/// due.
#[no_mangle]
pub extern "C" fn ruffle_touches_drive() {
    net::set_wait_frame(Some(pause_wait_frame));
    menu::drive();
    net::set_wait_frame(None);
}

static PAUSE_WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One frame of the pause's TOUCHES pages, drawn and shown while a profile
/// request waits on the network: the frozen game, the page and its loading
/// card, as the C++ loop draws them. The page is whatever the flow left (the
/// loading card); the flow sets its result only once its answer is in.
fn pause_wait_frame() {
    use std::sync::atomic::Ordering;
    extern "C" {
        fn svcSleepThread(nano: i64);
        fn gl_context_swap();
    }
    if PAUSE_WAITING.swap(true, Ordering::Relaxed) {
        // A request from inside a frame drawn here: no frame to draw, so wait
        // a little rather than poll flat out.
        unsafe { svcSleepThread(4_000_000) };
        return;
    }
    ruffle_redraw_paused_frozen();
    ruffle_touches_draw();
    unsafe { gl_context_swap() };
    PAUSE_WAITING.store(false, Ordering::Relaxed);
}

/// Touchscreen for the IN-GAME pause editor (TOUCHES). The launcher has had
/// `ruffle_library_touch` since v1.2.0; the pause panels drew the same lists
/// through the same renderers and simply had nothing feeding them, so the
/// on-screen keyboard could only be reached with a stick.
///
/// Drag a list to scroll it, tap a row to move the cursor, tap the same row
/// again to take it (which is `menu::input("A")`, not a copy of what A does).
/// The gesture itself is `render::row_touch_feed`, the same one the launcher
/// uses, so the two entrances to this editor cannot behave differently.
#[no_mangle]
pub extern "C" fn ruffle_menu_touch(x: f32, y: f32, pressed: c_int) {
    // Only while the editor owns the screen. The published table outlives the
    // panel that published it, and the last one standing before a game launched
    // was the launcher's.
    if !menu::is_active() {
        backend::render::row_touch_cancel();
        return;
    }
    // C++ hands us PHYSICAL screen pixels; the panel's rows were published in the
    // LOGICAL viewport, which is portrait while the picture is turned. Undo the
    // turn here, at the single point where the outside world's coordinates come
    // in, exactly as `ruffle_handle_mouse_move` does.
    //
    // The zoom is NOT undone, unlike there: `world_matrix` gates it on
    // `game_layer`, and the pause panel is drawn outside that layer. Undoing it
    // would move the panel's hit boxes with a zoom the panel never had.
    let pw = VIEWPORT_W as f32;
    let ph = VIEWPORT_H as f32;
    let (x, y) = match backend::render::game_rotation() {
        1 => (y, pw - x),
        2 => (pw - x, ph - y),
        3 => (ph - y, x),
        _ => (x, y),
    };
    match backend::render::row_touch_feed(x, y, pressed != 0) {
        backend::render::RowTouch::Tap(sx, sy) => {
            // The sub-screen that is up RIGHT NOW, in the same 70-89 band the
            // library uses. Read from the menu module rather than from the
            // render stamp: the stamp is written at draw time, and C++ serves
            // buttons before touch, so it lags by a frame on exactly the frame
            // that matters.
            let live = 70 + menu::screen_kind() as u32;
            // The rail and the page's caption go back, as B does; the parts
            // of a row's control (an option, the switch, an armed arrow) act
            // at once; the rest of a row is the usual double tap.
            if backend::render::ui_back_hit(live, sx, sy) {
                menu::touch_back();
            } else if let Some((row, part)) = backend::render::ui_seg_hit(live, sx, sy) {
                menu::touch_part(row, part);
            } else if let Some(hit) = backend::render::ui_cells_hit(live, sx, sy) {
                if menu::touch_select(hit) {
                    menu::input("A");
                }
            }
        }
        // No Scrolled arm: the editor is a pad now and the keyboard picker was
        // never a list, so neither publishes a scrolling row view and a drag
        // over them has nothing to commit. Both answer taps, which is the arm
        // above.
        _ => {}
    }
}

/// What `ruffle_pause_touch` answers besides a row (the C++ PAUSE_TAP_*): no
/// tap, a tap on the way back (the rail, the page's caption), or a part of a
/// row's control acted on here, the row in the low byte: a value set, a value
/// the console refused, or the option already in force.
pub(crate) const PAUSE_TAP_NONE: c_int = -1;
pub(crate) const PAUSE_TAP_BACK: c_int = -2;
pub(crate) const PAUSE_TAP_SET: c_int = 0x1000;
pub(crate) const PAUSE_TAP_REFUSED: c_int = 0x2000;
pub(crate) const PAUSE_TAP_SAME: c_int = 0x3000;

/// Touchscreen on the pause's own panels (the main one and ECRAN). `live` is
/// the panel C++ has up (`UI_KIND_PAUSE` or `UI_KIND_SCREEN`).
///
/// A tap on a row returns the row: C++ moves its cursor there, or acts when
/// the cursor was already on it, the double tap every list of the app uses.
/// A tap on an option of a choice sets it here and now, with no arming, and
/// the switch flips (input rule 6): that is what they show. A tap anywhere
/// but on the armed row keeps the armed value first, as Up / Down do.
#[no_mangle]
pub extern "C" fn ruffle_pause_touch(x: f32, y: f32, pressed: c_int, live: c_int) -> c_int {
    // Physical pixels in, logical viewport out: the panel is drawn in the
    // logical viewport, portrait while the picture is turned. Same undoing as
    // `ruffle_menu_touch`, and for the same reason the zoom is not undone.
    let pw = VIEWPORT_W as f32;
    let ph = VIEWPORT_H as f32;
    let (x, y) = match backend::render::game_rotation() {
        1 => (y, pw - x),
        2 => (pw - x, ph - y),
        3 => (ph - y, x),
        _ => (x, y),
    };
    let backend::render::RowTouch::Tap(sx, sy) = backend::render::row_touch_feed(x, y, pressed != 0) else {
        return PAUSE_TAP_NONE;
    };
    let kind = live.max(0) as u32;
    if backend::render::ui_back_hit(kind, sx, sy) {
        pause_values::confirm();
        return PAUSE_TAP_BACK;
    }
    if let Some((row, part)) = backend::render::ui_seg_hit(kind, sx, sy) {
        use backend::render::{SEG_NEXT, SEG_PREV};
        let done = match pause_value_of(live, row) {
            Some(v) if part == SEG_PREV || part == SEG_NEXT => {
                if pause_values::armed() == Some(v) {
                    pause_values::step(if part == SEG_PREV { -1 } else { 1 })
                } else {
                    0
                }
            }
            Some(v) => pause_values::set(v, part.min(u8::MAX as usize) as u8),
            None if pause_row_key(live, row) == Some("AA") => {
                pause_values::confirm();
                pause_values::toggle_aa();
                1
            }
            None if pause_row_key(live, row) == Some("FPS") => {
                pause_values::confirm();
                pause_values::toggle_fps();
                1
            }
            None => 0,
        };
        let row = row.min(0xFF) as c_int;
        return match done {
            1 => PAUSE_TAP_SET | row,
            -1 => PAUSE_TAP_REFUSED | row,
            _ => PAUSE_TAP_SAME | row,
        };
    }
    match backend::render::ui_cells_hit(kind, sx, sy) {
        Some(row) => {
            // On the armed row itself the tap is A, which C++ turns into
            // keeping the value; anywhere else the value is kept here.
            if pause_values::armed().is_some() && pause_value_of(live, row) != pause_values::armed() {
                pause_values::confirm();
            }
            row as c_int
        }
        None => PAUSE_TAP_NONE,
    }
}

// ── Library boot screen (Phase 3.4) ──────────────────────────────────────
//
// Standalone SwitchRenderBackend used by the pre-Ruffle library UI. Lives
// in its own slot because the Ruffle one is owned by `Player` and doesn't
// exist yet at boot. Once the user picks a game we drop this renderer so
// its GL resources (96 MB arena VBO/IBO, shader programs, banner texture)
// free up before `ruffle_init` builds Ruffle's own.

static LIBRARY_RENDERER: Mutex<Option<SwitchRenderBackend>> = Mutex::new(None);

/// Read `settings.json` and nothing else.
///
/// Exists for the forwarder launch path. `ruffle_library_init` calls `loc::init`
/// on its way up, but a forwarder launch skips the whole library phase
/// (`cpp/src/main.cpp`, the `if (!forwarder_swf)` block), so it never ran. That
/// is not only the UI language: `loc::init` is where EVERY global default comes
/// from, so a game started from a HOME-menu shortcut fell back to 0 for the
/// display mode, the rotation, the zoom, the screen filter and the overclock,
/// ignoring whatever the player had set in REGLAGES. Per-game values were fine,
/// because those are read from the game's own `.prefs`; it was the fallback
/// underneath them that was missing.
///
/// Cheap and idempotent: one small file read, storing into atomics. The library
/// path calls `loc::init` again a moment later and that is harmless.
#[no_mangle]
pub extern "C" fn ruffle_loc_init() {
    loc::init();
}

#[no_mangle]
pub extern "C" fn ruffle_library_init() -> c_int {
    // The launcher NEVER turns, whatever the game the player just left was set
    // to. The rotation is a global in the renderer -- one place, so that the
    // game, its pause panel and its pointer cannot disagree -- and the price of
    // that choice is that returning from a turned game has to put it back. It
    // did not, so quitting Flappy Bird left the whole of FlashNX on its side.
    crate::backend::render::set_game_rotation(0);
    // Same for the zoom, and for the same reason: it is a global on the game's
    // layer, and the launcher is not the game.
    crate::backend::render::set_game_zoom(100, 0, 0, VIEWPORT_W as f32, VIEWPORT_H as f32);
    // And the texture sampling (issue #108). Covers and UI plates are drawn at
    // arbitrary scales and are not pixel art, so a game left on SHARP must not
    // hand the gallery its own taste on the way out.
    crate::backend::render::set_pixel_filter(0);
    // Pick the UI language (settings.json → system language → English)
    // before anything draws.
    loc::init();
    // UI renders at panel size (the C++ side keeps the surface there until a
    // game launches), so the library stays sharp.
    let mut renderer = match SwitchRenderBackend::new_ui(UI_VIEWPORT_W, UI_VIEWPORT_H) {
        Some(r) => r,
        None => {
            log(b"library_init: SwitchRenderBackend::new failed\n\0");
            return -1;
        }
    };
    // Decode the embedded banner PNG and upload as a GL texture. On
    // failure (corrupt asset, OOM) we set tex=0 and the library falls back
    // to ASCII title — no fatal.
    if let Some((rgba, w, h)) = library::decode_banner() {
        let tex = renderer.upload_rgba_texture(&rgba, w, h);
        if tex != 0 {
            library::set_banner_texture(tex, w, h);
        }
    }
    if let Ok(mut slot) = LIBRARY_RENDERER.lock() {
        *slot = Some(renderer);
    }
    // Fresh renderer = empty glyph atlas, so the CJK font is cold again: re-arm the
    // language picker's loading panel (else it freezes on the re-upload after a game).
    library::note_renderer_reset();
    // Phase 3.7 — write embedded CA bundle to SD so libcurl can verify
    // TLS certs. Cheap & idempotent (no-op if already present at the
    // right size). Done here once per `.nro` boot, not per library cycle.
    net::boot_init();
    // Make sure the user-facing root dir exists. Downloads write here
    // and the SD scan list reads from it. Idempotent (errors on EEXIST
    // are silently swallowed by `create_dir_all`).
    let _ = std::fs::create_dir_all("sdmc:/flashnx");
    log(b"library_init: standalone renderer + banner ready\n\0");
    0
}

/// Push one `.swf` path onto the library's scan list. Called by
/// `swf_picker_run` (cpp/src/swf_picker.cpp) per file. Returns 0 on success.
#[no_mangle]
pub extern "C" fn ruffle_library_add_path(path: *const c_char, mtime: u64) -> c_int {
    if path.is_null() {
        return -1;
    }
    let s = unsafe { core::ffi::CStr::from_ptr(path) };
    let Ok(p) = s.to_str() else { return -2 };
    if library::add_path(p, mtime) { 0 } else { -3 }
}

/// Record one path from the SD scan's directory listing (games AND sidecars),
/// so the per-game sidecar probes resolve in memory instead of hitting the SD.
/// Called by `scan_dir_all` for every `readdir` entry, before any `add_path`
/// for that directory.
#[no_mangle]
pub extern "C" fn ruffle_library_note_file(path: *const c_char) {
    if path.is_null() {
        return;
    }
    let s = unsafe { core::ffi::CStr::from_ptr(path) };
    if let Ok(p) = s.to_str() {
        library::note_file(p);
    }
}

/// Bracket the SD scan: `begin` loads the cached scan metadata (so an unchanged
/// game costs no file access at all), `end` rewrites it if anything missed.
#[no_mangle]
pub extern "C" fn ruffle_library_scan_begin() {
    library::scan_begin();
}

#[no_mangle]
pub extern "C" fn ruffle_library_scan_end() {
    library::scan_end();
}

/// Mark a scanned directory as fully enumerated (or confirmed absent), so the
/// index may answer "this sidecar isn't there" without an SD probe.
#[no_mangle]
pub extern "C" fn ruffle_library_note_dir(dir: *const c_char) {
    if dir.is_null() {
        return;
    }
    let s = unsafe { core::ffi::CStr::from_ptr(dir) };
    if let Ok(d) = s.to_str() {
        library::note_dir(d);
    }
}

/// Transition the library from Inactive → List/Empty. Call after the SD
/// scan has populated all entries.
#[no_mangle]
pub extern "C" fn ruffle_library_open() {
    library::open();
}

#[no_mangle]
pub extern "C" fn ruffle_library_active() -> c_int {
    if library::is_active() { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn ruffle_library_picked() -> c_int {
    if library::picked() { 1 } else { 0 }
}

/// Forward a Switch-button down-edge (e.g. "A", "Up", "Minus") to the
/// library state machine. Returns 1 if consumed, 0 otherwise.
#[no_mangle]
pub extern "C" fn ruffle_library_input(button_name: *const c_char) -> c_int {
    if button_name.is_null() {
        return 0;
    }
    let s = unsafe { core::ffi::CStr::from_ptr(button_name) };
    let Ok(b) = s.to_str() else { return 0 };
    if library::input(b) { 1 } else { 0 }
}

/// Forward the current touchscreen state to the JOUER gallery: drag to scroll,
/// tap a tile to select it, tap the selected tile again to launch. `pressed`
/// != 0 means a finger is down at `(x, y)` in screen px; 0 means no touch.
#[no_mangle]
pub extern "C" fn ruffle_library_touch(x: f32, y: f32, pressed: c_int) {
    library::touch(x, y, pressed != 0);
}

/// Render one library frame to the current GL framebuffer. C++ calls
/// `gl_context_swap` afterwards.
#[no_mangle]
pub extern "C" fn ruffle_library_render() {
    let Ok(mut slot) = LIBRARY_RENDERER.lock() else { return };
    let Some(backend) = slot.as_mut() else { return };
    library::render(backend);
}

/// 1 when the next keyboard must be FlashNX's own (`kbd_fallback.rs`): the
/// console's would crash it for want of system modules' memory. net.cpp asks
/// before each keyboard.
#[no_mangle]
pub extern "C" fn ruffle_kbd_fallback_wanted() -> c_int {
    if kbd_fallback::wanted() { 1 } else { 0 }
}

/// FlashNX's own keyboard, in place of `swkbdShow`: the same text in, the same
/// UTF-8 out in `out` (never cut inside a character), 0 when validated and -1
/// when cancelled. `in_game`: over the game, on its renderer; otherwise on the
/// launcher's. `kind`: net.cpp's KBD_TEXT, KBD_URL or KBD_FIELD; `flags` and
/// `maxlen` are a game field's (bit 0 password, 1 several lines, 2 digits).
#[no_mangle]
pub extern "C" fn ruffle_kbd_fallback(
    in_game: c_int,
    kind: c_int,
    header: *const c_char,
    guide: *const c_char,
    initial: *const c_char,
    flags: c_int,
    maxlen: c_int,
    out: *mut c_char,
    cap: c_int,
) -> c_int {
    if out.is_null() || cap < 2 {
        return -1;
    }
    let text_of = |p: *const c_char| -> std::string::String {
        if p.is_null() {
            std::string::String::new()
        } else {
            unsafe { core::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned()
        }
    };
    let kind = kbd_fallback::Kind::from_c(kind);
    let field = kind == kbd_fallback::Kind::Field;
    // As many characters as the console's keyboard is given (`swkbd_char_limit`):
    // four bytes each at most, so whatever is typed comes back whole.
    let mut max_chars = ((cap - 1) / 4).max(1) as usize;
    if field && maxlen > 0 {
        max_chars = max_chars.min(maxlen as usize);
    }
    let spec = kbd_fallback::Spec {
        header: text_of(header),
        guide: text_of(guide),
        initial: text_of(initial),
        kind,
        password: field && flags & 1 != 0,
        multiline: field && flags & 2 != 0,
        numeric: field && flags & 4 != 0,
        max_chars,
    };
    let typed = if in_game != 0 {
        let Some(state) = (unsafe { (*core::ptr::addr_of_mut!(STATE)).as_mut() }) else { return -1 };
        let Ok(mut player) = state.player.lock() else { return -1 };
        let renderer = player.renderer_mut();
        let Some(backend) = <dyn std::any::Any>::downcast_mut::<SwitchRenderBackend>(renderer) else {
            return -1;
        };
        kbd_fallback::run(backend, spec, true)
    } else {
        // The launcher's prompts run from `library::input`, never inside a
        // render: the renderer is free. Should that change, no keyboard rather
        // than a deadlock.
        let Ok(mut slot) = LIBRARY_RENDERER.try_lock() else {
            log(b"keyboard: the launcher's renderer is busy, no keyboard\n\0");
            return -1;
        };
        let Some(backend) = slot.as_mut() else { return -1 };
        kbd_fallback::run(backend, spec, false)
    };
    let Some(text) = typed else { return -1 };
    let room = (cap - 1) as usize;
    let mut end = text.len().min(room);
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out as *mut u8, end);
        *out.add(end) = 0;
    }
    0
}

/// Copy the selected SWF path into a C-owned buffer. Returns 0 on success.
/// -1 if no path was picked (user quit), -2 if `cap` is too small.
#[no_mangle]
pub extern "C" fn ruffle_library_selected_path(out: *mut c_char, cap: c_int) -> c_int {
    let Some(path) = library::selected_path() else { return -1 };
    let bytes = path.as_bytes();
    let needed = bytes.len() + 1; // +1 for NUL
    if (cap as usize) < needed {
        return -2;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, bytes.len());
        *out.add(bytes.len()) = 0;
    }
    0
}

/// Drop the standalone library renderer so its GL resources (~96 MB arena
/// + shader programs + banner texture) free BEFORE `ruffle_init` builds
/// Ruffle's own. Idempotent.
#[no_mangle]
pub extern "C" fn ruffle_library_shutdown() {
    // Nothing left in flight, and the thumbnails' textures freed while the
    // renderer and its GL context are still up.
    library::shutdown_leftovers(!library::picked());
    log(b"library_shutdown: network stopped, thumbnails freed\n\0");
    if let Ok(mut slot) = LIBRARY_RENDERER.lock() {
        if slot.is_some() {
            log(b"library_shutdown: dropping standalone renderer\n\0");
        }
        *slot = None;
    }
}

/// The game's play time, when the console closes FlashNX from a game (HOME >
/// Close, #134): no library will open again to bank it.
#[no_mangle]
pub extern "C" fn ruffle_library_bank_playtime() {
    library::bank_playtime();
}

/// Reset all per-game state so the next library cycle picks up a fresh
/// game cleanly: library entries cleared, keymap dropped (next
/// `init_for_swf` re-reads sidecar), CACHED_SWF + OVERRIDE_SWF_PATH
/// cleared (next `ruffle_init` re-reads the new pick from SD). Called by
/// C++ when the user picks QUITTER in the in-game pause menu and we
/// loop back to the library.
#[no_mangle]
pub extern "C" fn ruffle_library_reset() {
    log(b"library_reset: clearing entries / keymap / SWF cache / override\n\0");
    library::reset();
    keymap::reset();
    if let Ok(mut g) = CACHED_SWF.lock() {
        *g = None;
    }
    if let Ok(mut g) = OVERRIDE_SWF_PATH.lock() {
        *g = None;
    }
    // The page of the game left (#140, #141) has nothing to say to the next.
    if let Ok(mut g) = PAGE_CTX.lock() {
        *g = None;
    }
    if let Ok(mut g) = EI_PAGE.lock() {
        *g = EiPage::Unset;
    }
    if let Ok(mut g) = PAGE_NAV_CURRENT.lock() {
        *g = None;
    }
    if let Ok(mut g) = PAGE_NAV_PENDING.lock() {
        *g = None;
    }
    // Last: the emptiest the process ever gets between two games. `ruffle_
    // shutdown` has already dropped the player (and with it the audio worker
    // thread, so this is the single-threaded moment too), the resets above
    // have freed what the launcher held for the game that just ended, and the
    // library has not begun rebuilding itself yet. Anything still live in a
    // chunk here is live for the rest of the session.
    let trimmed = dl_trim();
    let (dl_used, dl_held, dl_segs) = dl_segments();
    log_str(&std::format!(
        "teardown: dlmalloc gave back {} MB, holds {} MB in {} segments for {} MB of blocks\n",
        trimmed / (1024 * 1024),
        dl_held / (1024 * 1024),
        dl_segs,
        dl_used / (1024 * 1024)
    ));
    log_alloc_census("teardown");
}

/// Switch button codes shared with `cpp/src/main.cpp`. Keep these in sync.
/// We map joycon → Flash key events; Mario 63 (and most AS2 Flash games)
/// use Space/Z for jump, Enter for start, arrows for movement.
pub(crate) const SK_NONE: c_int = 0;
pub(crate) const SK_SPACE: c_int = 1;
pub(crate) const SK_ENTER: c_int = 2;
pub(crate) const SK_ESCAPE: c_int = 3;
pub(crate) const SK_LEFT: c_int = 4;
pub(crate) const SK_RIGHT: c_int = 5;
pub(crate) const SK_UP: c_int = 6;
pub(crate) const SK_DOWN: c_int = 7;
pub(crate) const SK_Z: c_int = 8;
pub(crate) const SK_X: c_int = 9;
pub(crate) const SK_SHIFT: c_int = 10;
pub(crate) const SK_P: c_int = 11;
// Full alphabet — A-Z minus Z/X/P which already have constants. Order
// = alphabetical for readability; the numeric SK_* values are an
// opaque enum (only matters that they're unique and stable). Phase
// 3.3.bis (2026-05-26 nuit) — bumped from 12-key platformer subset to
// full keyboard so games binding to arbitrary letters (Flappy Bird
// "press A to jump", Mario Forever "press W to throw", etc.) work.
pub(crate) const SK_A: c_int = 12;
pub(crate) const SK_B: c_int = 13;
pub(crate) const SK_C: c_int = 14;
pub(crate) const SK_D: c_int = 15;
pub(crate) const SK_E: c_int = 16;
pub(crate) const SK_F: c_int = 17;
pub(crate) const SK_G: c_int = 18;
pub(crate) const SK_H: c_int = 19;
pub(crate) const SK_I: c_int = 20;
pub(crate) const SK_J: c_int = 21;
pub(crate) const SK_K: c_int = 22;
pub(crate) const SK_L: c_int = 23;
pub(crate) const SK_M: c_int = 24;
pub(crate) const SK_N: c_int = 25;
pub(crate) const SK_O: c_int = 26;
pub(crate) const SK_Q: c_int = 27;
pub(crate) const SK_R: c_int = 28;
pub(crate) const SK_S: c_int = 29;
pub(crate) const SK_T: c_int = 30;
pub(crate) const SK_U: c_int = 31;
pub(crate) const SK_V: c_int = 32;
pub(crate) const SK_W: c_int = 33;
pub(crate) const SK_Y: c_int = 34;
// Digits 0-9.
pub(crate) const SK_0: c_int = 35;
pub(crate) const SK_1: c_int = 36;
pub(crate) const SK_2: c_int = 37;
pub(crate) const SK_3: c_int = 38;
pub(crate) const SK_4: c_int = 39;
pub(crate) const SK_5: c_int = 40;
pub(crate) const SK_6: c_int = 41;
pub(crate) const SK_7: c_int = 42;
pub(crate) const SK_8: c_int = 43;
pub(crate) const SK_9: c_int = 44;
// Common non-letter keys.
pub(crate) const SK_TAB: c_int = 45;
pub(crate) const SK_BACKSPACE: c_int = 46;
pub(crate) const SK_CONTROL: c_int = 47;
pub(crate) const SK_ALT: c_int = 48;
// Pseudo-codes: NOT keyboard keys. A button bound to one of these fires a mouse
// click at the cursor instead of a key event — the C++ in-game loop routes them
// to `ruffle_handle_mouse_button` / `ruffle_handle_mouse_right`. `key_descriptor`
// returns None for them, so they never reach `ruffle_handle_key`.
pub(crate) const SK_MOUSE_LEFT: c_int = 49;
pub(crate) const SK_MOUSE_RIGHT: c_int = 50;
// Numpad digits 0-9 (Flash key codes 96-105, distinct from the top-row digits
// 48-57). Many 2-player Flash games hard-code P2 to the keypad (Bleach vs Naruto
// P2 = Numpad 1-6, KOF Wing). Added via PR #46 (YuQiyang).
pub(crate) const SK_NUMPAD0: c_int = 51;
pub(crate) const SK_NUMPAD1: c_int = 52;
pub(crate) const SK_NUMPAD2: c_int = 53;
pub(crate) const SK_NUMPAD3: c_int = 54;
pub(crate) const SK_NUMPAD4: c_int = 55;
pub(crate) const SK_NUMPAD5: c_int = 56;
pub(crate) const SK_NUMPAD6: c_int = 57;
pub(crate) const SK_NUMPAD7: c_int = 58;
pub(crate) const SK_NUMPAD8: c_int = 59;
pub(crate) const SK_NUMPAD9: c_int = 60;
// Function keys F1-F12 (issue #57 — games that hard-code F1..F12 for menus /
// hotkeys). Contiguous 61-72 so `key_descriptor` can range-match.
pub(crate) const SK_F1: c_int = 61;
pub(crate) const SK_F2: c_int = 62;
pub(crate) const SK_F3: c_int = 63;
pub(crate) const SK_F4: c_int = 64;
pub(crate) const SK_F5: c_int = 65;
pub(crate) const SK_F6: c_int = 66;
pub(crate) const SK_F7: c_int = 67;
pub(crate) const SK_F8: c_int = 68;
pub(crate) const SK_F9: c_int = 69;
pub(crate) const SK_F10: c_int = 70;
pub(crate) const SK_F11: c_int = 71;
pub(crate) const SK_F12: c_int = 72;
// Punctuation / symbol keys on the main block — so the visual keyboard picker
// (issue #55) can offer a full PC layout, and games reading `-`/`=`/etc. work.
pub(crate) const SK_MINUS: c_int = 73; // `-` (Minus)
pub(crate) const SK_EQUALS: c_int = 74; // `=`
pub(crate) const SK_LBRACKET: c_int = 75; // `[`
pub(crate) const SK_RBRACKET: c_int = 76; // `]`
pub(crate) const SK_SEMICOLON: c_int = 77; // `;`
pub(crate) const SK_QUOTE: c_int = 78; // `'`
pub(crate) const SK_COMMA: c_int = 79; // `,`
pub(crate) const SK_PERIOD: c_int = 80; // `.`
pub(crate) const SK_SLASH: c_int = 81; // `/`
pub(crate) const SK_BACKSLASH: c_int = 82; // `\`
pub(crate) const SK_BACKQUOTE: c_int = 83; // backquote
// Numpad operators (distinct keycodes from the main block). The picker's `+`
// maps here (there is no lone `+` physical key — it's Shift+= on a real board),
// which is also what most Flash zoom controls poll.
pub(crate) const SK_NUMPAD_ADD: c_int = 84; // `+`
pub(crate) const SK_NUMPAD_SUB: c_int = 85; // `-` (keypad)
pub(crate) const SK_NUMPAD_MUL: c_int = 86; // `*`
pub(crate) const SK_NUMPAD_DIV: c_int = 87; // `/` (keypad)
pub(crate) const SK_NUMPAD_DECIMAL: c_int = 88; // `.` (keypad)
pub(crate) const SK_NUMPAD_ENTER: c_int = 89; // keypad Enter
// Caps Lock (Flash keyCode 20). Niche, but some games gate a mechanic on it:
// "This is the Only Level" stage 24 (issue #61) opens the exit gate ONLY while
// Caps Lock is held. Ruffle maps PhysicalKey::CapsLock -> KeyCode 20 and, on a
// synthesised KeyDown, both add_key(20) and toggle_key(20) fire — so a button
// bound here drives Key.isDown(20) AND Key.isToggled(20) with no extra plumbing.
pub(crate) const SK_CAPSLOCK: c_int = 90;

// Pseudo-code, like the two mouse buttons: opens the console keyboard instead of
// sending a key. Ruffle raises the keyboard on its own when an editable field
// takes focus, but only for fields it recognises as focused — a game whose text
// box it does not track leaves the player with no way in at all. Bound to a
// button, this is that way in. `key_descriptor` returns None for it.
pub(crate) const SK_KEYBOARD: c_int = 91;

fn key_descriptor(code: c_int) -> Option<KeyDescriptor> {
    let (physical, logical) = match code {
        SK_SPACE => (PhysicalKey::Space, LogicalKey::Character(' ')),
        SK_ENTER => (PhysicalKey::Enter, LogicalKey::Named(NamedKey::Enter)),
        SK_ESCAPE => (PhysicalKey::Escape, LogicalKey::Named(NamedKey::Escape)),
        SK_LEFT => (PhysicalKey::ArrowLeft, LogicalKey::Named(NamedKey::ArrowLeft)),
        SK_RIGHT => (PhysicalKey::ArrowRight, LogicalKey::Named(NamedKey::ArrowRight)),
        SK_UP => (PhysicalKey::ArrowUp, LogicalKey::Named(NamedKey::ArrowUp)),
        SK_DOWN => (PhysicalKey::ArrowDown, LogicalKey::Named(NamedKey::ArrowDown)),
        SK_SHIFT => (PhysicalKey::ShiftLeft, LogicalKey::Named(NamedKey::Shift)),
        // A-Z (alphabetical). Each is a physical KeyX + logical char
        // 'x' (lowercase — Flash treats the logical key as the
        // unmodified char; Shift is handled separately).
        SK_A => (PhysicalKey::KeyA, LogicalKey::Character('a')),
        SK_B => (PhysicalKey::KeyB, LogicalKey::Character('b')),
        SK_C => (PhysicalKey::KeyC, LogicalKey::Character('c')),
        SK_D => (PhysicalKey::KeyD, LogicalKey::Character('d')),
        SK_E => (PhysicalKey::KeyE, LogicalKey::Character('e')),
        SK_F => (PhysicalKey::KeyF, LogicalKey::Character('f')),
        SK_G => (PhysicalKey::KeyG, LogicalKey::Character('g')),
        SK_H => (PhysicalKey::KeyH, LogicalKey::Character('h')),
        SK_I => (PhysicalKey::KeyI, LogicalKey::Character('i')),
        SK_J => (PhysicalKey::KeyJ, LogicalKey::Character('j')),
        SK_K => (PhysicalKey::KeyK, LogicalKey::Character('k')),
        SK_L => (PhysicalKey::KeyL, LogicalKey::Character('l')),
        SK_M => (PhysicalKey::KeyM, LogicalKey::Character('m')),
        SK_N => (PhysicalKey::KeyN, LogicalKey::Character('n')),
        SK_O => (PhysicalKey::KeyO, LogicalKey::Character('o')),
        SK_P => (PhysicalKey::KeyP, LogicalKey::Character('p')),
        SK_Q => (PhysicalKey::KeyQ, LogicalKey::Character('q')),
        SK_R => (PhysicalKey::KeyR, LogicalKey::Character('r')),
        SK_S => (PhysicalKey::KeyS, LogicalKey::Character('s')),
        SK_T => (PhysicalKey::KeyT, LogicalKey::Character('t')),
        SK_U => (PhysicalKey::KeyU, LogicalKey::Character('u')),
        SK_V => (PhysicalKey::KeyV, LogicalKey::Character('v')),
        SK_W => (PhysicalKey::KeyW, LogicalKey::Character('w')),
        SK_X => (PhysicalKey::KeyX, LogicalKey::Character('x')),
        SK_Y => (PhysicalKey::KeyY, LogicalKey::Character('y')),
        SK_Z => (PhysicalKey::KeyZ, LogicalKey::Character('z')),
        // 0-9.
        SK_0 => (PhysicalKey::Digit0, LogicalKey::Character('0')),
        SK_1 => (PhysicalKey::Digit1, LogicalKey::Character('1')),
        SK_2 => (PhysicalKey::Digit2, LogicalKey::Character('2')),
        SK_3 => (PhysicalKey::Digit3, LogicalKey::Character('3')),
        SK_4 => (PhysicalKey::Digit4, LogicalKey::Character('4')),
        SK_5 => (PhysicalKey::Digit5, LogicalKey::Character('5')),
        SK_6 => (PhysicalKey::Digit6, LogicalKey::Character('6')),
        SK_7 => (PhysicalKey::Digit7, LogicalKey::Character('7')),
        SK_8 => (PhysicalKey::Digit8, LogicalKey::Character('8')),
        SK_9 => (PhysicalKey::Digit9, LogicalKey::Character('9')),
        // Common modifier / control keys.
        SK_TAB => (PhysicalKey::Tab, LogicalKey::Named(NamedKey::Tab)),
        SK_BACKSPACE => (PhysicalKey::Backspace, LogicalKey::Named(NamedKey::Backspace)),
        SK_CONTROL => (PhysicalKey::ControlLeft, LogicalKey::Named(NamedKey::Control)),
        SK_ALT => (PhysicalKey::AltLeft, LogicalKey::Named(NamedKey::Alt)),
        // Caps Lock — Flash keyCode 20. Logical mapping drives the code; a held
        // button gives Key.isDown(20) (issue #61, "This is the Only Level" st.24).
        SK_CAPSLOCK => (PhysicalKey::CapsLock, LogicalKey::Named(NamedKey::CapsLock)),
        // Numpad 0-9 — the KeyLocation::Numpad below makes Ruffle emit the
        // distinct keypad codes (96-105) these games listen for.
        SK_NUMPAD0 => (PhysicalKey::Numpad0, LogicalKey::Character('0')),
        SK_NUMPAD1 => (PhysicalKey::Numpad1, LogicalKey::Character('1')),
        SK_NUMPAD2 => (PhysicalKey::Numpad2, LogicalKey::Character('2')),
        SK_NUMPAD3 => (PhysicalKey::Numpad3, LogicalKey::Character('3')),
        SK_NUMPAD4 => (PhysicalKey::Numpad4, LogicalKey::Character('4')),
        SK_NUMPAD5 => (PhysicalKey::Numpad5, LogicalKey::Character('5')),
        SK_NUMPAD6 => (PhysicalKey::Numpad6, LogicalKey::Character('6')),
        SK_NUMPAD7 => (PhysicalKey::Numpad7, LogicalKey::Character('7')),
        SK_NUMPAD8 => (PhysicalKey::Numpad8, LogicalKey::Character('8')),
        SK_NUMPAD9 => (PhysicalKey::Numpad9, LogicalKey::Character('9')),
        // Function keys F1-F12. Physical + logical are both the named key; no
        // printable char, so they never take the TextInput/keyPress path.
        SK_F1 => (PhysicalKey::F1, LogicalKey::Named(NamedKey::F1)),
        SK_F2 => (PhysicalKey::F2, LogicalKey::Named(NamedKey::F2)),
        SK_F3 => (PhysicalKey::F3, LogicalKey::Named(NamedKey::F3)),
        SK_F4 => (PhysicalKey::F4, LogicalKey::Named(NamedKey::F4)),
        SK_F5 => (PhysicalKey::F5, LogicalKey::Named(NamedKey::F5)),
        SK_F6 => (PhysicalKey::F6, LogicalKey::Named(NamedKey::F6)),
        SK_F7 => (PhysicalKey::F7, LogicalKey::Named(NamedKey::F7)),
        SK_F8 => (PhysicalKey::F8, LogicalKey::Named(NamedKey::F8)),
        SK_F9 => (PhysicalKey::F9, LogicalKey::Named(NamedKey::F9)),
        SK_F10 => (PhysicalKey::F10, LogicalKey::Named(NamedKey::F10)),
        SK_F11 => (PhysicalKey::F11, LogicalKey::Named(NamedKey::F11)),
        SK_F12 => (PhysicalKey::F12, LogicalKey::Named(NamedKey::F12)),
        // Punctuation — physical drives the Flash keyCode, logical the char.
        SK_MINUS => (PhysicalKey::Minus, LogicalKey::Character('-')),
        SK_EQUALS => (PhysicalKey::Equal, LogicalKey::Character('=')),
        SK_LBRACKET => (PhysicalKey::BracketLeft, LogicalKey::Character('[')),
        SK_RBRACKET => (PhysicalKey::BracketRight, LogicalKey::Character(']')),
        SK_SEMICOLON => (PhysicalKey::Semicolon, LogicalKey::Character(';')),
        SK_QUOTE => (PhysicalKey::Quote, LogicalKey::Character('\'')),
        SK_COMMA => (PhysicalKey::Comma, LogicalKey::Character(',')),
        SK_PERIOD => (PhysicalKey::Period, LogicalKey::Character('.')),
        SK_SLASH => (PhysicalKey::Slash, LogicalKey::Character('/')),
        SK_BACKSLASH => (PhysicalKey::Backslash, LogicalKey::Character('\\')),
        SK_BACKQUOTE => (PhysicalKey::Backquote, LogicalKey::Character('`')),
        // Numpad operators (KeyLocation::Numpad below gives them the keypad codes).
        SK_NUMPAD_ADD => (PhysicalKey::NumpadAdd, LogicalKey::Character('+')),
        SK_NUMPAD_SUB => (PhysicalKey::NumpadSubtract, LogicalKey::Character('-')),
        SK_NUMPAD_MUL => (PhysicalKey::NumpadMultiply, LogicalKey::Character('*')),
        SK_NUMPAD_DIV => (PhysicalKey::NumpadDivide, LogicalKey::Character('/')),
        SK_NUMPAD_DECIMAL => (PhysicalKey::NumpadDecimal, LogicalKey::Character('.')),
        SK_NUMPAD_ENTER => (PhysicalKey::NumpadEnter, LogicalKey::Named(NamedKey::Enter)),
        _ => return None,
    };
    let key_location = if (SK_NUMPAD0..=SK_NUMPAD9).contains(&code)
        || (SK_NUMPAD_ADD..=SK_NUMPAD_ENTER).contains(&code)
    {
        KeyLocation::Numpad
    } else {
        KeyLocation::Standard
    };
    Some(KeyDescriptor {
        physical_key: physical,
        logical_key: logical,
        key_location,
    })
}

/// Forward a key event from the C++ side. `code` is one of the `SK_*`
/// constants above. `down = true` for press, `false` for release.
#[no_mangle]
pub extern "C" fn ruffle_handle_key(code: c_int, down: bool) {
    if code == SK_NONE {
        return;
    }
    let Some(key) = key_descriptor(code) else {
        return;
    };
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    // Ruffle dispatches an AVM1 button `keyPress` (and `onClipEvent(keyPress)`)
    // for a PRINTABLE character from a TextInput event — only special keys
    // (arrows, Enter, Escape, …) come from KeyDown (see
    // `ButtonKeyCode::from_input_event` in ruffle_core::events). We synthesise
    // keys from controller buttons and emit ONLY KeyDown/KeyUp, so a button
    // bound to a letter/digit/space fed `Key.isDown` polling (movement, pickup)
    // but never fired a game's char keyPress handler — e.g. Scooby-Doo: Mayan
    // Monster Mayhem reads H (help) and S/T (switch inventory object) as
    // `keyPress` conditions, so they did nothing no matter which button you
    // mapped to them, while arrow movement + space-as-isDown worked. Emit the
    // matching TextInput right after the KeyDown, exactly as a real keyboard
    // would, so those keyPress handlers fire. Press only — TextInput has no up.
    let text_codepoint = if down {
        match &key.logical_key {
            LogicalKey::Character(c) if ('\u{20}'..='\u{7e}').contains(c) => Some(*c),
            _ => None,
        }
    } else {
        None
    };
    let event = if down {
        PlayerEvent::KeyDown { key }
    } else {
        PlayerEvent::KeyUp { key }
    };
    if let Ok(mut p) = state.player.lock() {
        p.handle_event(event);
        if let Some(codepoint) = text_codepoint {
            p.handle_event(PlayerEvent::TextInput { codepoint });
        }
    }
}

/// The pointer is off the stage until used, and again after this long without
/// a move or a click (`ruffle_init`, `render_frame_with_dt`).
const POINTER_IDLE_S: u64 = 5;
/// Whether the pointer leaves the stage when unused (`pointeridle.off`: never).
static POINTER_IDLE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);
/// The pointer is on the stage because it was used, and when it last was
/// (`ruffle_tick_now` ticks).
static POINTER_ON_STAGE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static POINTER_LAST_USE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// A move or a click of the pointer: on the stage, until it rests again.
fn note_pointer_use(p: &mut ruffle_core::Player) {
    p.set_mouse_in_stage(true);
    if POINTER_IDLE.load(core::sync::atomic::Ordering::Relaxed) {
        POINTER_LAST_USE.store(unsafe { ruffle_tick_now() }, core::sync::atomic::Ordering::Relaxed);
        POINTER_ON_STAGE.store(true, core::sync::atomic::Ordering::Relaxed);
    }
}

/// Move the virtual cursor to `(x, y)` in screen pixels and forward a
/// `MouseMove` event to the Player. Called from C++ when the right stick
/// is deflected or a touch event happens.
#[no_mangle]
pub extern "C" fn ruffle_handle_mouse_move(x: c_int, y: c_int) {
    move_cursor(x, y, true);
}

/// Place the virtual cursor without it counting as a use of the pointer: in
/// the middle when a game starts or restarts, or where it already is after the
/// screen's framing changed. It stays off the stage until the player moves it
/// (see `ruffle_init`): the first build of this centred it with
/// `ruffle_handle_mouse_move` and the picking never stopped. Otherwise as
/// `ruffle_handle_mouse_move`.
#[no_mangle]
pub extern "C" fn ruffle_place_mouse(x: c_int, y: c_int) {
    move_cursor(x, y, false);
}

fn move_cursor(x: c_int, y: c_int, used: bool) {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    // The C++ side speaks in PHYSICAL screen pixels; the player thinks in the
    // logical viewport, which is portrait and turned. Undo the turn here, at the
    // single point where the outside world's coordinates come in -- anything
    // further downstream would have to know about rotation too.
    let px = x.clamp(0, VIEWPORT_W as c_int) as f32;
    let py = y.clamp(0, VIEWPORT_H as c_int) as f32;
    let pw = VIEWPORT_W as f32;
    let ph = VIEWPORT_H as f32;
    let unrotate = |ax: f32, ay: f32| match crate::backend::render::game_rotation() {
        1 => (ay, pw - ax),
        2 => (pw - ax, ph - ay),
        3 => (ph - ay, ax),
        _ => (ax, ay),
    };
    // Where to DRAW the crosshair: exactly where the stick put it.
    let (cx, cy) = unrotate(px, py);
    state.cursor_x = cx;
    state.cursor_y = cy;
    // What it POINTS AT: undo the free zoom first, in physical screen space,
    // because that is the order `world_matrix` composed it in (zoom after turn).
    // Skipping this is not a subtle error -- at 200% every click lands at half
    // its distance from the middle of the screen.
    let zp = crate::backend::render::game_zoom_percent();
    let (sx, sy) = if zp == 100 {
        (px, py)
    } else {
        let z = zp as f32 / 100.0;
        let (ox, oy) = crate::backend::render::game_pan();
        (
            (px - ox as f32 - pw * 0.5 * (1.0 - z)) / z,
            (py - oy as f32 - ph * 0.5 * (1.0 - z)) / z,
        )
    };
    let (gx, gy) = unrotate(sx, sy);
    state.cursor_stage_x = gx;
    state.cursor_stage_y = gy;
    // Ruffle's viewport is in screen pixels, denser than the logical ones on
    // a TV (#144).
    let k = crate::backend::render::render_scale() as f64;
    if let Ok(mut p) = state.player.lock() {
        // The pointer is used: it is on the stage (see `ruffle_init`).
        if used {
            note_pointer_use(&mut p);
        }
        p.handle_event(PlayerEvent::MouseMove {
            x: gx as f64 * k,
            y: gy as f64 * k,
        });
    }
}

/// Click / release the left mouse button at the current cursor position.
/// `down = true` for press, `false` for release.
fn handle_mouse_button_impl(button: MouseButton, down: bool) {
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return,
        }
    };
    state.cursor_clicked = down;
    // The STAGE point, not the screen one: see `cursor_stage_x`. In Ruffle's
    // screen pixels, as `move_cursor` sends it (#144).
    let k = crate::backend::render::render_scale() as f64;
    let x = state.cursor_stage_x as f64 * k;
    let y = state.cursor_stage_y as f64 * k;
    if let Ok(mut p) = state.player.lock() {
        let event = if down {
            PlayerEvent::MouseDown {
                x,
                y,
                button,
                index: None,
            }
        } else {
            PlayerEvent::MouseUp { x, y, button }
        };
        note_pointer_use(&mut p);
        p.handle_event(event);
    }
}

/// Left mouse button at the cursor. `down = true` press, `false` release.
#[no_mangle]
pub extern "C" fn ruffle_handle_mouse_button(down: bool) {
    handle_mouse_button_impl(MouseButton::Left, down);
}

/// Right mouse button at the cursor (a button bound to "Right click"). Lets Flash
/// games that use the right click (context actions, secondary fire) be played
/// without a physical mouse.
#[no_mangle]
pub extern "C" fn ruffle_handle_mouse_right(down: bool) {
    handle_mouse_button_impl(MouseButton::Right, down);
}

/// Returns 1 (clearing the flag) if Ruffle's focus tracker asked us to raise
/// the software keyboard since the last poll — i.e. an editable TextField just
/// gained focus (the user clicked it, re-clicked it, or it was focused by AS
/// code). Returns 0 otherwise. The C++ game loop polls this once per frame and,
/// when set, runs swkbd via `ruffle_keyboard_field` + `ruffle_keyboard_submit`.
#[no_mangle]
pub extern "C" fn ruffle_keyboard_take_request() -> c_int {
    if backend::ui::take_keyboard_request() {
        1
    } else {
        0
    }
}

/// Raise the same request by hand, from a button bound to `SK_KEYBOARD`. The
/// automatic path only fires for a field Ruffle tracks as focused; this one does
/// not care, which is the entire point of having it.
#[no_mangle]
pub extern "C" fn ruffle_keyboard_request_manual() {
    backend::ui::request_keyboard_manual();
}

/// Type `text` into the movie as if it came from a keyboard: for each character
/// a KeyDown, the matching TextInput, then a KeyUp.
///
/// This is the fallback when the manual keyboard opens with no editable field
/// focused, where `ruffle_keyboard_submit` has nothing to write into. TextInput
/// is what an EditText consumes and also what fires an AVM1 `keyPress` handler
/// (see the note in `ruffle_handle_key`), so a game with its own text box still
/// receives what was typed. Returns the number of characters sent.
#[no_mangle]
pub extern "C" fn ruffle_keyboard_type_text(text: *const c_char) -> c_int {
    if text.is_null() {
        return 0;
    }
    let Ok(s) = (unsafe { core::ffi::CStr::from_ptr(text) }).to_str() else {
        return 0;
    };
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return 0,
        }
    };
    let Ok(mut p) = state.player.lock() else {
        return 0;
    };
    let mut sent = 0;
    for c in s.chars() {
        // The key half is best-effort: only characters that map to one of our
        // Switch key codes carry a KeyDown/KeyUp, the rest are text only.
        let key = char_key_code(c).and_then(key_descriptor);
        // With no field focused, the only consumer left is the AVM1 keyPress
        // handler, and the SWF format defines that over ASCII 32..126 only
        // (`ButtonKeyCode::from_input_event` refuses anything else). So a
        // character typed in Chinese lands nowhere on THIS path, and the count
        // has to say so: the keyboard accepts the input (issue #75), a game
        // with a real text field receives it through `ruffle_keyboard_submit`,
        // and here it is silently dropped. Counting it as sent would be a lie
        // the caller cannot check.
        let deliverable = key.is_some() || matches!(c as u32, 32..=126);
        if let Some(k) = key.clone() {
            p.handle_event(PlayerEvent::KeyDown { key: k });
        }
        p.handle_event(PlayerEvent::TextInput { codepoint: c });
        if let Some(k) = key {
            p.handle_event(PlayerEvent::KeyUp { key: k });
        }
        if deliverable {
            sent += 1;
        }
    }
    sent
}

/// The header of the keyboard a game's text field opens, in the menu language,
/// copied into `out` (UTF-8, NUL-terminated, cut on a character boundary to fit
/// `cap`). Every other keyboard header comes from the string tables; this one
/// was "Text input" in every language. Returns 1, or 0 when `out` is unusable.
#[no_mangle]
pub extern "C" fn ruffle_keyboard_header(out: *mut c_char, cap: c_int) -> c_int {
    if out.is_null() || cap < 1 {
        return 0;
    }
    let text = loc_ui::ui().kbd_game_text_header;
    let mut n = text.len().min(cap as usize - 1);
    while n > 0 && !text.is_char_boundary(n) {
        n -= 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out as *mut u8, n);
        *out.add(n) = 0;
    }
    1
}

/// Switch key code for a printable character, when one exists. Only the keys the
/// mapper already knows about: letters (typed unshifted), digits, space.
fn char_key_code(c: char) -> Option<c_int> {
    let code = match c.to_ascii_lowercase() {
        ' ' => SK_SPACE,
        '\n' | '\r' => SK_ENTER,
        'a' => SK_A, 'b' => SK_B, 'c' => SK_C, 'd' => SK_D, 'e' => SK_E,
        'f' => SK_F, 'g' => SK_G, 'h' => SK_H, 'i' => SK_I, 'j' => SK_J,
        'k' => SK_K, 'l' => SK_L, 'm' => SK_M, 'n' => SK_N, 'o' => SK_O,
        'p' => SK_P, 'q' => SK_Q, 'r' => SK_R, 's' => SK_S, 't' => SK_T,
        'u' => SK_U, 'v' => SK_V, 'w' => SK_W, 'x' => SK_X, 'y' => SK_Y,
        'z' => SK_Z,
        '0' => SK_0, '1' => SK_1, '2' => SK_2, '3' => SK_3, '4' => SK_4,
        '5' => SK_5, '6' => SK_6, '7' => SK_7, '8' => SK_8, '9' => SK_9,
        _ => return None,
    };
    Some(code)
}

/// Describe the focused editable TextField so C++ can configure swkbd to match
/// it. Pre-fills `out` with the field's current text (UTF-8, NUL-terminated,
/// truncated to `cap` on a char boundary), sets `*out_flags` (bit0 = password,
/// bit1 = multiline, bit2 = digits-only → numeric keypad) and `*out_max` (the
/// field's max char count, 0 = unlimited). Returns 1 if a focused editable
/// field exists, 0 otherwise (in which case the outputs are left untouched).
#[no_mangle]
pub extern "C" fn ruffle_keyboard_field(
    out: *mut c_char,
    cap: c_int,
    out_flags: *mut c_int,
    out_max: *mut c_int,
) -> c_int {
    if out.is_null() || cap < 1 {
        return 0;
    }
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return 0,
        }
    };
    let Ok(mut p) = state.player.lock() else {
        return 0;
    };
    let info = p.mutate_with_update_context(|context| {
        let et = context.focus_tracker.get_as_edit_text()?;
        if !et.is_editable() {
            return None;
        }
        let text = et.text().to_utf8_lossy().into_owned();
        let mut flags: c_int = 0;
        if et.is_password() {
            flags |= 1;
        }
        if et.is_multiline() {
            flags |= 2;
        }
        // A digits-only `restrict` is a strong hint that the field wants a
        // numeric keypad (high-score initials are letters, but level passwords
        // and numeric entries are often restricted to 0-9).
        if let Some(r) = et.restrict() {
            let r = r.to_utf8_lossy();
            if !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()) {
                flags |= 4;
            }
        }
        Some((text, flags, et.max_chars()))
    });
    let Some((text, flags, max_chars)) = info else {
        return 0;
    };
    // Pre-fill: truncate to cap-1 bytes ending on a UTF-8 char boundary.
    let bytes = text.as_bytes();
    let mut n = bytes.len().min(cap as usize - 1);
    while n > 0 && !text.is_char_boundary(n) {
        n -= 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, n);
        *out.add(n) = 0;
        if !out_flags.is_null() {
            *out_flags = flags;
        }
        if !out_max.is_null() {
            *out_max = max_chars;
        }
    }
    1
}

/// Replace the focused editable TextField's content with `text` (UTF-8, the
/// string swkbd returned). Routed through Ruffle's normal text events
/// (select-all, then per-character TextInput) so the SWF's change handlers fire
/// exactly as if the user had typed — many games update on TextInput/onChanged.
/// Newlines map to Enter (for multiline fields). Returns 0 on success, -1 if no
/// editable field is focused (avoids a stray select-all hitting the stage).
#[no_mangle]
pub extern "C" fn ruffle_keyboard_submit(text: *const c_char) -> c_int {
    if text.is_null() {
        return -1;
    }
    let s = unsafe { core::ffi::CStr::from_ptr(text) };
    let Ok(s) = s.to_str() else {
        return -1;
    };
    let state = unsafe {
        match (*core::ptr::addr_of_mut!(STATE)).as_mut() {
            Some(s) => s,
            None => return -1,
        }
    };
    let Ok(mut p) = state.player.lock() else {
        return -1;
    };
    let has_field = p.mutate_with_update_context(|context| {
        context
            .focus_tracker
            .get_as_edit_text()
            .is_some_and(|et| et.is_editable())
    });
    if !has_field {
        return -1;
    }
    // Select the whole field, then retype: the first inserted character
    // replaces the selection and the rest append. If `text` is empty we delete
    // the selection instead, clearing the field.
    p.handle_event(PlayerEvent::TextControl {
        code: TextControlCode::SelectAll,
    });
    if s.is_empty() {
        p.handle_event(PlayerEvent::TextControl {
            code: TextControlCode::Backspace,
        });
    } else {
        for c in s.chars() {
            match c {
                '\r' => {}
                '\n' => {
                    p.handle_event(PlayerEvent::TextControl {
                        code: TextControlCode::Enter,
                    });
                }
                _ => {
                    p.handle_event(PlayerEvent::TextInput { codepoint: c });
                }
            }
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn ruffle_shutdown() {
    unsafe {
        STATE = None;
    }
    // Every save the game queued, its last flushes included, is on the card
    // before anything else (the library, a delete, the app quitting) runs.
    crate::backend::storage::drain_saves();
    // The level database a game's server ran on (Happy Wheels, #130), closed
    // with its game: a delete of the game must find it free.
    crate::backend::hwserver::close();
    // The native music emulators the game left (gme.rs): its Player is gone.
    ruffle_core::flashnx_gme::reset();
    // Before the SESSION END marker, so its summary line counts as the game's.
    crate::clock_auto::end_game();
    keymap::GYRO_MODE.store(keymap::GYRO_OFF, core::sync::atomic::Ordering::Relaxed);
    // Profiling build only (the map is empty otherwise): where each compiled
    // op of this game starts, for `temp/perf-tools/jit_ops.py`. Overwritten by
    // every game, so it describes the last one.
    let map = ruffle_core::jit_map_text();
    if !map.is_empty() {
        let rc = unsafe {
            swf_picker_write_file(
                c"sdmc:/switch/FlashNX/jitmap.txt".as_ptr(),
                map.as_ptr(),
                map.len() as u32,
            )
        };
        log_str(&std::format!("jit: op map {} bytes written rc={}\n", map.len(), rc));
    }
    // Closes the window the SESSION START marker opened. The ring does not stop
    // at the end of a game — SIGNALER UN BUG is only reachable by quitting one,
    // so every report's tail ends in launcher traffic — and nothing said where
    // the game's own lines stopped. Logged after the teardown, not before, so
    // whatever the Player drops on its way out still counts as the game's.
    log_str(&std::format!(
        "=== SESSION END: {} (everything below is the launcher) ===\n",
        crate::bugreport::ring_game(),
    ));
    // The ExternalInterface tables belong to the MOVIE, not to the process, and
    // these two outlived it: the launcher tears the player down between games
    // and builds a new one, so game B started with game A's registered callback
    // names still listed and, worse, with anything still queued for A waiting to
    // be called on B's first frame. `queue_container_callback` matches by name
    // without case, so a name two games happen to share was enough to fire a
    // callback into a movie that never asked for it.
    if let Ok(mut c) = EI_CALLBACKS.lock() {
        c.clear();
    }
    if let Ok(mut q) = EI_PENDING.lock() {
        q.clear();
    }
}

#[no_mangle]
pub unsafe extern "Rust" fn __getrandom_v03_custom(
    dest: *mut u8,
    len: usize,
) -> Result<(), getrandom::Error> {
    use core::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(0x9E3779B97F4A7C15);
    let mut state = SEED.load(Ordering::Relaxed);
    for i in 0..len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *dest.add(i) = (state.wrapping_mul(0x2545F4914F6CDD1D) >> 32) as u8;
    }
    SEED.store(state, Ordering::Relaxed);
    Ok(())
}

fn log(msg_nul: &[u8]) {
    unsafe { ruffle_log_cstr(msg_nul.as_ptr() as *const c_char) };
}

fn log_str(s: &str) {
    let mut bytes = s.as_bytes().to_vec();
    bytes.push(0);
    unsafe { ruffle_log_cstr(bytes.as_ptr() as *const c_char) };
}

/// Turn the small-object cache off for the whole process. Called from C++ at
/// boot when `sdmc:/switch/FlashNX/noalloc.on` exists, before the worker thread
/// starts — so before any Rust allocation, and therefore before the region
/// would have been reserved. Exists so a game can be measured with and without
/// the cache without swapping builds.
#[no_mangle]
pub extern "C" fn ruffle_alloc_force_off() {
    counting_alloc::FORCE_OFF.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Send medium blocks back to newlib instead of dlmalloc, for an A/B on the
/// same build: `sdmc:/switch/FlashNX/dlmalloc.off`, read at boot like
/// `noalloc.on`. Returns false when it came too late (dlmalloc had already
/// served a block) and was ignored.
#[no_mangle]
pub extern "C" fn ruffle_dlmalloc_force_off() -> bool {
    counting_alloc::dl_force_off()
}

/// dlmalloc: (bytes in use by Rust, bytes of segments held, segment count),
/// printed as `dlMB=used/held(count)`.
/// See `counting_alloc::dl_trim`.
pub(crate) fn dl_trim() -> u64 {
    counting_alloc::dl_trim()
}

pub(crate) fn dl_segments() -> (u64, u64, usize) {
    use std::sync::atomic::Ordering::Relaxed;
    (
        counting_alloc::DL_INUSE.load(Relaxed),
        counting_alloc::DL_SEG_BYTES.load(Relaxed),
        counting_alloc::DL_SEGS.load(Relaxed),
    )
}
