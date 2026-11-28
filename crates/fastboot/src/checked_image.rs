// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use byte_io::ByteSource;
use sparse_image::{ImageBlocks, SparseImageError, read_sparse_file};

/// An image that the install read before it writes the image to a partition.
pub(crate) struct CheckedImage {
    image: Rc<dyn ByteSource>,
    layout: ImageLayout,
}

enum ImageLayout {
    Raw,
    Sparse {
        blocks: ImageBlocks,
        contents_len: u64,
    },
}

/// The downloads that send an image to a partition, each one flashed after it arrives.
pub(crate) struct ImageDownloads {
    downloads: Vec<Rc<dyn ByteSource>>,
    written_len: u64,
}

impl CheckedImage {
    pub(crate) fn read(image: Rc<dyn ByteSource>) -> Result<Self, SparseImageError> {
        let layout = match read_sparse_file(&*image)? {
            Some(file) => ImageLayout::Sparse {
                contents_len: file.contents_len(),
                blocks: ImageBlocks::of_sparse(Rc::clone(&image), &file),
            },
            None => ImageLayout::Raw,
        };
        Ok(Self { image, layout })
    }

    pub(crate) fn len(&self) -> u64 {
        self.image.len()
    }

    /// The image whole when it fits one download of `max_download` bytes, otherwise split into
    /// sparse images that do. `None` when a download of `max_download` bytes is too short for one
    /// block of the image.
    ///
    /// # Errors
    ///
    /// Returns the [`SparseImageError`] of a sparse image of the split whose header cannot be read
    /// back.
    pub(crate) fn plan(
        &self,
        max_download: u32,
    ) -> Result<Option<ImageDownloads>, SparseImageError> {
        if self.image.len() <= u64::from(max_download) {
            let written_len = match &self.layout {
                ImageLayout::Raw => self.image.len(),
                ImageLayout::Sparse { contents_len, .. } => *contents_len,
            };
            return Ok(Some(ImageDownloads {
                downloads: vec![Rc::clone(&self.image)],
                written_len,
            }));
        }
        let Some(parts) = (match &self.layout {
            ImageLayout::Raw => ImageBlocks::of_raw(Rc::clone(&self.image))
                .and_then(|blocks| blocks.split(max_download)),
            ImageLayout::Sparse { blocks, .. } => blocks.split(max_download),
        }) else {
            return Ok(None);
        };
        // `ImageBlocks::split` gives every sparse image the block count of the whole image.
        let written_len = match parts.first() {
            Some(first) => read_sparse_file(first)?.map_or(first.len(), |file| file.contents_len()),
            None => 0,
        };
        Ok(Some(ImageDownloads {
            downloads: parts
                .into_iter()
                .map(|part| -> Rc<dyn ByteSource> { Rc::new(part) })
                .collect(),
            written_len,
        }))
    }
}

impl ImageDownloads {
    pub(crate) fn bodies(&self) -> &[Rc<dyn ByteSource>] {
        &self.downloads
    }

    pub(crate) fn sent_len(&self) -> u64 {
        self.downloads.iter().map(|download| download.len()).sum()
    }

    /// The bytes that the downloads write to the partition.
    pub(crate) fn written_len(&self) -> u64 {
        self.written_len
    }
}

#[cfg(test)]
mod tests {
    use byte_io::{MemorySource, to_len};
    use sparse_image::{BLOCK_LEN, min_split_len};

    use super::*;
    use crate::test_images::{blocks_len, filled_blocks, sparse_image};

    fn checked(bytes: Vec<u8>) -> CheckedImage {
        CheckedImage::read(Rc::new(MemorySource::new(bytes))).unwrap()
    }

    fn planned(image: &CheckedImage, max_download: u32) -> ImageDownloads {
        image.plan(max_download).unwrap().unwrap()
    }

    fn whole_download(downloads: &ImageDownloads) -> bool {
        matches!(downloads.bodies(), [body] if body.len() == downloads.sent_len())
    }

    #[test]
    fn a_raw_image_sent_whole_writes_its_own_length_to_the_partition() {
        let image = checked(vec![1; 100]);
        assert!(matches!(image.layout, ImageLayout::Raw));
        assert_eq!(planned(&image, 100).written_len(), 100);
    }

    #[test]
    fn a_raw_image_split_into_sparse_images_writes_whole_blocks_to_the_partition() {
        let image = checked(vec![1; usize::try_from(blocks_len(2)).unwrap() + 100]);
        let max_download = u32::try_from(min_split_len(BLOCK_LEN)).unwrap();
        assert_eq!(planned(&image, max_download).written_len(), blocks_len(3));
    }

    #[test]
    fn a_sparse_image_writes_the_blocks_it_describes_to_the_partition() {
        let image = checked(sparse_image(2, 8));
        for max_download in [u32::MAX, u32::try_from(min_split_len(BLOCK_LEN)).unwrap()] {
            assert_eq!(planned(&image, max_download).written_len(), blocks_len(10));
        }
    }

    #[test]
    fn an_image_that_fits_one_download_goes_out_whole() {
        for bytes in [vec![1; 100], sparse_image(2, 8)] {
            let len = to_len(bytes.len());
            let downloads = planned(&checked(bytes), u32::try_from(len).unwrap());
            assert!(whole_download(&downloads));
            assert_eq!(downloads.sent_len(), len);
        }
    }

    #[test]
    fn a_longer_raw_image_goes_out_as_sparse_images() {
        let raw = checked(filled_blocks(3, 1));
        let max_download = u32::try_from(min_split_len(BLOCK_LEN)).unwrap();
        assert_eq!(planned(&raw, max_download).bodies().len(), 3);
    }

    #[test]
    fn a_download_too_short_for_one_block_has_no_plan() {
        let max_download = u32::try_from(min_split_len(BLOCK_LEN) - 1).unwrap();
        assert!(
            checked(sparse_image(2, 8))
                .plan(max_download)
                .unwrap()
                .is_none()
        );
    }
}
