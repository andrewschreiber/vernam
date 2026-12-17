// SPDX-License-Identifier: AGPL-3.0-only
//! Tests through the exported API, with the vault and progress callbacks implemented in Rust
//! the way Kotlin and Swift implement them.

use std::path::Path;
use std::sync::Arc;
use std::thread;

use vernam_ffi::entropy::{BayerPattern, CalibrationConfig, CameraFrame, ColorPlane, HealthKind};
use vernam_ffi::error::{EntropyError, PadError, TransferError, VaultError};
use vernam_ffi::file::OpenedFile;
use vernam_ffi::pad::{AttachmentMode, FileKeeper};
use vernam_ffi::pad::{DecryptedMessage, EntropyGrade, RegionId};
use vernam_ffi::transfer::{
    IncomingPad, PadSetup, TransferObserver, TransferOptions, TransferProgress,
};
use vernam_ffi::vault::WrapKey;
use vernam_ffi::*;
use vernam_otp::KeyVault as _;

/// A `KeyVault` over `vernam_otp::MemoryKeyVault`, as an app would wrap its keystore.
struct TestVault(vernam_otp::MemoryKeyVault);

fn verr(e: vernam_otp::VaultError) -> VaultError {
    VaultError::Failed { reason: e.0 }
}

impl KeyVault for TestVault {
    fn new_wrap_key(&self) -> Result<WrapKey, VaultError> {
        let k = self.0.new_wrap_key().map_err(verr)?;
        Ok(WrapKey {
            id: k.id.clone(),
            key: k.key.clone(),
        })
    }
    fn load(&self, id: String) -> Result<Option<Vec<u8>>, VaultError> {
        self.0.load(&id).map_err(verr)
    }
    fn destroy(&self, id: String) -> Result<(), VaultError> {
        self.0.destroy(&id).map_err(verr)
    }
    fn read_counter(&self, pad_id: Vec<u8>) -> Result<Option<u64>, VaultError> {
        self.0
            .read_counter(&pad_id.try_into().unwrap())
            .map_err(verr)
    }
    fn advance_counter(&self, pad_id: Vec<u8>, value: u64) -> Result<(), VaultError> {
        self.0
            .advance_counter(&pad_id.try_into().unwrap(), value)
            .map_err(verr)
    }
}

fn vault() -> Arc<dyn KeyVault> {
    Arc::new(TestVault(vernam_otp::MemoryKeyVault::new()))
}

struct Quiet;
impl TransferProgress for Quiet {
    fn on_progress(&self, _done: u64, _total: u64) -> bool {
        true
    }
}

fn id(b: u8) -> Vec<u8> {
    let mut k = vec![b; 33];
    k[0] = 0x05;
    k
}

fn setup(dir: &Path, me: u8, peer: u8) -> PadSetup {
    PadSetup {
        dir: dir.to_str().unwrap().into(),
        my_identity: id(me),
        peer_identity: id(peer),
        existing_pad: None,
    }
}

const PAD_LEN: u64 = 16 << 20;

/// End to end: QR pairing over localhost TCP, confirm on both sides, then text, attachment,
/// replay and a control message in both directions.
#[test]
fn qr_tcp_transfer_then_messages() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir_a, dir_b) = (tmp.path().join("a"), tmp.path().join("b"));
    let (va, vb) = (vault(), vault());

    let listener = TransferListener::bind("127.0.0.1:0".into()).unwrap();
    let pairing =
        ReceiverPairing::new(vec![format!("127.0.0.1:{}", listener.port().unwrap())]).unwrap();
    let qr = pairing.qr_text().unwrap();
    let rx = {
        let (listener, pairing, setup_b, vb) = (
            listener.clone(),
            pairing.clone(),
            setup(&dir_b, 2, 1),
            vb.clone(),
        );
        thread::spawn(move || {
            listener.receive_qr(
                pairing,
                setup_b,
                TransferOptions::default(),
                vb,
                Box::new(Quiet),
            )
        })
    };
    let source = PadSource::csprng(PAD_LEN).unwrap();
    let pending_a = send_pad_qr(
        qr,
        source.clone(),
        setup(&dir_a, 1, 2),
        TransferOptions::default(),
        va.clone(),
        Box::new(Quiet),
    )
    .unwrap();
    let pending_b = rx.join().unwrap().unwrap();

    assert_eq!(pending_a.verify(), pending_b.verify());
    assert_eq!(pending_a.verify().words.len(), 4);
    assert_eq!(pending_a.pad_id(), pending_b.pad_id());
    assert!(source.is_spent() && pairing.is_spent().unwrap());
    let route = pending_b.route().unwrap();
    assert_eq!(route.scope, transfer::AddressScope::Loopback);
    assert_eq!(route.local_address, "127.0.0.1");
    assert_eq!(pending_a.route().unwrap().peer_address, "127.0.0.1");
    let a = pending_a.confirm().unwrap();
    let b = pending_b.confirm().unwrap();
    assert_eq!(pending_a.confirm().err(), Some(PadError::Closed));

    let (ia, ib) = (a.info().unwrap(), b.info().unwrap());
    assert_ne!(ia.role, ib.role);
    assert_eq!(ia.entropy_grade, EntropyGrade::CsprngOnly);
    assert_eq!(
        (ia.total_len, ib.pad_tag.clone()),
        (PAD_LEN, ia.pad_tag.clone())
    );

    let env = a.encrypt_text("hello over the pad".into()).unwrap();
    assert_eq!(envelope_pad_tag(env.clone()), Some(ia.pad_tag.clone()));
    assert_eq!(
        b.decrypt(env.clone()).unwrap(),
        DecryptedMessage::Text {
            text: "hello over the pad".into()
        }
    );
    assert_eq!(b.decrypt(env).err(), Some(PadError::Replay));

    let file = vec![7u8; 100_000];
    let env = b.encrypt_attachment(file.clone()).unwrap();
    assert_eq!(
        a.decrypt(env).unwrap(),
        DecryptedMessage::Attachment { data: file }
    );

    // A ACKs B's text region; B applies it.
    let b_text = if ib.role == vernam_ffi::pad::Role::I {
        RegionId::TextIr
    } else {
        RegionId::TextRi
    };
    let ack = a.encrypt_ack(b_text).unwrap();
    assert!(matches!(
        b.decrypt(ack).unwrap(),
        DecryptedMessage::Control {
            rollback_detected: false,
            ..
        }
    ));
    assert!(b.budget().unwrap().text_messages_left > 0);

    // A pad-protected file through paths (the B_* carrier), then a tampered copy.
    let (plain, sealed, opened) = (
        tmp.path().join("photo.jpg"),
        tmp.path().join("vernam.bin"),
        tmp.path().join("opened"),
    );
    let photo: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
    std::fs::write(&plain, &photo).unwrap();
    let s = |p: &Path| p.to_str().unwrap().to_string();
    let out = a
        .encrypt_file(
            s(&plain),
            s(&sealed),
            "image/jpeg".into(),
            "photo.jpg".into(),
        )
        .unwrap();
    assert_eq!(out.protection, AttachmentMode::PadProtected);
    assert_eq!(out.carrier, carrier_attachment());
    assert_eq!(out.envelope_len, std::fs::metadata(&sealed).unwrap().len());
    let mut bad = std::fs::read(&sealed).unwrap();
    bad[1000] ^= 1;
    let tampered = tmp.path().join("tampered.bin");
    std::fs::write(&tampered, &bad).unwrap();
    assert!(matches!(
        b.decrypt_file(s(&tampered), s(&opened)),
        Err(PadError::AuthFailed { .. })
    ));
    assert!(!opened.exists() && !tmp.path().join("opened.part").exists());
    // A keeper that refuses: no output, the envelope still opens (iOS STATUS gap 4).
    struct Refuse;
    impl FileKeeper for Refuse {
        fn keep(&self, file: OpenedFile) -> bool {
            assert_eq!(file.file_name, "photo.jpg");
            false
        }
    }
    assert!(matches!(
        b.decrypt_file_kept(s(&sealed), s(&opened), Box::new(Refuse)),
        Err(PadError::Io { .. })
    ));
    assert!(!opened.exists() && !tmp.path().join("opened.part").exists());
    let got = b.decrypt_file(s(&sealed), s(&opened)).unwrap();
    assert_eq!(
        (got.content_type.as_str(), got.file_name.as_str(), got.len),
        ("image/jpeg", "photo.jpg", photo.len() as u64)
    );
    assert_eq!(std::fs::read(&opened).unwrap(), photo);
    assert_eq!(
        b.decrypt_file(s(&sealed), s(&opened)).err(),
        Some(PadError::Replay)
    );
    assert!(!a.controls_pending().unwrap() && a.take_due_controls().unwrap().is_empty());

    // A second handle on the same pad directory is refused while the first is open.
    assert_eq!(
        VernamPad::open(dir_a.to_str().unwrap().into(), va.clone()).err(),
        Some(PadError::PadBusy)
    );

    // Reopen from disk, then shred.
    drop(a);
    let a = VernamPad::open(dir_a.to_str().unwrap().into(), va).unwrap();
    assert_eq!(a.info().unwrap().pad_id, ia.pad_id);
    a.shred().unwrap();
    assert!(!dir_a.join("pad.vpad").exists());
    assert_eq!(a.info().err(), Some(PadError::Closed));
}

/// Courier file, and the identity check on the receiver: metadata naming another peer is
/// refused before any pad is written (installing it could give both sides one role).
#[test]
fn courier_refuses_wrong_peer_then_reads() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir_a, dir_b) = (tmp.path().join("a"), tmp.path().join("b"));
    let path = tmp.path().join("pad.vpadx").to_str().unwrap().to_string();
    let pairing = ReceiverPairing::new(vec![]).unwrap();
    let stored = pairing.to_bytes().unwrap();

    let source = PadSource::csprng(PAD_LEN).unwrap();
    let pending_a = write_courier(
        path.clone(),
        pairing.qr_text().unwrap(),
        source,
        setup(&dir_a, 1, 2),
        vault(),
        Box::new(Quiet),
    )
    .unwrap();

    let wrong = read_courier(
        path.clone(),
        pairing,
        setup(&dir_b, 2, 3),
        TransferOptions::default(),
        vault(),
        Box::new(Quiet),
    );
    assert_eq!(wrong.err(), Some(TransferError::IdentityMismatch));
    assert!(!dir_b.join("pad.vpad").exists());

    let small = TransferOptions {
        max_pad_len: 4 << 20,
        ..Default::default()
    };
    let pairing = ReceiverPairing::from_bytes(stored.clone()).unwrap();
    let r = read_courier(
        path.clone(),
        pairing,
        setup(&dir_b, 2, 1),
        small,
        vault(),
        Box::new(Quiet),
    );
    assert_eq!(
        r.err(),
        Some(TransferError::PadTooLarge {
            total_len: PAD_LEN,
            max: 4 << 20
        })
    );

    // The observer sees the pad before any byte is stored; a refusal leaves nothing.
    struct Refuse(std::sync::Mutex<Option<IncomingPad>>);
    impl TransferObserver for Refuse {
        fn on_header(&self, pad: IncomingPad) -> bool {
            *self.0.lock().unwrap() = Some(pad);
            false
        }
        fn on_progress(&self, _: u64, _: u64) -> bool {
            true
        }
    }
    let refuse = Arc::new(Refuse(std::sync::Mutex::new(None)));
    struct Shared(Arc<Refuse>);
    impl TransferObserver for Shared {
        fn on_header(&self, pad: IncomingPad) -> bool {
            self.0.on_header(pad)
        }
        fn on_progress(&self, d: u64, t: u64) -> bool {
            self.0.on_progress(d, t)
        }
    }
    let pairing = ReceiverPairing::from_bytes(stored.clone()).unwrap();
    let r = read_courier_observed(
        path.clone(),
        pairing,
        setup(&dir_b, 2, 1),
        TransferOptions::default(),
        vault(),
        Box::new(Shared(refuse.clone())),
    );
    assert_eq!(r.err(), Some(TransferError::Cancelled));
    let seen = refuse.0.lock().unwrap().clone().unwrap();
    assert_eq!((seen.total_len, seen.pad_id), (PAD_LEN, pending_a.pad_id()));
    assert!(std::fs::read_dir(&dir_b).map_or(true, |d| d.count() == 0));

    let pairing = ReceiverPairing::from_bytes(stored).unwrap();
    let pending_b = read_courier(
        path,
        pairing,
        setup(&dir_b, 2, 1),
        TransferOptions::default(),
        vault(),
        Box::new(Quiet),
    )
    .unwrap();
    assert_eq!(pending_a.verify(), pending_b.verify());
    pending_b.discard().unwrap();
    assert!(!dir_b.join("pad.vpad").exists());
}

/// A session that fails before the receiver proves its key sends no pad byte, so the
/// sender's local pad is shredded and the source stays usable for a retry.
#[test]
fn failed_auth_keeps_source_and_leaves_no_pad() {
    let tmp = tempfile::tempdir().unwrap();
    let dir_a = tmp.path().join("a");
    let listener = TransferListener::bind("127.0.0.1:0".into()).unwrap();
    let hint = vec![format!("127.0.0.1:{}", listener.port().unwrap())];
    let shown = ReceiverPairing::new(hint.clone()).unwrap();
    let other = ReceiverPairing::new(hint).unwrap();
    let rx = {
        let (listener, setup_b) = (listener.clone(), setup(&tmp.path().join("b"), 2, 1));
        thread::spawn(move || {
            listener.receive_qr(
                other,
                setup_b,
                TransferOptions::default(),
                vault(),
                Box::new(Quiet),
            )
        })
    };
    let source = PadSource::csprng(PAD_LEN).unwrap();
    let r = send_pad_qr(
        shown.qr_text().unwrap(),
        source.clone(),
        setup(&dir_a, 1, 2),
        TransferOptions::default(),
        vault(),
        Box::new(Quiet),
    );
    assert_eq!(r.err(), Some(TransferError::Auth));
    assert!(rx.join().unwrap().is_err());
    assert_eq!(source.byte_len(), PAD_LEN);
    assert!(!dir_a.join("pad.vpad").exists() && !dir_a.join("state.vst").exists());
}

fn camera_frame(f: &camera_entropy::RawFrame, pad: usize) -> CameraFrame {
    let stride = f.width as usize * 2 + pad;
    let mut data = vec![0xEEu8; stride * f.height as usize];
    for (y, row) in f.samples.chunks(f.width as usize).enumerate() {
        for (x, s) in row.iter().enumerate() {
            data[y * stride + 2 * x..y * stride + 2 * x + 2].copy_from_slice(&s.to_le_bytes());
        }
    }
    CameraFrame {
        width: f.width,
        height: f.height,
        row_stride: stride as u32,
        cfa: BayerPattern::Bggr,
        black_level: f.black_level,
        white_level: f.white_level,
        iso: f.iso,
        exposure_ns: f.exposure_ns,
        data,
    }
}

/// Calibrate and collect through the FFI with row-padded frames (Android's rowStride), then
/// take a grade-0 pad source.
#[test]
fn entropy_calibrate_collect_take() {
    use camera_entropy::synth::{Rng, Sensor};
    let sensor = Sensor::iphone17_like(256, 192);
    let mut rng = Rng::new(0xF00D);
    let cal = Calibrator::new(CalibrationConfig {
        device: "synth".into(),
        only_planes: vec![ColorPlane::R],
        assessed_bound: None,
    });
    for (level, s) in [150.0, 400.0, 1000.0, 2500.0].iter().enumerate() {
        for _ in 0..16 {
            cal.add_frame(level as u32, camera_frame(&sensor.frame(*s, &mut rng), 24))
                .unwrap();
        }
    }
    let cal = cal.finish().unwrap();
    assert_eq!(cal.summary().clean_phases.iter().filter(|c| **c).count(), 1);
    let mut old = cal.to_bytes();
    old[..8].copy_from_slice(b"VCAL1\0\0\0");
    assert_eq!(
        EntropyCalibration::from_bytes(old).err(),
        Some(EntropyError::StaleCalibration {
            found: 1,
            current: 2
        })
    );
    let cal = EntropyCalibration::from_bytes(cal.to_bytes()).unwrap();

    // Review doc 12, D5: a cap smaller than one pair is refused; a small cap fills and
    // refuses frames until bytes are pulled.
    let dir = tempfile::tempdir().unwrap();
    let ledger = dir.path().join("frames.vledger");
    let path = ledger.to_str().unwrap().to_string();
    assert!(matches!(
        EntropyCollector::new(cal.clone(), 64, path.clone(), Some(1024)),
        Err(EntropyError::Config { .. })
    ));
    let mut min_cap = 1024;
    while EntropyCollector::new(cal.clone(), 64, path.clone(), Some(min_cap)).is_err() {
        min_cap += 1024;
    }
    let capped =
        EntropyCollector::new(cal.clone(), 64, path.clone(), Some(min_cap + 1024)).unwrap();
    // Review doc 12, D1: one collector per ledger at a time.
    assert!(matches!(
        EntropyCollector::new(cal.clone(), 64, path.clone(), None),
        Err(EntropyError::Ledger { .. })
    ));
    let mut full = None;
    let mut fed = Vec::new();
    for _ in 0..400 {
        let f = sensor.frame(1000.0, &mut rng);
        let r = capped.feed(camera_frame(&f, 8));
        fed.push(f);
        if let Err(e) = r {
            full = Some(e);
            break;
        }
    }
    let Some(EntropyError::BufferFull { available, cap }) = full else {
        panic!("{full:?}")
    };
    assert_eq!(
        (cap, available),
        (min_cap + 1024, capped.available().unwrap())
    );
    assert_eq!(
        capped.pull_bytes(available).unwrap().len() as u64,
        available
    );
    capped
        .feed(camera_frame(&sensor.frame(1000.0, &mut rng), 8))
        .unwrap();
    drop(capped);

    // Review doc 12, D1: a later collector on the same ledger refuses the frames fed before
    // (each a hard DuplicateFrame failure) and makes no bytes from them.
    let again = EntropyCollector::new(cal.clone(), 64, path.clone(), None).unwrap();
    fed.pop(); // refused by BufferFull before the ledger: never recorded, never used
    assert!(fed.len() >= 2, "{}", fed.len());
    for f in &fed {
        assert_eq!(again.feed(camera_frame(f, 8)).unwrap(), 0);
    }
    let ev = again.drain_events().unwrap();
    assert_eq!(ev.len(), fed.len());
    assert!(ev.iter().all(|e| e.kind == HealthKind::Replayed));
    assert_eq!(again.available().unwrap(), 0);
    drop(again);

    let coll = EntropyCollector::new(cal, 64, path, None).unwrap();
    let mut short = camera_frame(&sensor.frame(1000.0, &mut rng), 0);
    short.data.truncate(100);
    assert!(matches!(coll.feed(short), Err(EntropyError::Frame { .. })));
    while coll.available().unwrap() < 4096 {
        coll.feed(camera_frame(&sensor.frame(1000.0, &mut rng), 8))
            .unwrap();
    }
    let report = coll.report().unwrap();
    assert_eq!(
        (report.grade, report.failures),
        (Some(EntropyGrade::PhysicalTrng), 0)
    );
    assert_eq!((report.delta_log2, report.seed_id.as_str()), (64, "v1"));
    let last = report.last_block.unwrap();
    assert_eq!((last.delta_log2, last.seed_id.as_str()), (64, "v1"));
    assert!(coll.drain_events().unwrap().is_empty());
    assert!(matches!(
        coll.take_pad_source(u64::MAX, false),
        Err(EntropyError::NotEnoughBytes { .. })
    ));
    let src = coll.take_pad_source(4096, false).unwrap();
    assert_eq!(
        (src.byte_len(), src.grade()),
        (4096, Some(EntropyGrade::PhysicalTrng))
    );
}

/// SPEC-v0 2.10 end to end: a pad between phone A and peer B (courier), then A assigns a
/// linked Desktop and copies the pad to it over localhost TCP in code mode. The Desktop's
/// messages reach B as device 1 and reach A as its own party's.
#[test]
fn linked_device_copy_over_code_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir_a, dir_b, dir_d) = (
        tmp.path().join("a"),
        tmp.path().join("b"),
        tmp.path().join("d"),
    );
    let path = tmp.path().join("pad.vpadx").to_str().unwrap().to_string();
    let pairing = ReceiverPairing::new(vec![]).unwrap();
    let pending_a = write_courier(
        path.clone(),
        pairing.qr_text().unwrap(),
        PadSource::csprng(PAD_LEN).unwrap(),
        setup(&dir_a, 1, 2),
        vault(),
        Box::new(Quiet),
    )
    .unwrap();
    let opts = TransferOptions::default();
    let b = read_courier(
        path,
        pairing,
        setup(&dir_b, 2, 1),
        opts.clone(),
        vault(),
        Box::new(Quiet),
    )
    .unwrap()
    .confirm()
    .unwrap();
    let a = pending_a.confirm().unwrap();

    let d = a.add_device(25).unwrap();
    assert_eq!(d, 1);
    for env in a.take_pending_controls().unwrap() {
        let o = b.decrypt_from(env, false).unwrap();
        assert!(matches!(o.message, DecryptedMessage::Control { .. }));
    }

    struct Accept;
    impl TransferObserver for Accept {
        fn on_header(&self, _: IncomingPad) -> bool {
            true
        }
        fn on_progress(&self, _: u64, _: u64) -> bool {
            true
        }
    }
    let listener = TransferListener::bind("127.0.0.1:0".into()).unwrap();
    let hint = format!("127.0.0.1:{}", listener.port().unwrap());
    let code = generate_pairing_code();
    let (l2, c2, s2, o2) = (
        listener.clone(),
        code.clone(),
        setup(&dir_d, 1, 2),
        opts.clone(),
    );
    let rx = thread::spawn(move || l2.receive_device_code(c2, s2, o2, vault(), Box::new(Accept)));
    let shown = send_device_code(
        code,
        vec![hint],
        a.clone(),
        d,
        id(1),
        id(2),
        opts,
        Box::new(Quiet),
        None,
    )
    .unwrap();
    let pending_d = rx.join().unwrap().unwrap();
    assert_eq!(pending_d.verify(), shown);
    let desk = pending_d.confirm().unwrap();
    assert_eq!(desk.info().unwrap().device, d);

    let env = desk.encrypt_text("from the desktop".into()).unwrap();
    let at_b = b.decrypt_from(env.clone(), false).unwrap();
    assert_eq!(
        (at_b.message, at_b.own_party, at_b.sender_device),
        (
            DecryptedMessage::Text {
                text: "from the desktop".into()
            },
            false,
            d
        )
    );
    let at_a = a.decrypt_from(env, true).unwrap();
    assert!(at_a.own_party && at_a.sender_device == d);
    let reply = b.encrypt_text("to both".into()).unwrap();
    assert!(desk.decrypt_from(reply.clone(), false).is_ok() && a.decrypt(reply).is_ok());

    // One export per device number; unlinking refuses the Desktop's later envelopes.
    let again = TransferListener::bind("127.0.0.1:0".into()).unwrap();
    let r = send_device_code(
        generate_pairing_code(),
        vec![format!("127.0.0.1:{}", again.port().unwrap())],
        a.clone(),
        d,
        id(1),
        id(2),
        TransferOptions {
            connect_timeout_ms: 500,
            ..Default::default()
        },
        Box::new(Quiet),
        None,
    );
    assert!(r.is_err());
    for env in a.revoke_device(d).unwrap() {
        b.decrypt(env).unwrap();
    }
    let late = desk.encrypt_text("late".into()).unwrap();
    assert_eq!(b.decrypt(late).err(), Some(PadError::Revoked));
}

/// SPEC-v0 5.11 through the exported API: the address helpers, and a typed hint or bind
/// address that could reach the internet is refused before any connection or pad is made.
#[test]
fn internet_addresses_are_refused() {
    use transfer::{transfer_address_allowed, transfer_address_scope, AddressScope};
    assert_eq!(
        transfer_address_scope("fe80::1%en0".into()),
        Some(AddressScope::LinkLocal)
    );
    assert_eq!(
        transfer_address_scope("[fd00::1]".into()),
        Some(AddressScope::UniqueLocal)
    );
    assert_eq!(
        transfer_address_scope("100.80.1.2".into()),
        Some(AddressScope::Overlay)
    );
    assert_eq!(transfer_address_scope("phone.local".into()), None);
    assert!(transfer_address_allowed("172.20.10.2".into()));
    assert!(transfer_address_allowed("169.254.7.8".into()));
    assert!(!transfer_address_allowed("8.8.8.8".into()));
    assert!(!transfer_address_allowed("not an ip".into()));

    assert!(matches!(
        ReceiverPairing::new(vec!["8.8.8.8:47100".into()]),
        Err(TransferError::NotLocal { .. })
    ));
    assert!(matches!(
        TransferListener::bind("8.8.8.8:0".into()),
        Err(TransferError::NotLocal { .. })
    ));

    let tmp = tempfile::tempdir().unwrap();
    let source = PadSource::csprng(PAD_LEN).unwrap();
    let r = send_pad_code(
        generate_pairing_code(),
        vec!["100.101.102.103:47100".into()],
        source.clone(),
        setup(&tmp.path().join("a"), 1, 2),
        TransferOptions::default(),
        vault(),
        Box::new(Quiet),
    );
    assert_eq!(
        r.err(),
        Some(TransferError::NotLocal {
            address: "100.101.102.103".into()
        })
    );
    assert!(!source.is_spent());
}
