// SPDX-License-Identifier: AGPL-3.0-only
//! Re-pairing with an existing pad (SPEC-v0 5.14) over TCP: the pad bytes join the session
//! key, the new pad carries a one-time Poly1305 tag, and every refusal comes before `Ok`.

use std::cell::Cell;
use std::io::Write;
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};
use vernam_transfer::{
    receive_streaming_with, send_with, tcp, Error, QrPayload, ReceiverAuth, ReceiverPairing,
    RepairKey, RepairSecret, Resolver, SenderAuth, Transferred, CHUNK_SIZE,
};
use zeroize::Zeroizing;

const IO: Duration = Duration::from_secs(60);
const REF: &[u8] = b"existing-pad slot 7";

fn ok(_: u64, _: u64) -> bool {
    true
}

fn secret(ikm: u8, mac: u8) -> RepairSecret {
    RepairSecret {
        ikm: Zeroizing::new([ikm; 32]),
        mac_key: Zeroizing::new([mac; 32]),
    }
}

fn key(ikm: u8, mac: u8) -> RepairKey {
    RepairKey {
        reference: REF.to_vec(),
        secret: secret(ikm, mac),
    }
}

fn pad(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 131 % 251) as u8).collect()
}

/// Counts what reached the sink, so a test can see that nothing did.
#[derive(Default)]
struct Sink(Vec<u8>);

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What the receiver side gives the transfer: no resolver, or one that returns these bytes
/// for the expected reference.
#[derive(Clone, Copy)]
enum Rx {
    None,
    Bytes(u8, u8),
}

type Outcome = (
    Result<Transferred, Error>,
    Result<(Transferred, Vec<u8>), Error>,
    bool,
);

/// One QR (or code) session: sender with `tx`, receiver with `rx`. Returns both results and
/// whether the resolver ran.
fn session(code: bool, tx: Option<RepairKey>, rx: Rx, data: Vec<u8>) -> Outcome {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let hint = l.local_addr().unwrap().to_string();
    let mut pairing = ReceiverPairing::new(vec![hint.clone()]).unwrap();
    let qr = QrPayload::parse(&pairing.qr_text()).unwrap();
    let rx_thread = thread::spawn(move || {
        let mut conn = tcp::accept_one(&l, IO).unwrap();
        let ran_cell = Cell::new(false);
        let ran = &ran_cell;
        let resolver: Option<Resolver<'_>> = match rx {
            Rx::None => None,
            Rx::Bytes(i, m) => Some(Box::new(move |meta: &[u8], reference: &[u8]| {
                ran.set(true);
                assert_eq!(meta, b"meta");
                assert_eq!(reference, REF);
                Ok(secret(i, m))
            })),
        };
        let auth = if code {
            ReceiverAuth::Code("0123456789")
        } else {
            ReceiverAuth::Qr(&mut pairing)
        };
        let r = receive_streaming_with(&mut conn, auth, |_| Ok(Sink::default()), resolver, &mut ok)
            .map(|(t, s)| (t, s.0));
        (r, ran_cell.get())
    });
    let mut conn = tcp::connect_hints(&[hint], Duration::from_secs(2), IO).unwrap();
    let auth = if code {
        SenderAuth::Code("0123456789")
    } else {
        SenderAuth::Qr(&qr)
    };
    let len = data.len() as u64;
    let s = send_with(&mut conn, auth, &mut &data[..], len, b"meta", tx, &mut ok);
    drop(conn);
    let (r, ran) = rx_thread.join().unwrap();
    (s, r, ran)
}

#[test]
fn top_up_round_trip_qr_and_code() {
    for code in [false, true] {
        let data = pad(2 * CHUNK_SIZE + 17);
        let (s, r, ran) = session(code, Some(key(1, 2)), Rx::Bytes(1, 2), data.clone());
        let s = s.unwrap();
        let (r, got) = r.unwrap();
        assert!(ran);
        assert_eq!(got, data);
        assert_eq!(s.pad_hash, <[u8; 32]>::from(Sha256::digest(&data)));
        assert_eq!(r.pad_hash, s.pad_hash);
        assert_eq!(r.verify, s.verify, "code mode {code}");

        // The pad bytes change the session: same pad, no re-pairing, other verify code.
        let (plain, _, _) = session(code, None, Rx::None, data);
        assert_ne!(plain.unwrap().verify, s.verify);
    }
}

#[test]
fn first_meeting_is_unchanged() {
    let data = pad(CHUNK_SIZE + 1);
    let (s, r, ran) = session(false, None, Rx::None, data.clone());
    assert!(!ran);
    assert_eq!(r.unwrap().1, data);
    assert!(s.is_ok());
}

/// The receiver holds other bytes (a different pad, or a different slot): the key check
/// fails right after META, before any pad byte; the sender never sends one.
#[test]
fn wrong_existing_pad_fails_before_any_pad_byte() {
    let (s, r, ran) = session(false, Some(key(1, 2)), Rx::Bytes(9, 2), pad(CHUNK_SIZE));
    assert!(ran);
    assert!(
        matches!(r, Err(Error::ExistingPad(why)) if why.contains("differ")),
        "{r:?}"
    );
    assert!(s.is_err());
}

/// Either side without the existing pad: refused. A man in the middle who strips the
/// re-pairing block (a receiver that expects one gets none) is caught the same way.
#[test]
fn missing_existing_pad_on_either_side_fails() {
    let (s, r, ran) = session(false, None, Rx::Bytes(1, 2), pad(CHUNK_SIZE));
    assert!(!ran);
    assert!(matches!(r, Err(Error::ExistingPad(_))), "{r:?}");
    assert!(s.is_err());

    let (s, r, _) = session(false, Some(key(1, 2)), Rx::None, pad(CHUNK_SIZE));
    assert!(matches!(r, Err(Error::ExistingPad(_))), "{r:?}");
    assert!(s.is_err());
}

/// A sender that knows the 32 key bytes (so every AEAD frame opens) but not the one-time
/// MAC key: the tag on the new pad does not verify and the receiver refuses it at FINAL. In
/// the mirror case (a receiver without the MAC key) the receiver's check fails the same way,
/// so the sender never gets CONFIRM.
#[test]
fn tag_without_the_mac_key_is_refused() {
    let (s, r, _) = session(
        false,
        Some(key(1, 66)),
        Rx::Bytes(1, 2),
        pad(CHUNK_SIZE + 3),
    );
    assert!(
        matches!(r, Err(Error::ExistingPad(why)) if why.contains("tag")),
        "{r:?}"
    );
    assert!(s.is_err());

    let (s, r, _) = session(
        false,
        Some(key(1, 2)),
        Rx::Bytes(1, 66),
        pad(CHUNK_SIZE + 3),
    );
    assert!(
        matches!(r, Err(Error::ExistingPad(why)) if why.contains("tag")),
        "{r:?}"
    );
    assert!(s.is_err());
}

/// A resolver error (a used or unknown slot) ends the receive with that error.
#[test]
fn resolver_refusal_ends_the_receive() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let hint = l.local_addr().unwrap().to_string();
    let mut pairing = ReceiverPairing::new(vec![hint.clone()]).unwrap();
    let qr = QrPayload::parse(&pairing.qr_text()).unwrap();
    let rx = thread::spawn(move || {
        let mut conn = tcp::accept_one(&l, IO).unwrap();
        let resolver: Resolver<'_> =
            Box::new(|_, _| Err(Error::ExistingPad("those bytes are already used")));
        receive_streaming_with(
            &mut conn,
            ReceiverAuth::Qr(&mut pairing),
            |_| Ok(Sink::default()),
            Some(resolver),
            &mut ok,
        )
        .map(|_| ())
    });
    let mut conn = tcp::connect_hints(&[hint], Duration::from_secs(2), IO).unwrap();
    let data = pad(100);
    let s = send_with(
        &mut conn,
        SenderAuth::Qr(&qr),
        &mut &data[..],
        100,
        b"meta",
        Some(key(1, 2)),
        &mut ok,
    );
    drop(conn);
    assert!(matches!(
        rx.join().unwrap(),
        Err(Error::ExistingPad("those bytes are already used"))
    ));
    assert!(s.is_err());
}
