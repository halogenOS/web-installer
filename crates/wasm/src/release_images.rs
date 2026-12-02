// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use release::{
    BuiltImageFiles, BuiltImageStores, Image, PartitionName, Release, ReleaseFile, SourceIndex,
    SourceUse,
};
use sha256::Sha256Digest;

use crate::arrived_bytes::ArrivedBytes;
use crate::build_step::BuildStep;
use crate::built_images::{
    ImageFetches, build_checked_image, built_image_fetches, fetch_image_files,
};
use crate::file_fetches::{Fetch, fetch_all};
use crate::file_store_records::{FileStoreRecords, file_store_names};
use crate::files_to_pick::pick_files_the_page_cannot_download;
use crate::firmware_source::FirmwareSource;
use crate::images_for::ImagesFor;
use crate::install_failure::FilesKept;
use crate::kept_images::{KeptImages, keep_stored_files, prepare_stored_image};
use crate::kept_stores::KeptStores;
use crate::page::Storage;
use crate::page_failure::InstallFailure;
use crate::picked_release_files::PickedReleaseFiles;
use crate::progress::Progress;
use crate::release_files_failure::ReleaseFilesError;
use crate::releases::PublishedRelease;
use crate::remote_file::RemoteFile;
use crate::step_graph::{Fills, Needs, ResultsToFill, StepGraph, StepResult};
use crate::stock_files::{OpenedFirmware, open_stock_firmware};
use crate::stored_files::{Destination, StoredName};
use crate::stored_parts::first_missing_byte;

pub(crate) struct ImagePlan<'r> {
    storage: &'r Storage,
    release: &'r Release,
    images: Vec<(&'r PartitionName, &'r Image)>,
    kept: Vec<&'r PartitionName>,
    stores: BuiltImageStores<'r>,
    built: Vec<ImageFetches<'r>>,
    whole: Vec<Fetch<'r>>,
    kept_whole_bytes: u64,
    kept_stores: KeptStores,
    files_kept: Option<FilesKept>,
}

pub(crate) struct StoredImages<'a>(BTreeMap<&'a PartitionName, StepResult<BuildStep<'a>, ()>>);

pub(crate) async fn store_checked_images(
    storage: &Storage,
    release: &Release,
    published: &PublishedRelease,
    run: ImagesFor,
) -> Result<Option<InstallFailure>, ReleaseFilesError> {
    let plan = ImagePlan::prepare(storage, release, published, run).await?;
    let mut graph = plan.step_graph::<ReleaseFilesError>();
    let _stored_once_the_graph_ends = plan.add_steps(&mut graph);
    graph.run().await?;
    Ok(plan.files_kept())
}

impl<'r> ImagePlan<'r> {
    pub(crate) async fn prepare(
        storage: &'r Storage,
        release: &'r Release,
        published: &PublishedRelease,
        run: ImagesFor,
    ) -> Result<Self, ReleaseFilesError> {
        let images = run.images(release);
        let super_layouts = run.super_layouts(release, published)?;
        let destinations: Vec<Destination<'_>> = images
            .iter()
            .map(|&(partition, image)| image_destination(partition, image))
            .chain(super_layouts.iter().map(|&(_, to)| to))
            .collect();
        let firmware_parts = firmware_sources(release, &images)
            .into_iter()
            .flat_map(|(source, firmware)| firmware.stored_parts(source));
        let every_file_store = planned_file_stores(&images);
        let store_names: Vec<StoredName<'_>> = firmware_parts
            .chain(file_store_names(&every_file_store))
            .collect();
        let (kept, kept_stores) = keep_stored_files(storage, &destinations, &store_names).await?;
        let (kept_whole, whole): (Vec<_>, Vec<_>) =
            whole_image_fetches(release, &images, super_layouts, published, &kept)?
                .into_iter()
                .partition(|fetch| kept.has(fetch.to.name));
        let (kept_images, images): (Vec<_>, Vec<_>) = images
            .into_iter()
            .partition(|&(partition, _)| kept.has(StoredName::Image(partition)));
        let kept_built_or_unpacked = kept_images
            .iter()
            .filter(|(_, image)| matches!(image, Image::Built(_) | Image::Stock { .. }));
        for (partition, _) in kept_built_or_unpacked {
            storage.report(&Progress::ImageChecked {
                partition: partition.as_str(),
            });
        }
        let kept_images: Vec<_> = kept_images
            .into_iter()
            .map(|(partition, _)| partition)
            .collect();
        let file_records =
            FileStoreRecords::start(storage, &kept_stores, &every_file_store).await?;
        let built = built_image_fetches(
            release,
            published,
            &every_file_store,
            &file_records,
            &kept_images,
        )?;
        Ok(Self {
            storage,
            release,
            images,
            kept: kept_images,
            stores: every_file_store,
            built,
            whole,
            kept_whole_bytes: kept_whole.iter().map(|fetch| fetch.to.size).sum(),
            kept_stores,
            files_kept: file_records.files_kept,
        })
    }

    /// The failure to delete stored files of an earlier run that the release does not use, which
    /// the run carries to its end.
    pub(crate) fn files_kept(&self) -> Option<InstallFailure> {
        self.files_kept.as_ref().map(FilesKept::to_install_failure)
    }

    /// The file stores of the images that the run builds.
    fn built_files(&self) -> impl Iterator<Item = &BuiltImageFiles<'r>> {
        self.stores
            .images
            .iter()
            .filter(|files| !self.kept.contains(&files.partition))
    }

    pub(crate) fn step_graph<'g, E: 'g>(&'g self) -> StepGraph<'g, BuildStep<'g>, E> {
        let storage = self.storage;
        StepGraph::new(move |&step, awaited| {
            storage.report(&Progress::Waiting {
                step,
                awaited: awaited.copied(),
            });
        })
    }

    pub(crate) fn add_steps<'g, E: From<ReleaseFilesError> + 'g>(
        &'g self,
        graph: &mut StepGraph<'g, BuildStep<'g>, E>,
    ) -> StoredImages<'g> {
        let storage = self.storage;
        let kept = &self.kept_stores;
        let firmware_sources = firmware_sources(self.release, &self.images);
        let mut fills = Fills::default();
        let (picked, release_files) = fills.one(BuildStep::ReleaseFiles);
        let (picked_parts, firmware_parts) =
            fills.each(BuildStep::StockFirmware, firmware_sources.keys().copied());
        let fetches = self
            .whole
            .iter()
            .chain(self.built.iter().flat_map(|image| &image.fetches));
        let firmwares = firmware_sources
            .iter()
            .map(|(&index, source)| (index, source.parts()))
            .collect();
        let firmware_of_source = firmware_sources.clone();
        graph.add_filling(fills, async move {
            Ok(pick_files_the_page_cannot_download(
                storage,
                fetches,
                &firmwares,
                |source, part| {
                    first_missing_byte(storage, kept, firmware_of_source[&source], source, part)
                },
                &release_files,
                &firmware_parts,
            )
            .await?)
        });
        let firmwares: BTreeMap<SourceIndex, StepResult<BuildStep<'g>, OpenedFirmware>> =
            picked_parts
                .into_iter()
                .map(|(source, picked)| {
                    let firmware = firmware_sources[&source];
                    let opened = graph.add(BuildStep::StockFirmware, |needs| async move {
                        let picked = needs.of(&picked).await;
                        Ok(open_stock_firmware(storage, kept, source, firmware, picked).await?)
                    });
                    (source, opened)
                })
                .collect();
        let ready_made = self.add_ready_made_images_step(graph, &picked);
        let mut stored = self.add_built_image_steps(graph, &picked, &firmwares);
        for &(partition, image) in &self.images {
            let step = match image {
                Image::Shipped { .. } | Image::Fetched { .. } => ready_made[partition].clone(),
                Image::Stock {
                    source,
                    partition: stock_partition,
                    ..
                } => {
                    let firmware = firmwares[source].clone();
                    graph.add(image_step(partition), |needs| async move {
                        let firmware = needs.of(&firmware).await;
                        Ok(firmware
                            .unpack_image(storage, partition, stock_partition, image)
                            .await?)
                    })
                }
                Image::Built(_) => continue,
            };
            let _first_step_of_partition = stored.insert(partition, step);
        }
        for &partition in &self.kept {
            let kept = graph.add(image_step(partition), |_| async { Ok(()) });
            let _first_step_of_partition = stored.insert(partition, kept);
        }
        StoredImages(stored)
    }

    fn add_ready_made_images_step<'g, E: From<ReleaseFilesError> + 'g>(
        &'g self,
        graph: &mut StepGraph<'g, BuildStep<'g>, E>,
        picked: &StepResult<BuildStep<'g>, PickedReleaseFiles>,
    ) -> BTreeMap<&'g PartitionName, StepResult<BuildStep<'g>, ()>> {
        let picked = picked.clone();
        let images = self.whole.iter().filter_map(stored_image);
        graph.add_each(
            BuildStep::ReadyMadeImages,
            images,
            |needs, stored| async move {
                let picked = needs.of(&picked).await;
                Ok(self.fetch_whole_images(picked, &stored).await?)
            },
        )
    }

    fn add_built_image_steps<'g, E: From<ReleaseFilesError> + 'g>(
        &'g self,
        graph: &mut StepGraph<'g, BuildStep<'g>, E>,
        picked: &StepResult<BuildStep<'g>, PickedReleaseFiles>,
        firmwares: &BTreeMap<SourceIndex, StepResult<BuildStep<'g>, OpenedFirmware>>,
    ) -> BTreeMap<&'g PartitionName, StepResult<BuildStep<'g>, ()>> {
        let inputs: Vec<InputSteps<_>> = self
            .built_files()
            .zip(&self.built)
            .map(|(files, fetches)| self.add_input_steps(graph, files, fetches, picked, firmwares))
            .collect();
        self.built_files()
            .zip(&self.built)
            .zip(awaited_by_builds(&inputs))
            .map(|((files, fetches), awaited)| {
                (
                    files.partition,
                    self.add_build_step(graph, files, fetches, awaited),
                )
            })
            .collect()
    }

    fn add_input_steps<'g, E: From<ReleaseFilesError> + 'g>(
        &'g self,
        graph: &mut StepGraph<'g, BuildStep<'g>, E>,
        files: &'g BuiltImageFiles<'g>,
        image_fetches: &'g ImageFetches<'g>,
        picked: &StepResult<BuildStep<'g>, PickedReleaseFiles>,
        firmwares: &BTreeMap<SourceIndex, StepResult<BuildStep<'g>, OpenedFirmware>>,
    ) -> InputSteps<StepResult<BuildStep<'g>, ()>> {
        let storage = self.storage;
        let partition = files.partition;
        let fetched = graph.add(
            BuildStep::ImageFiles {
                partition: partition.as_str(),
            },
            |needs| {
                let picked = picked.clone();
                async move {
                    let picked = needs.of(&picked).await;
                    Ok(fetch_image_files(storage, image_fetches, picked).await?)
                }
            },
        );
        let read = graph.add(
            BuildStep::StockFiles {
                partition: partition.as_str(),
            },
            |needs| {
                let firmwares = firmwares.clone();
                async move {
                    for (source, stock_files) in &image_fetches.stock_files {
                        let firmware = needs.of(&firmwares[source]).await;
                        firmware.read_files(storage, partition, stock_files).await?;
                    }
                    Ok(())
                }
            },
        );
        InputSteps {
            fetched,
            read,
            shared_fetched: image_fetches.shared_files_fetched(),
            shared_read: image_fetches.shared_files_read(),
            shared_used: files.shared_used.iter().map(|file| file.sha256).collect(),
        }
    }

    fn add_build_step<'g, E: From<ReleaseFilesError> + 'g>(
        &'g self,
        graph: &mut StepGraph<'g, BuildStep<'g>, E>,
        files: &'g BuiltImageFiles<'g>,
        fetches: &'g ImageFetches<'g>,
        awaited: Vec<StepResult<BuildStep<'g>, ()>>,
    ) -> StepResult<BuildStep<'g>, ()> {
        let storage = self.storage;
        graph.add(image_step(files.partition), |needs| async move {
            for input in &awaited {
                needs.wait_for(input).await;
            }
            Ok(build_checked_image(storage, files, fetches).await?)
        })
    }

    async fn fetch_whole_images(
        &self,
        picked: &PickedReleaseFiles,
        stored: &ResultsToFill<&PartitionName, ()>,
    ) -> Result<(), ReleaseFilesError> {
        let storage = self.storage;
        for fetch in &self.whole {
            let (len, file) = fetch
                .stored_start()
                .map_or((0, &fetch.file), |start| (start.len, &start.file));
            prepare_stored_image(storage, &fetch.to, len, file).await?;
        }
        let kept_bytes = self.kept_whole_bytes;
        let total = kept_bytes + self.whole.iter().map(|fetch| fetch.to.size).sum::<u64>();
        let page = storage.clone();
        let arrived = ArrivedBytes::start(kept_bytes, total, move |done| {
            page.report(&Progress::FetchingImages { done, total });
        });
        fetch_all(storage, &self.whole, picked, &arrived, |fetch| {
            if let Some(partition) = stored_image(fetch) {
                stored.fill(&partition, ());
            }
        })
        .await?;
        storage.report(&Progress::FetchedImagesChecked);
        Ok(())
    }
}

impl<'a> StoredImages<'a> {
    pub(crate) async fn wait_for(
        &self,
        needs: &Needs<'_, BuildStep<'a>>,
        partition: &PartitionName,
    ) {
        needs.wait_for(&self.0[partition]).await;
    }
}

struct InputSteps<S> {
    fetched: S,
    read: S,
    shared_fetched: Vec<Sha256Digest>,
    shared_read: Vec<Sha256Digest>,
    shared_used: Vec<Sha256Digest>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum InputStep {
    Fetched,
    Read,
}

impl<S> InputSteps<S> {
    fn step(&self, input: InputStep) -> &S {
        match input {
            InputStep::Fetched => &self.fetched,
            InputStep::Read => &self.read,
        }
    }
}

fn awaited_by_builds<S: Clone>(inputs: &[InputSteps<S>]) -> Vec<Vec<S>> {
    let writers: BTreeMap<Sha256Digest, (usize, InputStep)> = inputs
        .iter()
        .enumerate()
        .flat_map(|(image, input)| {
            let fetched = input
                .shared_fetched
                .iter()
                .map(move |&file| (file, (image, InputStep::Fetched)));
            let read = input
                .shared_read
                .iter()
                .map(move |&file| (file, (image, InputStep::Read)));
            fetched.chain(read)
        })
        .collect();
    inputs
        .iter()
        .enumerate()
        .map(|(image, input)| {
            let awaited: BTreeSet<(usize, InputStep)> =
                [(image, InputStep::Fetched), (image, InputStep::Read)]
                    .into_iter()
                    .chain(input.shared_used.iter().map(|file| writers[file]))
                    .collect();
            awaited
                .into_iter()
                .map(|(writer, step)| inputs[writer].step(step).clone())
                .collect()
        })
        .collect()
}

fn firmware_sources<'r>(
    release: &'r Release,
    images: &[(&PartitionName, &Image)],
) -> BTreeMap<SourceIndex, FirmwareSource<'r>> {
    images
        .iter()
        .flat_map(|(_, image)| image.source_uses())
        .filter(|&(_, used)| used != SourceUse::GitBlob)
        .map(|(source, _)| (source, FirmwareSource::of(release.source(source))))
        .collect()
}

/// The stores of the files of the images of `images` that the run builds.
fn planned_file_stores<'r>(images: &[(&'r PartitionName, &'r Image)]) -> BuiltImageStores<'r> {
    BuiltImageStores::of(
        images
            .iter()
            .filter_map(|&(partition, image)| Some((partition, image.built()?))),
    )
}

/// The partition of the image that `fetch` stores, or `None` for a super layout.
fn stored_image<'a>(fetch: &Fetch<'a>) -> Option<&'a PartitionName> {
    match fetch.to.name {
        StoredName::Image(partition) => Some(partition),
        _ => None,
    }
}

fn image_step(partition: &PartitionName) -> BuildStep<'_> {
    BuildStep::Image {
        partition: partition.as_str(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_waits_for_its_own_inputs_and_for_the_steps_that_write_the_shared_files_it_uses() {
        let [firmware_blob, overlay, font] =
            [&b"firmware blob"[..], b"overlay", b"font"].map(Sha256Digest::of);
        let inputs = [
            InputSteps {
                fetched: "odm fetched",
                read: "odm read",
                shared_fetched: vec![overlay],
                shared_read: Vec::new(),
                shared_used: vec![overlay],
            },
            InputSteps {
                fetched: "vendor fetched",
                read: "vendor read",
                shared_fetched: Vec::new(),
                shared_read: vec![firmware_blob, font],
                shared_used: vec![firmware_blob, overlay, font],
            },
            InputSteps {
                fetched: "system fetched",
                read: "system read",
                shared_fetched: Vec::new(),
                shared_read: Vec::new(),
                shared_used: vec![overlay],
            },
            InputSteps {
                fetched: "product fetched",
                read: "product read",
                shared_fetched: Vec::new(),
                shared_read: Vec::new(),
                shared_used: Vec::new(),
            },
        ];

        let awaited = awaited_by_builds(&inputs);

        assert_eq!(
            awaited,
            [
                vec!["odm fetched", "odm read"],
                vec!["odm fetched", "vendor fetched", "vendor read"],
                vec!["odm fetched", "system fetched", "system read"],
                vec!["product fetched", "product read"],
            ]
        );
    }
}
