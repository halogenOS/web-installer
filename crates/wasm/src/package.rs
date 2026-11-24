// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::VecDeque;

use byte_io::to_len;
use ota_package::{OtaPackage, PackageError, PayloadChunk, PayloadImage, PayloadOperations};
use release::{Package, PartitionName, Release, payload_images};
use sha256::RunningDigest;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::build_step::BuildStep;
use crate::host_source::HostSource;
use crate::images_for::ImagesFor;
use crate::package_failure::PackageFailure;
use crate::page::{ChunkCompressors, PackageFile, PackagePage, Storage};
use crate::progress::{Progress, ReleasePlan, ShownPercent};
use crate::release_files_failure::ReleaseFilesError;
use crate::release_images::{ImagePlan, StoredImages};
use crate::releases::read_release_of_tag;
use crate::step_graph::Needs;
use crate::stored_files::StoredName;

/// Builds the OTA package of the release tagged `release_tag`, writes it to the file that `page`
/// opens and reports the progress to `page`.
///
/// # Errors
///
/// Fails with a [page failure](crate#failures) that describes the step that failed.
#[wasm_bindgen(js_name = savePackage)]
pub async fn save_package(page: PackagePage, release_tag: String) -> Result<(), JsValue> {
    run(&Storage::new(page.clone().into()), page, &release_tag)
        .await
        .map_err(|failure| failure.to_page_failure())
}

async fn run(
    storage: &Storage,
    page: PackagePage,
    release_tag: &str,
) -> Result<(), PackageFailure> {
    storage.report(&Progress::ReadingRelease);
    let (published, release) = read_release_of_tag(storage.site(), release_tag).await?;
    storage.report(&Progress::ReleaseRead(ReleasePlan::of(
        &release,
        ImagesFor::Package,
    )));
    let plan = ImagePlan::prepare(storage, &release, &published, ImagesFor::Package).await?;
    let mut graph = plan.step_graph();
    let stored = plan.add_steps(&mut graph);
    let release = &release;
    let _package_written = graph.add(BuildStep::Zip, |needs| async move {
        write_package(storage, release, page, &stored, &needs).await
    });
    graph.run().await?;
    let files_kept = storage.remove_all_files().await.err();
    storage.report(&Progress::PackageSaved {
        files_kept: files_kept.map(|failure| PackageFailure::FilesKept(failure).to_note()),
    });
    Ok(())
}

async fn write_package<'s>(
    storage: &Storage,
    release: &Release,
    page: PackagePage,
    stored: &StoredImages<'s>,
    needs: &Needs<'_, BuildStep<'s>>,
) -> Result<(), PackageFailure> {
    let parts = release.parts();
    let package = &parts.package;
    let listed = payload_images(&parts.images, &package.partitions)
        .map(|(partition, image)| PayloadImage {
            partition: partition.clone(),
            size: image.size(),
            sha256: image.sha256(),
        })
        .collect();
    let operations =
        PayloadOperations::new(listed, &package.partitions).map_err(package_failure)?;
    let mut ota_package = OtaPackage::new(package, &operations).map_err(package_failure)?;
    let compressors = ChunkCompressors::new(page.clone());
    let mut out = PackageOutput {
        file: PackageFile::new(page).map_err(PackageFailure::Page)?,
        storage,
        stored,
        package,
        digest: RunningDigest::default(),
        written: 0,
        shown: ShownPercent::default(),
    };
    out.write(ota_package.head()).await?;
    for partition in operations.partitions() {
        stored.wait_for(needs, partition.partition()).await;
        let source = open_stored_image(storage, partition.partition())?;
        write_operation_data(
            partition.chunks(&source).map_err(package_failure)?,
            &compressors,
            &mut ota_package,
            &mut out,
        )
        .await?;
    }
    out.write(&ota_package.tail()).await?;
    out.close().await
}

async fn write_operation_data<'a>(
    mut chunks: impl Iterator<Item = Result<PayloadChunk<'a>, PackageError>>,
    compressors: &ChunkCompressors,
    ota_package: &mut OtaPackage<'_>,
    out: &mut PackageOutput<'_, '_>,
) -> Result<(), PackageFailure> {
    let window = 2 * compressors.count().map_err(PackageFailure::Page)?.get();
    let mut compressions = VecDeque::with_capacity(window);
    loop {
        while compressions.len() < window
            && let Some(chunk) = chunks.next()
        {
            let PayloadChunk { listed, bytes } = chunk.map_err(package_failure)?;
            let compression = compressors
                .start(listed.kind(), &bytes)
                .map_err(PackageFailure::Page)?;
            compressions.push_back((listed, compression));
        }
        let Some((listed, compression)) = compressions.pop_front() else {
            return Ok(());
        };
        let data = compression
            .data()
            .await
            .map_err(PackageFailure::Compression)?;
        ota_package
            .take_data(listed, &data)
            .map_err(package_failure)?;
        out.write(&data).await?;
    }
}

fn package_failure(error: PackageError) -> PackageFailure {
    match error {
        PackageError::Read { source, .. } => PackageFailure::ImagesUnreadable(source),
        PackageError::SizeDiffers {
            partition,
            listed,
            found,
        } => PackageFailure::StoredImageSizeDiffers {
            partition,
            listed,
            found,
        },
        error => PackageFailure::Write(error),
    }
}

fn open_stored_image(
    storage: &Storage,
    partition: &PartitionName,
) -> Result<HostSource, PackageFailure> {
    let name = StoredName::Image(partition).to_string();
    Ok(storage
        .open_stored(&name)
        .map_err(ReleaseFilesError::from)?)
}

struct PackageOutput<'a, 's> {
    file: PackageFile,
    storage: &'a Storage,
    stored: &'a StoredImages<'s>,
    package: &'a Package,
    digest: RunningDigest,
    written: u64,
    shown: ShownPercent,
}

impl PackageOutput<'_, '_> {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), PackageFailure> {
        self.file
            .write(bytes)
            .await
            .map_err(|source| PackageFailure::of_file_write(self.file.stored_name(), source))?;
        self.digest.update(bytes);
        self.written += to_len(bytes.len());
        let total = self.package.size;
        if self.stored.all_exist() && self.shown.advances_to(self.written, total) {
            self.storage.report(&Progress::WritingPackage {
                done: self.written,
                total,
            });
        }
        Ok(())
    }

    async fn close(self) -> Result<(), PackageFailure> {
        let found = self.digest.finish();
        if found != self.package.sha256 || self.written != self.package.size {
            return Err(PackageFailure::Differs {
                listed: self.package.sha256,
                listed_size: self.package.size,
                found,
                found_size: self.written,
            });
        }
        let stored_name = self.file.stored_name().map(str::to_owned);
        self.file
            .close()
            .await
            .map_err(|failure| PackageFailure::of_file_close(stored_name.as_deref(), failure))
    }
}
