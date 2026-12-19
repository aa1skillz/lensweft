//! Round 7 (R7-A): compressed sealed history images.
//!
//! A history segment is sealed exactly as in Round 6 (copy, verbatim Format 4 audit,
//! content digest against the active rows, carried-key commitment in the header). With the
//! lab switch `F4D_SEG_ZSTD=<level>` (1..=19, default off) the finished SQLite image is then
//! stored as one zstd frame. The manifest's `file_sha256` and `bytes` describe the stored
//! bytes, so the strict epoch check still reads and hashes every byte that exists on disk,
//! now fewer of them. Nothing about the integrity contract changes:
//!
//! * the image is a deterministic function of the stored bytes (zstd decoding is
//!   deterministic and the frame carries its content size and checksum);
//! * at seal, the stored frame is decoded again and must reproduce the audited image byte
//!   for byte before the file is hashed, named and published;
//! * every reader decodes the stored bytes into a read-only in-memory database, so the
//!   relational checks run on the same image that was audited at seal.
//!
//! Spool segments stay plain SQLite files (they are short-lived and rewritten on promotion).

use super::*;
use std::io::Read;

/// The zstd frame magic number (RFC 8878 section 3.1.1).
pub const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
/// Upper bound on a decoded image (a history segment holds at most one rotation of the
/// active cap; Round 6 segments are about 0.7 MB). Larger frames are refused unread.
pub const MAX_IMAGE: u64 = 64 << 20;

/// `F4D_SEG_ZSTD=<level>`: compress new history segments at this zstd level. Off by default.
pub fn level() -> Option<i32> {
    super::profile::var("F4D_SEG_ZSTD")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
        .filter(|l| (1..=19).contains(l))
}

pub fn is_compressed(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[..4] == ZSTD_MAGIC
}

/// True when the file starts with the zstd magic number.
pub fn file_is_compressed(path: &Path) -> std::io::Result<bool> {
    let mut f = fs::File::open(path)?;
    let mut head = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        let n = f.read(&mut head[got..])?;
        if n == 0 {
            return Ok(false);
        }
        got += n;
    }
    Ok(head == ZSTD_MAGIC)
}

/// Decode a stored frame into the SQLite image. Refuses frames without a declared content
/// size, larger than `MAX_IMAGE`, with trailing data or whose decoded length differs.
pub fn decode(stored: &[u8]) -> Result<Vec<u8>, DError> {
    let bad = |m: &str| DError::SegmentIntegrity(format!("sealed image: {m}"));
    let size = match zstd::zstd_safe::get_frame_content_size(stored) {
        Ok(Some(n)) => n,
        _ => return Err(bad("frame without content size")),
    };
    if size > MAX_IMAGE {
        return Err(bad("declared image too large"));
    }
    let frame_len =
        zstd::zstd_safe::find_frame_compressed_size(stored).map_err(|_| bad("unreadable frame"))?;
    if frame_len != stored.len() {
        return Err(bad("trailing bytes after the frame"));
    }
    let image =
        zstd::bulk::decompress(stored, size as usize).map_err(|_| bad("frame does not decode"))?;
    if image.len() as u64 != size {
        return Err(bad("decoded length differs from the frame header"));
    }
    Ok(image)
}

/// Encode an image (with content size and frame checksum) and prove it decodes back to the
/// same bytes before anything is written.
pub fn encode(image: &[u8], level: i32) -> Result<Vec<u8>, DError> {
    let mut c = zstd::bulk::Compressor::new(level).map_err(DError::Io)?;
    c.include_checksum(true).map_err(DError::Io)?;
    c.include_contentsize(true).map_err(DError::Io)?;
    let stored = c.compress(image).map_err(DError::Io)?;
    if decode(&stored)? != image {
        return Err(DError::SegmentIntegrity(
            "sealed image does not round-trip".into(),
        ));
    }
    Ok(stored)
}

/// Test hook: a checksummed frame with no size cap or round-trip check (R7 tests only).
#[doc(hidden)]
pub fn encode_unchecked_for_test(image: &[u8], level: i32) -> Vec<u8> {
    let mut c = zstd::bulk::Compressor::new(level).expect("compressor");
    c.include_checksum(true).expect("checksum");
    c.include_contentsize(true).expect("contentsize");
    c.compress(image).expect("compress")
}

/// Open a decoded image as a read-only in-memory database.
pub fn open_image(image: &[u8]) -> Result<Connection, DError> {
    let mut db = Connection::open_in_memory()?;
    db.deserialize_read_exact(
        rusqlite::MAIN_DB,
        std::io::Cursor::new(image),
        image.len(),
        true,
    )?;
    db.pragma_update(None, "query_only", true)?;
    Ok(db)
}

/// Replace the plain image at `tmp` with its compressed frame (same path, fsynced).
pub fn compress_in_place(tmp: &Path, level: i32) -> Result<(u64, u64), DError> {
    let image = fs::read(tmp)?;
    let stored = encode(&image, level)?;
    let work = tmp.with_extension("zst.tmp");
    {
        let mut f = fs::File::create(&work)?;
        f.write_all(&stored)?;
        f.sync_all()?;
    }
    fs::rename(&work, tmp)?;
    Ok((image.len() as u64, stored.len() as u64))
}
