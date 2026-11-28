// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

#![forbid(unsafe_code)]

use std::error::Error;
use std::future::Future;

/// The pair of USB bulk pipes to a phone, one transfer at a time in each direction.
///
/// Each `send` is one USB transfer, ended as the protocol of the interface needs. adb ends a
/// transfer of a whole number of packets with a zero-length packet (`usb_write` in
/// `packages/modules/adb/client/usb_linux.cpp` of android-17.0.0_r1, checked 2026-11-28).
/// fastboot sends none.
pub trait Link {
    type Error: Error + 'static;

    /// The most bytes one `send` hands to the transport, a whole number of USB packets.
    const SEND_LIMIT: usize;

    /// Sends `bytes` to the phone in one transfer of at most [`Self::SEND_LIMIT`] bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Self::Error`] when the transfer fails.
    fn send(&mut self, bytes: &[u8]) -> impl Future<Output = Result<(), Self::Error>>;

    /// Receives one transfer of 1 to `limit` bytes from the phone.
    ///
    /// # Errors
    ///
    /// Returns [`Self::Error`] when the transfer fails or does not have 1 to `limit` bytes.
    fn receive(&mut self, limit: u32) -> impl Future<Output = Result<Vec<u8>, Self::Error>>;
}
