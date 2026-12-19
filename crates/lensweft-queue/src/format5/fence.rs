//! Round 6 workstream D (lab switch `F4D_CKPT_FENCE=1`, WAL + lineage stores only):
//! a checkpoint fence for the residuals around step 0 of the lineage rotation.
//!
//! Problem (measured in `tests/r6_doublefault.rs`): step 0 copies every frame since the
//! last rotation into the main file without moving the lineage generation. A main file
//! that step 0 wrote, completely (process death before step A) or partly (torn by a crash
//! during the copy), paired with a stale strict prefix of the -wal it was copying, has
//! the same nonce and the same generation as its own -wal: the R5 checks accept it, and
//! frames in the prefix override newer pages, so an acknowledged claim can be undone.
//!
//! Fence protocol (the rotation in `rotate_lineage_with`):
//!   F. before step 0, durably write `<store>.ckpt-fence` = (salt-1, salt-2, committed
//!      frames F, generation g) of the -wal as it stands (write temp, fsync, rename,
//!      fsync the directory); nothing to fence when the -wal holds no committed frame;
//!   0. RESTART checkpoint instead of TRUNCATE: the copied frames stay in the -wal until
//!      the next writer restarts it (salt-1 + 1), so a crash anywhere in step 0 leaves
//!      the full -wal beside the main file;
//!   A, B as before; once step B finished (step A is in the main file, the generation
//!      check now covers any prefix), the fence file is removed and the directory synced.
//!
//! Check at open, before SQLite reads anything, when a fence file exists:
//!   * the -wal carries the fenced salts: it must hold at least F committed frames;
//!   * otherwise (no -wal, an empty one, other salts) step 0 must have finished: either
//!     the -wal restarted after it (salt-1 = fenced salt-1 + 1), or the main file's
//!     generation moved past g (step A reached it). Anything else is refused.
//!
//! Not covered in Round 6 (documented): a checkpoint run by another program (no fence is
//! written), a lost fence file together with the two faults above, and a stale -wal
//! prefix with no checkpoint in progress (storage dropping synced frames).
//!
//! Round 7 workstream C (fence v2, same switch): the fence also names, for every page in
//! the fenced frames, a 64-bit digest of the main file's image before the copy (`pre`)
//! and of the newest committed frame image (`final`). While a fence is open (a busy step
//! 0), each commit of this process refreshes it to the -wal as it then stands (same
//! salts only). At open, when the -wal the fence names is gone and the generation did
//! not move (the Round 6 refusal), the main file is classified page by page: every
//! fenced page holding its `final` image proves that a complete checkpoint of the fenced
//! frames reached the main file (step 0 finished, or another program checkpointed), so
//! the store opens and a lineage rotation runs at once; any page holding its `pre`
//! image, a missing page, or any other image is refused as before. A v1 fence file keeps
//! the Round 6 rule.
//!
//! Round 8 investigation (lab switch `F4D_FENCE_DIGEST=256`, fence v3): the same fence
//! with full-width SHA-256 page digests instead of 64-bit prefixes. v2 and v3 files are
//! both read; a refresh keeps the width of the fence it extends. Full width removes the
//! 2^64 second-preimage margin as a concern, but the fence file sits in the queue
//! directory unauthenticated: whoever can write the directory can write the fence, so
//! width alone gives no adversarial integrity (see the R8 trust-model specification).
//!
//! Round 9 D35 (lab switch `F4D_FENCE_AUTH=1` on top of `F4D_CKPT_FENCE=1`, default off):
//! fence v4. Full-width SHA-256 page digests (as v3) plus three bindings:
//!   * an HMAC-SHA256 tag over the whole file body under a fence key derived from the
//!     Owner's key file (`F4D_FENCE_KEY_FILE`, outside the queue directory) with the
//!     domain label `f4d/r9/fence/v1` and the message prefix `f4d-ckpt-fence-v4\0`;
//!     the key derivation separates it from the checkpoint record, the attestation and
//!     the witness below even when the same key bytes are used;
//!   * the lineage nonce of the store the fence was written for (wrong identity: a fence
//!     copied from another store, or another lineage of the same store, is refused while
//!     its generation is still current) and a fence sequence number;
//!   * optionally (`F4D_FENCE_WITNESS`, a path in the anchor's trust domain) an external
//!     witness record, tagged under `f4d/r9/fence-witness/v1`, that names the newest
//!     fence (sequence, generation, salts, frames, nonce) and whether it is open or
//!     closed. The witness turns the two attacks that a tag cannot stop into refusals:
//!     deleting an open fence, and replaying an older authentic fence (an earlier
//!     sequence, or an earlier refresh of the current one with fewer frames).
//!
//! Write order keeps every crash window open-able: a fence or refresh is written to the
//! queue directory first and to the witness second (a local fence one step ahead of the
//! witness is accepted); closing marks the witness closed first and removes the local
//! fence second (a local fence at or below the closed sequence is stale and is removed).
//! A v1/v2/v3 fence is refused while authentication is on, and a v4 fence is refused
//! while it is off (no key to check it).

use super::DError;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn fence_on() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| super::profile::var("F4D_CKPT_FENCE").as_deref() == Ok("1"))
}

/// The fence file beside the active store.
pub fn checkpoint_fence_path(dir: &Path) -> PathBuf {
    PathBuf::from(format!("{}.ckpt-fence", super::active_path(dir).display()))
}

fn wal_path(dir: &Path) -> PathBuf {
    PathBuf::from(format!("{}-wal", super::active_path(dir).display()))
}

/// Salts and committed frame count of a -wal file, read the way SQLite recovers it:
/// header checksum, then frames while their salts match and the running checksum holds;
/// committed = frames up to the last commit frame. None when there is no valid header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalInfo {
    pub salt1: u32,
    pub salt2: u32,
    pub committed: u64,
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn cksum(big: bool, data: &[u8], s: (u32, u32)) -> (u32, u32) {
    let (mut s0, mut s1) = s;
    for w in data.as_chunks::<8>().0 {
        let (a, b) = if big {
            (be32(&w[..4]), be32(&w[4..]))
        } else {
            (
                u32::from_le_bytes([w[0], w[1], w[2], w[3]]),
                u32::from_le_bytes([w[4], w[5], w[6], w[7]]),
            )
        };
        s0 = s0.wrapping_add(a).wrapping_add(s1);
        s1 = s1.wrapping_add(b).wrapping_add(s0);
    }
    (s0, s1)
}

/// A -wal scanned the way SQLite recovers it, with the offset of the newest committed
/// image of every page (R7-C).
pub struct WalScan {
    pub info: WalInfo,
    pub page_size: usize,
    pub last: std::collections::BTreeMap<u32, usize>,
}

pub fn wal_info(bytes: &[u8]) -> Option<WalInfo> {
    wal_scan(bytes).map(|w| w.info)
}

pub fn wal_scan(bytes: &[u8]) -> Option<WalScan> {
    if bytes.len() < 32 {
        return None;
    }
    let magic = be32(&bytes[0..]);
    if magic & 0xFFFF_FFFE != 0x377f_0682 {
        return None;
    }
    let big = magic & 1 == 1;
    let ps = be32(&bytes[8..]) as usize;
    if !(512..=65536).contains(&ps) || !ps.is_power_of_two() {
        return None;
    }
    let mut s = cksum(big, &bytes[..24], (0, 0));
    if s != (be32(&bytes[24..]), be32(&bytes[28..])) {
        return None;
    }
    let (salt1, salt2) = (be32(&bytes[16..]), be32(&bytes[20..]));
    let mut committed = 0u64;
    let mut n = 0u64;
    let mut off = 32;
    let mut pending: Vec<(u32, usize)> = Vec::new();
    let mut last = std::collections::BTreeMap::new();
    while off + 24 + ps <= bytes.len() {
        let h = &bytes[off..off + 24];
        if be32(&h[8..]) != salt1 || be32(&h[12..]) != salt2 {
            break;
        }
        s = cksum(big, &h[..8], s);
        s = cksum(big, &bytes[off + 24..off + 24 + ps], s);
        if s != (be32(&h[16..]), be32(&h[20..])) {
            break;
        }
        n += 1;
        pending.push((be32(h), off + 24));
        if be32(&h[4..]) != 0 {
            committed = n;
            last.extend(pending.drain(..));
        }
        off += 24 + ps;
    }
    Some(WalScan {
        info: WalInfo {
            salt1,
            salt2,
            committed,
        },
        page_size: ps,
        last,
    })
}

fn read_wal(dir: &Path) -> Option<WalInfo> {
    fs::read(wal_path(dir)).ok().and_then(|b| wal_info(&b))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Fence {
    salt1: u32,
    salt2: u32,
    frames: u64,
    gen: i64,
    /// R7-C (v2): page size and, per fenced page, (page number, pre, final) digests;
    /// `pre` is None when the main file did not hold the page yet. Empty for v1.
    /// R8: digests are `width` bytes (8 for v2, 32 for v3).
    page_size: usize,
    width: usize,
    pages: Vec<(u32, Option<Vec<u8>>, Vec<u8>)>,
    /// R9 D35 (v4 only): fence sequence and the lineage nonce it was written for.
    auth: Option<(u64, Vec<u8>)>,
}

// ------------------------------------------------------------------ R9 D35 auth

const FENCE_LABEL: &[u8] = b"f4d/r9/fence/v1";
const WITNESS_LABEL: &[u8] = b"f4d/r9/fence-witness/v1";
const FENCE_PREFIX: &[u8] = b"f4d-ckpt-fence-v4\0";
const WITNESS_PREFIX: &[u8] = b"f4d-fence-witness-v1\0";

/// Keys and witness path of an authenticated fence (None: D35 off).
pub struct FenceAuth {
    fence_key: [u8; 32],
    witness_key: [u8; 32],
    witness: Option<PathBuf>,
}

/// D35 switch, read on each call (labs change it per store).
pub fn fence_auth_on() -> bool {
    super::profile::var("F4D_FENCE_AUTH").as_deref() == Ok("1")
}

fn fence_auth(dir: &Path) -> Result<Option<FenceAuth>, DError> {
    if !fence_auth_on() {
        return Ok(None);
    }
    let path = super::profile::var("F4D_FENCE_KEY_FILE")
        .map_err(|_| DError::Attestation("F4D_FENCE_AUTH=1 needs F4D_FENCE_KEY_FILE".into()))?;
    let key = fs::read(&path)?;
    if key.len() < 32 {
        return Err(DError::Attestation(
            "fence key shorter than 32 bytes".into(),
        ));
    }
    let witness = witness_path(dir)?;
    // Production (D35 as frozen for F4): the freshness witness is mandatory, because only
    // the witness refuses a deleted or replayed fence.
    if witness.is_none() && super::profile::is("F4D_FENCE_WITNESS_REQUIRED", "1") {
        return Err(DError::Attestation(
            "the authenticated fence needs a freshness witness path".into(),
        ));
    }
    Ok(Some(FenceAuth {
        fence_key: super::integrity::hmac_sha256(&key, FENCE_LABEL),
        witness_key: super::integrity::hmac_sha256(&key, WITNESS_LABEL),
        witness,
    }))
}

/// The freshness witness of the store in `dir`. A witness belongs to exactly one store,
/// so a process that serves several stores needs one witness file per store: production
/// derives it inside the deployment's witness directory from the store directory's
/// canonical path (`<witness dir>/<first 32 hex of SHA-256(path)>.witness`). The lab
/// switch `F4D_FENCE_WITNESS` names one exact file instead (single-store labs only).
/// The witness directory must not be inside the store directory: a copy of the store
/// must not carry its own witness.
pub fn witness_path(dir: &Path) -> Result<Option<PathBuf>, DError> {
    if let Ok(p) = super::profile::var("F4D_FENCE_WITNESS") {
        return Ok(Some(PathBuf::from(p)));
    }
    let Ok(wdir) = super::profile::var("F4D_FENCE_WITNESS_DIR") else {
        return Ok(None);
    };
    let wdir = PathBuf::from(wdir);
    let store = fs::canonicalize(dir)?;
    let canon_w = fs::canonicalize(&wdir)?;
    if canon_w.starts_with(&store) {
        return Err(DError::Attestation(
            "the fence witness directory is inside the store directory".into(),
        ));
    }
    let id = super::hex(&Sha256::digest(store.as_os_str().as_encoded_bytes()));
    Ok(Some(wdir.join(format!("{}.witness", &id[..32]))))
}

fn tag(key: &[u8; 32], prefix: &[u8], body: &[u8]) -> [u8; 32] {
    let mut m = Vec::with_capacity(prefix.len() + body.len());
    m.extend_from_slice(prefix);
    m.extend_from_slice(body);
    super::integrity::hmac_sha256(key, &m)
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |x, (p, q)| x | (p ^ q)) == 0
}

/// Splits `<body>mac <hex>\n` and checks the tag (None: malformed or wrong tag).
fn verify_tail<'a>(text: &'a str, key: &[u8; 32], prefix: &[u8]) -> Option<&'a str> {
    let cut = text.rfind("mac ")?;
    let (body, tail) = text.split_at(cut);
    let mac = tail.strip_prefix("mac ")?.strip_suffix('\n')?;
    let want = super::hex(&tag(key, prefix, body.as_bytes()));
    ct_eq(mac.as_bytes(), want.as_bytes()).then_some(body)
}

/// External witness of the newest fence of one store.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Witness {
    open: bool,
    seq: u64,
    gen: i64,
    salt1: u32,
    salt2: u32,
    frames: u64,
    nonce: Vec<u8>,
}

fn read_witness(a: &FenceAuth) -> Result<Option<Witness>, DError> {
    let Some(path) = &a.witness else {
        return Ok(None);
    };
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let bad = || DError::RollbackSuspected("fence witness unreadable or not authentic".into());
    let body = verify_tail(&text, &a.witness_key, WITNESS_PREFIX).ok_or_else(bad)?;
    let mut it = body.split_whitespace();
    if it.next() != Some("f4d-fence-witness-v1") {
        return Err(bad());
    }
    let w = (|| {
        Some(Witness {
            open: match it.next()? {
                "open" => true,
                "closed" => false,
                _ => return None,
            },
            seq: it.next()?.parse().ok()?,
            gen: it.next()?.parse().ok()?,
            salt1: it.next()?.parse().ok()?,
            salt2: it.next()?.parse().ok()?,
            frames: it.next()?.parse().ok()?,
            nonce: unhex(it.next()?, 16)?,
        })
    })()
    .ok_or_else(bad)?;
    Ok(Some(w))
}

fn write_witness(a: &FenceAuth, w: &Witness) -> Result<(), DError> {
    let Some(path) = &a.witness else {
        return Ok(());
    };
    let body = format!(
        "f4d-fence-witness-v1 {} {} {} {} {} {} {}\n",
        if w.open { "open" } else { "closed" },
        w.seq,
        w.gen,
        w.salt1,
        w.salt2,
        w.frames,
        super::hex(&w.nonce)
    );
    let text = format!(
        "{body}mac {}\n",
        super::hex(&tag(&a.witness_key, WITNESS_PREFIX, body.as_bytes()))
    );
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    if let Some(parent) = path.parent() {
        super::fsync_dir(parent)?;
    }
    Ok(())
}

fn witness_of(f: &Fence, open: bool) -> Witness {
    let (seq, nonce) = f.auth.clone().unwrap_or_default();
    Witness {
        open,
        seq,
        gen: f.gen,
        salt1: f.salt1,
        salt2: f.salt2,
        frames: f.frames,
        nonce,
    }
}

/// Reads and checks the local fence file. With D35 on, only an authentic v4 fence is a
/// fence; with it off, a v4 fence cannot be checked and is unreadable.
fn load_fence(text: &str, a: Option<&FenceAuth>) -> Option<Fence> {
    match a {
        Some(a) => {
            let body = verify_tail(text, &a.fence_key, FENCE_PREFIX)?;
            parse(body).filter(|f| f.auth.is_some())
        }
        None => parse(text).filter(|f| f.auth.is_none()),
    }
}

fn parse(s: &str) -> Option<Fence> {
    let mut lines = s.lines();
    let mut it = lines.next()?.split_whitespace();
    let (v2, width, v4) = match it.next()? {
        "f4d-ckpt-fence-v1" => (false, 8, false),
        "f4d-ckpt-fence-v2" => (true, 8, false),
        "f4d-ckpt-fence-v3" => (true, 32, false),
        "f4d-ckpt-fence-v4" => (true, 32, true),
        _ => return None,
    };
    let mut f = Fence {
        salt1: it.next()?.parse().ok()?,
        salt2: it.next()?.parse().ok()?,
        frames: it.next()?.parse().ok()?,
        gen: it.next()?.parse().ok()?,
        page_size: 0,
        width,
        pages: Vec::new(),
        auth: None,
    };
    if !v2 {
        return Some(f);
    }
    f.page_size = it.next()?.parse().ok()?;
    let count: usize = it.next()?.parse().ok()?;
    if v4 {
        let seq: u64 = it.next()?.parse().ok()?;
        f.auth = Some((seq, unhex(it.next()?, 16)?));
    }
    for _ in 0..count {
        let mut p = lines.next()?.split_whitespace();
        let pgno: u32 = p.next()?.parse().ok()?;
        let pre = match p.next()? {
            "-" => None,
            h => Some(unhex(h, width)?),
        };
        let fin = unhex(p.next()?, width)?;
        f.pages.push((pgno, pre, fin));
    }
    // A truncated v2 file (fewer page lines than declared) is unreadable, not v1.
    if lines.next() != Some("end") {
        return None;
    }
    Some(f)
}

/// SHA-256 of a page image, cut to `width` bytes (8: v2, 32: v3).
fn hw(b: &[u8], width: usize) -> Vec<u8> {
    sha2::Sha256::digest(b)[..width].to_vec()
}

fn unhex(h: &str, width: usize) -> Option<Vec<u8>> {
    if h.len() != width * 2 {
        return None;
    }
    (0..width)
        .map(|i| u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok())
        .collect()
}

/// R8 lab switch: `F4D_FENCE_DIGEST=256` writes v3 fences (full-width digests).
fn width_from_env() -> usize {
    if super::profile::var("F4D_FENCE_DIGEST").as_deref() == Ok("256") {
        32
    } else {
        8
    }
}

/// The main file's image of a page (None past the end of the file).
fn main_page(main: &mut fs::File, pgno: u32, ps: usize) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::{Read, Seek, SeekFrom};
    let off = (u64::from(pgno) - 1) * ps as u64;
    if main.metadata()?.len() < off + ps as u64 {
        return Ok(None);
    }
    main.seek(SeekFrom::Start(off))?;
    let mut b = vec![0u8; ps];
    main.read_exact(&mut b)?;
    Ok(Some(b))
}

fn build_fence(
    dir: &Path,
    gen: i64,
    width: usize,
    auth: Option<(u64, Vec<u8>)>,
) -> Result<Option<Fence>, DError> {
    let Ok(bytes) = fs::read(wal_path(dir)) else {
        return Ok(None);
    };
    let Some(w) = wal_scan(&bytes).filter(|w| w.info.committed > 0) else {
        return Ok(None);
    };
    let mut main = fs::File::open(super::active_path(dir))?;
    let ps = w.page_size;
    let mut pages = Vec::with_capacity(w.last.len());
    for (&pgno, &off) in &w.last {
        let pre = main_page(&mut main, pgno, ps)?.map(|b| hw(&b, width));
        pages.push((pgno, pre, hw(&bytes[off..off + ps], width)));
    }
    Ok(Some(Fence {
        salt1: w.info.salt1,
        salt2: w.info.salt2,
        frames: w.info.committed,
        gen,
        page_size: ps,
        width,
        pages,
        auth,
    }))
}

fn store_fence(dir: &Path, f: &Fence, a: Option<&FenceAuth>) -> Result<(), DError> {
    let path = checkpoint_fence_path(dir);
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    {
        let mut out = String::with_capacity(160 + f.pages.len() * (8 + 4 * f.width));
        let version = match (&f.auth, f.width) {
            (Some(_), _) => "v4",
            (None, 32) => "v3",
            _ => "v2",
        };
        out.push_str(&format!(
            "f4d-ckpt-fence-{version} {} {} {} {} {} {}",
            f.salt1,
            f.salt2,
            f.frames,
            f.gen,
            f.page_size,
            f.pages.len()
        ));
        if let Some((seq, nonce)) = &f.auth {
            out.push_str(&format!(" {seq} {}", super::hex(nonce)));
        }
        out.push('\n');
        for (pgno, pre, fin) in &f.pages {
            let fin = super::hex(fin);
            match pre {
                Some(p) => out.push_str(&format!("{pgno} {} {fin}\n", super::hex(p))),
                None => out.push_str(&format!("{pgno} - {fin}\n")),
            }
        }
        out.push_str("end\n");
        if let Some(a) = a {
            let mac = super::hex(&tag(&a.fence_key, FENCE_PREFIX, out.as_bytes()));
            out.push_str(&format!("mac {mac}\n"));
        }
        let mut file = fs::File::create(&tmp)?;
        file.write_all(out.as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&tmp, &path)?;
    super::fsync_dir(dir)?;
    Ok(())
}

/// Step F: fence the -wal as it stands. Returns whether a fence was written.
/// R9 D35: with authentication on, the fence is v4 (next sequence after the witness and
/// any local fence, the store's current lineage nonce), written locally and then to the
/// witness as open.
pub fn write_checkpoint_fence(dir: &Path, db: &Connection) -> Result<bool, DError> {
    if read_wal(dir).filter(|w| w.committed > 0).is_none() {
        return Ok(false);
    }
    let gen: i64 = db.query_row("SELECT g FROM d_gen WHERE id=1", [], |r| r.get(0))?;
    let a = fence_auth(dir)?;
    let (width, auth) = match &a {
        Some(a) => {
            let nonce: Vec<u8> =
                db.query_row("SELECT nonce FROM d_lineage WHERE id=1", [], |r| r.get(0))?;
            let local = fs::read_to_string(checkpoint_fence_path(dir))
                .ok()
                .and_then(|t| load_fence(&t, Some(a)))
                .and_then(|f| f.auth.map(|x| x.0))
                .unwrap_or(0);
            let witnessed = read_witness(a)?.map(|w| w.seq).unwrap_or(0);
            (32, Some((local.max(witnessed) + 1, nonce)))
        }
        None => (width_from_env(), None),
    };
    let Some(f) = build_fence(dir, gen, width, auth)? else {
        return Ok(false);
    };
    store_fence(dir, &f, a.as_ref())?;
    if let Some(a) = &a {
        write_witness(a, &witness_of(&f, true))?;
    }
    Ok(true)
}

/// R7-C: while a v2 fence is open, extend it to the -wal as it now stands (same salts,
/// more committed frames). R8: rebase it when this commit restarted the -wal. Called
/// after each commit of this process. Leaves the fence as it is in every other case
/// (no fence, a v1 fence, other salts, an empty -wal). R9 D35: an authenticated fence
/// keeps its sequence and nonce; the witness follows the local file.
pub fn refresh_fence(dir: &Path) -> Result<bool, DError> {
    let path = checkpoint_fence_path(dir);
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let a = fence_auth(dir)?;
    let Some(old) = load_fence(&text, a.as_ref()).filter(|f| f.page_size != 0) else {
        return Ok(false);
    };
    let Some(new) = build_fence(dir, old.gen, old.width, old.auth.clone())? else {
        return Ok(false);
    };
    // R8 workstream C: this process's commit restarted the -wal (salt-1 + 1). SQLite
    // restarts a -wal only after a complete checkpoint (every frame copied, the main
    // file synced) with no reader left on it, so the fenced frames are in the main file
    // and the old fence can prove nothing more. Rebase it onto the restarted -wal: same
    // generation, `pre` = the main file now, `final` = the new frames. Without this an
    // external TRUNCATE of the restarted -wal followed by a crash was refused (R7
    // residual). Any other salt change (more than one restart, a foreign writer) leaves
    // the fence as it is: the safe direction.
    let rebase = new.salt1 == old.salt1.wrapping_add(1) && new.frames > 0;
    if !rebase && ((new.salt1, new.salt2) != (old.salt1, old.salt2) || new.frames <= old.frames) {
        return Ok(false);
    }
    store_fence(dir, &new, a.as_ref())?;
    if let Some(a) = &a {
        write_witness(a, &witness_of(&new, true))?;
    }
    Ok(true)
}

/// R7-C: whether a fence file is open beside the store.
pub fn fence_open(dir: &Path) -> bool {
    checkpoint_fence_path(dir).exists()
}

/// Removes the fence once step B finished. R9 D35: the witness is marked closed first,
/// then the local file goes (a crash between them leaves a stale local fence that the
/// next open removes).
pub fn clear_checkpoint_fence(dir: &Path) -> Result<(), DError> {
    let path = checkpoint_fence_path(dir);
    if let Some(a) = fence_auth(dir)? {
        let local = fs::read_to_string(&path)
            .ok()
            .and_then(|t| load_fence(&t, Some(&a)));
        let closed = match (local, read_witness(&a)?) {
            (Some(f), _) => Some(witness_of(&f, false)),
            (None, Some(w)) => Some(Witness { open: false, ..w }),
            (None, None) => None,
        };
        if let Some(w) = closed {
            write_witness(&a, &w)?;
        }
    }
    match fs::remove_file(&path) {
        Ok(()) => {
            super::fsync_dir(dir)?;
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// What the raw -wal says, read before SQLite opens the store (None: no fence file).
pub struct FenceCheck {
    fence: Fence,
    wal: Option<WalInfo>,
    dir: PathBuf,
}

pub fn pre_open(dir: &Path) -> Result<Option<FenceCheck>, DError> {
    let path = checkpoint_fence_path(dir);
    let a = fence_auth(dir)?;
    let text = match fs::read_to_string(&path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let refused = |m: String| Err(DError::RollbackSuspected(m));
    let fence = match &text {
        None => None,
        Some(t) => Some(load_fence(t, a.as_ref()).ok_or_else(|| {
            DError::RollbackSuspected(if a.is_some() {
                "checkpoint fence file unreadable or not authentic".into()
            } else {
                "checkpoint fence file unreadable".into()
            })
        })?),
    };
    // R9 D35: the external witness against the local fence.
    let witness = match &a {
        Some(a) => read_witness(a)?,
        None => None,
    };
    let mut floor = 0u64;
    let fence = match (fence, witness) {
        (None, None) => return Ok(None),
        (None, Some(w)) if !w.open => return Ok(None),
        (None, Some(w)) => {
            return refused(format!(
                "the fence witness names open fence {} but the fence file is missing",
                w.seq
            ))
        }
        (Some(f), None) => {
            // No witness yet: only the first fence of a store can be one step ahead.
            if let (Some(a), Some((seq, _))) = (&a, &f.auth) {
                if a.witness.is_some() && *seq != 1 {
                    return refused(format!(
                        "fence {seq} has no witness record (witness missing or replaced)"
                    ));
                }
            }
            f
        }
        (Some(f), Some(w)) => {
            let seq = f.auth.as_ref().map(|x| x.0).unwrap_or(0);
            let nonce_ok = f.auth.as_ref().is_some_and(|x| x.1 == w.nonce);
            if !w.open && seq <= w.seq {
                // Closed at or after this fence: stale (a crash between closing the
                // witness and removing the file, or a replayed old fence). Remove it.
                fs::remove_file(&path)?;
                super::fsync_dir(dir)?;
                return Ok(None);
            }
            if seq == w.seq + 1 {
                // Written locally, the witness not yet updated (crash window): the
                // newest fence, checked as usual below.
                f
            } else if seq == w.seq && w.open {
                let same_salts = (f.salt1, f.salt2) == (w.salt1, w.salt2);
                let rebased = f.salt1 == w.salt1.wrapping_add(1);
                if !nonce_ok || f.gen != w.gen {
                    return refused(format!(
                        "fence {seq} does not match its witness (lineage or generation)"
                    ));
                }
                if same_salts && f.frames < w.frames {
                    return refused(format!(
                        "fence {seq} is an older refresh than its witness ({} of {} frames)",
                        f.frames, w.frames
                    ));
                }
                if !same_salts && !rebased {
                    return refused(format!(
                        "fence {seq} names other -wal salts than its witness"
                    ));
                }
                if same_salts {
                    floor = w.frames;
                }
                f
            } else {
                return refused(format!(
                    "fence {seq} is not the fence its witness names ({} {})",
                    if w.open { "open" } else { "closed" },
                    w.seq
                ));
            }
        }
    };
    let wal = read_wal(dir);
    let need = fence.frames.max(floor);
    if let Some(w) = wal.filter(|w| (w.salt1, w.salt2) == (fence.salt1, fence.salt2)) {
        if w.committed < need {
            return refused(format!(
                "-wal is shorter than the checkpoint that was copying it ({} of {} committed frames)",
                w.committed, need
            ));
        }
    }
    Ok(Some(FenceCheck {
        fence,
        wal,
        dir: dir.to_path_buf(),
    }))
}

/// Second half, with the store open (generation as SQLite sees it). Returns true when
/// the store opened only because the main file proved a complete checkpoint of the fenced
/// frames (R7-C); the caller then rotates the lineage before anything is written.
pub fn post_open(chk: &FenceCheck, db: &Connection) -> Result<bool, DError> {
    let f = &chk.fence;
    // R9 D35: a v4 fence belongs to one lineage of one store. While its generation is
    // current the store's nonce must be the fence's; a generation below the fence's is
    // a main file older than the fence (or another store's).
    if let Some((seq, nonce)) = &f.auth {
        let g: i64 = db.query_row("SELECT g FROM d_gen WHERE id=1", [], |r| r.get(0))?;
        let n: Vec<u8> =
            db.query_row("SELECT nonce FROM d_lineage WHERE id=1", [], |r| r.get(0))?;
        if g < f.gen || (g == f.gen && &n != nonce) {
            return Err(DError::RollbackSuspected(format!(
                "checkpoint fence {seq} was written for another store or lineage (generation {} vs {g})",
                f.gen
            )));
        }
    }
    let same = chk
        .wal
        .is_some_and(|w| (w.salt1, w.salt2) == (f.salt1, f.salt2));
    if same {
        return Ok(false);
    }
    let restarted = chk.wal.is_some_and(|w| w.salt1 == f.salt1.wrapping_add(1));
    let g: i64 = db.query_row("SELECT g FROM d_gen WHERE id=1", [], |r| r.get(0))?;
    if restarted || g > f.gen {
        return Ok(false);
    }
    match classify(&chk.dir, f)? {
        Some(Pages::AllFinal) => Ok(true),
        other => Err(DError::RollbackSuspected(format!(
            "checkpoint fence open (generation {}) but the -wal it fenced is gone and the main file's generation is {g}{}",
            f.gen,
            match other {
                Some(Pages::Pre(p)) => format!("; page {p} still holds its image from before the copy"),
                Some(Pages::Missing(p)) => format!("; page {p} is missing from the main file"),
                Some(Pages::Other(p)) => format!("; page {p} holds neither the fenced nor the earlier image"),
                _ => String::new(),
            }
        ))),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Pages {
    AllFinal,
    Pre(u32),
    Missing(u32),
    Other(u32),
}

/// R7-C: the main file against the fenced page digests (None for a v1 fence).
fn classify(dir: &Path, f: &Fence) -> Result<Option<Pages>, DError> {
    if f.page_size == 0 || f.pages.is_empty() {
        return Ok(None);
    }
    let mut main = fs::File::open(super::active_path(dir))?;
    for (pgno, pre, fin) in &f.pages {
        let pgno = *pgno;
        let Some(img) = main_page(&mut main, pgno, f.page_size)? else {
            return Ok(Some(Pages::Missing(pgno)));
        };
        let h = hw(&img, f.width);
        if &h == fin {
            continue;
        }
        if pre.as_ref() == Some(&h) {
            return Ok(Some(Pages::Pre(pgno)));
        }
        return Ok(Some(Pages::Other(pgno)));
    }
    Ok(Some(Pages::AllFinal))
}
