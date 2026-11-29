// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt::{self, Display, Formatter, Write};

use serde::{Serialize, Serializer};

const BYTES_PER_MEGABYTE: u64 = 1_000_000;

/// Keeps the number and its unit on one line.
const NO_BREAK_SPACE: char = '\u{a0}';

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShownSize(pub(crate) u64);

impl Display for ShownSize {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let megabytes = self.0.div_ceil(BYTES_PER_MEGABYTE).to_string();
        for (index, digit) in megabytes.chars().enumerate() {
            if index > 0 && (megabytes.len() - index).is_multiple_of(3) {
                f.write_char(',')?;
            }
            f.write_char(digit)?;
        }
        f.write_char(NO_BREAK_SPACE)?;
        f.write_str("MB")
    }
}

impl Serialize for ShownSize {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_shown_in_whole_megabytes_rounded_up_with_grouped_thousands() {
        assert_eq!(ShownSize(642_000_001).to_string(), "643\u{a0}MB");
        assert_eq!(ShownSize(1_234_000_000).to_string(), "1,234\u{a0}MB");
        assert_eq!(ShownSize(999_000_000).to_string(), "999\u{a0}MB");
    }
}
