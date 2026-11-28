// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;

use byte_io::SourceError;
use release::PartitionName;
use sparse_image::SparseImageError;

#[derive(Debug)]
pub enum FastbootError<E> {
    Link(E),
    Failed { command: String, message: String },
    UnexpectedReply { command: String, reply: String },
    Read(SourceError),
    Split(SparseImageError),
    OtherSlotUnread { partition: PartitionName },
    CannotSend { len: u64, max_download: u64 },
}

impl<E: fmt::Display> fmt::Display for FastbootError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(source) => write!(f, "the connection to the phone failed: {source}"),
            Self::Failed { command, message } => {
                write!(f, "{command} failed on the phone: {message}")
            }
            Self::UnexpectedReply { command, reply } => {
                write!(f, "the phone sent {reply:?} after {command}")
            }
            Self::Read(source) => {
                write!(
                    f,
                    "a file cannot be read while it is sent to the phone: {source}"
                )
            }
            Self::Split(source) => write!(
                f,
                "an image split into downloads cannot be read back: {source}"
            ),
            Self::OtherSlotUnread { partition } => write!(
                f,
                "the install writes {partition} to the other slot, but the check did not read \
                 which slot that is"
            ),
            Self::CannotSend { len, max_download } => write!(
                f,
                "an image of {len} bytes cannot be sent in downloads of at most {max_download} \
                 bytes"
            ),
        }
    }
}

impl<E: Error + 'static> Error for FastbootError<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Link(source) => Some(source),
            Self::Read(source) => Some(source),
            Self::Split(source) => Some(source),
            Self::Failed { .. }
            | Self::OtherSlotUnread { .. }
            | Self::UnexpectedReply { .. }
            | Self::CannotSend { .. } => None,
        }
    }
}

/// Why the install of a release cannot be prepared before the phone is connected.
#[derive(Debug)]
pub enum PrepareError {
    Read(SourceError),
    UserDataPartition(PartitionName),
    SparseImage {
        partition: PartitionName,
        source: SparseImageError,
    },
}

impl fmt::Display for PrepareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(source) => write!(f, "a file of the release cannot be read: {source}"),
            Self::UserDataPartition(partition) => write!(
                f,
                "the release writes an image to {partition}, which holds user data, and the \
                 installer never writes user data"
            ),
            Self::SparseImage { partition, source } => {
                write!(
                    f,
                    "the sparse image of {partition} cannot be read: {source}"
                )
            }
        }
    }
}

impl Error for PrepareError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read(source) => Some(source),
            Self::SparseImage { source, .. } => Some(source),
            Self::UserDataPartition(_) => None,
        }
    }
}
