//! Round 5 (R5-3): multi-buffer SHA-256 must equal `sha2` byte for byte, for every engine,
//! every length around block and padding boundaries, and with lanes refilled mid-run.
use lensweft_queue::format5::mbsha::{digest_all, Engine};
use sha2::{Digest, Sha256};

fn msgs(lens: &[usize], seed: u64) -> Vec<Vec<u8>> {
    let mut x = seed;
    lens.iter()
        .map(|&n| {
            (0..n)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    x as u8
                })
                .collect()
        })
        .collect()
}

fn check(engine: Engine, data: &[Vec<u8>]) {
    let refs: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
    let got = digest_all(engine, &refs);
    assert_eq!(got.len(), data.len());
    for (i, m) in data.iter().enumerate() {
        let want: [u8; 32] = Sha256::digest(m).into();
        assert_eq!(got[i], want, "{engine:?} message {i} len {}", m.len());
    }
}

#[test]
fn known_vectors() {
    let abc = hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let empty = hex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    let two = hex("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    for e in [Engine::Sha2, Engine::Mb8, Engine::Mb4] {
        let got = digest_all(
            e,
            &[
                b"abc",
                b"",
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            ],
        );
        assert_eq!(got, vec![abc, empty, two], "{e:?}");
    }
}

#[test]
fn every_length_0_to_300() {
    let lens: Vec<usize> = (0..=300).collect();
    let data = msgs(&lens, 7);
    for e in [Engine::Mb8, Engine::Mb4] {
        check(e, &data);
    }
}

#[test]
fn uneven_lengths_refill_lanes() {
    // Long and short messages mixed so lanes finish at different blocks and are refilled.
    let lens = [
        700_001,
        3,
        64,
        55,
        56,
        63,
        119,
        120,
        1 << 20,
        0,
        9_999,
        128,
        127,
        129,
        65_536,
        1,
        2,
        4_096,
        300_000,
        55,
        56,
    ];
    let data = msgs(&lens, 99);
    for e in [Engine::Mb8, Engine::Mb4] {
        check(e, &data);
    }
}

#[test]
fn fewer_messages_than_lanes() {
    for k in 0..9 {
        let data = msgs(&vec![1000; k], k as u64 + 1);
        for e in [Engine::Mb8, Engine::Mb4] {
            check(e, &data);
        }
    }
}

#[test]
fn one_flipped_bit_changes_only_its_digest() {
    let base = msgs(&[5_000; 8], 3);
    let mut bad = base.clone();
    bad[5][4_321] ^= 0x10;
    for e in [Engine::Mb8, Engine::Mb4] {
        let r1: Vec<&[u8]> = base.iter().map(Vec::as_slice).collect();
        let r2: Vec<&[u8]> = bad.iter().map(Vec::as_slice).collect();
        let (a, b) = (digest_all(e, &r1), digest_all(e, &r2));
        for i in 0..8 {
            assert_eq!(a[i] == b[i], i != 5, "{e:?} lane {i}");
        }
    }
}

fn hex(s: &str) -> [u8; 32] {
    let mut o = [0u8; 32];
    for i in 0..32 {
        o[i] = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
    }
    o
}

#[test]
fn file_sources_stream_in_chunks() {
    use lensweft_queue::format5::mbsha::{digest_sources, Source, CHUNK};
    let dir = tempfile::tempdir().unwrap();
    let lens = [
        0,
        1,
        63,
        64,
        65,
        CHUNK - 1,
        CHUNK,
        CHUNK + 1,
        3 * CHUNK + 57,
        700_123,
        120,
        5,
        2 * CHUNK + 56,
    ];
    let data = msgs(&lens, 42);
    let paths: Vec<_> = data
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let p = dir.path().join(format!("f{i}"));
            std::fs::write(&p, m).unwrap();
            p
        })
        .collect();
    for e in [Engine::Sha2, Engine::Mb8, Engine::Mb4] {
        let srcs = paths
            .iter()
            .map(|p| Source::File(std::fs::File::open(p).unwrap()))
            .collect();
        let got = digest_sources(e, srcs).unwrap();
        for (i, m) in data.iter().enumerate() {
            let want: [u8; 32] = Sha256::digest(m).into();
            assert_eq!(got[i], want, "{e:?} file {i} len {}", m.len());
        }
    }
}
