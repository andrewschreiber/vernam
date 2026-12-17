// SPDX-License-Identifier: AGPL-3.0-only
//! Re-pairing with an existing pad (SPEC-v0 5.14) through the exported API: top-ups over
//! TCP (QR and code) and optical, a linked-device copy, and the pad accounting (the bytes
//! are burned on both sides after a success and after a failure).

use std::path::Path;
use std::sync::Arc;
use std::thread;

use vernam_ffi::error::{TransferError, VaultError};
use vernam_ffi::optical::{
    optical_min_frames, optical_source_bytes, OpticalCameraFormat, OpticalCameraFrame,
    OpticalImage, OpticalPhase, OpticalReceiver, OpticalSender,
};
use vernam_ffi::pad::RegionId;
use vernam_ffi::transfer::{
    IncomingPad, PadSetup, TransferObserver, TransferOptions, TransferProgress,
};
use vernam_ffi::vault::WrapKey;
use vernam_ffi::*;
use vernam_otp::KeyVault as _;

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
    fn on_progress(&self, _: u64, _: u64) -> bool {
        true
    }
}

/// Refuses the pad at the header (after the re-pairing step ran).
struct Refuse;
impl TransferObserver for Refuse {
    fn on_header(&self, _: IncomingPad) -> bool {
        false
    }
    fn on_progress(&self, _: u64, _: u64) -> bool {
        true
    }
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

fn id(b: u8) -> Vec<u8> {
    let mut k = vec![b; 33];
    k[0] = 0x05;
    k
}

fn setup(dir: &Path, me: u8, peer: u8, existing: Option<&Arc<VernamPad>>) -> PadSetup {
    PadSetup {
        dir: dir.to_str().unwrap().into(),
        my_identity: id(me),
        peer_identity: id(peer),
        existing_pad: existing.cloned(),
    }
}

const PAD_LEN: u64 = 16 << 20;

/// A first meeting (courier, no existing pad): parties 1 (`a`) and 2 (`b`).
fn first_pads(root: &Path, tag: &str) -> (Arc<VernamPad>, Arc<VernamPad>) {
    let path = root
        .join(format!("{tag}.vpadx"))
        .to_str()
        .unwrap()
        .to_string();
    let pairing = ReceiverPairing::new(vec![]).unwrap();
    let pa = write_courier(
        path.clone(),
        pairing.qr_text().unwrap(),
        PadSource::csprng(PAD_LEN).unwrap(),
        setup(&root.join(format!("{tag}-a")), 1, 2, None),
        vault(),
        Box::new(Quiet),
    )
    .unwrap();
    let b = read_courier(
        path,
        pairing,
        setup(&root.join(format!("{tag}-b")), 2, 1, None),
        TransferOptions::default(),
        vault(),
        Box::new(Quiet),
    )
    .unwrap()
    .confirm()
    .unwrap();
    (pa.confirm().unwrap(), b)
}

/// Keystream bytes left in one control region, as `pad` sees it (its own region: what it can
/// still send; the peer's: what it has not seen consumed).
fn control_left(pad: &VernamPad, region: RegionId) -> u64 {
    pad.budget()
        .unwrap()
        .regions
        .into_iter()
        .find(|r| r.region == region)
        .unwrap()
        .remaining
}

type TxResult = Result<Arc<PendingPad>, TransferError>;

/// One QR or code top-up over localhost: party 1 sends with `tx_existing`, party 2 receives
/// with `rx_existing`. Returns (sender, receiver).
fn top_up(
    root: &Path,
    tag: &str,
    code: bool,
    tx_existing: Option<&Arc<VernamPad>>,
    rx_existing: Option<&Arc<VernamPad>>,
    observer: Box<dyn TransferObserver>,
) -> (TxResult, TxResult) {
    let listener = TransferListener::bind("127.0.0.1:0".into()).unwrap();
    let hint = format!("127.0.0.1:{}", listener.port().unwrap());
    let pairing = ReceiverPairing::new(vec![hint.clone()]).unwrap();
    let qr = pairing.qr_text().unwrap();
    let pcode = generate_pairing_code();
    let rx = {
        let (l, s, c) = (
            listener.clone(),
            setup(&root.join(format!("{tag}-rx")), 2, 1, rx_existing),
            pcode.clone(),
        );
        thread::spawn(move || {
            let o = TransferOptions::default();
            if code {
                l.receive_code_observed(c, s, o, vault(), observer)
            } else {
                l.receive_qr_observed(pairing, s, o, vault(), observer)
            }
        })
    };
    let s = setup(&root.join(format!("{tag}-tx")), 1, 2, tx_existing);
    let source = PadSource::csprng(PAD_LEN).unwrap();
    let o = TransferOptions::default();
    let sent = if code {
        send_pad_code(pcode, vec![hint], source, s, o, vault(), Box::new(Quiet))
    } else {
        send_pad_qr(qr, source, s, o, vault(), Box::new(Quiet))
    };
    (sent, rx.join().unwrap())
}

#[test]
fn tcp_top_up_qr_and_code_burns_the_bytes_on_both_sides() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = first_pads(tmp.path(), "old");
    for (n, code) in [(0, false), (1, true)] {
        let (a0, b0) = (
            control_left(&a, RegionId::ControlIr),
            control_left(&b, RegionId::ControlIr),
        );
        let (s, r) = top_up(
            tmp.path(),
            &format!("new{n}"),
            code,
            Some(&a),
            Some(&b),
            Box::new(Accept),
        );
        let (s, r) = (s.unwrap(), r.unwrap());
        assert_eq!(s.verify(), r.verify());
        assert_eq!(s.pad_id(), r.pad_id());
        // One control block of the sender's region, gone on both sides.
        assert_eq!(control_left(&a, RegionId::ControlIr), a0 - 64);
        assert_eq!(control_left(&b, RegionId::ControlIr), b0 - 64);
        let (na, nb) = (s.confirm().unwrap(), r.confirm().unwrap());
        let env = na.encrypt_text("on the new pad".into()).unwrap();
        assert!(nb.decrypt(env).is_ok());
    }
    // The old pad still works both ways after the top-ups.
    let env = a.encrypt_text("old pad".into()).unwrap();
    assert!(b.decrypt(env).is_ok());
    let env = b.encrypt_text("old pad back".into()).unwrap();
    assert!(a.decrypt(env).is_ok());
}

/// The receiver refuses the pad after the re-pairing step ran: the transfer fails, nothing is
/// installed, and the bytes are burned on both sides anyway.
#[test]
fn failed_top_up_still_burns_the_bytes_on_both_sides() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = first_pads(tmp.path(), "old");
    let (a0, b0) = (
        control_left(&a, RegionId::ControlIr),
        control_left(&b, RegionId::ControlIr),
    );
    let (s, r) = top_up(
        tmp.path(),
        "new",
        false,
        Some(&a),
        Some(&b),
        Box::new(Refuse),
    );
    assert!(matches!(r, Err(TransferError::Cancelled)), "{:?}", r.err());
    assert!(s.is_err());
    assert_eq!(control_left(&a, RegionId::ControlIr), a0 - 64);
    assert_eq!(control_left(&b, RegionId::ControlIr), b0 - 64);
    assert!(!tmp.path().join("new-rx").join("pad.vpad").exists());
}

/// One side without the existing pad, or a receiver with another pad: refused before
/// anything is installed. A first meeting (neither side) is unchanged.
#[test]
fn missing_or_wrong_existing_pad_fails_before_installation() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = first_pads(tmp.path(), "old");
    let (_, other_b) = first_pads(tmp.path(), "other");

    let b0 = control_left(&b, RegionId::ControlIr);
    let (s, r) = top_up(tmp.path(), "m1", false, Some(&a), None, Box::new(Accept));
    assert!(
        matches!(r, Err(TransferError::ExistingPad { .. })),
        "{:?}",
        r.err()
    );
    assert!(s.is_err());

    let a0 = control_left(&a, RegionId::ControlIr);
    let (s, r) = top_up(tmp.path(), "m2", false, None, Some(&b), Box::new(Accept));
    assert!(
        matches!(r, Err(TransferError::ExistingPad { .. })),
        "{:?}",
        r.err()
    );
    assert!(s.is_err());
    // Nothing was reserved by a sender without an existing pad, nothing burned on `b`.
    assert_eq!(control_left(&a, RegionId::ControlIr), a0);
    assert_eq!(control_left(&b, RegionId::ControlIr), b0);

    // Another pad between the same two identities: its pad tag is unknown to the reference.
    let (s, r) = top_up(
        tmp.path(),
        "m3",
        true,
        Some(&a),
        Some(&other_b),
        Box::new(Accept),
    );
    match r {
        Err(TransferError::ExistingPad { reason }) => assert!(reason.contains("another pad")),
        other => panic!("{:?}", other.err()),
    }
    assert!(s.is_err());

    // A sender's existing pad of another pair of identities (here the receiver's side of the
    // pair) is refused before any pad byte is reserved or sent.
    let b1 = control_left(&b, RegionId::ControlRi);
    let (s, r) = top_up(
        tmp.path(),
        "m4",
        false,
        Some(&b),
        Some(&b),
        Box::new(Accept),
    );
    assert!(
        matches!(s, Err(TransferError::ExistingPad { .. })),
        "{:?}",
        s.err()
    );
    assert!(r.is_err());
    assert_eq!(control_left(&b, RegionId::ControlRi), b1);

    let (s, r) = top_up(tmp.path(), "first", false, None, None, Box::new(Accept));
    assert_eq!(s.unwrap().verify(), r.unwrap().verify());
}

/// A party-internal copy to a linked device that already holds the pad: the primary keys the
/// copy with its own control entry; the new device resolves the reference in its old copy.
#[test]
fn linked_device_copy_with_an_existing_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = first_pads(tmp.path(), "old");
    let copy = |d: u32, dir: &str, existing: Option<&Arc<VernamPad>>| {
        let listener = TransferListener::bind("127.0.0.1:0".into()).unwrap();
        let hint = format!("127.0.0.1:{}", listener.port().unwrap());
        let code = generate_pairing_code();
        let (l, c, s) = (
            listener.clone(),
            code.clone(),
            setup(&tmp.path().join(dir), 1, 2, existing),
        );
        let rx = thread::spawn(move || {
            l.receive_device_code(c, s, TransferOptions::default(), vault(), Box::new(Accept))
        });
        let shown = send_device_code(
            code,
            vec![hint],
            a.clone(),
            d,
            id(1),
            id(2),
            TransferOptions::default(),
            Box::new(Quiet),
            existing.map(|_| a.clone()),
        );
        (shown, rx.join().unwrap())
    };
    let d1 = a.add_device(20).unwrap();
    for env in a.take_pending_controls().unwrap() {
        b.decrypt_from(env, false).unwrap();
    }
    let (shown, got) = copy(d1, "d1", None);
    let desk = got.unwrap().confirm().unwrap();
    assert!(shown.is_ok());
    for env in a.take_pending_controls().unwrap() {
        desk.decrypt_from(env, true).unwrap();
    }

    // The Desktop is linked again (a new device number) and keeps its old copy meanwhile.
    let d2 = a.add_device(20).unwrap();
    let ctl = a.take_pending_controls().unwrap();
    for env in &ctl {
        b.decrypt_from(env.clone(), false).unwrap();
        desk.decrypt_from(env.clone(), true).unwrap();
    }
    let a0 = control_left(&a, RegionId::ControlIr);
    let (shown, got) = copy(d2, "d2", Some(&desk));
    let new_desk = got.unwrap();
    assert_eq!(new_desk.verify(), shown.unwrap());
    assert_eq!(new_desk.confirm().unwrap().info().unwrap().device, d2);
    // The primary spent one control block of its own entry (the old copy's burn of the same
    // block is checked in vernam-otp, `repair_bytes_for_a_linked_device`).
    assert_eq!(control_left(&a, RegionId::ControlIr), a0 - 64);

    // The new device without its old copy: refused.
    let d3 = a.add_device(10).unwrap();
    let (shown, got) = copy(d3, "d3-missing", None);
    assert!(
        shown.is_ok() && got.is_ok(),
        "no re-pairing on either side is fine"
    );
    let d4 = a.add_device(10).unwrap();
    let listener = TransferListener::bind("127.0.0.1:0".into()).unwrap();
    let hint = format!("127.0.0.1:{}", listener.port().unwrap());
    let code = generate_pairing_code();
    let (l, c, s) = (
        listener.clone(),
        code.clone(),
        setup(&tmp.path().join("d4"), 1, 2, None),
    );
    let rx = thread::spawn(move || {
        l.receive_device_code(c, s, TransferOptions::default(), vault(), Box::new(Accept))
    });
    let shown = send_device_code(
        code,
        vec![hint],
        a.clone(),
        d4,
        id(1),
        id(2),
        TransferOptions::default(),
        Box::new(Quiet),
        Some(a.clone()),
    );
    let got = rx.join().unwrap();
    assert!(
        matches!(got, Err(TransferError::ExistingPad { .. })),
        "{:?}",
        got.err()
    );
    assert!(shown.is_err());
}

fn as_camera(img: &OpticalImage) -> OpticalCameraFrame {
    let mut data = Vec::with_capacity(img.rgba.len() / 4 * 3);
    for &[r, g, b, _] in img.rgba.as_chunks::<4>().0 {
        data.extend_from_slice(&[r, g, b]);
    }
    OpticalCameraFrame {
        width: img.width,
        height: img.height,
        format: OpticalCameraFormat::Rgb,
        plane0: data,
        stride0: img.width * 3,
        plane1: vec![],
        plane2: vec![],
        uv_stride: 0,
        uv_pixel_stride: 1,
        full_range: true,
    }
}

/// Optical top-up through the FFI objects: the session reaches streaming with matching
/// frames (the receiver's first ACK under the re-paired keys is what lets the sender stream),
/// and the bytes are burned on both sides. A receiver without the existing pad fails at META.
/// The full 16 MiB optical round trip with re-pairing runs in `vernam-optical`'s
/// `tests/repair.rs` at the message level.
#[test]
fn optical_top_up_starts_streaming_and_burns_the_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = first_pads(tmp.path(), "old");
    let (a0, b0) = (
        control_left(&a, RegionId::ControlIr),
        control_left(&b, RegionId::ControlIr),
    );
    let n = optical_min_frames();
    let tx = OpticalSender::new(
        PadSource::csprng(optical_source_bytes(n)).unwrap(),
        setup(&tmp.path().join("otx"), 1, 2, Some(&a)),
        n,
    )
    .unwrap();
    let rx = OpticalReceiver::new(
        setup(&tmp.path().join("orx"), 2, 1, Some(&b)),
        1 << 30,
        vault(),
    )
    .unwrap();
    for _ in 0..30 {
        rx.on_camera_frame(as_camera(&tx.next_frame(500).unwrap()))
            .unwrap();
        if let Some(m) = rx.control_message().unwrap() {
            tx.on_link_message(m).unwrap();
        }
    }
    let (s, r) = (tx.status().unwrap(), rx.status().unwrap());
    assert_eq!(s.phase, OpticalPhase::Streaming);
    assert!(s.frames_confirmed > 10, "{s:?}");
    assert_eq!(r.frames_confirmed, s.frames_confirmed);
    assert_eq!(control_left(&a, RegionId::ControlIr), a0 - 64);
    assert_eq!(control_left(&b, RegionId::ControlIr), b0 - 64);

    // A receiver without the existing pad refuses the re-paired metadata.
    let tx = OpticalSender::new(
        PadSource::csprng(optical_source_bytes(n)).unwrap(),
        setup(&tmp.path().join("otx2"), 1, 2, Some(&a)),
        n,
    )
    .unwrap();
    let rx = OpticalReceiver::new(
        setup(&tmp.path().join("orx2"), 2, 1, None),
        1 << 30,
        vault(),
    )
    .unwrap();
    let mut refused = None;
    for _ in 0..20 {
        if let Err(e) = rx.on_camera_frame(as_camera(&tx.next_frame(500).unwrap())) {
            refused = Some(e);
            break;
        }
        if let Some(m) = rx.control_message().unwrap() {
            tx.on_link_message(m).unwrap();
        }
    }
    assert!(
        matches!(refused, Some(TransferError::ExistingPad { .. })),
        "{refused:?}"
    );
    assert_ne!(tx.status().unwrap().phase, OpticalPhase::Streaming);
}
