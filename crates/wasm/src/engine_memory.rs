// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

//! The memory of the engine in a processor worker. A worker that starts reading stock archives
//! first grows its memory to what the workers that read them already hold, so a browser that
//! cannot give that much refuses the grow before the job starts.

use js_sys::WebAssembly::Memory;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};

use crate::host::HostFailure;
use crate::number::{integer_of, number_of};

/// The bytes of a page of WebAssembly memory.
const PAGE_BYTES: u64 = 65_536;

fn held_bytes() -> u64 {
    let pages = wasm_bindgen::memory().unchecked_into::<Memory>().grow(0);
    u64::from(pages) * PAGE_BYTES
}

/// Returns the bytes of memory that the engine holds in this worker. The memory of a WebAssembly
/// instance never shrinks, so this is the most it held since it was loaded.
#[wasm_bindgen(js_name = heldMemory)]
#[must_use]
pub fn held_memory() -> f64 {
    number_of(held_bytes()).expect("a 32-bit memory holds fewer bytes than a number holds exactly")
}

/// Grows the memory that the engine holds in this worker to at least `bytes`, and returns whether
/// the browser gave it. The memory grown stays free for the allocations of later jobs.
///
/// # Errors
///
/// Fails with a [host contract violation](crate#failures) when `bytes` is not a whole number from
/// 0 up.
#[wasm_bindgen(js_name = growMemoryTo)]
pub fn grow_memory_to(bytes: f64) -> Result<bool, JsValue> {
    let wanted = integer_of(bytes)
        .map_err(|error| HostFailure::contract_violation(error.to_string()).to_error())?;
    let Some(missing) = wanted
        .checked_sub(held_bytes())
        .filter(|&missing| missing > 0)
    else {
        return Ok(true);
    };
    let Ok(missing) = usize::try_from(missing) else {
        return Ok(false);
    };
    // The allocator of the Rust standard library on wasm32 (dlmalloc) keeps a freed block for its
    // next allocations, and WebAssembly memory never shrinks, so the reserve stays held.
    Ok(Vec::<u8>::new().try_reserve_exact(missing).is_ok())
}
