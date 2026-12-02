// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::iter;
use std::rc::Rc;

use byte_io::{Body, ByteSource, SliceSource, SourceBody};
use image_build::{FileToFill, ImageBuildError, build_image};
use release::{
    BuiltImage, BuiltImageFiles, BuiltImageStores, Content, Image, ImagePath, Origin,
    PartitionName, Release, ReleaseFile, SourceIndex, StockSpan, StoredFile,
};
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use tsify::Tsify;

use crate::arrived_bytes::ArrivedBytes;
use crate::cpu_job::{CpuWork, JobFile, run_on_cpu};
use crate::cpu_page::CpuStorage;
use crate::file_fetches::{Fetch, fetch_all};
use crate::file_store_records::{FileStoreRecord, FileStoreRecords, StoreTarget};
use crate::kept_stores::drop_records_on_difference;
use crate::page::{JobProgress, Storage};
use crate::picked_release_files::PickedReleaseFiles;
use crate::progress::{Progress, ShownPercent};
use crate::release_files_failure::ReleaseFilesError;
use crate::releases::PublishedRelease;
use crate::remote_file::RemoteFile;
use crate::stock_files::StockFile;
use crate::stored_files::{Destination, StoredFileUnreadable, StoredName, create_stored_file};

type StockFilesBySource = BTreeMap<SourceIndex, Vec<StockFile>>;

/// The span of each stock file whose span the release lists, by its source, its partition and
/// its path.
type StockSpans<'r> = BTreeMap<(SourceIndex, &'r PartitionName, &'r ImagePath), StockSpan>;

pub(crate) struct ImageFetches<'a> {
    pub(crate) partition: &'a PartitionName,
    pub(crate) stock_files: StockFilesBySource,
    pub(crate) fetches: Vec<Fetch<'a>>,
    /// The files that the stores hold from an earlier run, which no fetch downloads again.
    held: Vec<Destination<'a>>,
    shared_read: Vec<Sha256Digest>,
    pub(crate) own: StoreTarget<'a>,
    shared: StoreTarget<'a>,
}

impl ImageFetches<'_> {
    pub(crate) fn shared_files_fetched(&self) -> Vec<Sha256Digest> {
        self.fetches
            .iter()
            .map(|fetch| &fetch.to)
            .chain(&self.held)
            .filter(|to| matches!(to.name, StoredName::SharedStore(_)))
            .map(|to| to.sha256)
            .collect()
    }

    pub(crate) fn shared_files_read(&self) -> Vec<Sha256Digest> {
        self.shared_read.clone()
    }
}

pub(crate) fn built_image_fetches<'a>(
    release: &Release,
    published: &PublishedRelease,
    stores: &BuiltImageStores<'a>,
    records: &FileStoreRecords<'a>,
    kept: &[&PartitionName],
) -> Result<Vec<ImageFetches<'a>>, ReleaseFilesError> {
    let mut fetched_shared = BTreeSet::new();
    let spans = stock_spans(release);
    stores
        .images
        .iter()
        .zip(&records.images)
        .filter(|(files, _)| !kept.contains(&files.partition))
        .map(|(files, own)| {
            let unshared = files.unshared.files().map(|file| (file, own));
            let shared_first = files
                .shared_used
                .iter()
                .filter(|file| fetched_shared.insert(file.sha256))
                .map(|file| (file, &records.shared));
            split_store_files(
                release,
                published,
                &spans,
                files.partition,
                unshared.chain(shared_first),
                own,
                &records.shared,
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
    let report = move |done| {
        page.report(&Progress::FetchingFiles {
            partition: &partition,
            done,
            total,
        });
    };
    report(held);
    let arrived = ArrivedBytes::start(held, total, report);
    fetch_all(
        storage,
        &image.fetches,
        picked,
        &arrived,
        |_built_once_every_file_is_stored| {},
    )
    .await
}

/// Whether the build of `image` reads files of the stock firmware.
pub(crate) fn reads_stock_files(image: &BuiltImage) -> bool {
    image
        .unfree_files
        .values()
        .any(|content| matches!(content, Content::Stock { .. }))
}

pub(crate) fn uses_shared_store(files: &BuiltImageFiles<'_>) -> bool {
    !files.shared_used.is_empty()
}

pub(crate) async fn build_checked_image(
    storage: &Storage,
    files: &BuiltImageFiles<'_>,
    fetches: &ImageFetches<'_>,
) -> Result<(), ReleaseFilesError> {
    let read_records = iter::once(&*fetches.own.record)
        .chain(uses_shared_store(files).then_some(&*fetches.shared.record));
    let built = build_image_from_stores(storage, files, fetches).await;
    drop_records_on_difference(read_records, built).await?;
    storage.report(&Progress::ImageChecked {
        partition: files.partition.as_str(),
    });
    Ok(())
}

async fn build_image_from_stores(
    storage: &Storage,
    files: &BuiltImageFiles<'_>,
    fetches: &ImageFetches<'_>,
) -> Result<(), ReleaseFilesError> {
    let BuiltImageFiles {
        partition, image, ..
    } = *files;
    let own_name = fetches.own.name.to_string();
    let mut stores = vec![sealed_store(storage, own_name).await?];
    let placed_shared = if uses_shared_store(files) {
        let store = stores.len();
        stores.push(JobFile::Filling {
            name: fetches.shared.name.to_string(),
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

fn stock_spans(release: &Release) -> StockSpans<'_> {
    release
        .parts()
        .images
        .values()
        .filter_map(Image::built)
        .flat_map(|image| image.unfree_files.values())
        .filter_map(|content| match content {
            Content::Stock {
                source,
                partition,
                path,
                stock_span: Some(span),
                ..
            } => Some(((*source, partition, path), *span)),
            _ => None,
        })
        .collect()
}

/// The fetches of the files that `built` reads from its own store, recorded in `own`, and from
/// the shared store, recorded in `shared`, each paired with the record of its store.
fn split_store_files<'s, 'a: 's>(
    release: &Release,
    published: &PublishedRelease,
    spans: &StockSpans<'_>,
    built: &'a PartitionName,
    files: impl IntoIterator<Item = (&'s StoredFile<'a>, &'s FileStoreRecord<'a>)>,
    own: &FileStoreRecord<'a>,
    shared: &FileStoreRecord<'a>,
) -> Result<ImageFetches<'a>, ReleaseFilesError> {
    let mut image = ImageFetches {
        partition: built,
        stock_files: StockFilesBySource::new(),
        fetches: Vec::new(),
        held: Vec::new(),
        shared_read: Vec::new(),
        own: own.target.clone(),
        shared: shared.target.clone(),
    };
    for (stored, record) in files {
        let to = Destination {
            name: record.target.name,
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
                if matches!(to.name, StoredName::SharedStore(_)) {
                    image.shared_read.push(stored.sha256);
                }
                image
                    .stock_files
                    .entry(source)
                    .or_default()
                    .push(StockFile {
                        partition: partition.clone(),
                        path: path.clone(),
                        sha256: stored.sha256,
                        size: stored.size,
                        to: to.name.to_string(),
                        offset: stored.offset,
                        span: spans.get(&(source, partition, path)).copied(),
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
            Origin::ShippedImage { .. } | Origin::StockImage { .. } | Origin::PayloadMetadata => {
                unreachable!(
                    "BuiltImageStores lays out only the files that a built image is built from"
                )
            }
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
    type Report = JobProgress;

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

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn stock_file(path: &str, span: Option<Value>) -> Value {
        let digest = Sha256Digest::of(path.as_bytes());
        let mut file = json!({
            "kind": "stock",
            "source": 0,
            "partition": "vendor",
            "path": path,
            "stock_sha256": digest,
            "stock_size": 100,
            "sha256": digest,
            "size": 100,
        });
        if let Some(span) = span {
            file["stock_span"] = span;
        }
        file
    }

    fn release_of(unfree_files: &Value) -> Release {
        let digest = Sha256Digest::of(b"a part of the release");
        let signatures = "AQID";
        Release::from_json(
            &json!({
                "format": 3,
                "device": "device",
                "build": "build",
                "requirements": [],
                "sources": [{
                    "kind": "image_archive",
                    "parts": [{
                        "file_name": "image.7z",
                        "address": "https://github.com/maker/firmware/releases/download/v1/image.7z",
                        "sha256": digest,
                        "size": 1000,
                    }],
                }],
                "images": {"vendor": {
                    "kind": "built",
                    "size": 4096,
                    "sha256": digest,
                    "free_bytes": {"sha256": digest, "size": 5},
                    "unfree_files": unfree_files,
                }},
                "install": [],
                "package": {
                    "facts": {
                        "build": {
                            "device": "device",
                            "fingerprint": "maker/device/device:17/CP2A/1:user/release-keys",
                            "incremental": "1",
                            "sdk_level": 37,
                            "security_patch_level": "2026-11-01",
                            "timestamp": 0,
                        },
                        "ota_certificate":
                            "-----BEGIN CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----\n",
                    },
                    "partitions": {},
                    "payload_crc32": 0,
                    "signatures": {
                        "metadata": signatures,
                        "payload": signatures,
                        "whole_file": signatures,
                    },
                    "sha256": digest,
                    "size": 1,
                },
            })
            .to_string(),
        )
        .unwrap()
    }

    #[test]
    fn only_the_stock_files_that_list_their_span_have_one_by_their_source_partition_and_path() {
        let release = release_of(&json!({
            "etc/listed": stock_file(
                "etc/listed",
                Some(json!({"inode": 12, "start": 4096, "end": 4195})),
            ),
            "etc/unlisted": stock_file("etc/unlisted", None),
        }));
        let vendor = PartitionName::try_from("vendor".to_owned()).unwrap();
        let listed = ImagePath::try_from("etc/listed".to_owned()).unwrap();

        assert_eq!(
            stock_spans(&release),
            BTreeMap::from([(
                (SourceIndex(0), &vendor, &listed),
                StockSpan::new(12, 4096, 4195).unwrap()
            )])
        );
    }

    fn built_vendor(release: &Release) -> &BuiltImage {
        release
            .parts()
            .images
            .values()
            .find_map(Image::built)
            .unwrap()
    }

    #[test]
    fn a_built_image_with_a_stock_file_reads_stock_files() {
        let release = release_of(&json!({"etc/listed": stock_file("etc/listed", None)}));
        assert!(reads_stock_files(built_vendor(&release)));
    }

    #[test]
    fn a_built_image_without_unfree_files_reads_no_stock_files() {
        let release = release_of(&json!({"etc/listed": stock_file("etc/listed", None)}));
        let without_unfree_files = BuiltImage {
            unfree_files: BTreeMap::new(),
            ..built_vendor(&release).clone()
        };
        assert!(!reads_stock_files(&without_unfree_files));
    }
}
