// SPDX-License-Identifier: AGPL-3.0-only
//! The optical transfer through the exported API: two `PendingPad`s from screen frames.
//! The "camera" here sees each shown frame exactly (the codec's camera tests live in
//! vernam-optical); a fifth of the data frames are dropped and ACKs alternate between the
//! receiver's screen and the local link. Small frames (4 px tiles) keep the 16 MiB minimum
//! pad quick.

use std::path::Path;
use std::sync::Arc;

use vernam_ffi::error::{TransferError, VaultError};
use vernam_ffi::optical::{
    optical_decode, optical_frame_bytes, optical_min_frames, optical_source_bytes,
    OpticalCameraFormat, OpticalCameraFrame, OpticalImage, OpticalPhase,
};
use vernam_ffi::transfer::PadSetup;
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

/// The shown image as a BGRA camera frame (iOS order), padded rows.
fn as_camera(img: &OpticalImage) -> OpticalCameraFrame {
    let stride = img.width as usize * 4 + 16;
    let mut data = vec![0u8; stride * img.height as usize];
    for y in 0..img.height as usize {
        for x in 0..img.width as usize {
            let s = (y * img.width as usize + x) * 4;
            let d = y * stride + x * 4;
            data[d] = img.rgba[s + 2];
            data[d + 1] = img.rgba[s + 1];
            data[d + 2] = img.rgba[s];
            data[d + 3] = 255;
        }
    }
    OpticalCameraFrame {
        width: img.width,
        height: img.height,
        format: OpticalCameraFormat::Bgra,
        plane0: data,
        stride0: stride as u32,
        plane1: vec![],
        plane2: vec![],
        uv_stride: 0,
        uv_pixel_stride: 1,
        full_range: true,
    }
}

/// The whole 16 MiB minimum pad (about 2 400 frames). About two minutes in a debug build
/// (the pad writer and the frame copies are unoptimised there).
#[test]
#[ignore = "slow: run with --ignored"]
fn optical_transfer_makes_two_matching_pending_pads() {
    let (da, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let target = optical_min_frames();
    let source = PadSource::csprng(optical_source_bytes(target)).unwrap();
    let (va, vb) = (vault(), vault());
    let tx = OpticalSender::new(source, setup(da.path(), 1, 2), target).unwrap();
    let rx = OpticalReceiver::new(setup(db.path(), 2, 1), 1 << 30, vb).unwrap();
    let mut step = 0u64;
    while tx.status().unwrap().phase != OpticalPhase::Complete
        || rx.status().unwrap().phase != OpticalPhase::Complete
    {
        step += 1;
        assert!(step < 2 * target, "stuck: {:?}", tx.status().unwrap());
        let frame = tx.next_frame(500).unwrap();
        if !step.is_multiple_of(5) {
            rx.on_camera_frame(as_camera(&frame)).unwrap();
        }
        if step.is_multiple_of(2) {
            if let Some(img) = rx.control_frame(300).unwrap() {
                tx.on_camera_frame(as_camera(&img)).unwrap();
            }
        } else if let Some(m) = rx.control_message().unwrap() {
            tx.on_link_message(m).unwrap();
        }
    }
    let incoming = rx.incoming().unwrap().unwrap();
    assert_eq!(
        incoming.total_len,
        target * u64::from(optical_frame_bytes())
    );
    let (a, b) = (tx.finish(va).unwrap(), rx.finish().unwrap());
    assert_eq!(a.verify(), b.verify());
    assert_eq!(a.total_len(), b.total_len());
    assert!(tx.status().unwrap().frames_lost > 0);
    // Once only.
    assert!(rx.finish().is_err());
}

/// The fast check: pairing, metadata and the first confirmed frames through the FFI objects.
#[test]
fn optical_session_starts_and_confirms_frames() {
    let (da, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let target = optical_min_frames();
    let source = PadSource::csprng(optical_source_bytes(target)).unwrap();
    let tx = OpticalSender::new(source, setup(da.path(), 1, 2), target).unwrap();
    let rx = OpticalReceiver::new(setup(db.path(), 2, 1), 1 << 30, vault()).unwrap();
    assert!(rx.control_frame(300).unwrap().is_none()); // nothing to show before pairing
    for step in 0..40u32 {
        let frame = tx.next_frame(500).unwrap();
        assert_eq!(frame.rgba.len(), (frame.width * frame.height * 4) as usize);
        rx.on_camera_frame(as_camera(&frame)).unwrap();
        if step.is_multiple_of(2) {
            let img = rx.control_frame(300).unwrap().unwrap();
            assert!(tx.on_camera_frame(as_camera(&img)).unwrap());
        } else {
            tx.on_link_message(rx.control_message().unwrap().unwrap())
                .unwrap();
        }
    }
    let (s, r) = (tx.status().unwrap(), rx.status().unwrap());
    assert_eq!(s.phase, OpticalPhase::Streaming);
    assert_eq!(s.frame_bytes, optical_frame_bytes());
    assert!(s.frames_confirmed > 20, "{s:?}");
    assert_eq!(r.frames_confirmed, s.frames_confirmed);
    assert!(rx.incoming().unwrap().is_some());
    assert!(tx.finish(vault()).is_err()); // not complete
}

#[test]
fn a_receiver_for_another_peer_refuses_the_metadata() {
    let (da, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let n = optical_min_frames();
    let source = PadSource::csprng(optical_source_bytes(n)).unwrap();
    let tx = OpticalSender::new(source, setup(da.path(), 1, 2), n).unwrap();
    // The receiver expects identity 3 as its peer.
    let rx = OpticalReceiver::new(setup(db.path(), 2, 3), 1 << 30, vault()).unwrap();
    let mut refused = false;
    for _ in 0..20 {
        let frame = tx.next_frame(500).unwrap();
        match rx.on_camera_frame(as_camera(&frame)) {
            Err(TransferError::IdentityMismatch) => {
                refused = true;
                break;
            }
            r => {
                r.unwrap();
            }
        }
        if let Some(m) = rx.control_message().unwrap() {
            tx.on_link_message(m).unwrap();
        }
    }
    assert!(refused);
}

#[test]
fn bad_frames_and_short_sources_are_refused() {
    let d = tempfile::tempdir().unwrap();
    let short = PadSource::csprng(1000).unwrap();
    assert!(matches!(
        OpticalSender::new(short.clone(), setup(d.path(), 1, 2), optical_min_frames()),
        Err(TransferError::Source { .. })
    ));
    // Below the minimum pad (the source was given back by the first refusal).
    assert!(matches!(
        OpticalSender::new(short, setup(d.path(), 1, 2), 4),
        Err(TransferError::Source { .. })
    ));
    let bad = OpticalCameraFrame {
        width: 100,
        height: 100,
        format: OpticalCameraFormat::Nv12,
        plane0: vec![0; 100 * 100],
        stride0: 100,
        plane1: vec![0; 10],
        plane2: vec![],
        uv_stride: 100,
        uv_pixel_stride: 2,
        full_range: true,
    };
    assert!(optical_decode(bad).is_err());
}
