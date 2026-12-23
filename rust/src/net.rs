//! Phase 3.7 — archive.org import layer (HTTPS via C++ libcurl).
//!
//! Splits the work between Rust and C++ along the natural boundary:
//!   - C++ does the curl + TLS + file I/O work (see `cpp/src/net.cpp`).
//!   - Rust does URL parsing, JSON parsing, and state transitions.
//!
//! The CA bundle (Mozilla's ca-bundle.crt from msys2, ~228 KB) is embedded
//! here via `include_bytes!` and written to SD at boot. We pay 228 KB in
//! the .nro but skip a runtime download (the user couldn't bootstrap
//! HTTPS without already having HTTPS).

use core::ffi::{c_char, c_int};

extern "C" {
    // 0 when the console has no IP address (ruffle_bridge.cpp `net_state`).
    fn flashnx_online() -> c_int;
    fn write_cacert_to_sd(data: *const c_char, len: c_int) -> c_int;
    fn https_get_into_buf(url: *const c_char, buf: *mut c_char, cap: c_int) -> c_int;
    // Synchronous HTTPS POST with a JSON body (bug-report relay). Same return
    // contract as https_get_into_buf (-1 init, -2 transfer, -3 overflow).
    fn https_post_json(url: *const c_char, body: *const c_char, buf: *mut c_char, cap: c_int) -> c_int;
    // Fills `out` with a short description of the last transfer failure
    // ("curl 60 (...) http 0"). Read after a negative `https_get_into_buf`.
    fn https_last_error_desc(out: *mut c_char, cap: c_int);
    // Same failure as raw numbers, so we can map it to a SPECIFIC message.
    fn https_last_curl_code() -> c_int;
    fn https_last_http_code() -> c_int;
    fn https_download_start(url: *const c_char, out_path: *const c_char) -> c_int;
    fn https_download_start_ex(url: *const c_char, out_path: *const c_char, unpack: c_int) -> c_int;
    fn https_download_set_unpacked(bytes: u64);
    fn https_get_range(url: *const c_char, start: u64, len: u64, buf: *mut c_char, cap: c_int) -> c_int;
    fn https_download_space(size: *mut u64, need: *mut u64, free: *mut u64);
    fn flashnx_sd_free_bytes() -> i64;
    fn https_download_tick() -> c_int;
    fn https_download_progress(done_out: *mut u64, total_out: *mut u64);
    fn https_download_cancel();
    // A request on net.cpp's request thread: queued, polled, its answer taken.
    // `post` != 0 POSTs `body` as JSON. See `request_with_frames`.
    fn https_job_start(post: c_int, url: *const c_char, body: *const c_char) -> c_int;
    fn https_job_poll(id: c_int) -> c_int;
    fn https_job_take(id: c_int, out: *mut c_char, cap: c_int) -> c_int;
    fn https_job_cancel();
    // Async in-memory GET (archive.org metadata, Flashpoint searches): a request
    // of that same thread, so non-blocking and nothing of it on the caller's.
    fn https_get_start(url: *const c_char) -> c_int;
    fn https_get_tick() -> c_int;
    fn https_get_buffer(out: *mut c_char, cap: c_int) -> c_int;
    fn https_get_cancel();
    // Isolated async GET for cover/logo thumbnails (separate curl handle from
    // the metadata GET above — see net.cpp). Lets the gallery stream logos
    // without ever blocking the render thread.
    fn https_thumb_start(url: *const c_char) -> c_int;
    fn https_thumb_tick() -> c_int;
    fn https_thumb_slot_status(slot: c_int) -> c_int;
    fn https_thumb_slot_take(slot: c_int, out: *mut c_char, cap: c_int) -> c_int;
    fn https_thumb_cancel();
    // A HEAD in the same pool, and its answer (Content-Length or -1), taken once
    // its slot is done. Flashpoint details window.
    fn https_thumb_start_head(url: *const c_char) -> c_int;
    fn https_thumb_slot_take_length(slot: c_int) -> i64;
    // header/guide are localized prompt strings supplied by Rust (loc.rs).
    //
    // BUFFER SIZING: the C side limits the keyboard to `(cap - 1) / 4`
    // CHARACTERS, because a UTF-8 character is up to four bytes and these
    // keyboards can now type Chinese (issue #75). So every buffer below is
    // four times the number of characters that prompt means to allow, and a
    // Latin user sees exactly the ceiling they saw before.
    fn swkbd_prompt_url(header: *const c_char, guide: *const c_char, initial: *const c_char, out: *mut c_char, cap: c_int) -> c_int;
    fn swkbd_prompt_rename(header: *const c_char, guide: *const c_char, initial: *const c_char, out: *mut c_char, cap: c_int) -> c_int;
    fn swkbd_prompt_search(header: *const c_char, guide: *const c_char, initial: *const c_char, out: *mut c_char, cap: c_int) -> c_int;
    fn ruffle_log_cstr(msg: *const c_char);
}

/// What a blocking request calls between two polls when the launcher has a
/// frame to draw: `library::wait_frame`, set by the launcher's `render` around
/// its deferred flows (community profiles, a cover's search or download, the
/// bug report). None everywhere else (a game's navigator, boot), where
/// `http_get` / `post_json` stay the plain blocking calls they were.
static WAIT_FRAME: std::sync::Mutex<Option<fn()>> = std::sync::Mutex::new(None);

/// The console has no network at all: no IP address (Wi-Fi off or out of
/// range, no network set up). Only that: a console with an address that
/// fails Nintendo's own connection test (90DNS) is online for FlashNX, its
/// requests get through.
pub(crate) fn offline() -> bool {
    unsafe { flashnx_online() == 0 }
}

/// A request is not made offline (`offline`): it fails at once, saying so,
/// where it used to wait out a connection that could not be made and then
/// blame the server ("the console is online, something in between blocks").
fn offline_check() -> Result<(), std::string::String> {
    if offline() {
        log("net: no IP address, request not made\n");
        return Err(std::string::String::from(crate::loc::s().err_no_internet));
    }
    Ok(())
}

/// Draw frames from inside blocking requests (`Some`) or stop (`None`).
pub(crate) fn set_wait_frame(f: Option<fn()>) {
    if let Ok(mut g) = WAIT_FRAME.lock() {
        *g = f;
    }
}

/// `http_get` / `post_json` while the launcher can draw: the request runs on
/// net.cpp's request thread and the frames go on being drawn until it is done,
/// so the loading card keeps turning instead of freezing for the whole
/// transfer (1.3 to 3.9 s measured on the profiles, 2026-10-14). None when no
/// frame hook is set, and the caller does the blocking call itself.
fn request_with_frames(
    post: bool,
    url: &str,
    body: &str,
    cap: usize,
) -> Option<Result<std::vec::Vec<u8>, std::string::String>> {
    let hook = WAIT_FRAME.lock().ok().and_then(|g| *g)?;
    let url_c = cstr(url);
    let body_c = cstr(body);
    let id = unsafe {
        https_job_start(
            post as c_int,
            url_c.as_ptr() as *const c_char,
            if post { body_c.as_ptr() as *const c_char } else { core::ptr::null() },
        )
    };
    if id < 0 {
        return Some(Err(crate::loc::err_https(&std::format!("rc {}", id))));
    }
    loop {
        match unsafe { https_job_poll(id) } {
            0 => hook(),
            1 => break,
            -3 => {
                unsafe { https_job_cancel() };
                return Some(Err(std::string::String::from(crate::loc::s().err_response_big)));
            }
            -2 => {
                unsafe { https_job_cancel() };
                return Some(Err(https_error_message(Sink::Memory)));
            }
            rc => return Some(Err(crate::loc::err_https(&std::format!("rc {}", rc)))),
        }
    }
    let mut buf = std::vec![0u8; cap];
    let n = unsafe { https_job_take(id, buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) };
    if n == -3 {
        return Some(Err(std::string::String::from(crate::loc::s().err_response_big)));
    }
    if n < 0 {
        return Some(Err(crate::loc::err_https(&std::format!("rc {}", n))));
    }
    buf.truncate(n as usize);
    Some(Ok(buf))
}

/// NUL-terminate a string for passing to C.
fn cstr(s: &str) -> std::vec::Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

pub(crate) fn log(s: &str) {
    let mut bytes = s.as_bytes().to_vec();
    bytes.push(0);
    unsafe { ruffle_log_cstr(bytes.as_ptr() as *const _) };
}

/// Mozilla CA bundle (ca-bundle.crt copy from /c/devkitPro/msys2/usr/ssl/
/// certs/). 152 root certs as of May 2026. Mosts modern HTTPS servers
/// (archive.org / cloudflare / let's encrypt) verify against this.
const CACERT_PEM: &[u8] = include_bytes!("../../assets/cacert.pem");

/// Called once from `ruffle_library_init`. Writes the embedded CA bundle
/// to `sdmc:/switch/FlashNX/cacert.pem` (idempotent — skips if
/// already present at the right size). libcurl reads from that path via
/// CURLOPT_CAINFO. We can't use CURLOPT_CAINFO_BLOB (added in curl 7.77)
/// because switch-curl is 7.69.
pub fn boot_init() {
    let len = CACERT_PEM.len();
    let rc = unsafe {
        write_cacert_to_sd(CACERT_PEM.as_ptr() as *const c_char, len as c_int)
    };
    // Log presence + size at every boot. A missing/short cacert.pem makes
    // EVERY HTTPS call fail (curl 77/60); when a user reports the import
    // error this line tells us immediately whether the bundle is in place.
    log(&std::format!(
        "net: cacert.pem {} bytes, write_cacert_to_sd rc={}{}\n",
        len, rc,
        if rc != 0 { " (CA verify may fail)" } else { "" },
    ));
}

/// Short description of the last libcurl failure recorded by the C++ layer,
/// e.g. `"curl 60 (SSL peer certificate or SSH remote key was not OK) http 0"`.
/// Used to turn the opaque `-2` import error into something a user (with no
/// nxlink) can actually act on.
fn last_https_error() -> std::string::String {
    let mut buf = std::vec![0u8; 192];
    unsafe { https_last_error_desc(buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) };
    let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    buf.truncate(nul);
    std::string::String::from_utf8_lossy(&buf).into_owned()
}

/// Where the failed transfer was writing. Changes what curl 23 (write error)
/// means: in memory it's OUR cap rejecting an oversized response; to a file it's
/// the SD card refusing the write (full / unwritable).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sink {
    Memory,
    Sd,
}

/// A transfer that failed, as the importer's error page needs it: the sentence
/// for the player, and whether sending the same request again can work. The
/// page offers "try again" only then: on a 404 or an answer too big to keep, it
/// sent a request that failed the same way again.
pub struct Failure {
    pub msg: std::string::String,
    pub retry: bool,
    /// The card is full or refused the write: every later file of the same
    /// import would fail the same way, so the import stops instead of skipping.
    pub card: bool,
}

impl Failure {
    /// A failure that the same request will meet again.
    fn lasting(msg: &str) -> Self {
        Failure { msg: std::string::String::from(msg), retry: false, card: false }
    }
}

/// Free space on the SD card, None when the card cannot say.
pub(crate) fn sd_free_bytes() -> Option<u64> {
    let n = unsafe { flashnx_sd_free_bytes() };
    (n >= 0).then_some(n as u64)
}

/// The most SPECIFIC message we can give for the last transfer failure. One
/// catch-all sentence ("check the clock, the WiFi and the URL") is worse than
/// nothing: it blames the console clock for a search that merely returned too
/// much data, and it trains the user to ignore the error. The curl code says
/// which failure it actually was, so say that.
pub(crate) fn https_error_message(sink: Sink) -> std::string::String {
    https_failure(sink).msg
}

/// `https_error_message`, with whether trying again can help, decided in the
/// same arm as the sentence so the two cannot drift apart. No network, a
/// refused connection, a timeout, a server busy and a transfer cut short can
/// all pass on a second try. An answer too big for its buffer, a full card, a
/// certificate the console's clock rejects (a clock does not put itself right)
/// and a page that does not exist or is refused fail the same way again.
pub(crate) fn https_failure(sink: Sink) -> Failure {
    let curl = unsafe { https_last_curl_code() };
    let http = unsafe { https_last_http_code() } as i64;
    let lc = crate::loc::s();
    let owned = |s: &'static str| std::string::String::from(s);
    let (msg, retry) = match curl {
        // CURLE_WRITE_ERROR — our write callback returned short.
        23 => match sink {
            Sink::Memory => (owned(lc.err_response_big), false),
            Sink::Sd => (owned(lc.err_sd_write), false),
        },
        // COULDN'T_RESOLVE_PROXY / _HOST: the address never resolved. A console
        // with its WiFi off and one whose DNS is broken fail identically here,
        // so the message names both rather than blaming the WiFi alone — which
        // sent a connected player checking the one thing that worked (#103).
        5 | 6 => (crate::loc::fill_one(lc.err_offline, curl), true),
        // COULDN'T_CONNECT: the name DID resolve and the connection was refused.
        // Nothing to check on the console; something between it and the server
        // is saying no, which is a different sentence and a different fix.
        7 => (crate::loc::fill_one(lc.err_unreachable, curl), true),
        // OPERATION_TIMEDOUT.
        28 => (owned(lc.err_timeout), true),
        // TLS handshake / certificate problems. On Switch the usual cause is a
        // wrong console clock (the cert reads as not-yet-valid), so THIS is the
        // one place the clock advice belongs.
        35 | 51 | 53 | 54 | 58 | 59 | 60 | 66 | 77 | 83 => (owned(lc.err_tls), false),
        // Transfer itself was fine — the server said no (404 / 403 / 429 / 5xx).
        // Busy (429, 5xx) or too slow to hear us out (408) can pass later; any
        // other refusal is the same next time.
        _ if http >= 400 => (crate::loc::err_http_status(http), matches!(http, 408 | 429) || http >= 500),
        // Everything else: the transfer broke on its way, mid-connection.
        // This arm is reached only AFTER 5, 6 and 7 -- the three codes that mean
        // "no network" -- have been taken above, so the WiFi is the one thing
        // the code has just ruled out, and it used to be the only thing this
        // sentence accused (#103). It also asked to check a URL, which the
        // IMPORTER search user never typed: they typed a game name. The curl
        // detail stays in the parentheses, because that is what makes a report
        // diagnosable.
        _ => (crate::loc::err_https(&last_https_error()), true),
    };
    Failure { msg, retry, card: curl == 23 && sink == Sink::Sd }
}

/// Generic synchronous HTTPS GET into a freshly-allocated buffer; returns the
/// raw response bytes (truncated to the real length). `cap` bounds the
/// response (the C++ side returns -3 on overflow). Reuses the exact same
/// curl+TLS path as the archive.org metadata fetch — User-Agent `FlashNX/...`,
/// follows redirects, CA bundle from `cacert.pem`. Used by the `sources` layer
/// (Flashpoint search JSON, cover logos) and by `fetch_archive_metadata`.
pub(crate) fn http_get(
    url: &str,
    cap: usize,
) -> Result<std::vec::Vec<u8>, std::string::String> {
    offline_check()?;
    if let Some(r) = request_with_frames(false, url, "", cap) {
        return r;
    }
    let mut buf = std::vec![0u8; cap];
    let mut url_c = url.as_bytes().to_vec();
    url_c.push(0);
    let n = unsafe {
        https_get_into_buf(
            url_c.as_ptr() as *const c_char,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as c_int,
        )
    };
    if n == -3 {
        return Err(std::string::String::from(crate::loc::s().err_response_big));
    }
    if n < 0 {
        // -2 = transfer failed (curl/HTTP); name the real cause. Other negatives
        // (-1 init) carry no curl result, so show the raw code.
        if n == -2 {
            return Err(https_error_message(Sink::Memory));
        }
        return Err(crate::loc::err_https(&std::format!("rc {}", n)));
    }
    buf.truncate(n as usize);
    Ok(buf)
}

/// Synchronous HTTPS POST of a JSON `body` to `url`; returns the response
/// bytes (truncated to the real length). Same TLS path as `http_get`. Used by
/// the bug-report relay (`crate::bugreport`). Blocks the caller for the
/// duration (a couple seconds) — run it hoisted out of the LIBRARY lock, like
/// the other HTTPS flows.
pub(crate) fn post_json(
    url: &str,
    body: &str,
    cap: usize,
) -> Result<std::vec::Vec<u8>, std::string::String> {
    offline_check()?;
    if let Some(r) = request_with_frames(true, url, body, cap) {
        return r;
    }
    let mut buf = std::vec![0u8; cap];
    let url_c = cstr(url);
    let body_c = cstr(body);
    let n = unsafe {
        https_post_json(
            url_c.as_ptr() as *const c_char,
            body_c.as_ptr() as *const c_char,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as c_int,
        )
    };
    if n == -3 {
        // The relay's answer outgrew the buffer: a response too big, not the
        // archive.org one that `err_too_large` is worded for.
        return Err(std::string::String::from(crate::loc::s().err_response_big));
    }
    if n < 0 {
        if n == -2 {
            return Err(https_error_message(Sink::Memory));
        }
        return Err(crate::loc::err_https(&std::format!("rc {}", n)));
    }
    buf.truncate(n as usize);
    Ok(buf)
}

// ── archive.org metadata ───────────────────────────────────────────────

/// One file inside an archive.org item. Only fields we actually use.
#[derive(Debug, Clone)]
pub struct RemoteFile {
    pub name: std::string::String,
    pub size_bytes: u64,
    pub download_url: std::string::String,
}

/// Extract the item-id from an archive.org URL (or treat the input as a
/// bare item-id). Accepts:
///   - https://archive.org/details/<id>
///   - https://archive.org/download/<id>[/<filename>]
///   - <id>                                           (bare)
///
/// Any `#fragment` / `?query` is cut FIRST. curl never sends a fragment, so an
/// id that keeps one silently truncates every URL built from it afterwards: the
/// metadata call `metadata/<id>#` still succeeds (the fragment is dropped, so the
/// file list is correct and nothing looks wrong), but the download
/// `download/<id>#/<file>.swf` is fetched as `download/<id>` — archive.org's HTML
/// listing page, 200 OK — and written under the game's name. Issue #73 (5b.swf):
/// 148 KB of HTML saved as a `.swf`, reported as a successful download, then
/// skipped by every later scan with no way for the user to know why.
pub fn extract_item_id(url_or_id: &str) -> Option<std::string::String> {
    let trimmed = url_or_id.trim().split(['#', '?']).next().unwrap_or("").trim();
    if !trimmed.contains("://") && !trimmed.contains('/') {
        // Bare item-id.
        if trimmed.is_empty() {
            return None;
        }
        return Some(trimmed.to_string());
    }
    let parts: std::vec::Vec<&str> = trimmed.split('/').collect();
    for (i, p) in parts.iter().enumerate() {
        if (*p == "details" || *p == "download") && i + 1 < parts.len() {
            let id = parts[i + 1];
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
    }
    None
}

/// Parse archive.org metadata JSON → the item's `.swf` files. Used by the async
/// `tick_archive_fetch`. archive.org
/// returns `{server, dir, files:[...]}`; we build each download URL as
/// `https://archive.org/download/<item_id>/<filename URL-encoded>` (archive.org
/// redirects to the CDN, keeping us URL-stable across mirror moves).
fn parse_archive_metadata(buf: &[u8], item_id: &str) -> Result<std::vec::Vec<RemoteFile>, Failure> {
    // A garbled answer, which the next one may well not be.
    let json: serde_json::Value = serde_json::from_slice(buf).map_err(|e| {
        log(&std::format!("net: JSON parse failed: {}\n", e));
        Failure { msg: crate::loc::err_json(&e.to_string()), retry: true, card: false }
    })?;
    // archive.org answers an identifier it does not know with `{}` and HTTP
    // 200, so a typo in an address arrives here, not as a 404: say that, rather
    // than that some JSON lacks a field. Asking again gets the same `{}`.
    let files_json = json.get("files").and_then(|v| v.as_array()).ok_or_else(|| {
        log(&std::format!("net: archive.org/{} has no \"files\" (unknown item)\n", item_id));
        Failure::lasting(crate::loc_ui::ui().imp_err_item_missing)
    })?;
    let mut out: std::vec::Vec<RemoteFile> = std::vec::Vec::new();
    // Remember the item's WHOLE contents before filtering: a multi-file game's
    // data files are in here, and the importer looks them up by name later.
    if let Ok(mut g) = FETCH_ITEM_ALL_FILES.lock() {
        g.0 = item_id.to_string();
        g.1 = files_json
            .iter()
            .filter_map(|f| f.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()))
            .collect();
    }
    for f in files_json {
        let format = f.get("format").and_then(|v| v.as_str()).unwrap_or("");
        if format != "Shockwave Flash" {
            // Filter early — items have many non-SWF files (thumbnails, XMLs…).
            continue;
        }
        let name = f.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let size_bytes = f
            .get("size")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let download_url = std::format!(
            "https://archive.org/download/{}/{}",
            item_id,
            url_encode_path(&name),
        );
        out.push(RemoteFile { name, size_bytes, download_url });
    }
    log(&std::format!("net: archive.org/{} -> {} .swf file(s)\n", item_id, out.len()));
    Ok(out)
}

/// Result of polling the async metadata fetch.
pub enum ArchivePoll {
    Pending,
    Done(std::vec::Vec<RemoteFile>),
    Error(Failure),
}

/// item-id of the in-flight async fetch, kept so completion can build the
/// per-file download URLs (mirrors the sync path's `item_id` argument).
static FETCH_ITEM_ID: std::sync::Mutex<std::string::String> =
    std::sync::Mutex::new(std::string::String::new());

/// EVERY file name of the last item whose metadata we parsed, paired with that
/// item's id. The list shown to the user is SWF-only, but a game's DATA files
/// (level tables, XML config) sit in the same item and are what make it run, so
/// the importer needs to know they exist. Kept from the metadata we already
/// fetched rather than re-querying.
static FETCH_ITEM_ALL_FILES: std::sync::Mutex<(
    std::string::String,
    std::vec::Vec<std::string::String>,
)> = std::sync::Mutex::new((std::string::String::new(), std::vec::Vec::new()));

/// File names of archive.org item `item_id`, as seen by the last metadata fetch.
/// Empty when the cached list belongs to a different item (or nothing has been
/// fetched), so one item's files can never leak into another item's import.
pub fn archive_item_files(item_id: &str) -> std::vec::Vec<std::string::String> {
    match FETCH_ITEM_ALL_FILES.lock() {
        Ok(g) if g.0 == item_id => g.1.clone(),
        _ => std::vec::Vec::new(),
    }
}

/// Start the async archive.org metadata fetch (non-blocking). Returns
/// immediately; the C++ multi handle runs on each `tick_archive_fetch`.
pub fn start_archive_fetch(item_id: &str) -> Result<(), std::string::String> {
    offline_check()?;
    let url = std::format!("https://archive.org/metadata/{}", item_id);
    let url_c = cstr(&url);
    let rc = unsafe { https_get_start(url_c.as_ptr() as *const c_char) };
    if rc != 0 {
        log(&std::format!("net: https_get_start rc={}\n", rc));
        return Err(crate::loc::err_https(&std::format!("rc {}", rc)));
    }
    if let Ok(mut g) = FETCH_ITEM_ID.lock() {
        *g = item_id.to_string();
    }
    Ok(())
}

/// Poll the async metadata fetch once (call per frame while loading).
pub fn tick_archive_fetch() -> ArchivePoll {
    let rc = unsafe { https_get_tick() };
    if rc == 0 {
        return ArchivePoll::Pending;
    }
    if rc < 0 {
        log(&std::format!("net: archive fetch failed: {}\n", last_https_error()));
        return ArchivePoll::Error(https_failure(Sink::Memory));
    }
    // rc == 1: response ready — copy out of C++ and parse.
    const CAP: usize = 8 * 1024 * 1024;
    let mut buf = std::vec![0u8; CAP];
    let n = unsafe { https_get_buffer(buf.as_mut_ptr() as *mut c_char, CAP as c_int) };
    if n < 0 {
        return ArchivePoll::Error(Failure::lasting(crate::loc::s().err_too_large));
    }
    buf.truncate(n as usize);
    let item_id = FETCH_ITEM_ID.lock().map(|g| g.clone()).unwrap_or_default();
    match parse_archive_metadata(&buf, &item_id) {
        Ok(files) => ArchivePoll::Done(files),
        Err(e) => ArchivePoll::Error(e),
    }
}

/// Abort an in-flight async metadata fetch (user backed out).
pub fn cancel_archive_fetch() {
    unsafe { https_get_cancel() };
}

/// Result of polling a generic async GET (`start_get_async` / `tick_get_async`).
pub enum GetPoll {
    Pending,
    Done(std::vec::Vec<u8>),
    Error(std::string::String),
}

/// Start a generic async GET of `url` (non-blocking). Shares the single C++
/// `https_get_*` multi handle with the archive.org metadata fetch, so only one
/// of the two runs at a time (the UI serialises them). Used for the async
/// Flashpoint game search so its result list arrives behind a spinner instead
/// of freezing the UI on the blocking HTTP.
pub fn start_get_async(url: &str) -> Result<(), std::string::String> {
    offline_check()?;
    let url_c = cstr(url);
    let rc = unsafe { https_get_start(url_c.as_ptr() as *const c_char) };
    if rc != 0 {
        log(&std::format!("net: https_get_start rc={}\n", rc));
        return Err(crate::loc::err_https(&std::format!("rc {}", rc)));
    }
    Ok(())
}

/// Poll a generic async GET once (call per frame while loading). On `Done`,
/// hands back the raw response bytes for the caller to parse.
pub fn tick_get_async() -> GetPoll {
    let rc = unsafe { https_get_tick() };
    if rc == 0 {
        return GetPoll::Pending;
    }
    if rc < 0 {
        log(&std::format!("net: async GET failed: {}\n", last_https_error()));
        return GetPoll::Error(https_error_message(Sink::Memory));
    }
    const CAP: usize = 4 * 1024 * 1024;
    let mut buf = std::vec![0u8; CAP];
    let n = unsafe { https_get_buffer(buf.as_mut_ptr() as *mut c_char, CAP as c_int) };
    if n < 0 {
        return GetPoll::Error(std::string::String::from(crate::loc::s().err_response_big));
    }
    buf.truncate(n as usize);
    GetPoll::Done(buf)
}

/// Start a POST of the JSON `body` on net.cpp's request thread and return at
/// once with its id, to poll with `tick_post_async` from the frames. The
/// thread runs one request at a time and a new one supersedes it: the caller
/// makes sure no search of `start_get_async` is still on its way.
pub(crate) fn start_post_async(url: &str, body: &str) -> Result<i32, std::string::String> {
    offline_check()?;
    let url_c = cstr(url);
    let body_c = cstr(body);
    let id = unsafe { https_job_start(1, url_c.as_ptr() as *const c_char, body_c.as_ptr() as *const c_char) };
    if id < 0 {
        return Err(crate::loc::err_https(&std::format!("rc {}", id)));
    }
    Ok(id)
}

/// Poll a `start_post_async` request once. None when it is no longer the
/// thread's request (another one superseded it), which nobody reports.
pub(crate) fn tick_post_async(id: i32, cap: usize) -> Option<GetPoll> {
    match unsafe { https_job_poll(id) } {
        0 => Some(GetPoll::Pending),
        1 => {
            let mut buf = std::vec![0u8; cap];
            let n = unsafe { https_job_take(id, buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) };
            if n < 0 {
                return Some(GetPoll::Error(std::string::String::from(crate::loc::s().err_response_big)));
            }
            buf.truncate(n as usize);
            Some(GetPoll::Done(buf))
        }
        -4 => None,
        -3 => Some(GetPoll::Error(std::string::String::from(crate::loc::s().err_response_big))),
        _ => Some(GetPoll::Error(https_error_message(Sink::Memory))),
    }
}

/// A game's missing file asked of the request thread while the game plays
/// (`backend::navigator`, the Wayback Machine): started here, then polled from
/// the frames with `game_get_poll`, never waited on. None offline, or when the
/// thread could not start.
pub(crate) fn game_get_start(url: &str) -> Option<i32> {
    if offline() {
        return None;
    }
    let url_c = cstr(url);
    let id = unsafe { https_job_start(0, url_c.as_ptr() as *const c_char, core::ptr::null()) };
    (id > 0).then_some(id)
}

/// Where a `game_get_start` request is.
pub(crate) enum GamePoll {
    Pending,
    Done(std::vec::Vec<u8>),
    /// Refused by the server, too big, or lost on the way: the cause is in the log.
    Failed,
    /// Another request took the thread (a profile asked from the pause): ask again.
    Superseded,
}

pub(crate) fn game_get_poll(id: i32, cap: usize) -> GamePoll {
    match unsafe { https_job_poll(id) } {
        0 => GamePoll::Pending,
        1 => {
            let mut buf = std::vec![0u8; cap + 1];
            let n = unsafe { https_job_take(id, buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) };
            if n < 0 {
                return GamePoll::Failed;
            }
            buf.truncate(n as usize);
            GamePoll::Done(buf)
        }
        -4 => GamePoll::Superseded,
        _ => GamePoll::Failed,
    }
}

/// Drop a `game_get_start` request if it is still the thread's one.
pub(crate) fn game_get_cancel(id: i32) {
    if unsafe { https_job_poll(id) } != -4 {
        unsafe { https_job_cancel() };
    }
}

// ── Async thumbnail GET (cover/logo grids) ─────────────────────────────────

/// Start an async thumbnail GET in a free pool slot (covers download in
/// PARALLEL, up to the C++ pool size). Returns the slot index (>=0) to poll, or
/// a negative value when the pool is full / init failed. The render thumbnail
/// driver tracks slot -> url and polls each slot.
pub(crate) fn thumb_start(url: &str) -> i32 {
    let url_c = cstr(url);
    unsafe { https_thumb_start(url_c.as_ptr() as *const c_char) }
}

/// Pump EVERY in-flight thumbnail transfer once (call once per frame before
/// polling the slots).
pub(crate) fn thumb_pump() {
    unsafe {
        https_thumb_tick();
    }
}

/// Poll one slot: 1 = done OK, 0 = in flight, negative = done error / free.
pub(crate) fn thumb_slot_status(slot: i32) -> i32 {
    unsafe { https_thumb_slot_status(slot) }
}

/// Take a finished slot's bytes and free it. `Some` on success, `None` on error
/// / oversize. Call once after `thumb_slot_status(slot) != 0`.
pub(crate) fn thumb_slot_take(slot: i32) -> Option<std::vec::Vec<u8>> {
    const CAP: usize = 4 * 1024 * 1024;
    let mut buf = std::vec![0u8; CAP];
    let n = unsafe { https_thumb_slot_take(slot, buf.as_mut_ptr() as *mut c_char, CAP as c_int) };
    if n < 0 {
        return None;
    }
    buf.truncate(n as usize);
    Some(buf)
}

/// Abort ALL in-flight thumbnail GETs (gallery left / new search started).
pub(crate) fn thumb_cancel() {
    unsafe { https_thumb_cancel() };
}

/// Start a HEAD of `url` (follows redirects) in a free thumbnail slot: the size
/// of what is there without fetching it. Same return as `thumb_start`; poll the
/// slot with `thumb_slot_status`, then read it with `thumb_slot_take_length`.
/// The Flashpoint details window's download size, which used to be a blocking
/// HEAD that froze the window while it ran.
pub(crate) fn thumb_start_head(url: &str) -> i32 {
    let url_c = cstr(url);
    unsafe { https_thumb_start_head(url_c.as_ptr() as *const c_char) }
}

/// Take a finished HEAD's answer and free its slot: the size, or `None` when the
/// server did not give one or the request failed.
pub(crate) fn thumb_slot_take_length(slot: i32) -> Option<u64> {
    let n = unsafe { https_thumb_slot_take_length(slot) };
    if n > 0 {
        Some(n as u64)
    } else {
        None
    }
}

/// Percent-encode characters that aren't URL-safe in a path segment.
/// Keeps ASCII alphanumerics, `.`, `-`, `_`, `~`; everything else
/// becomes %XX (UTF-8 byte-per-byte). Spaces → %20.
pub(crate) fn url_encode_path(s: &str) -> std::string::String {
    let mut out = std::string::String::with_capacity(s.len());
    for &b in s.as_bytes() {
        let safe = matches!(b,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b'~');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&std::format!("%{:02X}", b));
        }
    }
    out
}

// ── Download lifecycle ─────────────────────────────────────────────────

/// Start an async download. The C++ side sets up a curl multi handle;
/// subsequent calls to `download_tick` pump it without blocking.
pub fn start_download(url: &str, out_path: &str) -> Result<(), std::string::String> {
    start_download_with(url, out_path, 0)
}

/// `start_download` for a GameZIP, which is extracted beside itself before it
/// is deleted: the room checked for is twice its size, or the zip plus
/// `unpacked` when its central directory was read first. `big`: the zip will
/// pass 4 GB and is written as a concatenation file (#130, net.cpp).
pub fn start_download_unpacked(
    url: &str,
    out_path: &str,
    big: bool,
    unpacked: Option<u64>,
) -> Result<(), std::string::String> {
    start_download_with(url, out_path, if big { 3 } else { 1 })?;
    if let Some(bytes) = unpacked {
        unsafe { https_download_set_unpacked(bytes) };
    }
    Ok(())
}

/// `len` bytes of `url` from `start` (an HTTP range), or `None`. A server that
/// ignores the range is refused at its first byte (net.cpp `https_get_range`)
/// and the range asked again: only some of the archive's servers do that.
pub fn get_range(url: &str, start: u64, len: u64) -> Option<std::vec::Vec<u8>> {
    if len == 0 || len > 16 * 1024 * 1024 {
        return None;
    }
    let url_c = cstr(url);
    let mut buf = std::vec![0u8; len as usize];
    for _ in 0..4 {
        let n = unsafe {
            https_get_range(
                url_c.as_ptr() as *const c_char,
                start,
                len,
                buf.as_mut_ptr() as *mut c_char,
                len as c_int,
            )
        };
        if n >= 0 {
            buf.truncate(n as usize);
            return Some(buf);
        }
        if n != -3 {
            return None;
        }
    }
    None
}

fn start_download_with(url: &str, out_path: &str, flags: c_int) -> Result<(), std::string::String> {
    offline_check()?;
    let url_c = cstr(url);
    let path_c = cstr(out_path);
    let rc = unsafe {
        if flags != 0 {
            https_download_start_ex(url_c.as_ptr() as *const c_char, path_c.as_ptr() as *const c_char, flags)
        } else {
            https_download_start(url_c.as_ptr() as *const c_char, path_c.as_ptr() as *const c_char)
        }
    };
    if rc != 0 {
        return Err(crate::loc::err_dl_start(rc));
    }
    Ok(())
}

/// Returns:
///   - `Ok(false)` → still in progress
///   - `Ok(true)`  → finished successfully
///   - `Err(f)`    → failed; the partial output file has been removed
pub fn tick_download() -> Result<bool, Failure> {
    let rc = unsafe { https_download_tick() };
    if rc == 0 {
        return Ok(false);
    }
    if rc == 1 {
        return Ok(true);
    }
    // -2 = the transfer itself failed and the curl result was recorded; name the
    // cause (SD full, server 404, clock/TLS...) rather than printing "code -2".
    if rc == -2 {
        log(&std::format!("net: download failed: {}\n", last_https_error()));
        return Err(https_failure(Sink::Sd));
    }
    // Stopped as soon as its size was known: it would not have fit.
    if rc == -6 {
        let (mut size, mut need, mut free) = (0u64, 0u64, 0u64);
        unsafe { https_download_space(&mut size, &mut need, &mut free) };
        return Err(Failure { msg: crate::loc::err_sd_space(size, need, free), retry: false, card: true });
    }
    Err(Failure { msg: crate::loc::err_dl_failed(rc), retry: true, card: false })
}

/// The HTTP status of the last transfer that got an answer (0 when none did).
pub fn last_http_code() -> i64 {
    unsafe { https_last_http_code() as i64 }
}

/// Current bytes downloaded / total bytes (0 until the Content-Length
/// header arrives).
pub fn download_progress() -> (u64, u64) {
    let mut done = 0u64;
    let mut total = 0u64;
    unsafe { https_download_progress(&mut done as *mut _, &mut total as *mut _) };
    (done, total)
}

pub fn cancel_download() {
    unsafe { https_download_cancel() };
}

// ── swkbd URL input ────────────────────────────────────────────────────

/// Prompt for an address via libnx's software keyboard, under `header` and
/// `guide` (adding one and fixing one are not the same question). `initial`
/// pre-fills the field, so a typo in a long address is a few keystrokes to
/// fix rather than a retype. Synchronous — the keyboard applet takes over the
/// whole screen until the user submits or cancels. Returns None if cancelled.
pub fn prompt_url(header: &str, guide: &str, initial: Option<&str>) -> Option<std::string::String> {
    let mut buf = std::vec![0u8; 4096];
    // Build NUL-terminated initial string (or NULL ptr if None).
    let initial_owned: Option<std::vec::Vec<u8>> = initial.map(|s| {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        v
    });
    let initial_ptr = initial_owned
        .as_ref()
        .map(|v| v.as_ptr() as *const c_char)
        .unwrap_or(core::ptr::null());
    let header_c = cstr(header);
    let guide_c = cstr(guide);
    let rc = unsafe {
        swkbd_prompt_url(
            header_c.as_ptr() as *const c_char,
            guide_c.as_ptr() as *const c_char,
            initial_ptr,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as c_int,
        )
    };
    if rc != 0 {
        return None;
    }
    let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    buf.truncate(nul);
    std::string::String::from_utf8(buf).ok().filter(|s| !s.is_empty())
}

/// Prompt for a new display name (Phase 3.4.bis RENOMMER). `initial` is
/// the current display name pre-filled so a small edit is one keystroke
/// away. Returns the typed text (which may be empty — meaning "revert
/// to basename") on commit, None on cancel.
pub fn prompt_rename(initial: &str) -> Option<std::string::String> {
    let mut buf = std::vec![0u8; 2048];
    let mut initial_owned = initial.as_bytes().to_vec();
    initial_owned.push(0);
    let header_c = cstr(crate::loc::s().kbd_rename_header);
    let guide_c = cstr(crate::loc::s().kbd_rename_guide);
    let rc = unsafe {
        swkbd_prompt_rename(
            header_c.as_ptr() as *const c_char,
            guide_c.as_ptr() as *const c_char,
            initial_owned.as_ptr() as *const c_char,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as c_int,
        )
    };
    if rc != 0 {
        return None;
    }
    let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    buf.truncate(nul);
    // We allow returning an empty string (caller interprets as "revert
    // to basename"), so don't filter empties here.
    std::string::String::from_utf8(buf).ok()
}

/// Short single-line prompt for the player's nickname (RÉGLAGES > PSEUDO),
/// pre-filled with the current value. Empty return = clear the nickname.
/// swkbd with a caller-supplied header and guide, for prompts that are neither
/// a rename nor a nickname. Same ceiling as the others: a folder name has no
/// business being longer.
pub fn prompt_with(header: &str, guide: &str, initial: &str) -> Option<std::string::String> {
    let mut buf = std::vec![0u8; 2048];
    let mut initial_owned = initial.as_bytes().to_vec();
    initial_owned.push(0);
    let header_c = cstr(header);
    let guide_c = cstr(guide);
    let rc = unsafe {
        swkbd_prompt_rename(
            header_c.as_ptr() as *const c_char,
            guide_c.as_ptr() as *const c_char,
            initial_owned.as_ptr() as *const c_char,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as c_int,
        )
    };
    // The C bridge returns 0 on success and -1 on failure — NOT a length.
    // Reading it as "positive means text" turned every accepted keyboard into a
    // silent cancel, which is exactly how it looked from the outside: press X,
    // type a name, nothing happens.
    if rc != 0 {
        return None;
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    let text = std::string::String::from_utf8_lossy(&buf[..end]).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

pub fn prompt_pseudo(initial: &str) -> Option<std::string::String> {
    // Sized for the nickname's limit: the keyboard takes (cap - 1) / 4
    // characters, so it stops at the 24 that are kept. A 512-byte buffer let it
    // take 127, and the Profil row then showed the name cut without a word.
    let mut buf = std::vec![0u8; crate::profiles::AUTHOR_MAX_CHARS * 4 + 1];
    let mut initial_owned = initial.as_bytes().to_vec();
    initial_owned.push(0);
    let header_c = cstr(crate::loc::s().set_pseudo);
    let guide_c = cstr(crate::loc::s().kbd_pseudo_guide);
    let rc = unsafe {
        swkbd_prompt_search(
            header_c.as_ptr() as *const c_char,
            guide_c.as_ptr() as *const c_char,
            initial_owned.as_ptr() as *const c_char,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as c_int,
        )
    };
    if rc != 0 {
        return None;
    }
    let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    buf.truncate(nul);
    std::string::String::from_utf8(buf).ok()
}

/// Generic long free-text prompt (~2000 characters, no prefill). Reuses the generic
/// C++ `swkbd_prompt_search` with caller-supplied header/guide. Used by the bug
/// report and the suggestion flow. Returns None on cancel; may return an empty
/// string (caller decides whether that's allowed).
pub fn prompt_long(header: &str, guide: &str) -> Option<std::string::String> {
    let mut buf = std::vec![0u8; 8192];
    let initial = [0u8]; // empty prefill
    let header_c = cstr(header);
    let guide_c = cstr(guide);
    let rc = unsafe {
        swkbd_prompt_search(
            header_c.as_ptr() as *const c_char,
            guide_c.as_ptr() as *const c_char,
            initial.as_ptr() as *const c_char,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as c_int,
        )
    };
    if rc != 0 {
        return None;
    }
    let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    buf.truncate(nul);
    std::string::String::from_utf8(buf).ok()
}

/// Bug-report description prompt (empty input allowed — the report still carries
/// the game's technical info).
pub fn prompt_bug() -> Option<std::string::String> {
    prompt_long(crate::loc::s().kbd_bug_header, crate::loc::s().kbd_bug_guide)
}

/// Search prompt for narrowing a list. `initial` pre-fills the input with
/// the currently-active search so the user can refine it. Returns the typed
/// text on commit (empty string = clear the search), None on cancel.
pub fn prompt_search(initial: &str) -> Option<std::string::String> {
    prompt_search_as(crate::loc::s().kbd_search_header, crate::loc::s().kbd_search_guide, initial)
}

/// `prompt_search` under a header and guide of the caller's: each importer
/// search says what it searches (Flashpoint by name, the saved sources by name
/// or address, an archive's files), where they all used to read "filter by file
/// name".
pub fn prompt_search_as(header: &str, guide: &str, initial: &str) -> Option<std::string::String> {
    let mut buf = std::vec![0u8; 1024];
    let mut initial_owned = initial.as_bytes().to_vec();
    initial_owned.push(0);
    let header_c = cstr(header);
    let guide_c = cstr(guide);
    let rc = unsafe {
        swkbd_prompt_search(
            header_c.as_ptr() as *const c_char,
            guide_c.as_ptr() as *const c_char,
            initial_owned.as_ptr() as *const c_char,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as c_int,
        )
    };
    if rc != 0 {
        return None;
    }
    let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    buf.truncate(nul);
    std::string::String::from_utf8(buf).ok()
}
