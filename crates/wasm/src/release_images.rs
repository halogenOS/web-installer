// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use byte_io::{ByteSource, READ_PIECE_LEN, Scratch, SourceBody};
use release::{
    BuiltImageStores, Image, PartitionName, Release, ReleaseFile, SourceIndex, SourceUse,
};
use sha256::Sha256Digest;

use crate::arrived_bytes::ArrivedBytes;
use crate::built_images::{ImageFetches, built_image_fetches, store_built_images};
use crate::file_fetches::{Fetch, fetch_all};
use crate::image_archive_files::unpack_image;
use crate::images_for::ImagesFor;
use crate::kept_images::{KeptImages, keep_stored_images, prepare_stored_image};
use crate::page::Storage;
use crate::picked_release_files::{
    PickedReleaseFiles, pick_release_files_the_page_cannot_download,
};
use crate::progress::Progress;
use crate::release_files_failure::ReleaseFilesError;
use crate::releases::PublishedRelease;
use crate::remote_file::RemoteFile;
use crate::stock_files::{OpenedFirmware, open_stock_firmware};
use crate::stored_files::{Destination, StoredFileUnreadable, StoredName};

pub(crate) async fn store_checked_images(
    storage: &Storage,
    release: &Release,
    published: &PublishedRelease,
    run: ImagesFor,
) -> Result<(), ReleaseFilesError> {
    let images = run.images(release);
    let super_layouts = run.super_layouts(release, published)?;
    let destinations: Vec<Destination<'_>> = images
        .iter()
        .map(|&(partition, image)| image_destination(partition, image))
        .chain(super_layouts.iter().map(|&(_, to)| to))
        .collect();
    let kept = keep_stored_images(storage, &destinations).await?;
    let (kept_images, images_to_store): (Vec<_>, Vec<_>) = images
        .iter()
        .copied()
        .partition(|&(partition, _)| kept.has(StoredName::Image(partition)));
    let stores = BuiltImageStores::of(
        images_to_store
            .iter()
            .filter_map(|&(partition, image)| Some((partition, image.built()?))),
    );
    let built = built_image_fetches(release, published, &stores)?;
    let mut firmwares = open_stock_firmwares(storage, release, &images_to_store).await?;
    let (kept_whole, whole): (Vec<_>, Vec<_>) =
        whole_image_fetches(release, &images, super_layouts, published, &kept)?
            .into_iter()
            .partition(|fetch| kept.has(fetch.to.name));
    let picked = pick_release_files_the_page_cannot_download(
        storage,
        whole
            .iter()
            .chain(built.iter().flat_map(ImageFetches::fetches)),
    )
    .await?;
    let kept_whole_bytes = kept_whole.iter().map(|fetch| fetch.to.size).sum();
    fetch_whole_images(storage, &whole, kept_whole_bytes, &picked).await?;
    unpack_whole_images(storage, &images_to_store, &firmwares).await?;
    // The progress of the fetched images already counts each kept image the page fetches whole.
    let kept_built_or_unpacked = kept_images
        .iter()
        .filter(|(_, image)| matches!(image, Image::Built(_) | Image::Stock { .. }));
    for (partition, _) in kept_built_or_unpacked {
        storage.report(&Progress::ImageChecked {
            partition: partition.as_str(),
        });
    }
    store_built_images(storage, &mut firmwares, &built, &stores.shared, &picked).await
}

async fn open_stock_firmwares(
    storage: &Storage,
    release: &Release,
    images: &[(&PartitionName, &Image)],
) -> Result<BTreeMap<SourceIndex, OpenedFirmware>, ReleaseFilesError> {
    let firmware_sources: BTreeSet<SourceIndex> = images
        .iter()
        .flat_map(|(_, image)| image.source_uses())
        .filter(|&(_, used)| used != SourceUse::GitBlob)
        .map(|(source, _)| source)
        .collect();
    let mut firmwares = BTreeMap::new();
    for source in firmware_sources {
        let opened = open_stock_firmware(storage, source, release.source(source)).await?;
        let _first_opening = firmwares.insert(source, opened);
    }
    Ok(firmwares)
}

async fn unpack_whole_images(
    storage: &Storage,
    images: &[(&PartitionName, &Image)],
    firmwares: &BTreeMap<SourceIndex, OpenedFirmware>,
) -> Result<(), ReleaseFilesError> {
    for &(partition, image) in images {
        let &Image::Stock {
            source,
            partition: ref stock_partition,
            sha256,
            size,
        } = image
        else {
            continue;
        };
        let OpenedFirmware::ImageArchive(archive) = &firmwares[&source] else {
            unreachable!("Release::new accepts whole images only from image archives")
        };
        let name = StoredName::Image(partition).to_string();
        let unpacked: Rc<dyn ByteSource> =
            Rc::new(unpack_image(storage, archive, stock_partition, &name, partition).await?);
        let found = Sha256Digest::of_body(
            &SourceBody::new(Rc::clone(&unpacked)),
            &mut Scratch::new(READ_PIECE_LEN),
        )
        .map_err(|source| StoredFileUnreadable { name, source })?;
        if unpacked.len() != size || found != sha256 {
            return Err(ReleaseFilesError::ImageDiffers {
                partition: partition.clone(),
                listed: sha256,
                found,
            });
        }
    }
    Ok(())
}

fn whole_image_fetches<'a>(
    release: &Release,
    images: &[(&'a PartitionName, &Image)],
    super_layouts: Vec<(RemoteFile, Destination<'a>)>,
    published: &PublishedRelease,
    kept: &KeptImages,
) -> Result<Vec<Fetch<'a>>, ReleaseFilesError> {
    let whole = images.iter().filter_map(|&(partition, image)| {
        let file = match image {
            Image::Shipped { .. } => published.asset(ReleaseFile::Image(partition)),
            Image::Fetched { blob } => Ok(RemoteFile::Source {
                source: release.git_repository(blob.source).clone(),
                path: blob.path.clone(),
            }),
            Image::Built(_) | Image::Stock { .. } => return None,
        };
        Some(file.map(|file| (file, image_destination(partition, image))))
    });
    whole
        .chain(super_layouts.into_iter().map(Ok))
        .map(|listed| listed.map(|(file, to)| Fetch::whole_image(file, to, kept)))
        .collect()
}

fn image_destination<'a>(partition: &'a PartitionName, image: &Image) -> Destination<'a> {
    Destination {
        name: StoredName::Image(partition),
        offset: 0,
        size: image.size(),
        sha256: image.sha256(),
    }
}

async fn fetch_whole_images(
    storage: &Storage,
    fetches: &[Fetch<'_>],
    kept_bytes: u64,
    picked: &PickedReleaseFiles,
) -> Result<(), ReleaseFilesError> {
    for fetch in fetches {
        let (len, file) = fetch
            .stored_start()
            .map_or((0, &fetch.file), |start| (start.len, &start.file));
        prepare_stored_image(storage, &fetch.to, len, file).await?;
    }
    let total = kept_bytes + fetches.iter().map(|fetch| fetch.to.size).sum::<u64>();
    let page = storage.clone();
    let arrived = ArrivedBytes::start(kept_bytes, total, move |done| {
        page.report(&Progress::FetchingImages { done, total });
    });
    fetch_all(storage, fetches, picked, arrived).await?;
    storage.report(&Progress::FetchedImagesChecked);
    Ok(())
}
