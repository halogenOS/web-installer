// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

//! The entry points that the page of the web installer calls.
//!
//! # Failures
//!
//! An entry point fails with one of three values:
//!
//! * a page failure, an object whose `cause` describes the failure and whose `nextStep` tells the
//!   person what to do;
//! * a host contract violation, an `Error` named `HostContractViolation`, when the page passes a
//!   value that the entry point cannot read;
//! * a compression failure, an `Error` named `CompressionFailed`, when the compressor fails on a
//!   chunk that the page sends to `compressChunk`.

#![forbid(unsafe_code)]

mod archive_ranges;
mod arrived_bytes;
mod build_step;
mod built_images;
mod carrier;
mod chunk_compression;
mod claim_len;
mod claim_record;
mod cpu_job;
mod cpu_job_run;
mod cpu_page;
mod engine_memory;
mod file_digest;
mod file_fetches;
mod file_store_records;
mod files_to_pick;
mod filled_ranges;
mod firmware_source;
mod github_releases;
mod host;
mod host_link;
mod host_sink;
mod host_source;
mod image_archive_files;
mod images_for;
mod install;
mod install_failure;
mod kept_images;
mod kept_stores;
mod keyed_picks;
mod non_empty;
mod number;
mod package;
mod package_failure;
mod packed_image;
mod page;
mod page_failure;
mod phone_check_failure;
mod phone_check_report;
mod phone_problem;
mod phone_refusal;
mod pick_refusal;
mod pick_screen;
mod picked_files;
mod picked_release_files;
mod progress;
mod range_arrival;
#[cfg(test)]
mod record_doubles;
mod refusal_failure;
mod release_fetches;
mod release_files_failure;
mod release_images;
mod releases;
mod remote_file;
mod reset_decode;
mod retry;
// Built into the copy of stock files once releases list the spans of the files and image-archive
// gives the runs of a block.
#[cfg(test)]
mod run_jobs;
mod shown_size;
mod sideload;
mod sideload_failure;
mod step_graph;
mod stock_file_sink;
mod stock_files;
mod stock_firmware_picks;
#[cfg(test)]
mod stock_part_doubles;
mod stored_copies;
mod stored_files;
mod stored_package;
mod stored_parts;
mod stored_pieces;
mod stored_reads;

pub use chunk_compression::compress_chunk;
pub use cpu_job::run_cpu_job;
pub use cpu_page::CpuPage;
pub use file_digest::FileDigest;
pub use install::install;
pub use install_failure::phone_problem_failure;
pub use package::save_package;
pub use package_failure::save_dialog_failure;
pub use page::{CompressionPage, InstallPage, PackagePage, ReleaseSite, SideloadPage, StoragePage};
pub use range_arrival::RangeArrival;
pub use releases::list_releases;
pub use retry::pause_before_retry_ms;
pub use sideload::{sideload_package, sideload_saved_package};

#[wasm_bindgen::prelude::wasm_bindgen(typescript_custom_section)]
const PAGE_INTERFACES_DECLARATION: &str = r#"import type { CompressionPage, CpuPage, InstallPage, PackagePage, PageLink, ReleaseSite, SideloadPage } from "./contract.ts";"#;

#[wasm_bindgen::prelude::wasm_bindgen(typescript_custom_section)]
const KEY_OF_EACH_MEMBER_DECLARATION: &str =
    "type KeyOfEachMember<Union> = Union extends unknown ? keyof Union : never;";
