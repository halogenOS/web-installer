// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

//! The jobs that copy the stock files of one stock image of an image archive. Where the release
//! lists the span of every file and the block of the image decodes in runs from resets of the
//! dictionary, the files go into jobs over neighbouring runs, which all start at once on the
//! reader workers. Any other image copies its files in one job, in the order of their paths.

use std::cell::{Cell, RefCell};
use std::num::NonZeroUsize;
use std::rc::Rc;

use futures_util::future::try_join_all;
use image_archive::{DecoderStart, WalkedStarts};
use release::{PartitionName, StockSpan};
use wasm_bindgen::JsValue;

use crate::archive_ranges::ImageDecode;
use crate::cpu_job::{CpuWork, run_on_cpu, run_on_cpu_reporting};
use crate::host::HostFailure;
use crate::image_archive_files::StockArchive;
use crate::page::Storage;
use crate::progress::Progress;
use crate::release_files_failure::ReleaseFilesError;
use crate::reset_decode::{FromBlockStart, FromReset, ResetDecode};
use crate::run_jobs::ImageRuns;
use crate::run_starts_walk::RunStartsWalk;
use crate::stock_files::{StockFile, StockFilesCopied, StockFilesRead};

/// The copy of `files`, the stock files of the image of `partition` that the built image `built`
/// reads.
pub(crate) struct StockFileJobs<'s> {
    pub(crate) storage: &'s Storage,
    pub(crate) archive: &'s StockArchive,
    pub(crate) built: &'s PartitionName,
    pub(crate) partition: &'s PartitionName,
    pub(crate) files: &'s [&'s StockFile],
    pub(crate) progress: Rc<JobsProgress>,
}

impl StockFileJobs<'_> {
    fn lists_every_span(&self) -> bool {
        self.files.iter().all(|file| file.span.is_some())
    }

    fn walk(&self) -> RunStartsWalk {
        RunStartsWalk {
            parts: self.archive.job_parts(),
            partition: self.partition.clone(),
        }
    }

    /// The files of each job that copies the files, planned over the runs of `walked` for the
    /// reader jobs that run at once now.
    fn planned_jobs(
        &self,
        walked: Option<&WalkedStarts>,
    ) -> Result<Vec<Vec<StockFile>>, ReleaseFilesError> {
        Ok(file_jobs(self.files, walked, self.storage.stock_readers()?))
    }

    /// Runs the work that `job` gives for the copy of the files of each of `jobs`, all at once,
    /// and reports the bytes that all of them copied.
    async fn run_at_once<J: CpuWork>(
        &self,
        jobs: Vec<Vec<StockFile>>,
        job: impl Fn(StockFilesRead) -> J,
    ) -> Result<Vec<J::Reply>, ReleaseFilesError> {
        self.progress.start_jobs(jobs.len());
        let unreadable: Rc<Cell<Option<HostFailure>>> = Rc::default();
        let ended = copy_at_once(jobs, |index, files| {
            let (progress, unreadable) = (Rc::clone(&self.progress), Rc::clone(&unreadable));
            let read = StockFilesRead {
                built: self.built.clone(),
                parts: self.archive.job_parts(),
                partition: self.partition.clone(),
                files,
            };
            run_on_cpu_reporting(self.storage, job(read), move |report: JsValue| {
                match serde_wasm_bindgen::from_value::<StockFilesCopied>(report) {
                    Ok(copied) => progress.job_copied(index, copied.done),
                    Err(error) => {
                        unreadable.set(Some(HostFailure::contract_violation(error.to_string())));
                    }
                }
            })
        })
        .await?;
        unreadable
            .take()
            .map_or(Ok(ended), |failure| Err(ReleaseFilesError::Page(failure)))
    }
}

impl ImageDecode for StockFileJobs<'_> {
    type Decoded = ();

    async fn decode_from_block_start(
        &self,
        walked: Option<WalkedStarts>,
    ) -> Result<(), ReleaseFilesError> {
        self.progress.show_copied_before();
        let walked = match walked {
            None if self.lists_every_span() => {
                let walk = FromBlockStart {
                    walked: None,
                    work: self.walk(),
                };
                run_on_cpu(self.storage, walk).await?
            }
            walked => walked,
        };
        let jobs = self.planned_jobs(walked.as_ref())?;
        let _copied_every_file: Vec<()> = self
            .run_at_once(jobs, |work| FromBlockStart {
                walked: walked.clone(),
                work,
            })
            .await?;
        Ok(())
    }

    async fn decode_from_reset(
        &self,
        start: DecoderStart,
    ) -> Result<ResetDecode<()>, ReleaseFilesError> {
        self.progress.show_copied_before();
        let walked = if self.lists_every_span() {
            let walk = FromReset {
                start: start.clone(),
                walked: None,
                work: self.walk(),
            };
            match run_on_cpu(self.storage, walk).await? {
                ResetDecode::Decoded(walked) => walked,
                ResetDecode::NoResetHere => return Ok(ResetDecode::NoResetHere),
            }
        } else {
            None
        };
        let jobs = self.planned_jobs(walked.as_ref())?;
        let decoded = self
            .run_at_once(jobs, |work| FromReset {
                start: start.clone(),
                walked: walked.clone(),
                work,
            })
            .await?;
        Ok(every_job_decoded(&decoded))
    }
}

/// The files of each job that copies `files`: jobs over the runs of `walked` where every file
/// lists its span, at most `readers` of them, and one job in the order of the paths of the files
/// otherwise.
fn file_jobs(
    files: &[&StockFile],
    walked: Option<&WalkedStarts>,
    readers: NonZeroUsize,
) -> Vec<Vec<StockFile>> {
    let spans: Option<Vec<(&StockFile, StockSpan)>> =
        files.iter().map(|file| Some((*file, file.span?))).collect();
    if let (Some(spans), Some(runs)) = (spans, walked.and_then(ImageRuns::of_walk)) {
        return runs
            .plan_jobs(&spans, |(_, span)| *span, readers)
            .into_iter()
            .map(|job| job.into_iter().map(|(file, _)| (*file).clone()).collect())
            .collect();
    }
    let mut in_path_order: Vec<StockFile> = files.iter().copied().cloned().collect();
    in_path_order.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
    vec![in_path_order]
}

/// Starts `copy` for the files of each of `jobs`, all at once, and waits for all of them.
async fn copy_at_once<T, F>(
    jobs: Vec<Vec<StockFile>>,
    copy: impl Fn(usize, Vec<StockFile>) -> F,
) -> Result<Vec<T>, ReleaseFilesError>
where
    F: Future<Output = Result<T, ReleaseFilesError>>,
{
    try_join_all(
        jobs.into_iter()
            .enumerate()
            .map(|(index, files)| copy(index, files)),
    )
    .await
}

/// Whether the jobs of one start decoded: a start from which one job found no reset is no reset.
fn every_job_decoded(decoded: &[ResetDecode<()>]) -> ResetDecode<()> {
    if decoded
        .iter()
        .all(|job| matches!(job, ResetDecode::Decoded(())))
    {
        ResetDecode::Decoded(())
    } else {
        ResetDecode::NoResetHere
    }
}

/// The bytes that the jobs which copy the stock files of one image copied, after `copied_before`
/// bytes of the images before, reported where their sum rises.
pub(crate) struct JobsProgress {
    copied_before: u64,
    by_job: RefCell<Vec<u64>>,
    shown: Cell<Option<u64>>,
    report: Box<dyn Fn(u64)>,
}

impl JobsProgress {
    pub(crate) fn new(copied_before: u64, report: impl Fn(u64) + 'static) -> Self {
        Self {
            copied_before,
            by_job: RefCell::default(),
            shown: Cell::default(),
            report: Box::new(report),
        }
    }

    /// The progress of the stock files of `built`, `total` bytes in all, reported to the page.
    pub(crate) fn reported_to(
        storage: &Storage,
        built: &PartitionName,
        copied_before: u64,
        total: u64,
    ) -> Self {
        let (page, partition) = (storage.clone(), built.clone());
        Self::new(copied_before, move |done| {
            page.report(&Progress::ReadingStockFiles(StockFilesCopied {
                partition: partition.clone(),
                done,
                total,
            }));
        })
    }

    /// Counts the bytes of `jobs` jobs from none, in place of the jobs counted before.
    fn start_jobs(&self, jobs: usize) {
        *self.by_job.borrow_mut() = vec![0; jobs];
    }

    /// Shows the bytes copied before the jobs of this image, before any of them starts.
    fn show_copied_before(&self) {
        self.show(self.copied_before);
    }

    /// Counts `done` bytes copied by the job `job` so far.
    fn job_copied(&self, job: usize, done: u64) {
        let sum = {
            let mut by_job = self.by_job.borrow_mut();
            by_job[job] = done;
            self.copied_before + by_job.iter().sum::<u64>()
        };
        self.show(sum);
    }

    /// Reports `copied` bytes where they are more than the bytes shown so far.
    fn show(&self, copied: u64) {
        if self.shown.get().is_none_or(|shown| copied > shown) {
            self.shown.set(Some(copied));
            (self.report)(copied);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future;
    use std::task::Poll;

    use byte_io::to_len;
    use futures_util::FutureExt;
    use sha256::Sha256Digest;

    use super::*;

    /// Four runs of 1000 decoded bytes each, packed in 100 bytes each, over an image that fills
    /// them.
    fn four_runs() -> WalkedStarts {
        let position =
            |run: u64| serde_json::json!({ "packed": run * 100, "unpacked": run * 1000 });
        serde_json::from_value(serde_json::json!({
            "partition": "vendor",
            "image": { "start": 0, "end": 4000 },
            "positions": (0..4).map(position).collect::<Vec<_>>(),
            "end": position(4),
        }))
        .unwrap()
    }

    fn stock_file(path: &str, span: Option<(u64, u64)>) -> StockFile {
        StockFile {
            partition: "vendor".parse().unwrap(),
            path: path.parse().unwrap(),
            sha256: Sha256Digest::of(path.as_bytes()),
            size: to_len(path.len()),
            to: path.to_owned(),
            offset: 0,
            span: span.map(|(start, end)| StockSpan::new(0, start, end).unwrap()),
        }
    }

    /// One file in each run, listed against the order of their paths.
    fn files_in_four_runs(last_span: Option<(u64, u64)>) -> Vec<StockFile> {
        vec![
            stock_file("d", Some((100, 200))),
            stock_file("c", Some((1100, 1200))),
            stock_file("b", Some((2100, 2200))),
            stock_file("a", last_span),
        ]
    }

    fn paths(jobs: &[Vec<StockFile>]) -> Vec<Vec<&str>> {
        jobs.iter()
            .map(|files| files.iter().map(|file| file.path.as_str()).collect())
            .collect()
    }

    fn two() -> NonZeroUsize {
        NonZeroUsize::new(2).unwrap()
    }

    #[test]
    fn files_that_all_list_their_spans_copy_in_jobs_over_neighbouring_runs_each_file_once() {
        let files = files_in_four_runs(Some((3100, 3200)));
        let listed: Vec<&StockFile> = files.iter().collect();

        let jobs = file_jobs(&listed, Some(&four_runs()), two());

        assert_eq!(paths(&jobs), [["d", "c"], ["b", "a"]]);
    }

    #[test]
    fn files_of_a_release_without_spans_copy_in_one_job_in_the_order_of_their_paths() {
        let files = files_in_four_runs(None);
        let listed: Vec<&StockFile> = files.iter().collect();

        for walked in [Some(four_runs()), None] {
            let jobs = file_jobs(&listed, walked.as_ref(), two());

            assert_eq!(paths(&jobs), [["a", "b", "c", "d"]]);
        }
    }

    #[test]
    fn files_of_an_image_without_runs_copy_in_one_job_in_the_order_of_their_paths() {
        let files = files_in_four_runs(Some((3100, 3200)));
        let listed: Vec<&StockFile> = files.iter().collect();

        let jobs = file_jobs(&listed, None, two());

        assert_eq!(paths(&jobs), [["a", "b", "c", "d"]]);
    }

    #[test]
    fn every_job_starts_before_the_first_one_ends() {
        let files = files_in_four_runs(Some((3100, 3200)));
        let listed: Vec<&StockFile> = files.iter().collect();
        let jobs = file_jobs(&listed, Some(&four_runs()), NonZeroUsize::new(4).unwrap());
        let started = &Cell::new(0);
        let count = jobs.len();

        let copied = copy_at_once(jobs, |_, files| {
            started.set(started.get() + 1);
            future::poll_fn(move |_| {
                if started.get() == count {
                    Poll::Ready(Ok(files.clone()))
                } else {
                    Poll::Pending
                }
            })
        })
        .now_or_never()
        .expect("a job waits only for the others to start")
        .unwrap();

        assert_eq!(paths(&copied), [["d"], ["c"], ["b"], ["a"]]);
    }

    #[test]
    fn a_start_from_which_one_of_several_jobs_finds_no_reset_is_no_reset() {
        let decoded = [ResetDecode::Decoded(()), ResetDecode::NoResetHere];

        assert!(matches!(
            every_job_decoded(&decoded),
            ResetDecode::NoResetHere
        ));
        assert!(matches!(
            every_job_decoded(&decoded[..1]),
            ResetDecode::Decoded(())
        ));
    }

    #[test]
    fn the_progress_of_an_image_is_the_sum_of_its_jobs_and_only_rises() {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let shown = Rc::clone(&reports);
        let progress = JobsProgress::new(100, move |done| shown.borrow_mut().push(done));

        progress.start_jobs(2);
        progress.job_copied(0, 0);
        progress.job_copied(1, 30);
        progress.job_copied(0, 20);
        progress.start_jobs(2);
        progress.job_copied(1, 40);
        progress.job_copied(0, 60);

        assert_eq!(*reports.borrow(), [100, 130, 150, 200]);
    }

    #[test]
    fn the_bytes_copied_before_an_image_show_before_its_jobs_start() {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let shown = Rc::clone(&reports);
        let progress = JobsProgress::new(100, move |done| shown.borrow_mut().push(done));

        progress.show_copied_before();
        progress.start_jobs(1);
        progress.job_copied(0, 0);
        progress.show_copied_before();

        assert_eq!(*reports.borrow(), [100]);
    }
}
