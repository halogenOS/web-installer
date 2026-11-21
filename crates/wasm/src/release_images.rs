// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display, Formatter};
use std::io::Write;
use std::rc::Rc;

use byte_io::{Body, ByteSource, READ_PIECE_LEN, Scratch, SliceSource, SourceBody, to_len};
use image_build::{FileToFill, ImageBuildError, build_image};
use release::{
    BuiltImage, BuiltImageFiles, BuiltImageStores, FileStore, Image, Origin, PartitionName,
    Release, ReleaseFile, SourceIndex, SourceUse, Step, StoredFile, WrittenImage, lfs_pointer,
    payload_images,
};
use sha256::Sha256Digest;

use crate::arrived_bytes::{ArrivedBytes, FileArrival};
use crate::file_digest::FileDigest;
use crate::host_sink::HostSink;
use crate::image_archive_files::unpack_image;
use crate::kept_images::{KeptImages, StoredStart, keep_stored_images, prepare_stored_image};
use crate::page::{Download, DownloadTarget, Storage, Transfer};
use crate::picked_release_files::{
    PickedReleaseFiles, pick_release_files_the_page_cannot_download,
};
use crate::progress::{Progress, ShownPercent};
use crate::release_files_failure::{FileDifference, ReleaseFilesError};
use crate::releases::PublishedRelease;
use crate::remote_file::RemoteFile;
use crate::stock_files::{OpenedFirmware, StockFile, open_stock_firmware};

#[derive(Clone, Copy, Debug)]
pub(crate) enum StoredName<'a> {
    Image(&'a PartitionName),
    OwnStore(&'a PartitionName),
    SharedStore,
    SuperEmpty,
    StockPart {
        source: SourceIndex,
        part: usize,
    },
    StockImage {
        source: SourceIndex,
        partition: &'a PartitionName,
    },
    /// Names the listed image and the address that the bytes of a whole stored image come from.
    StartRecord(&'a StoredName<'a>),
}

impl Display for StoredName<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image(partition) => write!(f, "{partition}.img"),
            Self::OwnStore(partition) => write!(f, "{partition}.store"),
            Self::SharedStore => f.write_str("shared-files.store"),
            Self::SuperEmpty => f.write_str("super_empty.img"),
            Self::StockPart { source, part } => write!(f, "stock-{}-part-{part}.7z", source.0),
            Self::StockImage { source, partition } => {
                write!(f, "stock-{}-{partition}.img", source.0)
            }
            Self::StartRecord(image) => write!(f, "{image}.start"),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Destination<'a> {
    pub(crate) name: StoredName<'a>,
    pub(crate) offset: u64,
    pub(crate) size: u64,
    pub(crate) sha256: Sha256Digest,
}

#[derive(Clone, Copy)]
pub(crate) enum ImagesFor {
    Install,
    Package,
}

impl ImagesFor {
    pub(crate) fn images(self, release: &Release) -> Vec<(&PartitionName, &Image)> {
        let parts = release.parts();
        match self {
            Self::Install => parts
                .images
                .iter()
                .filter(|(partition, _)| {
                    parts.install.iter().any(|step| {
                        matches!(step, Step::Flash { partition: flashed, .. } if flashed == *partition)
                    })
                })
                .collect(),
            Self::Package => payload_images(&parts.images, &parts.package.partitions).collect(),
        }
    }

    pub(crate) fn steps(self, release: &Release) -> Vec<&Step> {
        match self {
            Self::Install => fastboot::install_steps(release),
            Self::Package => release.parts().install.iter().collect(),
        }
    }

    fn super_layouts(
        self,
        release: &Release,
        published: &PublishedRelease,
    ) -> Result<Vec<(RemoteFile, Destination<'static>)>, ReleaseFilesError> {
        match self {
            Self::Install => release
                .parts()
                .install
                .iter()
                .filter_map(|step| match step {
                    Step::UpdateSuper { sha256, size, .. } => {
                        Some(published.asset(ReleaseFile::SuperEmpty).map(|file| {
                            let to = Destination {
                                name: StoredName::SuperEmpty,
                                offset: 0,
                                size: *size,
                                sha256: *sha256,
                            };
                            (file, to)
                        }))
                    }
                    Step::Flash { .. } | Step::RebootFastboot | Step::Erase { .. } => None,
                })
                .collect(),
            Self::Package => Ok(Vec::new()),
        }
    }
}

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
            .chain(built.iter().flat_map(|image| &image.fetches)),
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
    storage
        .create_file(&StoredName::SharedStore.to_string(), stores.shared.len())
        .await?;
    for image in &built {
        let files = image.files;
        let own_name = StoredName::OwnStore(files.partition).to_string();
        storage.create_file(&own_name, files.unshared.len()).await?;
        fetch_image_files(storage, &mut firmwares, image, &picked).await?;
        build_checked_image(storage, files, &stores.shared).await?;
        storage.remove_file(&own_name).await?;
        storage.report(&Progress::ImageChecked {
            partition: files.partition.as_str(),
        });
    }
    storage
        .remove_file(&StoredName::SharedStore.to_string())
        .await?;
    Ok(())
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
        .map_err(|source| ReleaseFilesError::Stored { name, source })?;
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

pub(crate) struct Fetch<'a> {
    pub(crate) file: RemoteFile,
    pub(crate) to: Destination<'a>,
    placement: Placement,
}

/// Where a fetch puts its bytes in its stored file.
enum Placement {
    /// At the offset of a store that other fetches fill too.
    InStore,
    /// Into the whole stored image, after the start of it that an earlier run stored, if any.
    WholeImage(Option<StoredStart>),
}

impl<'a> Fetch<'a> {
    fn in_store(file: RemoteFile, to: Destination<'a>) -> Self {
        Self {
            file,
            to,
            placement: Placement::InStore,
        }
    }

    fn whole_image(file: RemoteFile, to: Destination<'a>, kept: &KeptImages) -> Self {
        let start = kept.stored_start(to.name, &file);
        Self {
            file,
            to,
            placement: Placement::WholeImage(start),
        }
    }

    fn stored_start(&self) -> Option<&StoredStart> {
        match &self.placement {
            Placement::InStore => None,
            Placement::WholeImage(start) => start.as_ref(),
        }
    }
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

async fn fetch_all(
    storage: &Storage,
    fetches: &[Fetch<'_>],
    picked: &PickedReleaseFiles,
    arrived: ArrivedBytes,
) -> Result<(), ReleaseFilesError> {
    let mut begun_fetches = Vec::new();
    for fetch in fetches {
        let arrival = arrived.file(fetch.to.size);
        if let Some(file) = picked.file(&fetch.file) {
            file.copy_to(storage, &fetch.to, &arrival)?;
        } else {
            let begun = begin_fetch(storage, fetch, arrival.clone())?;
            begun_fetches.push((fetch, begun, arrival));
        }
    }
    for (fetch, begun, arrival) in begun_fetches {
        finish_fetch(storage, fetch, begun, arrival).await?;
    }
    Ok(())
}

/// A download of `file` into the stored file of a fetch.
struct BegunFetch {
    file: RemoteFile,
    digest: FileDigest,
    download: Download,
}

impl BegunFetch {
    fn start(
        storage: &Storage,
        file: RemoteFile,
        to: &Destination<'_>,
        digest: FileDigest,
    ) -> Result<Self, ReleaseFilesError> {
        let target = DownloadTarget {
            name: &to.name.to_string(),
            offset: to.offset,
            size: to.size,
        };
        let download = storage.start_download(&file.address(), &target, &digest)?;
        Ok(Self {
            file,
            digest,
            download,
        })
    }

    /// The size and the SHA-256 of the file that the download received.
    async fn received(self) -> Result<(u64, Sha256Digest), ReleaseFilesError> {
        match self.download.end().await? {
            Transfer::Received { value } => Ok((value, self.digest.digest())),
            Transfer::Failed { failure } => Err(ReleaseFilesError::Fetch {
                file: self.file,
                failure,
            }),
        }
    }
}

/// Starts `fetch` after the start of its image that an earlier run stored, where there is one.
fn begin_fetch(
    storage: &Storage,
    fetch: &Fetch<'_>,
    arrival: FileArrival,
) -> Result<BegunFetch, ReleaseFilesError> {
    let Some(start) = fetch.stored_start() else {
        return BegunFetch::start(
            storage,
            fetch.file.clone(),
            &fetch.to,
            FileDigest::new(arrival),
        );
    };
    // fetch_whole_images sized the stored image to its stored start.
    let name = fetch.to.name.to_string();
    let stored = SourceBody::new(Rc::new(storage.open_stored(&name)?));
    let digest = FileDigest::of_stored_start(arrival, &stored)
        .map_err(|source| ReleaseFilesError::Stored { name, source })?;
    BegunFetch::start(storage, start.file.clone(), &fetch.to, digest)
}

/// Waits for `begun` and checks the file it received against the listing of `fetch`. A fetch
/// whose stored bytes the host cannot continue, and a Git LFS pointer in place of the listed file,
/// start the fetch again from byte 0.
async fn finish_fetch(
    storage: &Storage,
    fetch: &Fetch<'_>,
    begun: BegunFetch,
    arrival: FileArrival,
) -> Result<(), ReleaseFilesError> {
    let begun = if fetch.stored_start().is_some() {
        match resume_outcome(begun.received().await, &fetch.to)? {
            ResumeOutcome::Complete => return Ok(()),
            ResumeOutcome::FetchFromStart => {
                restart_fetch(storage, fetch, fetch.file.clone(), arrival.clone()).await?
            }
        }
    } else {
        begun
    };
    let mut file = begun.file.clone();
    let mut found = begun.received().await?;
    if let Some(object) = file.lfs_object()
        && found == lfs_pointer_facts(&fetch.to)
    {
        found = restart_fetch(storage, fetch, object.clone(), arrival)
            .await?
            .received()
            .await?;
        file = object;
    }
    let (found_size, found) = found;
    if found_size != fetch.to.size || found != fetch.to.sha256 {
        return Err(ReleaseFilesError::FileDiffers(Box::new(FileDifference {
            file,
            listed: fetch.to.sha256,
            listed_size: fetch.to.size,
            found,
            found_size,
        })));
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum ResumeOutcome {
    Complete,
    FetchFromStart,
}

/// Reads what a fetch that continued stored bytes found. A range that the host refuses, and bytes
/// that do not make up the listed file, mean that the host cannot continue the stored bytes, so
/// the fetch starts again from byte 0. Every other failure stays the failure of the fetch.
fn resume_outcome(
    found: Result<(u64, Sha256Digest), ReleaseFilesError>,
    to: &Destination<'_>,
) -> Result<ResumeOutcome, ReleaseFilesError> {
    match found {
        Ok(found) if found == (to.size, to.sha256) => Ok(ResumeOutcome::Complete),
        Ok(_) => Ok(ResumeOutcome::FetchFromStart),
        Err(ReleaseFilesError::Fetch { failure, .. }) if failure.refuses_range() => {
            Ok(ResumeOutcome::FetchFromStart)
        }
        Err(error) => Err(error),
    }
}

/// Starts `fetch` again from byte 0 of `file`. A whole image first drops its stored bytes, so that
/// its length again counts the bytes that `file` served from the start.
async fn restart_fetch(
    storage: &Storage,
    fetch: &Fetch<'_>,
    file: RemoteFile,
    arrival: FileArrival,
) -> Result<BegunFetch, ReleaseFilesError> {
    if let Placement::WholeImage(_) = fetch.placement {
        prepare_stored_image(storage, &fetch.to, 0, &file).await?;
    }
    BegunFetch::start(storage, file, &fetch.to, FileDigest::new(arrival))
}

fn lfs_pointer_facts(to: &Destination<'_>) -> (u64, Sha256Digest) {
    let pointer = lfs_pointer(to.sha256, to.size);
    (to_len(pointer.len()), Sha256Digest::of(pointer.as_bytes()))
}

#[derive(Clone, Copy)]
struct NamedStore<'s, 'a> {
    store: &'s FileStore<'a>,
    name: StoredName<'s>,
}

#[derive(Clone, Copy)]
struct ImageStores<'s, 'a> {
    own: NamedStore<'s, 'a>,
    shared: NamedStore<'s, 'a>,
}

type StockFilesBySource<'a> = BTreeMap<SourceIndex, Vec<StockFile<'a>>>;

struct ImageFetches<'s, 'a> {
    files: &'s BuiltImageFiles<'a>,
    stock_files: StockFilesBySource<'a>,
    fetches: Vec<Fetch<'a>>,
}

fn built_image_fetches<'s, 'a>(
    release: &Release,
    published: &PublishedRelease,
    stores: &'s BuiltImageStores<'a>,
) -> Result<Vec<ImageFetches<'s, 'a>>, ReleaseFilesError> {
    let mut fetched_shared = BTreeSet::new();
    stores
        .images
        .iter()
        .map(|files| {
            let own_name = StoredName::OwnStore(files.partition);
            let unshared = files.unshared.files().map(|file| (file, own_name));
            let shared_first = files
                .shared_used
                .iter()
                .filter(|file| fetched_shared.insert(file.sha256))
                .map(|file| (file, StoredName::SharedStore));
            let (stock_files, fetches) =
                split_store_files(release, published, unshared.chain(shared_first))?;
            Ok(ImageFetches {
                files,
                stock_files,
                fetches,
            })
        })
        .collect()
}

async fn fetch_image_files(
    storage: &Storage,
    firmwares: &mut BTreeMap<SourceIndex, OpenedFirmware>,
    image: &ImageFetches<'_, '_>,
    picked: &PickedReleaseFiles,
) -> Result<(), ReleaseFilesError> {
    let partition = image.files.partition;
    for (source, files) in &image.stock_files {
        firmwares
            .get_mut(source)
            .expect("store_checked_images opens every firmware source of the images")
            .read_files(storage, partition, files)
            .await?;
    }
    let total = image.fetches.iter().map(|fetch| fetch.to.size).sum();
    let page = storage.clone();
    let partition = partition.as_str().to_owned();
    let arrived = ArrivedBytes::start(0, total, move |done| {
        page.report(&Progress::FetchingFiles {
            partition: &partition,
            done,
            total,
        });
    });
    fetch_all(storage, &image.fetches, picked, arrived).await
}

async fn build_checked_image(
    storage: &Storage,
    files: &BuiltImageFiles<'_>,
    shared: &FileStore<'_>,
) -> Result<(), ReleaseFilesError> {
    let BuiltImageFiles {
        partition, image, ..
    } = *files;
    let image_name = StoredName::Image(partition).to_string();
    storage.create_file(&image_name, image.size).await?;
    let written = write_image(
        storage,
        partition,
        image,
        ImageStores {
            own: NamedStore {
                store: &files.unshared,
                name: StoredName::OwnStore(partition),
            },
            shared: NamedStore {
                store: shared,
                name: StoredName::SharedStore,
            },
        },
        &image_name,
    )?;
    if written.sha256 != image.sha256 {
        return Err(ReleaseFilesError::ImageDiffers {
            partition: partition.clone(),
            listed: image.sha256,
            found: written.sha256,
        });
    }
    Ok(())
}

fn split_store_files<'s, 'a: 's>(
    release: &Release,
    published: &PublishedRelease,
    files: impl IntoIterator<Item = (&'s StoredFile<'a>, StoredName<'a>)>,
) -> Result<(StockFilesBySource<'a>, Vec<Fetch<'a>>), ReleaseFilesError> {
    let mut stock_files = StockFilesBySource::new();
    let mut fetches = Vec::new();
    for (stored, name) in files {
        let to = Destination {
            name,
            offset: stored.offset,
            size: stored.size,
            sha256: stored.sha256,
        };
        match stored.origin {
            Origin::Stock {
                source,
                partition,
                path,
            } => stock_files.entry(source).or_default().push(StockFile {
                partition,
                path,
                to,
            }),
            Origin::Source { source, path } => fetches.push(Fetch::in_store(
                RemoteFile::Source {
                    source: release.git_repository(source).clone(),
                    path: path.clone(),
                },
                to,
            )),
            Origin::FreeBytes { partition } => fetches.push(Fetch::in_store(
                published.asset(ReleaseFile::FreeBytes(partition))?,
                to,
            )),
            Origin::Delta { sha256 } => fetches.push(Fetch::in_store(
                published.asset(ReleaseFile::Delta(sha256))?,
                to,
            )),
        }
    }
    Ok((stock_files, fetches))
}

fn write_image(
    storage: &Storage,
    partition: &PartitionName,
    image: &BuiltImage,
    stores: ImageStores<'_, '_>,
    image_name: &str,
) -> Result<WrittenImage, ReleaseFilesError> {
    let own = open_store(storage, stores.own)?;
    let shared = open_store(storage, stores.shared)?;
    let stored_file = |sha256: &Sha256Digest| {
        own.file(sha256)
            .or_else(|| shared.file(sha256))
            .unwrap_or_else(|| {
                Err(ReleaseFilesError::FileNotInStore {
                    partition: partition.clone(),
                    sha256: *sha256,
                })
            })
    };
    let build_failure = |source| ReleaseFilesError::Build {
        partition: partition.clone(),
        source,
    };
    let files = image
        .unfree_files
        .iter()
        .map(|(path, content)| {
            FileToFill::new(
                path,
                content,
                stored_file(&content.fetched_file().sha256)?,
                |sha256| {
                    stored_file(sha256)
                        .map(|file| -> Rc<dyn Body> { Rc::new(SourceBody::new(file)) })
                },
            )
        })
        .collect::<Result<Vec<_>, ReleaseFilesError>>()?;
    let mut out = HostSink::open(storage.file_from(image_name, 0)?)?;
    let mut shown = ShownPercent::default();
    let written = build_image(
        stored_file(&image.free_bytes.sha256)?,
        &files,
        &mut out,
        &mut |done| {
            if shown.advances_to(done, image.size) {
                storage.report(&Progress::Building {
                    partition: partition.as_str(),
                    done,
                    total: image.size,
                });
            }
        },
    )
    .map_err(build_failure)?;
    out.flush()
        .map_err(|error| build_failure(ImageBuildError::Output(error)))?;
    Ok(written)
}

struct OpenedStore<'s, 'a> {
    store: &'s FileStore<'a>,
    name: String,
    source: Rc<dyn ByteSource>,
}

impl OpenedStore<'_, '_> {
    fn file(&self, sha256: &Sha256Digest) -> Option<Result<Rc<dyn ByteSource>, ReleaseFilesError>> {
        let stored = self.store.file(sha256)?;
        let slice = SliceSource::new(Rc::clone(&self.source), stored.offset, stored.size);
        Some(match slice {
            Ok(slice) => Ok(Rc::new(slice)),
            Err(source) => Err(ReleaseFilesError::Stored {
                name: self.name.clone(),
                source,
            }),
        })
    }
}

fn open_store<'s, 'a>(
    storage: &Storage,
    NamedStore { store, name }: NamedStore<'s, 'a>,
) -> Result<OpenedStore<'s, 'a>, ReleaseFilesError> {
    let name = name.to_string();
    Ok(OpenedStore {
        store,
        source: Rc::new(storage.open_stored(&name)?),
        name,
    })
}

#[cfg(test)]
mod tests {
    use byte_io::SourceError;

    use super::*;
    use crate::host::HostFailure;
    use crate::retry::TransferFailure;

    const IMAGE: &[u8] = b"super image";

    fn listed() -> Destination<'static> {
        Destination {
            name: StoredName::SuperEmpty,
            offset: 0,
            size: to_len(IMAGE.len()),
            sha256: Sha256Digest::of(IMAGE),
        }
    }

    fn failed_fetch(status: u16) -> ReleaseFilesError {
        ReleaseFilesError::Fetch {
            file: RemoteFile::Asset {
                release: "1".to_owned(),
                name: "super_empty.img".to_owned(),
                address: "https://release.example/super_empty.img".to_owned(),
            },
            failure: TransferFailure::Status {
                status,
                retry_after: None,
            },
        }
    }

    #[test]
    fn a_resume_that_ends_in_the_listed_file_completes_the_fetch() {
        let found = Ok((listed().size, listed().sha256));
        assert_eq!(
            resume_outcome(found, &listed()).ok(),
            Some(ResumeOutcome::Complete)
        );
    }

    #[test]
    fn a_resume_that_ends_in_other_bytes_fetches_from_byte_0() {
        let found = Ok((listed().size, Sha256Digest::of(b"other image")));
        assert_eq!(
            resume_outcome(found, &listed()).ok(),
            Some(ResumeOutcome::FetchFromStart)
        );
    }

    #[test]
    fn a_resume_whose_range_the_host_refuses_fetches_from_byte_0() {
        assert_eq!(
            resume_outcome(Err(failed_fetch(416)), &listed()).ok(),
            Some(ResumeOutcome::FetchFromStart)
        );
    }

    #[test]
    fn a_resume_that_fails_in_any_other_way_returns_its_failure() {
        let failures = [
            failed_fetch(404),
            ReleaseFilesError::Page(HostFailure::contract_violation(
                "download must give a result",
            )),
            ReleaseFilesError::Stored {
                name: "super_empty.img".to_owned(),
                source: SourceError::BodyChanged,
            },
        ];
        for failure in failures {
            let shown = failure.to_string();
            assert!(resume_outcome(Err(failure), &listed()).is_err(), "{shown}");
        }
    }
}
