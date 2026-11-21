// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::rc::Rc;

use byte_io::{Body, ByteSource, SliceSource, SourceBody};
use image_build::{FileToFill, ImageBuildError, build_image};
use release::{
    BuiltImage, BuiltImageFiles, BuiltImageStores, FileStore, Origin, PartitionName, Release,
    ReleaseFile, SourceIndex, StoredFile, WrittenImage,
};
use sha256::Sha256Digest;

use crate::arrived_bytes::ArrivedBytes;
use crate::file_fetches::{Fetch, fetch_all};
use crate::host_sink::HostSink;
use crate::page::Storage;
use crate::picked_release_files::PickedReleaseFiles;
use crate::progress::{Progress, ShownPercent};
use crate::release_files_failure::ReleaseFilesError;
use crate::releases::PublishedRelease;
use crate::remote_file::RemoteFile;
use crate::stock_files::{OpenedFirmware, StockFile};
use crate::stored_files::{Destination, StoredFileUnreadable, StoredName, create_stored_file};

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

pub(crate) struct ImageFetches<'s, 'a> {
    files: &'s BuiltImageFiles<'a>,
    stock_files: StockFilesBySource<'a>,
    fetches: Vec<Fetch<'a>>,
}

impl<'a> ImageFetches<'_, 'a> {
    pub(crate) fn fetches(&self) -> &[Fetch<'a>] {
        &self.fetches
    }
}

pub(crate) fn built_image_fetches<'s, 'a>(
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

/// Fetches the files of each image of `built` into its own store and the shared store, builds and
/// checks the image, and removes each store once no image needs it.
pub(crate) async fn store_built_images(
    storage: &Storage,
    firmwares: &mut BTreeMap<SourceIndex, OpenedFirmware>,
    built: &[ImageFetches<'_, '_>],
    shared: &FileStore<'_>,
    picked: &PickedReleaseFiles,
) -> Result<(), ReleaseFilesError> {
    let shared_name = StoredName::SharedStore.to_string();
    create_stored_file(storage, &shared_name, shared.len()).await?;
    for image in built {
        let files = image.files;
        let own_name = StoredName::OwnStore(files.partition).to_string();
        create_stored_file(storage, &own_name, files.unshared.len()).await?;
        fetch_image_files(storage, firmwares, image, picked).await?;
        build_checked_image(storage, files, shared).await?;
        storage.remove_file(&own_name).await?;
        storage.report(&Progress::ImageChecked {
            partition: files.partition.as_str(),
        });
    }
    storage.remove_file(&shared_name).await?;
    Ok(())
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
            .expect("store_checked_images opens every firmware source used by the images")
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
    create_stored_file(storage, &image_name, image.size).await?;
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
            Err(source) => Err(ReleaseFilesError::Stored(StoredFileUnreadable {
                name: self.name.clone(),
                source,
            })),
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
