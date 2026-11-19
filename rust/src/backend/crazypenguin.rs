//! Crazy Penguin Catapult keeps its progress.
//!
//! Flashpoint's copy (fc4ee6cf-011c-ea55-348e-04585d288b0f, the one
//! AddictingGames served) never saved: every save of the game goes through
//! its `LinkController`, behind a switch (`ldl`) that only the paid download
//! turned on, and nothing in this copy turns it on. Flash Player did the same:
//! a restart was back to level 1.
//!
//! For this game only, its main menu class (`screens.MainMenu`) is changed as
//! it loads: after each level won, the next level and the bears go into the
//! game's own SharedObject, under the download's names (`Penguindata`,
//! `levelsPassed`, `totalBears`); Play picks them up again as the download
//! did; the map gets the download's "reset" button back, behind a Yes/No (the
//! game's "Enable Sounds?" dialog, with that button's label as its title); the
//! end of the 20 levels clears the save. The rest of the game is untouched.
//!
//! The game is wrapped by MochiCrypt (an encrypted payload that its preloader
//! decrypts and loads after the Mochi ad). It is decrypted here, as the
//! preloader does, and played directly: Mochi's ad servers are gone, and the
//! preloader waited 10 s for them on every launch.
//!
//! Only the difference is kept here (`crazypenguin_menu.delta`, 17 KB), not the
//! game's code: copies from the original bytecode plus the new bytes, applied
//! only to the exact original (size and CRC32) and checked after. To rebuild
//! it: decrypt the game (`temp/swf-tools/mochicrypt_decrypt.py`), export
//! `screens.MainMenu` with JPEXS FFDec (`ffdec-cli -export script`), apply
//! `crazypenguin_menu.as.diff`, then
//!   ffdec-cli -replace inner.swf patched.swf screens.MainMenu MainMenu.as
//!   py -3 -I temp/swf-tools/abc_delta.py inner.swf patched.swf crazypenguin_menu.delta

use std::io::Read;

const MENU_DELTA: &[u8] = include_bytes!("crazypenguin_menu.delta");

/// Flashpoint's file, in bytes: the other way to know it when the game has
/// no address (copied to the card by hand, without its `.url`).
const FLASHPOINT_SIZE: usize = 4_023_320;

/// The movie to play for `url`: `None` to play `swf` as it is.
pub fn prepare(url: &str, swf: &[u8]) -> Option<Vec<u8>> {
    let named = url
        .to_ascii_lowercase()
        .ends_with("/crazy-penguin-catapult/crazypenguincatapult.swf");
    if !named && swf.len() != FLASHPOINT_SIZE {
        return None;
    }
    let started = std::time::Instant::now();
    match patched(swf) {
        Ok(movie) => {
            tracing::info!(
                "crazypenguin: decrypted and given its save ({} bytes, {} ms)",
                movie.len(),
                started.elapsed().as_millis()
            );
            Some(movie)
        }
        Err(why) => {
            // Another copy of the game, or another game of that size.
            if named {
                tracing::warn!("crazypenguin: left as it is: {why}");
            }
            None
        }
    }
}

fn patched(swf: &[u8]) -> Result<Vec<u8>, &'static str> {
    let outer = uncompressed(swf).ok_or("not a readable SWF")?;
    let payload = biggest_binary_data(&outer).ok_or("no MochiCrypt payload")?;
    let mut inner = mochicrypt(payload).ok_or("payload does not decrypt")?;
    if inner.get(0..3) != Some(b"FWS") {
        return Err("payload is not a SWF");
    }
    let (start, body, next) = first_tag(&inner, 82).ok_or("no DoABC in the game")?;
    let code = apply_delta(&inner[body..next], MENU_DELTA)?;
    let mut tag = Vec::with_capacity(code.len() + 6);
    tag.extend_from_slice(&((82u16 << 6) | 0x3F).to_le_bytes());
    tag.extend_from_slice(&(code.len() as u32).to_le_bytes());
    tag.extend_from_slice(&code);
    inner.splice(start..next, tag);
    let len = inner.len() as u32;
    inner[4..8].copy_from_slice(&len.to_le_bytes());
    Ok(inner)
}

fn uncompressed(swf: &[u8]) -> Option<Vec<u8>> {
    match swf.get(0..3)? {
        b"FWS" => Some(swf.to_vec()),
        b"CWS" => {
            let mut out = swf[0..8].to_vec();
            out[0] = b'F';
            flate2::read::ZlibDecoder::new(&swf[8..]).read_to_end(&mut out).ok()?;
            Some(out)
        }
        _ => None,
    }
}

/// Offset of the first tag (past the header's bit-packed frame rect).
fn first_tag_offset(data: &[u8]) -> Option<usize> {
    let nbits = (*data.get(8)? >> 3) as usize;
    Some(8 + (5 + 4 * nbits).div_ceil(8) + 4)
}

/// The tag at `at`: (code, body start, next tag), `None` at the end.
fn tag_at(data: &[u8], at: usize) -> Option<(u16, usize, usize)> {
    let head = u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?]);
    let code = head >> 6;
    let (len, body) = if head & 0x3F == 0x3F {
        let l = u32::from_le_bytes(data.get(at + 2..at + 6)?.try_into().ok()?) as usize;
        (l, at + 6)
    } else {
        ((head & 0x3F) as usize, at + 2)
    };
    let next = body.checked_add(len)?;
    (code != 0 && next <= data.len()).then_some((code, body, next))
}

/// The first top-level tag of `code`: (tag start, body start, next tag).
fn first_tag(data: &[u8], code: u16) -> Option<(usize, usize, usize)> {
    let mut at = first_tag_offset(data)?;
    while let Some((c, body, next)) = tag_at(data, at) {
        if c == code {
            return Some((at, body, next));
        }
        at = next;
    }
    None
}

/// The data of the largest DefineBinaryData: the payload of
/// `mochicrypt.Payload`.
fn biggest_binary_data(data: &[u8]) -> Option<&[u8]> {
    let mut at = first_tag_offset(data)?;
    let mut best: Option<&[u8]> = None;
    while let Some((code, body, next)) = tag_at(data, at) {
        // DefineBinaryData: character id (2), reserved (4), then the data.
        if code == 87 && next >= body + 6 && best.is_none_or(|b| next - body - 6 > b.len()) {
            best = Some(&data[body + 6..next]);
        }
        at = next;
    }
    best
}

/// `mochicrypt.Preloader.finish()`: RC4 keyed by the payload's last 16
/// bytes, over its first 128 KB only, then zlib.
fn mochicrypt(payload: &[u8]) -> Option<Vec<u8>> {
    let n = payload.len().checked_sub(16)?;
    let key = &payload[n..];
    let mut s: [u8; 256] = core::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i & 15]);
        s.swap(i, j as usize);
    }
    let mut data = payload.to_vec();
    let (mut i, mut j) = (0u8, 0u8);
    for byte in data.iter_mut().take(n.min(131_072)) {
        i = i.wrapping_add(1);
        let u = s[i as usize];
        j = j.wrapping_add(u);
        let v = s[j as usize];
        s[i as usize] = v;
        s[j as usize] = u;
        *byte ^= s[u.wrapping_add(v) as usize];
    }
    let mut out = Vec::with_capacity(8 << 20);
    // The stream ends before the 16 key bytes: they are left unread.
    flate2::read::ZlibDecoder::new(&data[..]).read_to_end(&mut out).ok()?;
    Some(out)
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(data);
    c.sum()
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// The bytecode `old` becomes with `delta` (format in
/// `temp/swf-tools/abc_delta.py`), or why not.
fn apply_delta(old: &[u8], delta: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(delta)
        .read_to_end(&mut raw)
        .map_err(|_| "delta unreadable")?;
    if raw.get(0..4) != Some(b"ABCD") {
        return Err("delta unreadable");
    }
    let header = (|| Some((u32_at(&raw, 4)?, u32_at(&raw, 8)?, u32_at(&raw, 12)?, u32_at(&raw, 16)?)))();
    let (old_len, old_crc, new_len, new_crc) = header.ok_or("delta unreadable")?;
    if old.len() != old_len as usize || crc32(old) != old_crc {
        return Err("not the copy the delta was made for");
    }
    let mut out = Vec::with_capacity(new_len as usize);
    let mut at = 20;
    while at < raw.len() {
        match raw[at] {
            0 => {
                let off = u32_at(&raw, at + 1).ok_or("delta cut short")? as usize;
                let len = u32_at(&raw, at + 5).ok_or("delta cut short")? as usize;
                out.extend_from_slice(old.get(off..off + len).ok_or("delta copies past the end")?);
                at += 9;
            }
            1 => {
                let len = u32_at(&raw, at + 1).ok_or("delta cut short")? as usize;
                out.extend_from_slice(raw.get(at + 5..at + 5 + len).ok_or("delta cut short")?);
                at += 5 + len;
            }
            _ => return Err("delta unreadable"),
        }
    }
    if out.len() != new_len as usize || crc32(&out) != new_crc {
        return Err("delta gave the wrong result");
    }
    Ok(out)
}
