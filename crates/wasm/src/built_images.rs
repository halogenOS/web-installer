// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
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
}

impl ImageFetches<'_> {
    pub(crate) fn shared_files_fetched(&self) -> Vec<Sha256Digest> {
        self.fetches
            .iter()
            .filter(|fetch| matches!(fetch.to.name, StoredName::SharedStore))
            .map(|fetch| fetch.to.sha256)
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
) -> Result<Vec<ImageFetches<'a>>, ReleaseFilesError> {
    let mut fetched_shared = BTreeSet::new();
    stores
        .images
        .iter()
        .map(|files| {
            let own = StockFileStore::Own(files.partition.clone());
            let unshared = files.unshared.files().map(|file| (file, own.clone()));
            let shared_first = files
                .shared_used
                .iter()
                .filter(|file| fetched_shared.insert(file.sha256))
                .map(|file| (file, StockFileStore::Shared));
            let (stock_files, fetches) = split_store_files(
                release,
                published,
                files.partition,
                unshared.chain(shared_first),
            )?;
            Ok(ImageFetches {
                partition: files.partition,
                stock_files,
                fetches,
            })
        })
        .collect()
}

pub(crate) async fn fetch_image_files(
    storage: &Storage,
    image: &ImageFetches<'_>,
    picked: &PickedReleaseFiles,
) -> Result<(), ReleaseFilesError> {
    let total = image.fetches.iter().map(|fetch| fetch.to.size).sum();
    let page = storage.clone();
    let partition = image.partition.as_str().to_owned();
    let arrived = ArrivedBytes::start(0, total, move |done| {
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
) -> Result<(), ReleaseFilesError> {
    let BuiltImageFiles {
        partition, image, ..
    } = *files;
    let own_name = StoredName::OwnStore(partition).to_string();
    let mut stores = vec![sealed_store(storage, own_name.clone()).await?];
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
    storage.remove_file(&own_name).await?;
    storage.report(&Progress::ImageChecked {
        partition: partition.as_str(),
    });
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

fn split_store_files<'s, 'a: 's>(
    release: &Release,
    published: &PublishedRelease,
    built: &'a PartitionName,
    files: impl IntoIterator<Item = (&'s StoredFile<'a>, StockFileStore)>,
) -> Result<(StockFilesBySource, Vec<Fetch<'a>>), ReleaseFilesError> {
    let mut stock_files = StockFilesBySource::new();
    let mut fetches = Vec::new();
    for (stored, store) in files {
        let to = Destination {
            name: match store {
                StockFileStore::Own(_) => StoredName::OwnStore(built),
                StockFileStore::Shared => StoredName::SharedStore,
            },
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
                partition: partition.clone(),
                path: path.clone(),
                sha256: stored.sha256,
                size: stored.size,
                to: store,
                offset: stored.offset,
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
        let stores = page
            .read_job_files(&self.stores, |store, source| StoredFileUnreadable {
                name: store.name().to_owned(),
                source,
            })
            .await?;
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
        let mut out = page
            .file_from(&StoredName::Image(&self.partition).to_string(), 0)
            .await?;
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
