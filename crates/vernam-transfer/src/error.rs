// SPDX-License-Identifier: AGPL-3.0-only
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// Transport or file error.
    Io(std::io::Error),
    /// The QR payload or a stored pairing is malformed.
    BadQr(&'static str),
    /// The pairing code is not 10 digits.
    BadCode,
    /// The peer broke the wire format.
    Protocol(&'static str),
    /// A frame failed authentication: wrong QR secret, wrong code, or tampering.
    Auth,
    /// The stream ended before its final frame.
    Truncated,
    /// Length or hash does not match (for example the pad source ran short).
    Mismatch(&'static str),
    /// The progress callback asked to stop.
    Cancelled,
    /// The peer sent a low-order X25519 key (the shared secret would be all zero).
    WeakKey,
    /// No hint address answered as a Vernam receiver.
    NoRoute,
    /// The pairing already completed one transfer; make a new one.
    Spent,
    /// An address outside the local-only policy (SPEC-v0 5.11, [`crate::addr`]): a QR hint, a
    /// typed hint or a bind address that could reach the internet.
    NotLocal(std::net::IpAddr),
    /// Re-pairing with an existing pad (SPEC-v0 5.14) failed: one side holds no existing
    /// pad, or a different one, or its bytes were already used, or the one-time tag on the
    /// new pad does not verify. Nothing may be installed.
    ExistingPad(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "i/o error: {e}"),
            Error::BadQr(why) => write!(f, "bad pairing payload: {why}"),
            Error::BadCode => write!(f, "pairing code must be 10 digits"),
            Error::Protocol(why) => write!(f, "protocol error: {why}"),
            Error::Auth => write!(
                f,
                "authentication failed (wrong pairing secret or code, or tampered data)"
            ),
            Error::Truncated => write!(f, "stream ended before the final frame"),
            Error::Mismatch(why) => write!(f, "mismatch: {why}"),
            Error::Cancelled => write!(f, "cancelled"),
            Error::WeakKey => write!(f, "peer key is low-order"),
            Error::NoRoute => write!(f, "no hint address answered as a vernam receiver"),
            Error::Spent => write!(f, "pairing already used; make a new one"),
            Error::NotLocal(ip) => write!(
                f,
                "{ip} is not a local address; pads move only over a local link"
            ),
            Error::ExistingPad(why) => write!(f, "re-pairing with the existing pad failed: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            Error::Truncated
        } else {
            Error::Io(e)
        }
    }
}
