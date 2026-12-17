// SPDX-License-Identifier: AGPL-3.0-only
//! The frame ledger on a file (review doc 12, D1; SPEC-v0 4 "Frame ledger").
//!
//! Format `VLEDG2`: an 8-byte header `b"VLEDG2\0\0"`, then 16-byte records, four per frame
//! ever fed to a collector on this device (one per CFA phase,
//! `camera_entropy::ledger::frame_digests`), append-only. A torn or zero-filled header left by
//! a crash at creation (nothing but zeros after it) is rewritten at open.
//! Nothing is ever removed. A torn last record (a crash during a write) is cut off when the
//! file is opened: no byte made from its frame left, because the generator syncs before it
//! lets bytes out (`Generator::read`, which `pull_bytes` and `take_pad_source` call).
//!
//! - Durability: `sync` writes the pending records and calls `File::sync_all` (on Apple
//!   platforms the standard library issues `F_FULLFSYNC`). It runs once per `pull_bytes` or
//!   `take_pad_source` that has bytes to give, not once per frame pair. A new file's directory is synced
//!   too. After a failed write or sync the ledger refuses every later call, so a half-written
//!   record is never followed by another; open a new collector (which cuts the torn tail).
//! - One collector at a time: the path is claimed in a process-wide set, and the file is locked
//!   (`File::try_lock`) where the platform supports it, both for the collector's life.
//!   A second collector on the same file fails with `EntropyError::Ledger`, so two sessions
//!   cannot accept the same frame concurrently. The standard library has no file lock on
//!   Android (`try_lock` returns `Unsupported`), so there only the in-process claim applies:
//!   two processes of one app opening the same ledger are not detected. The Android app runs
//!   its collector in one process. The lock goes with the Rust object: Kotlin
//!   must `close()` the old collector (or use `use { }`) and Swift must release its last
//!   reference before a new collector opens the same path; a Kotlin collector left to the
//!   garbage collector keeps the lock.
//! - Growth: 64 bytes per frame, on disk and in memory (about 35,000 frames, 2.2 MiB, per GiB
//!   of pad at the iPhone 13 mini's rate). Lookups are a binary search over the records loaded
//!   at open plus a hash set of this session's. The ledger holds at most [`MAX_RECORDS`]
//!   (64 MiB, 2^20 frames, about 30 GiB of pad); when it is full, `record` fails and the
//!   collector makes no more bytes (fail closed: pruning a record would reopen its frame to a
//!   replay). A larger file is refused at open before it is read, so open-time memory has the
//!   same bound.

use std::collections::HashSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use camera_entropy::ledger::{FrameDigest, FrameLedger, LedgerError, DIGEST_LEN};

use crate::error::EntropyError;

const MAGIC: &[u8; 8] = b"VLEDG2\0\0";

/// Most records a ledger holds: 2^22 (64 MiB).
pub const MAX_RECORDS: usize = 1 << 22;

/// Ledger paths that a live collector in this process holds (canonical form).
static CLAIMED: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// A claim on a ledger path in this process; released when dropped.
struct Claim(PathBuf);

impl Claim {
    fn take(path: PathBuf) -> Result<Claim, EntropyError> {
        let mut set = CLAIMED.lock().unwrap_or_else(|p| p.into_inner());
        if !set.insert(path.clone()) {
            return Err(in_use());
        }
        Ok(Claim(path))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        CLAIMED
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.0);
    }
}

fn in_use() -> EntropyError {
    EntropyError::Ledger {
        reason: "the ledger is in use by another collector".into(),
    }
}

pub(crate) struct FileLedger {
    file: File,
    /// Held for the collector's life; dropped after `file`.
    _claim: Claim,
    /// Records present when the file was opened, sorted.
    known: Vec<FrameDigest>,
    /// Records added since.
    session: HashSet<FrameDigest>,
    /// Records not yet written.
    pending: Vec<u8>,
    /// A write or sync failed: refuse everything.
    broken: bool,
}

/// Reads until `buf` is full or the file ends; returns how many bytes it read.
fn read_up_to(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Whether the rest of `r` is zero bytes.
fn all_zero(r: &mut impl Read) -> std::io::Result<bool> {
    let mut buf = [0u8; 4096];
    loop {
        match r.read(&mut buf)? {
            0 => return Ok(true),
            k if buf[..k].iter().any(|&b| b != 0) => return Ok(false),
            _ => {}
        }
    }
}

fn err(what: &str, e: std::io::Error) -> EntropyError {
    EntropyError::Ledger {
        reason: format!("{what}: {e}"),
    }
}

impl FileLedger {
    pub(crate) fn open(path: &Path) -> Result<FileLedger, EntropyError> {
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(path)
            .map_err(|e| err("open", e))?;
        let claim = Claim::take(path.canonicalize().map_err(|e| err("resolve path", e))?)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(in_use()),
            // No file lock on this platform (Android): the in-process claim is the guard.
            Err(TryLockError::Error(e)) if e.kind() == ErrorKind::Unsupported => {}
            Err(TryLockError::Error(e)) => return Err(err("lock", e)),
        }
        let len = file.metadata().map_err(|e| err("stat", e))?.len();
        // Open-time memory is bounded by the cap: a larger file is refused before it is read.
        if len > (MAGIC.len() + MAX_RECORDS * DIGEST_LEN + DIGEST_LEN) as u64 {
            return Err(EntropyError::Ledger {
                reason: format!("larger than {MAX_RECORDS} records"),
            });
        }
        let len = len as usize;
        let mut reader = BufReader::new(&file);
        let mut head = [0u8; 8];
        let got = read_up_to(&mut reader, &mut head).map_err(|e| err("read", e))?;
        let fresh = if got < MAGIC.len() {
            // Empty, or a header torn while the file was created: no record exists yet.
            MAGIC.starts_with(&head[..got]) || head[..got].iter().all(|&b| b == 0)
        } else if head == [0u8; 8] {
            // A header the file system left zero-filled after a crash at creation. Records are
            // written only after the header was synced, so the rest must be zero too.
            all_zero(&mut reader).map_err(|e| err("read", e))?
        } else {
            false
        };
        if fresh {
            drop(reader);
            file.set_len(0).map_err(|e| err("cut a torn header", e))?;
            file.write_all(MAGIC).map_err(|e| err("write header", e))?;
            file.sync_all().map_err(|e| err("sync", e))?;
            // The directory entry must be durable too, or the file can vanish in a crash.
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                File::open(dir)
                    .and_then(|d| d.sync_all())
                    .map_err(|e| err("sync directory", e))?;
            }
            return Ok(FileLedger::new(file, claim, Vec::new()));
        }
        if got < MAGIC.len() || &head != MAGIC {
            return Err(EntropyError::Ledger {
                reason: "not a VLEDG2 ledger".into(),
            });
        }
        let whole = (len - MAGIC.len()) / DIGEST_LEN;
        let mut known = Vec::with_capacity(whole);
        for _ in 0..whole {
            let mut d = [0u8; DIGEST_LEN];
            reader.read_exact(&mut d).map_err(|e| err("read", e))?;
            known.push(FrameDigest(d));
        }
        drop(reader);
        if MAGIC.len() + whole * DIGEST_LEN != len {
            file.set_len((MAGIC.len() + whole * DIGEST_LEN) as u64)
                .and_then(|()| file.sync_all())
                .map_err(|e| err("cut a torn record", e))?;
        }
        known.sort_unstable();
        known.dedup();
        Ok(FileLedger::new(file, claim, known))
    }

    fn new(file: File, claim: Claim, known: Vec<FrameDigest>) -> FileLedger {
        FileLedger {
            file,
            _claim: claim,
            known,
            session: HashSet::new(),
            pending: Vec::new(),
            broken: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.known.len() + self.session.len()
    }
}

impl FrameLedger for FileLedger {
    fn contains(&self, digest: &FrameDigest) -> bool {
        self.session.contains(digest) || self.known.binary_search(digest).is_ok()
    }

    fn record(&mut self, digest: &FrameDigest) -> Result<(), LedgerError> {
        if self.broken {
            return Err(LedgerError("an earlier write failed".into()));
        }
        if self.known.len() + self.session.len() >= MAX_RECORDS {
            return Err(LedgerError(format!("full ({MAX_RECORDS} records)")));
        }
        if self.session.insert(*digest) {
            self.pending.extend_from_slice(&digest.0);
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), LedgerError> {
        if self.broken {
            return Err(LedgerError("an earlier write failed".into()));
        }
        if self.pending.is_empty() {
            return Ok(());
        }
        let r = self
            .file
            .write_all(&self.pending)
            .and_then(|()| self.file.sync_all());
        match r {
            Ok(()) => {
                self.pending.clear();
                Ok(())
            }
            Err(e) => {
                self.broken = true;
                Err(LedgerError(format!("write or sync: {e}")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(b: u8) -> FrameDigest {
        FrameDigest([b; DIGEST_LEN])
    }

    #[test]
    fn records_survive_reopen_and_a_torn_tail_is_cut() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frames.vledger");
        {
            let mut l = FileLedger::open(&path).unwrap();
            assert!(!l.contains(&d(1)));
            l.record(&d(1)).unwrap();
            l.record(&d(2)).unwrap();
            assert!(l.contains(&d(1)));
            l.sync().unwrap();
            // A second collector on the same file is refused while this one lives.
            assert!(matches!(
                FileLedger::open(&path),
                Err(EntropyError::Ledger { .. })
            ));
            l.record(&d(3)).unwrap(); // never synced: lost, harmlessly
        }
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 8 + 2 * 16);
        // A torn record from a crash mid-write.
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&[9u8; 5]).unwrap();
        drop(f);
        let l = FileLedger::open(&path).unwrap();
        assert_eq!(l.len(), 2);
        assert!(l.contains(&d(1)) && l.contains(&d(2)) && !l.contains(&d(3)));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 8 + 2 * 16);
        drop(l);
        std::fs::write(&path, b"garbage!").unwrap();
        assert!(matches!(
            FileLedger::open(&path),
            Err(EntropyError::Ledger { .. })
        ));
        // A header left zero-filled by a crash at creation (with zero padding) is recreated.
        std::fs::write(&path, [0u8; 24]).unwrap();
        let mut l = FileLedger::open(&path).unwrap();
        assert_eq!(l.len(), 0);
        l.record(&d(4)).unwrap();
        l.sync().unwrap();
        drop(l);
        assert_eq!(std::fs::read(&path).unwrap()[..8], *MAGIC);
        // A zero header followed by data is not a crash at creation: refused.
        let mut z = vec![0u8; 8];
        z.extend_from_slice(&[7u8; 16]);
        std::fs::write(&path, z).unwrap();
        assert!(matches!(
            FileLedger::open(&path),
            Err(EntropyError::Ledger { .. })
        ));
    }
}
