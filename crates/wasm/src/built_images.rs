// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::iter;
use std::rc::Rc;

use byte_io::{Body, ByteSource, SliceSource, SourceBody};
use image_build::{FileToFill, ImageBuildError, build_image};
use release::{
    BuiltImage, BuiltImageFiles, BuiltImageStores, Origin, PartitionName, Release, ReleaseFile,
    SourceIndex, StoredFile,
};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use tsify::Tsify;

use crate::arrived_bytes::ArrivedBytes;
use crate::cpu_job::{CpuWork, JobFile, run_on_cpu};
use crate::cpu_page::CpuStorage;
use crate::file_fetches::{Fetch, fetch_all};
use crate::file_store_records::{CheckedFile, FileStoreRecord, FileStoreRecords};
use crate::kept_stores::{StoreRecord, drop_records_on_difference, remove_store};
use crate::page::Storage;
use crate::picked_release_files::PickedReleaseFiles;
use crate::progress::{Progress, ShownPercent};
use crate::release_files_failure::ReleaseFilesError;
use crate::releases::PublishedRelease;
use crate::remote_file::RemoteFile;
use crate::stock_files::StockFile;
use crate::stored_files::{
    Destination, StockFileStore, StoredFileUnreadable, StoredName, create_stored_file,
};

type StockFilesBySource = BTreeMap<SourceIndex, Vec<StockFile>>;

pub(crate) struct ImageFetches<'a> {
    pub(crate) partition: &'a PartitionName,
    pub(crate) stock_files: StockFilesBySource,
    pub(crate) fetches: Vec<Fetch<'a>>,
    /// The files that the stores hold from an earlier run, which no fetch downloads again.
    held: Vec<Destination<'a>>,
    own_record: Rc<StoreRecord<CheckedFile>>,
    shared_record: Rc<StoreRecord<CheckedFile>>,
}

impl ImageFetches<'_> {
    pub(crate) fn shared_files_fetched(&self) -> Vec<Sha256Digest> {
        self.fetches
            .iter()
            .map(|fetch| &fetch.to)
            .chain(&self.held)
            .filter(|to| matches!(to.name, StoredName::SharedStore))
            .map(|to| to.sha256)
            .collect()
    }

    pub(crate) fn shared_files_read(&self) -> Vec<Sha256Digest> {
        self.stock_files
            .values()
            .flatten()
            .filter(|file| file.to == StockFileStore::Shared)
            .map(|file| file.sha256)
            .collect()
    }
}

pub(crate) fn built_image_fetches<'a>(
    release: &Release,
    published: &PublishedRelease,
    stores: &BuiltImageStores<'a>,
    records: FileStoreRecords,
) -> Result<Vec<ImageFetches<'a>>, ReleaseFilesError> {
    let FileStoreRecords { shared, images } = records;
    let mut fetched_shared = BTreeSet::new();
    stores
        .images
        .iter()
        .zip(images)
        .map(|(files, own)| {
            let own_store = StockFileStore::Own(files.partition.clone());
            let unshared = files.unshared.files().map(|file| (file, own_store.clone()));
            let shared_first = files
                .shared_used
                .iter()
                .filter(|file| fetched_shared.insert(file.sha256))
                .map(|file| (file, StockFileStore::Shared));
            split_store_files(
                release,
                published,
                files.partition,
                unshared.chain(shared_first),
                &own,
                &shared,
            )
        })
        .collect()
}

pub(crate) async fn fetch_image_files(
    storage: &Storage,
    image: &ImageFetches<'_>,
    picked: &PickedReleaseFiles,
) -> Result<(), ReleaseFilesError> {
    let held = image.held.iter().map(|to| to.size).sum();
    let total = held + image.fetches.iter().map(|fetch| fetch.to.size).sum::<u64>();
    let page = storage.clone();
    let partition = image.partition.as_str().to_owned();
    let arrived = ArrivedBytes::start(held, total, move |done| {
        page.report(&Progress::FetchingFiles {
            partition: &partition,
            done,
            total,
        });
    });
    fetch_all(storage, &image.fetches, picked, &arrived).await
}

pub(crate) fn uses_shared_store(files: &BuiltImageFiles<'_>) -> bool {
    !files.shared_used.is_empty()
}

pub(crate) async fn build_checked_image(
    storage: &Storage,
    files: &BuiltImageFiles<'_>,
    fetches: &ImageFetches<'_>,
) -> Result<(), ReleaseFilesError> {
    let read_records = iter::once(&*fetches.own_record)
        .chain(uses_shared_store(files).then_some(&*fetches.shared_record));
    drop_records_on_difference(read_records, build_image_from_stores(storage, files).await).await?;
    remove_store(storage, StoredName::OwnStore(files.partition)).await?;
    storage.report(&Progress::ImageChecked {
        partition: files.partition.as_str(),
    });
    Ok(())
}

async fn build_image_from_stores(
    storage: &Storage,
    files: &BuiltImageFiles<'_>,
) -> Result<(), ReleaseFilesError> {
    let BuiltImageFiles {
        partition, image, ..
    } = *files;
    let own_name = StoredName::OwnStore(partition).to_string();
    let mut stores = vec![sealed_store(storage, own_name).await?];
    let placed_shared = if uses_shared_store(files) {
        let store = stores.len();
        stores.push(JobFile::Filling {
            name: StoredName::SharedStore.to_string(),
        });
        placed(&files.shared_used, store)
    } else {
        Vec::new()
    };
    let image_name = StoredName::Image(partition).to_string();
    create_stored_file(storage, &image_name, image.size).await?;
    let build = ImageBuild {
        partition: partition.clone(),
        image: image.clone(),
        files: placed(files.unshared.files(), 0)
            .into_iter()
            .chain(placed_shared)
            .collect(),
        stores,
    };
    let found = run_on_cpu(storage, build).await?;
    if found != image.sha256 {
        return Err(ReleaseFilesError::ImageDiffers {
            partition: partition.clone(),
            listed: image.sha256,
            found,
        });
    }
    Ok(())
}

async fn sealed_store(storage: &Storage, name: String) -> Result<JobFile, ReleaseFilesError> {
    let file = storage.sealed_file(&name).await?;
    Ok(JobFile::File { name, file })
}

fn placed<'f, 'a: 'f>(
    files: impl IntoIterator<Item = &'f StoredFile<'a>>,
    store: usize,
) -> Vec<PlacedFile> {
    files
        .into_iter()
        .map(|file| PlacedFile {
            sha256: file.sha256,
            store,
            offset: file.offset,
            size: file.size,
        })
        .collect()
}

/// The fetches of the files that `built` reads from its own store, recorded in `own`, and from
/// the shared store, recorded in `shared`.
fn split_store_files<'s, 'a: 's>(
    release: &Release,
    published: &PublishedRelease,
    built: &'a PartitionName,
    files: impl IntoIterator<Item = (&'s StoredFile<'a>, StockFileStore)>,
    own: &FileStoreRecord,
    shared: &FileStoreRecord,
) -> Result<ImageFetches<'a>, ReleaseFilesError> {
    let mut image = ImageFetches {
        partition: built,
        stock_files: StockFilesBySource::new(),
        fetches: Vec::new(),
        held: Vec::new(),
        own_record: own.record(),
        shared_record: shared.record(),
    };
    for (stored, store) in files {
        let (name, record) = match store {
            StockFileStore::Own(_) => (StoredName::OwnStore(built), own),
            StockFileStore::Shared => (StoredName::SharedStore, shared),
        };
        let to = Destination {
            name,
            offset: stored.offset,
            size: stored.size,
            sha256: stored.sha256,
        };
        let file = match stored.origin {
            Origin::Stock {
                source,
                partition,
                path,
            } => {
                image
                    .stock_files
                    .entry(source)
                    .or_default()
                    .push(StockFile {
                        partition: partition.clone(),
                        path: path.clone(),
                        sha256: stored.sha256,
                        size: stored.size,
                        to: store,
                        offset: stored.offset,
                    });
                continue;
            }
            Origin::Source { source, path } => RemoteFile::Source {
                source: release.git_repository(source).clone(),
                path: path.clone(),
            },
            Origin::FreeBytes { partition } => {
                published.asset(ReleaseFile::FreeBytes(partition))?
            }
            Origin::Delta { sha256 } => published.asset(ReleaseFile::Delta(sha256))?,
        };
        match record.fetch_unless_held(file, to) {
            Some(fetch) => image.fetches.push(fetch),
            None => image.held.push(to),
        }
    }
    Ok(image)
}

#[derive(Deserialize, Serialize, Tsify)]
pub(crate) struct ImageBuild {
    partition: PartitionName,
    image: BuiltImage,
    stores: Vec<JobFile>,
    files: Vec<PlacedFile>,
}

#[derive(Deserialize, Serialize, Tsify)]
struct PlacedFile {
    sha256: Sha256Digest,
    store: usize,
    offset: u64,
    size: u64,
}

impl CpuWork for ImageBuild {
    type Reply = Sha256Digest;

    async fn run(self, page: &CpuStorage) -> Result<Sha256Digest, ReleaseFilesError> {
        let stores = page.read_job_files(&self.stores, |store, source| StoredFileUnreadable {
            name: store.name().to_owned(),
            source,
        })?;
        let placed: BTreeMap<Sha256Digest, &PlacedFile> =
            self.files.iter().map(|file| (file.sha256, file)).collect();
        let stored_file = |sha256: &Sha256Digest| -> Result<Rc<dyn ByteSource>, ReleaseFilesError> {
            let not_in_store = || ReleaseFilesError::FileNotInStore {
                partition: self.partition.clone(),
                sha256: *sha256,
            };
            let file = placed.get(sha256).ok_or_else(not_in_store)?;
            let store = stores.get(file.store).ok_or_else(not_in_store)?;
            let slice =
                SliceSource::new(Rc::clone(store), file.offset, file.size).map_err(|source| {
                    StoredFileUnreadable {
                        name: self.stores[file.store].name().to_owned(),
                        source,
                    }
                })?;
            Ok(Rc::new(slice))
        };
        let build_failure = |source| ReleaseFilesError::Build {
            partition: self.partition.clone(),
            source,
        };
        let files = self
            .image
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
        let mut out = page.image_writer(&self.partition)?;
        let mut shown = ShownPercent::default();
        let size = self.image.size;
        let written = build_image(
            stored_file(&self.image.free_bytes.sha256)?,
            &files,
            &mut out,
            &mut |done| {
                if shown.advances_to(done, size) {
                    page.report(&Progress::Building {
                        partition: self.partition.as_str(),
                        done,
                        total: size,
                    });
                }
            },
        )
        .map_err(build_failure)?;
        out.flush()
            .map_err(|error| build_failure(ImageBuildError::Output(error)))?;
        Ok(written.sha256)
    }
}
