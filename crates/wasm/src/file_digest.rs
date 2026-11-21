// SPDX-License-Identifier: GPL-3.0-only

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use byte_io::{Body, READ_PIECE_LEN, Scratch, SourceError, to_len, visit_pieces};
use sha256::{RunningDigest, Sha256Digest};
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::arrived_bytes::FileArrival;
use crate::host::HostFailure;
use crate::number::number_of;

/// The SHA-256 of the bytes of a file from its first byte on, and how many bytes it covers.
#[wasm_bindgen]
pub struct FileDigest {
    digest: Rc<RefCell<RunningDigest>>,
    received: Rc<Cell<u64>>,
    arrival: FileArrival,
}

#[wasm_bindgen]
impl FileDigest {
    pub fn restart(&self) {
        *self.digest.borrow_mut() = RunningDigest::default();
        self.received.set(0);
        self.arrival.restart();
    }

    pub fn update(&self, piece: &[u8]) {
        let len = to_len(piece.len());
        self.digest.borrow_mut().update(piece);
        self.received.set(self.received.get() + len);
        self.arrival.add(len);
    }

    /// How many bytes of the file the digest covers, which is where the file goes on.
    ///
    /// # Errors
    ///
    /// Fails with a [host contract violation](crate#failures) when the count is beyond the
    /// numbers that JavaScript holds exactly.
    pub fn received(&self) -> Result<f64, JsValue> {
        number_of(self.received.get()).map_err(|error| HostFailure::from(error).to_error().into())
    }
}

impl FileDigest {
    /// Starts the digest of a file at its first byte, so the file counts no bytes before it.
    pub(crate) fn new(arrival: FileArrival) -> Self {
        arrival.restart();
        Self {
            digest: Rc::default(),
            received: Rc::default(),
            arrival,
        }
    }

    /// Starts the digest of a file with the first bytes of it that are already stored.
    pub(crate) fn of_stored_start(
        arrival: FileArrival,
        start: &dyn Body,
    ) -> Result<Self, SourceError> {
        let digest = Self::new(arrival);
        let _fed: u64 = visit_pieces(start, &mut Scratch::new(READ_PIECE_LEN), |piece| {
            digest.update(piece);
            Ok::<(), SourceError>(())
        })?;
        Ok(digest)
    }

    pub(crate) fn share(&self) -> Self {
        Self {
            digest: Rc::clone(&self.digest),
            received: Rc::clone(&self.received),
            arrival: self.arrival.clone(),
        }
    }

    pub(crate) fn digest(&self) -> Sha256Digest {
        self.digest.borrow().clone().finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrived_bytes::ArrivedBytes;

    fn digest_of_file(len: usize) -> FileDigest {
        let len = to_len(len);
        FileDigest::new(ArrivedBytes::start(0, len, |_| {}).file(len))
    }

    fn digest_in_pieces(bytes: &[u8], piece_len: usize) -> Sha256Digest {
        let digest = digest_of_file(bytes.len());
        let page = digest.share();
        for piece in bytes.chunks(piece_len) {
            page.update(piece);
        }
        digest.digest()
    }

    #[test]
    fn a_file_handed_in_as_pieces_has_the_digest_of_its_whole_bytes() {
        let file = b"vendor partition ".repeat(4096);
        for piece_len in [1, 777, file.len()] {
            assert_eq!(
                digest_in_pieces(&file, piece_len),
                Sha256Digest::of(&file),
                "{piece_len}"
            );
        }
    }

    const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    #[test]
    fn a_file_of_no_bytes_has_the_digest_of_no_bytes() {
        assert_eq!(digest_of_file(0).digest().to_string(), EMPTY_SHA256);
    }
}
