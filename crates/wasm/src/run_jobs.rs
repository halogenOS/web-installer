// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

//! The jobs that copy the stock files of an image from a solid LZMA2 block at the same time. Each
//! reset of the dictionary starts a run that decodes without the bytes before it, so a job decodes
//! only the runs that hold the bytes of its files. Neighbouring runs with listed files merge into
//! jobs whose decodes are as equal as the borders of the runs allow, and a run without a listed
//! file belongs to no job.

use std::num::NonZeroUsize;
use std::ops::Range;

/// A place in the LZMA2 stream of a block: its offset in the archive and in the decoded block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StreamPlace {
    pub(crate) packed: u64,
    pub(crate) unpacked: u64,
}

/// The bytes of an image that the copy of a stock file reads, from its first byte, the inode and
/// index of the file, to its last data byte, as offsets in the image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StockFileSpan {
    pub(crate) first: u64,
    pub(crate) last: u64,
}

/// The runs of the block of an image, from the last reset at or before the image to its end.
pub(crate) struct ImageRuns {
    /// The offset of the image in the decoded block.
    image_start: u64,
    /// The start of each run, then the end of the last one.
    borders: Vec<StreamPlace>,
}

/// A job of [`ImageRuns::plan_jobs`].
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct RunJob<'f, F> {
    /// The run whose reset the job decodes from first.
    pub(crate) first_run: usize,
    /// The files that the job copies, in the order of their spans in the image.
    pub(crate) files: Vec<&'f F>,
    /// The packed bytes that the job decodes, from the reset of each run it reads to the last
    /// byte it reads there.
    pub(crate) packed: u64,
}

/// A file of a plan with the bytes of the decoded block that its copy reads.
struct PlannedFile<'f, F> {
    file: &'f F,
    read: Range<u64>,
}

impl ImageRuns {
    /// The runs that start at `starts` and end at `end`, for the image at `image` in the decoded
    /// block. `None` where the starts do not ascend or the runs do not cover the image.
    pub(crate) fn new(
        image: Range<u64>,
        starts: Vec<StreamPlace>,
        end: StreamPlace,
    ) -> Option<Self> {
        let mut borders = starts;
        borders.push(end);
        let ascending = borders
            .windows(2)
            .all(|pair| pair[0].packed < pair[1].packed && pair[0].unpacked < pair[1].unpacked);
        let covered =
            borders.len() > 1 && borders[0].unpacked <= image.start && image.end <= end.unpacked;
        (ascending && covered).then_some(Self {
            image_start: image.start,
            borders,
        })
    }

    /// Splits the copies of `files`, whose spans `span_of` gives, into up to `jobs` jobs, each of
    /// the files whose last byte lies in neighbouring runs, so that the largest decode of a job is
    /// as small as the borders of the runs allow. A span counts as read from its first byte to its
    /// last, so a span that starts in an earlier run counts that run from there to its end.
    pub(crate) fn plan_jobs<'f, F>(
        &self,
        files: &'f [F],
        span_of: impl Fn(&F) -> StockFileSpan,
        jobs: NonZeroUsize,
    ) -> Vec<RunJob<'f, F>> {
        let by_run = self.files_by_last_run(files, span_of);
        let decodes = self.decodes_of_neighbours(&by_run);
        split_evenly(&decodes, jobs)
            .into_iter()
            .map(|listed| {
                let mut planned: Vec<&PlannedFile<'f, F>> =
                    by_run[listed.clone()].iter().flatten().collect();
                planned.sort_by_key(|file| (file.read.start, file.read.end));
                RunJob {
                    first_run: self.run_of(planned[0].read.start),
                    files: planned.iter().map(|file| file.file).collect(),
                    packed: decodes[listed.start][listed.end - 1 - listed.start],
                }
            })
            .collect()
    }

    /// The files of each run that holds the last byte of a file, in the order of the runs.
    fn files_by_last_run<'f, F>(
        &self,
        files: &'f [F],
        span_of: impl Fn(&F) -> StockFileSpan,
    ) -> Vec<Vec<PlannedFile<'f, F>>> {
        let mut by_run: Vec<Vec<PlannedFile<'f, F>>> =
            (0..self.run_count()).map(|_| Vec::new()).collect();
        for file in files {
            let span = span_of(file);
            let read = self.image_start + span.first..self.image_start + span.last + 1;
            by_run[self.run_of(read.end - 1)].push(PlannedFile { file, read });
        }
        by_run.retain(|files| !files.is_empty());
        by_run
    }

    /// The packed bytes that a job decodes for the files of each stretch of neighbouring entries
    /// of `by_run`: `decodes[first][len - 1]` for the `len` entries from `first` on.
    fn decodes_of_neighbours<F>(&self, by_run: &[Vec<PlannedFile<'_, F>>]) -> Vec<Vec<u64>> {
        (0..by_run.len())
            .map(|first| {
                let mut reached: Vec<Option<u64>> = vec![None; self.run_count()];
                by_run[first..]
                    .iter()
                    .map(|files| {
                        for file in files {
                            self.reach(&mut reached, &file.read);
                        }
                        self.packed_decode(&reached)
                    })
                    .collect()
            })
            .collect()
    }

    /// Extends the end of the decode of each run in `reached` to the bytes of `read` in it.
    fn reach(&self, reached: &mut [Option<u64>], read: &Range<u64>) {
        let runs = self.run_of(read.start)..=self.run_of(read.end - 1);
        for (run, reach) in runs.clone().zip(&mut reached[runs.clone()]) {
            let end = if run == *runs.end() {
                read.end
            } else {
                self.borders[run + 1].unpacked
            };
            *reach = (*reach).max(Some(end));
        }
    }

    /// The packed bytes of the decode of each run from its reset up to its end in `reached`.
    fn packed_decode(&self, reached: &[Option<u64>]) -> u64 {
        reached
            .iter()
            .enumerate()
            .filter_map(|(run, end)| Some(self.packed_until(run, (*end)?)))
            .sum()
    }

    /// The packed bytes that `run` decodes from its reset up to the offset `end` in the decoded
    /// block, taken as spread evenly over the run.
    fn packed_until(&self, run: usize, end: u64) -> u64 {
        let (start, next) = (self.borders[run], self.borders[run + 1]);
        let packed_len = u128::from(next.packed - start.packed);
        let unpacked_len = u128::from(next.unpacked - start.unpacked);
        let share = packed_len * u128::from(end - start.unpacked) / unpacked_len;
        u64::try_from(share).expect("a part of a run is no longer than the run")
    }

    fn run_count(&self) -> usize {
        self.borders.len() - 1
    }

    /// The run that holds the offset `unpacked` of the decoded block.
    fn run_of(&self, unpacked: u64) -> usize {
        let after = self
            .borders
            .partition_point(|border| border.unpacked <= unpacked);
        after.saturating_sub(1).min(self.run_count() - 1)
    }
}

/// The split of the entries that `decodes` gives the decodes of, as in
/// [`ImageRuns::decodes_of_neighbours`], into `jobs` stretches of neighbours or one for each entry
/// where there are fewer, whose largest decode is the smallest of all such splits.
fn split_evenly(decodes: &[Vec<u64>], jobs: NonZeroUsize) -> Vec<Range<usize>> {
    let entries = decodes.len();
    let jobs = jobs.get().min(entries);
    // largest[j][end]: the smallest largest decode of `j` stretches over the first `end` entries,
    // with the start of the last stretch.
    let mut largest: Vec<Vec<Option<(u64, usize)>>> = vec![vec![None; entries + 1]; jobs + 1];
    largest[0][0] = Some((0, 0));
    for j in 1..=jobs {
        for end in j..=entries {
            largest[j][end] = (j - 1..end)
                .filter_map(|start| {
                    let (before, _) = largest[j - 1][start]?;
                    Some((before.max(decodes[start][end - 1 - start]), start))
                })
                .min_by_key(|&(decode, _)| decode);
        }
    }
    let mut stretches = Vec::with_capacity(jobs);
    let mut end = entries;
    for j in (1..=jobs).rev() {
        let (_, start) =
            largest[j][end].expect("every entry up to `end` splits into `j` stretches");
        stretches.push(start..end);
        end = start;
    }
    stretches.reverse();
    stretches
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;
    const RUN: u64 = 256 << 20;

    /// The packed megabytes of each run of the vendor image of the Pong logical archive, a solid
    /// LZMA2 block with a reset every 256 MiB, from the native probe of 2026-11-28.
    const PONG_VENDOR_RUNS: [u64; 11] = [235, 268, 267, 219, 156, 118, 177, 132, 215, 179, 20];

    /// Runs of 256 MiB each that pack to `packed_mb` megabytes each, over an image that fills them.
    fn runs_of(packed_mb: &[u64]) -> ImageRuns {
        let mut end = StreamPlace {
            packed: 0,
            unpacked: 0,
        };
        let starts = packed_mb
            .iter()
            .map(|len| {
                let start = end;
                end = StreamPlace {
                    packed: start.packed + len * MB,
                    unpacked: start.unpacked + RUN,
                };
                start
            })
            .collect();
        ImageRuns::new(0..end.unpacked, starts, end).unwrap()
    }

    /// The span of a file that reads the image from `first` up to `end`.
    fn span(first: u64, end: u64) -> StockFileSpan {
        StockFileSpan {
            first,
            last: end - 1,
        }
    }

    fn plan<'f>(
        runs: &ImageRuns,
        files: &'f [StockFileSpan],
        jobs: usize,
    ) -> Vec<RunJob<'f, StockFileSpan>> {
        runs.plan_jobs(files, |file| *file, NonZeroUsize::new(jobs).unwrap())
    }

    /// The runs that hold the last bytes of the files of each job.
    fn runs_of_jobs(runs: &ImageRuns, jobs: &[RunJob<'_, StockFileSpan>]) -> Vec<Vec<usize>> {
        jobs.iter()
            .map(|job| {
                let mut held: Vec<usize> = job
                    .files
                    .iter()
                    .map(|file| runs.run_of(file.last))
                    .collect();
                held.dedup();
                held
            })
            .collect()
    }

    /// The vendor read of the draft: files in the first half of run 0 and through runs 3 to 9,
    /// none in runs 1, 2 and 10.
    fn pong_vendor_files() -> Vec<StockFileSpan> {
        let mut files = vec![span(0, RUN / 2)];
        files.extend((3..10).map(|run| span(run * RUN, (run + 1) * RUN)));
        files
    }

    #[test]
    fn neighbouring_runs_merge_into_the_jobs_whose_largest_decode_is_smallest() {
        let runs = runs_of(&PONG_VENDOR_RUNS);
        let files = pong_vendor_files();

        let jobs = plan(&runs, &files, 4);

        // Run 0 decodes to its middle, 117.5 MB, the other listed runs decode whole. Of the splits
        // of [117.5, 219, 156, 118, 177, 132, 215, 179] into four neighbouring stretches, the one
        // whose largest sum is smallest is {0, 3} 336.5, {4, 5} 274, {6, 7} 309, {8, 9} 394.
        assert_eq!(
            runs_of_jobs(&runs, &jobs),
            [vec![0, 3], vec![4, 5], vec![6, 7], vec![8, 9]]
        );
        let packed: Vec<u64> = jobs.iter().map(|job| job.packed).collect();
        assert_eq!(packed, [336_500_000, 274 * MB, 309 * MB, 394 * MB]);
    }

    #[test]
    fn runs_without_a_listed_file_belong_to_no_job() {
        let runs = runs_of(&PONG_VENDOR_RUNS);
        let files = pong_vendor_files();

        let jobs = plan(&runs, &files, 8);

        assert_eq!(
            runs_of_jobs(&runs, &jobs),
            [[0], [3], [4], [5], [6], [7], [8], [9]]
        );
        let decoded: u64 = jobs.iter().map(|job| job.packed).sum();
        assert_eq!(
            decoded,
            117_500_000 + (219 + 156 + 118 + 177 + 132 + 215 + 179) * MB
        );
    }

    #[test]
    fn a_job_starts_at_the_reset_before_the_inode_of_its_first_file_and_counts_that_run() {
        let runs = runs_of(&PONG_VENDOR_RUNS);
        let inode_in_run_3 = span(3 * RUN + RUN / 2, 4 * RUN + RUN / 4);
        let files = [span(0, RUN), inode_in_run_3];

        let jobs = plan(&runs, &files, 2);

        assert_eq!(jobs[1].first_run, 3);
        assert_eq!(jobs[1].packed, 219 * MB + 39 * MB);
    }

    #[test]
    fn a_job_lists_its_files_in_the_order_of_their_spans() {
        let runs = runs_of(&[10, 10]);
        let files = [
            span(RUN + 50, RUN + 60),
            span(20, 30),
            span(RUN + 10, RUN + 20),
        ];

        let jobs = plan(&runs, &files, 1);

        assert_eq!(jobs[0].files, [&files[1], &files[2], &files[0]]);
        assert_eq!(jobs[0].first_run, 0);
    }

    #[test]
    fn more_jobs_than_runs_with_files_give_one_job_for_each_such_run() {
        let runs = runs_of(&[10, 10, 10]);
        let files = [span(0, 10), span(2 * RUN, 2 * RUN + 10)];

        assert_eq!(plan(&runs, &files, 5).len(), 2);
        assert!(plan(&runs, &[], 5).is_empty());
    }

    #[test]
    fn runs_that_do_not_ascend_or_do_not_cover_the_image_are_refused() {
        let place = |packed, unpacked| StreamPlace { packed, unpacked };

        assert!(ImageRuns::new(0..10, vec![place(0, 0), place(5, 5)], place(9, 10)).is_some());
        assert!(ImageRuns::new(0..10, vec![place(0, 0), place(5, 5)], place(4, 10)).is_none());
        assert!(ImageRuns::new(2..10, vec![place(0, 3)], place(9, 10)).is_none());
        assert!(ImageRuns::new(0..11, vec![place(0, 0)], place(9, 10)).is_none());
        assert!(ImageRuns::new(0..10, Vec::new(), place(9, 10)).is_none());
    }
}
