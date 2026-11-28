// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::{self, Write};

pub(crate) trait StockFileSink: Write {
    fn write_out_held_bytes(self) -> io::Result<()>;
}
