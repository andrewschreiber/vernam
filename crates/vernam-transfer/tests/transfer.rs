// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end and tamper tests for vernam-transfer.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};
use vernam_transfer::{
    courier, receive, send, tcp, write_atomically, Error, QrPayload, ReceiverAuth, ReceiverPairing,
    SenderAuth, CHUNK_SIZE,
};

/// Deterministic synthetic pad, generated on the fly (never held in memory).
struct SynthPad {
    state: u64,
    left: u64,
}

impl SynthPad {
    fn new(seed: u64, len: u64) -> Self {
        SynthPad {
            state: seed | 1,
            left: len,
        }
    }
}

impl Read for SynthPad {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = (buf.len() as u64).min(self.left) as usize;
        for chunk in buf[..n].chunks_mut(8) {
            self.state ^= self.state << 13;
            self.state ^= self.state >> 7;
            self.state ^= self.state << 17;
            chunk.copy_from_slice(&self.state.to_le_bytes()[..chunk.len()]);
        }
        self.left -= n as u64;
        Ok(n)
    }
}

/// Sink that hashes and counts instead of storing.
#[derive(Default)]
struct HashSink {
    h: Sha256,
    n: u64,
}

impl Write for HashSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.h.update(buf);
        self.n += buf.len() as u64;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn synth_hash(seed: u64, len: u64) -> [u8; 32] {
    let mut s = HashSink::default();
    std::io::copy(&mut SynthPad::new(seed, len), &mut s).unwrap();
    s.h.finalize().into()
}

fn ok(_: u64, _: u64) -> bool {
    true
}

const IO: Duration = Duration::from_secs(60);

/// Records everything written through it (the sender-to-receiver half of a session).
struct Tee<'a> {
    inner: &'a mut std::net::TcpStream,
    log: Vec<u8>,
}

impl Read for Tee<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Write for Tee<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.log.extend_from_slice(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn listener() -> (TcpListener, String) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let hint = l.local_addr().unwrap().to_string();
    (l, hint)
}

#[test]
fn tcp_qr_end_to_end_64mib() {
    const LEN: u64 = 64 << 20;
    let (l, hint) = listener();
    // Accepts TCP (kernel backlog) but never speaks: not a Vernam receiver.
    let (_silent, silent_hint) = listener();
    let mut pairing =
        ReceiverPairing::new(vec!["169.254.254.254:9".into(), silent_hint, hint]).unwrap();
    let qr_text = pairing.qr_text();

    let rx = thread::spawn(move || {
        let mut conn = tcp::accept_one(&l, IO).unwrap();
        let mut sink = HashSink::default();
        let r = receive(
            &mut conn,
            ReceiverAuth::Qr(&mut pairing),
            &mut sink,
            &mut ok,
        )
        .unwrap();
        assert!(matches!(pairing.to_bytes(), Err(Error::Spent)));
        (r, sink.h.finalize(), sink.n)
    });

    let qr = QrPayload::parse(&qr_text).unwrap();
    // Hint 1 is link-local with no peer, hint 2 accepts but sends no banner (it used to
    // hang the sender forever); connect_hints must fall through to the receiver.
    let mut conn = tcp::connect_hints(
        qr.hints(),
        Duration::from_millis(300),
        Duration::from_millis(300),
    )
    .unwrap();
    conn.set_read_timeout(Some(IO)).unwrap();
    conn.set_write_timeout(Some(IO)).unwrap();
    let mut last = (0, 0);
    let mut calls = 0;
    let mut progress = |d, t| {
        last = (d, t);
        calls += 1;
        true
    };
    let s = send(
        &mut conn,
        SenderAuth::Qr(&qr),
        &mut SynthPad::new(7, LEN),
        LEN,
        b"pad-id:42",
        &mut progress,
    )
    .unwrap();
    let (r, sink_hash, sink_len) = rx.join().unwrap();

    let expected = synth_hash(7, LEN);
    assert_eq!(s.pad_hash, expected);
    assert_eq!(r.pad_hash, expected);
    assert_eq!(<[u8; 32]>::from(sink_hash), expected);
    assert_eq!(sink_len, LEN);
    assert_eq!(r.meta, b"pad-id:42");
    assert_eq!(r.verify, s.verify);
    assert_eq!(last, (LEN, LEN));
    assert_eq!(calls, LEN as usize / CHUNK_SIZE);
}

/// SPEC-v0 5.11: a typed hint list with any non-local address is refused before the client
/// connects anywhere, even when a local hint in the same list would answer.
#[test]
fn connect_refuses_non_local_hints() {
    let (l, hint) = listener();
    for bad in [
        "8.8.8.8:47100",
        "100.100.100.100:47100",
        "[2001:4860::8888]:47100",
    ] {
        let r = tcp::connect_hints(
            &[hint.clone(), bad.into()],
            Duration::from_millis(300),
            Duration::from_millis(300),
        );
        assert!(matches!(r, Err(Error::NotLocal(_))), "{bad}: {r:?}");
    }
    // Nothing reached the listener.
    l.set_nonblocking(true).unwrap();
    assert!(l.accept().is_err());
    // A link-local IPv6 hint with no scope to try is skipped, not an error.
    l.set_nonblocking(false).unwrap();
    let rx = thread::spawn(move || tcp::accept_one(&l, IO).map(|_| ()));
    tcp::connect_hints(
        &["[fe80::1]:9".into(), hint],
        Duration::from_millis(300),
        IO,
    )
    .unwrap();
    rx.join().unwrap().unwrap();
}

/// Run one TCP session in code mode; returns (sender result, receiver result).
fn code_session(
    send_code: &str,
    recv_code: &'static str,
    len: u64,
) -> (
    Result<vernam_transfer::Transferred, Error>,
    Result<vernam_transfer::Transferred, Error>,
) {
    let (l, hint) = listener();
    let rx = thread::spawn(move || {
        let mut conn = tcp::accept_one(&l, IO).unwrap();
        receive(
            &mut conn,
            ReceiverAuth::Code(recv_code),
            &mut HashSink::default(),
            &mut ok,
        )
    });
    let mut conn = tcp::connect_hints(&[hint], Duration::from_secs(2), IO).unwrap();
    let s = send(
        &mut conn,
        SenderAuth::Code(send_code),
        &mut SynthPad::new(3, len),
        len,
        &[],
        &mut ok,
    );
    drop(conn);
    (s, rx.join().unwrap())
}

#[test]
fn tcp_code_pairing_and_wrong_code() {
    let len = CHUNK_SIZE as u64 + 5;
    let (s, r) = code_session("01234 56789", "0123456789", len);
    let (s, r) = (s.unwrap(), r.unwrap());
    assert_eq!(s.pad_hash, synth_hash(3, len));
    assert_eq!(r.pad_hash, s.pad_hash);

    let (s, r) = code_session("0123456789", "0123456788", len);
    assert!(matches!(s, Err(Error::Auth)), "{s:?}");
    assert!(r.is_err());
}

#[test]
fn tcp_wrong_qr_secret_fails() {
    let (l, hint) = listener();
    let mut pairing = ReceiverPairing::new(vec![hint]).unwrap();
    let mut forged = pairing.to_bytes().unwrap();
    forged[0] ^= 1; // same receiver key and hints, different secret
    let forged_qr =
        QrPayload::parse(&ReceiverPairing::from_bytes(&forged).unwrap().qr_text()).unwrap();

    let rx = thread::spawn(move || {
        let mut conn = tcp::accept_one(&l, IO).unwrap();
        let r = receive(
            &mut conn,
            ReceiverAuth::Qr(&mut pairing),
            &mut HashSink::default(),
            &mut ok,
        );
        (r, pairing)
    });
    let mut conn = tcp::connect_hints(forged_qr.hints(), Duration::from_secs(2), IO).unwrap();
    let s = send(
        &mut conn,
        SenderAuth::Qr(&forged_qr),
        &mut SynthPad::new(1, 1000),
        1000,
        &[],
        &mut ok,
    );
    drop(conn);
    assert!(matches!(s, Err(Error::Auth)), "{s:?}");
    let (r, pairing) = rx.join().unwrap();
    assert!(r.is_err());
    // A failed session leaves the pairing usable: the receiver may accept again.
    assert!(!pairing.is_spent());
}

/// Regression: QR mode used to derive keys only from the static pairing and the sender's
/// header, so a recorded TCP session replayed to the same pairing (or saved as a .vpadx)
/// delivered the same pad a second time.
#[test]
fn recorded_tcp_session_does_not_replay() {
    let (l, hint) = listener();
    let mut pairing = ReceiverPairing::new(vec![hint]).unwrap();
    let stored = pairing.to_bytes().unwrap(); // the copy an app keeps for a courier file
    let qr = QrPayload::parse(&pairing.qr_text()).unwrap();
    let rx = thread::spawn(move || {
        let mut conn = tcp::accept_one(&l, IO).unwrap();
        receive(
            &mut conn,
            ReceiverAuth::Qr(&mut pairing),
            &mut HashSink::default(),
            &mut ok,
        )
    });
    let mut conn = tcp::connect_hints(qr.hints(), Duration::from_secs(2), IO).unwrap();
    let mut tee = Tee {
        inner: &mut conn,
        log: Vec::new(),
    };
    let len = CHUNK_SIZE as u64 + 77;
    send(
        &mut tee,
        SenderAuth::Qr(&qr),
        &mut SynthPad::new(4, len),
        len,
        IDENTITY_META,
        &mut ok,
    )
    .unwrap();
    let recorded = tee.log;
    assert_eq!(rx.join().unwrap().unwrap().meta, IDENTITY_META);
    // Version 2 (research 17 B3): a recorder of the TCP stream does not see the metadata.
    assert!(!contains(&recorded, IDENTITY_META));
    assert!(!contains(&recorded, &IDENTITY_META[..33]));

    // Over TCP, to a stored copy of the pairing.
    let (l, hint) = listener();
    let rx = thread::spawn(move || {
        let mut copy = ReceiverPairing::from_bytes(&stored).unwrap();
        let mut conn = tcp::accept_one(&l, IO).unwrap();
        let r = receive(
            &mut conn,
            ReceiverAuth::Qr(&mut copy),
            &mut HashSink::default(),
            &mut ok,
        );
        (r, copy)
    });
    let mut attacker = tcp::connect_hints(&[hint], Duration::from_secs(2), IO).unwrap();
    // The receiver fails at META and closes, so the rest of the write may hit a broken pipe.
    let _ = attacker.write_all(&recorded);
    let (r, copy) = rx.join().unwrap();
    assert!(matches!(r, Err(Error::Auth)), "{r:?}");

    // As a courier file.
    let mut copy = copy;
    let r = courier::read(
        &mut &recorded[..],
        &mut copy,
        &mut HashSink::default(),
        &mut ok,
    );
    assert!(matches!(r, Err(Error::Protocol(_))), "{r:?}");
}

// ---- courier ----

const COURIER_LEN: u64 = 3 * CHUNK_SIZE as u64 + 12345;

type Stored = zeroize::Zeroizing<Vec<u8>>;

fn courier_bytes() -> (Vec<u8>, Stored) {
    let pairing = ReceiverPairing::new(vec![]).unwrap();
    let qr = QrPayload::parse(&pairing.qr_text()).unwrap();
    let mut out = Vec::new();
    courier::write(
        &mut out,
        &qr,
        &mut SynthPad::new(9, COURIER_LEN),
        COURIER_LEN,
        b"m",
        &mut ok,
    )
    .unwrap();
    (out, pairing.to_bytes().unwrap())
}

/// Read with a fresh copy of the stored pairing (a success spends the copy).
fn read_courier(bytes: &[u8], stored: &[u8]) -> Result<vernam_transfer::Transferred, Error> {
    let mut pairing = ReceiverPairing::from_bytes(stored).unwrap();
    courier::read(
        &mut &bytes[..],
        &mut pairing,
        &mut HashSink::default(),
        &mut ok,
    )
}

/// The clear version-2 header: magic, version, mode, the sender's ephemeral key.
const HEADER_LEN: usize = 38;

/// Byte ranges `(start, end)` of each frame after the header (META first).
fn frames(bytes: &[u8]) -> Vec<(usize, usize)> {
    let mut at = HEADER_LEN;
    let mut out = Vec::new();
    while at < bytes.len() {
        let len = u32::from_le_bytes(bytes[at + 1..at + 5].try_into().unwrap()) as usize;
        out.push((at, at + 5 + len));
        at += 5 + len;
    }
    out
}

#[test]
fn courier_file_round_trip() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("courier-rt");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let vpadx = dir.join(format!("pad.{}", courier::EXTENSION));

    // Receiver shows the QR, then stores the pairing until the file arrives.
    let stored = ReceiverPairing::new(vec![]).unwrap().to_bytes().unwrap();
    let qr = QrPayload::parse(&ReceiverPairing::from_bytes(&stored).unwrap().qr_text()).unwrap();

    // Regression: a part file left by a killed process made every later write fail with
    // AlreadyExists.
    std::fs::write(
        dir.join(format!("pad.{}.part", courier::EXTENSION)),
        b"stale",
    )
    .unwrap();

    let sent = write_atomically(&vpadx, |f| {
        courier::write(
            f,
            &qr,
            &mut SynthPad::new(5, COURIER_LEN),
            COURIER_LEN,
            b"meta",
            &mut ok,
        )
    })
    .unwrap();

    assert!(!dir
        .join(format!("pad.{}.part", courier::EXTENSION))
        .exists());

    let mut pairing = ReceiverPairing::from_bytes(&stored).unwrap();
    let mut sink = HashSink::default();
    let got = courier::read(
        &mut std::fs::File::open(&vpadx).unwrap(),
        &mut pairing,
        &mut sink,
        &mut ok,
    )
    .unwrap();
    assert_eq!(<[u8; 32]>::from(sink.h.finalize()), got.pad_hash);
    assert_eq!(got.pad_hash, synth_hash(5, COURIER_LEN));
    assert_eq!(got.pad_hash, sent.pad_hash);
    assert_eq!(got.verify, sent.verify);
    assert_eq!(got.meta, b"meta");

    // Single use: the same pairing value refuses a second read.
    let mut sink = HashSink::default();
    let again = courier::read(
        &mut std::fs::File::open(&vpadx).unwrap(),
        &mut pairing,
        &mut sink,
        &mut ok,
    );
    assert!(matches!(again, Err(Error::Spent)), "{again:?}");
}

#[test]
fn courier_tampering_is_rejected() {
    let (good, pairing) = courier_bytes();
    let first = read_courier(&good, &pairing).unwrap();
    assert_eq!(first.pad_hash, synth_hash(9, COURIER_LEN));
    let f = frames(&good);
    assert_eq!(f.len(), 6); // META + 4 data frames + final

    // Flipped byte in a data frame's ciphertext.
    let mut b = good.clone();
    b[f[1].0 + 100] ^= 0x01;
    assert!(matches!(read_courier(&b, &pairing), Err(Error::Auth)));

    // Flipped byte in the header's ephemeral key (bound by the key and the transcript).
    let mut b = good.clone();
    b[10] ^= 0x01;
    assert!(matches!(read_courier(&b, &pairing), Err(Error::Auth)));

    // Flipped byte in the sealed metadata frame.
    let mut b = good.clone();
    b[f[0].0 + 9] ^= 0x01;
    assert!(matches!(read_courier(&b, &pairing), Err(Error::Auth)));

    // A version-1 header is refused.
    let mut b = good.clone();
    b[4] = 1;
    assert!(matches!(
        read_courier(&b, &pairing),
        Err(Error::Protocol(_))
    ));

    // Dropped chunk: frame 1 removed, frame 2 now sits at index 1.
    let b = [&good[..f[1].0], &good[f[1].1..]].concat();
    assert!(matches!(read_courier(&b, &pairing), Err(Error::Auth)));

    // Reordered chunks 1 and 2 (same length, swapped).
    let b = [
        &good[..f[1].0],
        &good[f[2].0..f[2].1],
        &good[f[1].0..f[1].1],
        &good[f[2].1..],
    ]
    .concat();
    assert!(matches!(read_courier(&b, &pairing), Err(Error::Auth)));

    // Truncated mid-frame, and cut cleanly before the final frame.
    assert!(matches!(
        read_courier(&good[..f[2].0 + 7], &pairing),
        Err(Error::Truncated)
    ));
    assert!(matches!(
        read_courier(&good[..f[5].0], &pairing),
        Err(Error::Truncated)
    ));
    // Cut right after the header, before META.
    assert!(matches!(
        read_courier(&good[..HEADER_LEN], &pairing),
        Err(Error::Truncated)
    ));

    // Trailing data after the final frame.
    let b = [&good[..], &[0u8]].concat();
    assert!(matches!(
        read_courier(&b, &pairing),
        Err(Error::Protocol(_))
    ));

    // A frame from another session under the same pairing (different ephemeral key).
    let qr = QrPayload::parse(&ReceiverPairing::from_bytes(&pairing).unwrap().qr_text()).unwrap();
    let mut second = Vec::new();
    courier::write(
        &mut second,
        &qr,
        &mut SynthPad::new(9, COURIER_LEN),
        COURIER_LEN,
        b"m",
        &mut ok,
    )
    .unwrap();
    let g = frames(&second);
    let b = [&good[..f[1].0], &second[g[1].0..g[1].1], &good[f[1].1..]].concat();
    assert!(matches!(read_courier(&b, &pairing), Err(Error::Auth)));
    // ... and the other session's META frame.
    let b = [&good[..f[0].0], &second[g[0].0..g[0].1], &good[f[0].1..]].concat();
    assert!(matches!(read_courier(&b, &pairing), Err(Error::Auth)));

    // Same pad, another session: the verify code is session-bound, so it differs.
    let other = read_courier(&second, &pairing).unwrap();
    assert_eq!(other.pad_hash, first.pad_hash);
    assert_ne!(other.verify, first.verify);
}

#[test]
fn short_pad_source_is_an_error() {
    let pairing = ReceiverPairing::new(vec![]).unwrap();
    let qr = QrPayload::parse(&pairing.qr_text()).unwrap();
    let r = courier::write(
        &mut Vec::new(),
        &qr,
        &mut SynthPad::new(1, 10),
        11,
        &[],
        &mut ok,
    );
    assert!(matches!(r, Err(Error::Mismatch(_))), "{r:?}");
}

/// Contract: the header callback sees the length and metadata before the sink gets a
/// byte, its refusal is the error returned (pairing kept), and on success it gets the sink back.
#[test]
fn header_callback_streams_and_can_refuse() {
    let (bytes, stored) = courier_bytes();
    let mut pairing = ReceiverPairing::from_bytes(&stored).unwrap();
    let r = courier::read_streaming(
        &mut &bytes[..],
        &mut pairing,
        |h| -> Result<HashSink, Error> {
            assert_eq!((h.total_len, &h.meta[..]), (COURIER_LEN, &b"m"[..]));
            Err(Error::Mismatch("refused by the app"))
        },
        &mut ok,
    );
    assert!(matches!(r, Err(Error::Mismatch("refused by the app"))));
    assert!(!pairing.is_spent());
    let (t, sink) = courier::read_streaming(
        &mut &bytes[..],
        &mut pairing,
        |_| Ok(HashSink::default()),
        &mut ok,
    )
    .unwrap();
    assert_eq!(sink.n, COURIER_LEN);
    assert_eq!(t.pad_hash, synth_hash(9, COURIER_LEN));
}

/// Stand-in for a `VMT1` block: recognisable 33-byte "identity keys" and a pad id.
const IDENTITY_META: &[u8] =
    b"VMT1-pad-id-0123\x05identity-key-of-the-sender-AAAAA\x05identity-key-of-the-receiver-BBB";

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Research 17 B3: version 2 keeps the pad length and the metadata (identity keys, pad id,
/// time) out of the clear header. The header is 38 bytes, nothing in the file matches the
/// metadata or the length, and two metadata sizes (peer pad, device copy) give the same META
/// frame size.
#[test]
fn metadata_and_length_are_not_in_clear() {
    let pairing = ReceiverPairing::new(vec![]).unwrap();
    let qr = QrPayload::parse(&pairing.qr_text()).unwrap();
    let write = |meta: &[u8]| {
        let mut out = Vec::new();
        courier::write(
            &mut out,
            &qr,
            &mut SynthPad::new(2, COURIER_LEN),
            COURIER_LEN,
            meta,
            &mut ok,
        )
        .unwrap();
        out
    };
    let file = write(IDENTITY_META);
    assert_eq!(&file[..5], b"VXFR\x02");
    assert!(!contains(&file, IDENTITY_META));
    assert!(!contains(&file, &IDENTITY_META[16..49]));
    assert!(!contains(
        &file[..HEADER_LEN + 200],
        &COURIER_LEN.to_le_bytes()
    ));

    let f = frames(&file);
    let other = write(&[7u8; 111]); // a VMD1-sized block
    let g = frames(&other);
    assert_eq!(f[0].1 - f[0].0, g[0].1 - g[0].0);
    assert_eq!(f[0].1 - f[0].0, 5 + 128 + 16);

    let mut copy = ReceiverPairing::from_bytes(&pairing.to_bytes().unwrap()).unwrap();
    let got = courier::read(&mut &file[..], &mut copy, &mut HashSink::default(), &mut ok).unwrap();
    assert_eq!(got.meta, IDENTITY_META);
    assert_eq!(got.total_len, COURIER_LEN);
}
