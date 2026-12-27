//! Round 5 (R5-3): SHA-256 for many whole messages at once, for CPUs without the SHA
//! extensions (SHA-NI).
//!
//! The digest is plain FIPS 180-4 SHA-256 of each message, byte for byte the value
//! `sha2::Sha256::digest` returns; only the schedule of the work differs. Messages are hashed
//! side by side in SIMD lanes (8 lanes with AVX2, 4 lanes with SSE2, which every x86_64 CPU
//! has), and a lane that finishes its message takes the next one. Nothing is cached and nothing
//! is skipped: every byte of every message goes through the compression function.
//!
//! Engine choice (`engine()`): SHA-NI present, or not x86_64, keeps `sha2` (one message at a
//! time); otherwise AVX2 multi-buffer, else SSE2 multi-buffer. `F4D_HASH_ENGINE` forces
//! `sha2`, `mb8` or `mb4` (test-lab measurement only); `mb8` falls back to `mb4` when AVX2 is
//! absent. Correctness is checked against `sha2` by `tests/mbsha.rs`.

use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// `sha2` crate, one message at a time (uses SHA-NI when the CPU has it).
    Sha2,
    /// AVX2, 8 messages side by side.
    Mb8,
    /// SSE2, 4 messages side by side.
    Mb4,
}

impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Engine::Sha2 => "sha2",
            Engine::Mb8 => "mb8",
            Engine::Mb4 => "mb4",
        }
    }
}

#[cfg(target_arch = "x86_64")]
fn has_avx2() -> bool {
    std::arch::is_x86_feature_detected!("avx2")
}

#[cfg(target_arch = "x86_64")]
fn has_sha_ni() -> bool {
    // Lab emulation of a CPU without SHA extensions (feature `format5-lab-no-sha-ni`).
    if cfg!(feature = "format5-lab-no-sha-ni") {
        return false;
    }
    // The `sha2` crate uses its SHA-NI path only with all three.
    std::arch::is_x86_feature_detected!("sha")
        && std::arch::is_x86_feature_detected!("sse2")
        && std::arch::is_x86_feature_detected!("ssse3")
        && std::arch::is_x86_feature_detected!("sse4.1")
}

/// The engine this process uses for whole-file verification.
pub fn engine() -> Engine {
    #[cfg(target_arch = "x86_64")]
    {
        match super::profile::var("F4D_HASH_ENGINE").ok().as_deref() {
            Some("sha2") => return Engine::Sha2,
            Some("mb8") => return if has_avx2() { Engine::Mb8 } else { Engine::Mb4 },
            Some("mb4") => return Engine::Mb4,
            _ => {}
        }
        if has_sha_ni() {
            Engine::Sha2
        } else if has_avx2() {
            Engine::Mb8
        } else {
            Engine::Mb4
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        Engine::Sha2
    }
}

/// SHA-256 of each message, in input order, with the given engine.
pub fn digest_all(engine: Engine, msgs: &[&[u8]]) -> Vec<[u8; 32]> {
    digest_sources(engine, msgs.iter().map(|m| Source::Mem(m)).collect())
        .expect("in-memory sources cannot fail")
}

#[cfg(target_arch = "x86_64")]
const IV: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

#[cfg(target_arch = "x86_64")]
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

thread_local! {
    /// Round 5 (R5-2): wall and thread-CPU nanoseconds spent in file reads by this thread.
    static READ_NS: std::cell::Cell<(u128, u128)> = const { std::cell::Cell::new((0, 0)) };
}

/// Read time (wall, thread CPU) in nanoseconds accumulated by this thread so far.
pub fn read_ns() -> (u128, u128) {
    READ_NS.with(|c| c.get())
}

#[cfg(target_os = "linux")]
pub fn thread_cpu_ns() -> u128 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: valid pointer to a timespec on the stack.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as u128 * 1_000_000_000 + ts.tv_nsec as u128
}
#[cfg(not(target_os = "linux"))]
pub fn thread_cpu_ns() -> u128 {
    0
}

fn timed_read(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    use std::io::Read;
    let (w, c) = (std::time::Instant::now(), thread_cpu_ns());
    let r = f.read(buf);
    let (dw, dc) = (w.elapsed().as_nanos(), thread_cpu_ns().saturating_sub(c));
    READ_NS.with(|x| {
        let (a, b) = x.get();
        x.set((a + dw, b + dc))
    });
    r
}

/// Where a lane's message comes from: memory, or a file read in bounded chunks.
pub enum Source<'a> {
    Mem(&'a [u8]),
    File(std::fs::File),
}

/// Bytes a file lane reads per refill (`L` lanes hold `L` such buffers).
pub const CHUNK: usize = 256 << 10;

/// One lane: its message source, the unread part of the current chunk, and its padded tail.
#[cfg(target_arch = "x86_64")]
struct Lane<'a> {
    idx: usize,
    src: Source<'a>,
    buf: Vec<u8>,
    off: usize,
    filled: usize,
    eof: bool,
    total: u64,
    /// Padded tail (1 or 2 blocks) once the source is exhausted; `tail_at` blocks served.
    tail: Option<([u8; 128], usize, usize)>,
}

#[cfg(target_arch = "x86_64")]
impl<'a> Lane<'a> {
    fn new(idx: usize, src: Source<'a>, buf: Vec<u8>) -> Self {
        let mut lane = Self {
            idx,
            src,
            buf,
            off: 0,
            filled: 0,
            eof: false,
            total: 0,
            tail: None,
        };
        if let Source::Mem(m) = &lane.src {
            lane.filled = m.len();
            lane.total = m.len() as u64;
            lane.eof = true;
        }
        lane
    }
    fn data(&self) -> &[u8] {
        match &self.src {
            Source::Mem(m) => m,
            Source::File(_) => &self.buf,
        }
    }
    /// Make the next block available; reads from the file when the chunk runs out.
    fn ensure(&mut self) -> std::io::Result<()> {
        if self.tail.is_some() || self.off + 64 <= self.filled {
            return Ok(());
        }
        if let Source::File(f) = &mut self.src {
            while !self.eof && self.off + 64 > self.filled {
                // Keep the unread remainder (< 64 bytes) at the front, then fill.
                self.buf.copy_within(self.off..self.filled, 0);
                self.filled -= self.off;
                self.off = 0;
                if self.buf.len() < CHUNK {
                    self.buf.resize(CHUNK, 0);
                }
                let n = timed_read(f, &mut self.buf[self.filled..])?;
                if n == 0 {
                    self.eof = true;
                } else {
                    self.filled += n;
                    self.total += n as u64;
                }
            }
        }
        if self.off + 64 > self.filled {
            let rem = self.filled - self.off;
            let mut t = [0u8; 128];
            t[..rem].copy_from_slice(&self.data()[self.off..self.filled]);
            t[rem] = 0x80;
            let blocks = if rem < 56 { 1 } else { 2 };
            t[blocks * 64 - 8..blocks * 64]
                .copy_from_slice(&self.total.wrapping_mul(8).to_be_bytes());
            self.off = self.filled;
            self.tail = Some((t, blocks, 0));
        }
        Ok(())
    }
    fn block(&self) -> &[u8; 64] {
        let s = match &self.tail {
            Some((t, _, at)) => &t[at * 64..at * 64 + 64],
            None => &self.data()[self.off..self.off + 64],
        };
        s.try_into().expect("64-byte block")
    }
    /// Advance one block; true when the message is finished.
    fn advance(&mut self) -> bool {
        match &mut self.tail {
            Some((_, blocks, at)) => {
                *at += 1;
                *at == *blocks
            }
            None => {
                self.off += 64;
                false
            }
        }
    }
    fn take_buf(self) -> Vec<u8> {
        self.buf
    }
}

#[cfg(target_arch = "x86_64")]
fn load<'a, const L: usize>(
    srcs: &mut std::vec::IntoIter<Source<'a>>,
    pool: &mut Vec<Vec<u8>>,
    l: usize,
    lanes: &mut [Option<Lane<'a>>],
    state: &mut [[u32; L]; 8],
    next: &mut usize,
) {
    lanes[l] = srcs.next().map(|src| {
        let lane = Lane::new(*next, src, pool.pop().unwrap_or_default());
        *next += 1;
        lane
    });
    if lanes[l].is_some() {
        for (w, iv) in IV.iter().enumerate() {
            state[w][l] = *iv;
        }
    }
}

/// Drive `L` lanes over all sources; `compress` advances every lane by one block.
/// `state[w][l]` is word `w` of lane `l`.
#[cfg(target_arch = "x86_64")]
fn run<'a, const L: usize>(
    srcs: Vec<Source<'a>>,
    compress: impl Fn(&mut [[u32; L]; 8], [&[u8; 64]; L]),
) -> std::io::Result<Vec<[u8; 32]>> {
    let mut out = vec![[0u8; 32]; srcs.len()];
    let zero = [0u8; 64];
    let mut state = [[0u32; L]; 8];
    let mut lanes: Vec<Option<Lane<'a>>> = (0..L).map(|_| None).collect();
    let mut pool: Vec<Vec<u8>> = Vec::new();
    let mut it = srcs.into_iter();
    let mut next = 0usize;
    for l in 0..L {
        load(&mut it, &mut pool, l, &mut lanes, &mut state, &mut next);
    }
    while lanes.iter().any(Option::is_some) {
        for lane in lanes.iter_mut().flatten() {
            lane.ensure()?;
        }
        let blocks: [&[u8; 64]; L] =
            std::array::from_fn(|l| lanes[l].as_ref().map_or(&zero, |lane| lane.block()));
        compress(&mut state, blocks);
        for l in 0..L {
            let done = match lanes[l].as_mut() {
                Some(lane) => lane.advance().then_some(lane.idx),
                None => None,
            };
            if let Some(idx) = done {
                for w in 0..8 {
                    out[idx][w * 4..w * 4 + 4].copy_from_slice(&state[w][l].to_be_bytes());
                }
                if let Some(lane) = lanes[l].take() {
                    pool.push(lane.take_buf());
                }
                load(&mut it, &mut pool, l, &mut lanes, &mut state, &mut next);
            }
        }
    }
    Ok(out)
}

/// SHA-256 of each source, in input order. `Engine::Sha2` streams files through one reused
/// 1 MiB buffer, as Round 4 did.
pub fn digest_sources(engine: Engine, srcs: Vec<Source<'_>>) -> std::io::Result<Vec<[u8; 32]>> {
    match engine {
        #[cfg(target_arch = "x86_64")]
        Engine::Mb8 if has_avx2() => run::<8>(srcs, |s, b| unsafe { x8::compress(s, b) }),
        #[cfg(target_arch = "x86_64")]
        Engine::Mb8 | Engine::Mb4 => run::<4>(srcs, |s, b| unsafe { x4::compress(s, b) }),
        _ => {
            let mut buf = vec![0u8; 1 << 20];
            let mut out = Vec::with_capacity(srcs.len());
            for src in srcs {
                match src {
                    Source::Mem(m) => out.push(Sha256::digest(m).into()),
                    Source::File(mut f) => {
                        let mut h = Sha256::new();
                        loop {
                            let n = timed_read(&mut f, &mut buf)?;
                            if n == 0 {
                                break;
                            }
                            h.update(&buf[..n]);
                        }
                        out.push(h.finalize().into());
                    }
                }
            }
            Ok(out)
        }
    }
}

/// Lane-parallel compression for one vector width. `$v` vector type, `$n` lanes, `$tf` target
/// feature, then the intrinsics for that width.
macro_rules! lanes_impl {
    ($modname:ident, $n:literal, $tf:literal, $v:ty, $set1:ident, $add:ident, $xor:ident,
     $and:ident, $andnot:ident, $or:ident, $srl:ident, $sll:ident, $loadu:ident, $storeu:ident) => {
        #[cfg(target_arch = "x86_64")]
        mod $modname {
            use super::K;
            use std::arch::x86_64::*;

            macro_rules! rotr {
                ($x:expr, $r:literal) => {
                    $or($srl::<$r>($x), $sll::<{ 32 - $r }>($x))
                };
            }

            #[inline(always)]
            unsafe fn ld(a: &[u32; $n]) -> $v {
                $loadu(a.as_ptr() as *const _)
            }
            #[inline(always)]
            unsafe fn st(a: &mut [u32; $n], v: $v) {
                $storeu(a.as_mut_ptr() as *mut _, v)
            }

            #[target_feature(enable = $tf)]
            pub unsafe fn compress(state: &mut [[u32; $n]; 8], blocks: [&[u8; 64]; $n]) {
                let mut w: [$v; 16] = [$set1(0); 16];
                for (t, wt) in w.iter_mut().enumerate() {
                    let mut tmp = [0u32; $n];
                    for (l, b) in blocks.iter().enumerate() {
                        tmp[l] = u32::from_be_bytes([
                            b[4 * t],
                            b[4 * t + 1],
                            b[4 * t + 2],
                            b[4 * t + 3],
                        ]);
                    }
                    *wt = ld(&tmp);
                }
                let mut a = ld(&state[0]);
                let mut b = ld(&state[1]);
                let mut c = ld(&state[2]);
                let mut d = ld(&state[3]);
                let mut e = ld(&state[4]);
                let mut f = ld(&state[5]);
                let mut g = ld(&state[6]);
                let mut h = ld(&state[7]);
                for t in 0..64 {
                    let wt = if t < 16 {
                        w[t]
                    } else {
                        let w15 = w[(t + 1) & 15];
                        let w2 = w[(t + 14) & 15];
                        let s0 = $xor($xor(rotr!(w15, 7), rotr!(w15, 18)), $srl::<3>(w15));
                        let s1 = $xor($xor(rotr!(w2, 17), rotr!(w2, 19)), $srl::<10>(w2));
                        let v = $add($add(w[t & 15], s0), $add(w[(t + 9) & 15], s1));
                        w[t & 15] = v;
                        v
                    };
                    let s1 = $xor($xor(rotr!(e, 6), rotr!(e, 11)), rotr!(e, 25));
                    let ch = $xor($and(e, f), $andnot(e, g));
                    let t1 = $add($add($add(h, s1), $add(ch, $set1(K[t] as i32))), wt);
                    let s0 = $xor($xor(rotr!(a, 2), rotr!(a, 13)), rotr!(a, 22));
                    let maj = $xor($xor($and(a, b), $and(a, c)), $and(b, c));
                    let t2 = $add(s0, maj);
                    h = g;
                    g = f;
                    f = e;
                    e = $add(d, t1);
                    d = c;
                    c = b;
                    b = a;
                    a = $add(t1, t2);
                }
                for (i, v) in [a, b, c, d, e, f, g, h].into_iter().enumerate() {
                    let cur = ld(&state[i]);
                    st(&mut state[i], $add(cur, v));
                }
            }
        }
    };
}

lanes_impl!(
    x8,
    8,
    "avx2",
    __m256i,
    _mm256_set1_epi32,
    _mm256_add_epi32,
    _mm256_xor_si256,
    _mm256_and_si256,
    _mm256_andnot_si256,
    _mm256_or_si256,
    _mm256_srli_epi32,
    _mm256_slli_epi32,
    _mm256_loadu_si256,
    _mm256_storeu_si256
);
lanes_impl!(
    x4,
    4,
    "sse2",
    __m128i,
    _mm_set1_epi32,
    _mm_add_epi32,
    _mm_xor_si128,
    _mm_and_si128,
    _mm_andnot_si128,
    _mm_or_si128,
    _mm_srli_epi32,
    _mm_slli_epi32,
    _mm_loadu_si128,
    _mm_storeu_si128
);
