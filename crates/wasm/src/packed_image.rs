// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::io;

use byte_io::{ByteSource, SourceCursor, SourceError, clamp_len, to_len};
use image_archive::{ArchiveError, ImageArchive, ImageReader};

pub(crate) struct PackedImage {
    len: u64,
    reader: RefCell<ImageReader<SourceCursor>>,
}

impl PackedImage {
    pub(crate) fn of(
        archive: &ImageArchive,
        partition: &str,
        reader: ImageReader<SourceCursor>,
    ) -> Result<Self, ArchiveError> {
        Ok(Self {
            len: archive.image_len(partition)?,
            reader: RefCell::new(reader),
        })
    }
}

impl ByteSource for PackedImage {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        let len = to_len(buf.len());
        self.ensure_range(offset, len)?;
        self.reader
            .borrow_mut()
            .read_at(offset, buf)
            .map_err(|error| match error {
                ArchiveError::Read(source) => SourceError::Io(source),
                error => SourceError::Decode {
                    range: offset..offset + len,
                    source: io::Error::other(error),
                },
            })
    }

    fn read_up_to(&self, offset: u64, len: u64) -> Result<Vec<u8>, SourceError> {
        self.ensure_range(offset, len)?;
        let mut bytes = vec![0; clamp_len(len, usize::MAX)];
        self.read_at(offset, &mut bytes)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Cursor, Write};
    use std::rc::Rc;

    use byte_io::MemorySource;
    use fs_read::testing::bytes::{put, to_u32};
    use fs_read::testing::erofs_compressed::{
        self, CompressedImage, FILE_NAME, Head, IndexKind, Stored,
    };
    use fs_read::testing::erofs_image::{
        DirEntry, FileType, INODE_SLOT, Inode, Superblock, directory_block,
    };
    use futures_util::FutureExt;
    use release::StockSpan;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};
    use sha256::Sha256Digest;
    use stock_package::PackageError;

    use super::*;
    use crate::image_archive_files::copy_partition_files;
    use crate::release_files_failure::ReleaseFilesError;
    use crate::stock_file_sink::StockFileSink;
    use crate::stock_files::StockFile;
    use crate::stored_files::{StoreFile, StoredName};

    const SYSTEM_LEN: usize = 300_000;
    const VENDOR_LEN: usize = 200_000;
    const BLOCK: usize = 4096;

    fn image_bytes(seed: u8, len: usize) -> Vec<u8> {
        (0..len)
            .map(|n| u8::try_from(n % 251).unwrap() ^ seed)
            .collect()
    }

    fn packed_vendor(vendor: &[u8]) -> PackedImage {
        let system = image_bytes(1, SYSTEM_LEN);
        let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
        let _entries = writer
            .push_archive_entries(
                vec![
                    ArchiveEntry::new_file("system.img"),
                    ArchiveEntry::new_file("vendor.img"),
                ],
                vec![SourceReader::new(&system[..]), SourceReader::new(vendor)],
            )
            .unwrap();
        let bytes: Rc<dyn ByteSource> =
            Rc::new(MemorySource::new(writer.finish().unwrap().into_inner()));
        let parts = || vec![SourceCursor::new(Rc::clone(&bytes))];
        let archive = ImageArchive::open(parts()).unwrap();
        PackedImage::of(
            &archive,
            "vendor",
            archive.image_reader(parts(), "vendor").unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn reads_the_bytes_of_an_image_in_any_order() {
        let vendor = image_bytes(2, VENDOR_LEN);
        let image = packed_vendor(&vendor);
        for (offset, len) in [(150_000, 4096), (10, 512), (VENDOR_LEN - 20, 20), (0, 1)] {
            let start = u64::try_from(offset).unwrap();
            assert_eq!(
                image.read_up_to(start, to_len(len)).unwrap(),
                vendor[offset..offset + len],
                "{len} bytes from {offset}"
            );
        }
    }

    #[test]
    fn refuses_a_read_past_the_end_of_the_image() {
        let image = packed_vendor(&image_bytes(2, VENDOR_LEN));
        let mut buf = [0; 10];
        assert!(matches!(
            image.read_at(image.len() - 5, &mut buf),
            Err(SourceError::PastEnd { .. })
        ));
    }

    fn erofs_image(content: &[u8]) -> Vec<u8> {
        let mut image = CompressedImage::new(to_len(content.len()), IndexKind::Full);
        for (n, block) in content.chunks(BLOCK).enumerate() {
            image.extents.push(erofs_compressed::Extent {
                start: to_len(n * BLOCK),
                head: Head::Plain,
                stored: n,
            });
            image.stored.push(Stored::plain(block.to_vec(), 1));
        }
        image.build()
    }

    struct StoreSink<'s> {
        store: &'s RefCell<Vec<u8>>,
        at: usize,
    }

    impl Write for StoreSink<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.store.borrow_mut()[self.at..self.at + bytes.len()].copy_from_slice(bytes);
            self.at += bytes.len();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl StockFileSink for StoreSink<'_> {
        fn write_out_held_bytes(self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn copies_a_stock_file_from_the_packed_image_to_its_place_in_the_store() {
        let content = image_bytes(3, 3 * BLOCK + 100);
        let vendor = erofs_image(&content);
        let offset = BLOCK;
        let stock_files = [StockFile {
            partition: "vendor".parse().unwrap(),
            path: FILE_NAME.parse().unwrap(),
            sha256: Sha256Digest::of(&content),
            size: to_len(content.len()),
            to: StoredName::SharedStore(StoreFile::First).to_string(),
            offset: to_len(offset),
            span: None,
        }];
        let store = RefCell::new(vec![0; offset + content.len() + BLOCK]);
        let reports = RefCell::new(Vec::new());

        let _copied: u64 = copy_partition_files(
            packed_vendor(&vendor),
            &"vendor".parse().unwrap(),
            &stock_files.iter().collect::<Vec<_>>(),
            async |_, at| {
                Ok(StoreSink {
                    store: &store,
                    at: usize::try_from(at).unwrap(),
                })
            },
            &|done| reports.borrow_mut().push(done),
        )
        .now_or_never()
        .unwrap()
        .unwrap();

        let store = store.into_inner();
        assert_eq!(store[offset..offset + content.len()], content);
        assert!(store[..offset].iter().all(|&byte| byte == 0));
        assert!(
            store[offset + content.len()..]
                .iter()
                .all(|&byte| byte == 0)
        );
        assert_eq!(*reports.borrow(), [to_len(content.len())]);
    }

    const META_BLOCK: usize = 1;
    const ROOT_DIR_BLOCK: usize = 2;
    const ROOT_NID: usize = 1;

    struct PlainFile<'f> {
        name: &'f str,
        block: usize,
        content: &'f [u8],
    }

    /// The node id of the `n`th file of [`erofs_of_plain_files`].
    fn nid_of(n: usize) -> usize {
        ROOT_NID + 1 + n
    }

    fn erofs_of_plain_files(files: &[PlainFile<'_>]) -> Vec<u8> {
        let blocks = 1 + files.iter().map(|file| file.block).max().unwrap();
        let inode_at = |nid: usize| META_BLOCK * BLOCK + nid * INODE_SLOT;
        let mut image = vec![0; blocks * BLOCK];
        Superblock {
            root_nid: u16::try_from(ROOT_NID).unwrap(),
            inodes: to_len(files.len() + 1),
            blocks,
            meta_block: META_BLOCK,
            ..Superblock::default()
        }
        .write(&mut image);
        let directory_entry = |name, nid, file_type| DirEntry {
            name,
            nid: to_len(nid),
            file_type,
        };
        let mut entries = vec![
            directory_entry(".", ROOT_NID, FileType::Directory),
            directory_entry("..", ROOT_NID, FileType::Directory),
        ];
        for (n, file) in files.iter().enumerate() {
            entries.push(directory_entry(file.name, nid_of(n), FileType::Regular));
        }
        let directory = directory_block(&entries);
        put(&mut image, ROOT_DIR_BLOCK * BLOCK, &directory);
        Inode {
            mode: 0o040_755,
            nlink: 2,
            size: to_len(directory.len()),
            raw_blkaddr: to_u32(ROOT_DIR_BLOCK),
            ino: to_u32(ROOT_NID),
            ..Inode::default()
        }
        .write(&mut image, inode_at(ROOT_NID));
        for (n, file) in files.iter().enumerate() {
            Inode {
                mode: 0o100_644,
                nlink: 1,
                size: to_len(file.content.len()),
                raw_blkaddr: to_u32(file.block),
                ino: to_u32(nid_of(n)),
                ..Inode::default()
            }
            .write(&mut image, inode_at(nid_of(n)));
            put(&mut image, file.block * BLOCK, file.content);
        }
        image
    }

    /// The vendor image of [`two_plain_files`], which stores the second file before the first.
    fn two_plain_files() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let (first, second) = (image_bytes(4, 1000), image_bytes(5, 2000));
        let vendor = erofs_of_plain_files(&[
            PlainFile {
                name: "a-stored-after",
                block: 5,
                content: &first,
            },
            PlainFile {
                name: "b-stored-before",
                block: 3,
                content: &second,
            },
        ]);
        (vendor, first, second)
    }

    fn stock_file(path: &str, content: &[u8], offset: usize, inode: Option<usize>) -> StockFile {
        StockFile {
            partition: "vendor".parse().unwrap(),
            path: path.parse().unwrap(),
            sha256: Sha256Digest::of(content),
            size: to_len(content.len()),
            to: format!("{path} at {offset}"),
            offset: to_len(offset),
            span: inode.map(|inode| StockSpan::new(to_len(inode), 0, 0).unwrap()),
        }
    }

    /// Copies `stock_files` from `vendor` into a store of `len` bytes, and returns the result of
    /// the copy, the store and the stored files written to, in order.
    fn copy_into_store(
        vendor: &[u8],
        stock_files: &[StockFile],
        len: usize,
    ) -> (Result<u64, ReleaseFilesError>, Vec<u8>, Vec<String>) {
        let store = RefCell::new(vec![0; len]);
        let copied_to = RefCell::new(Vec::new());
        let copied = copy_partition_files(
            packed_vendor(vendor),
            &"vendor".parse().unwrap(),
            &stock_files.iter().collect::<Vec<_>>(),
            async |to: &str, at| {
                copied_to.borrow_mut().push(to.to_owned());
                Ok(StoreSink {
                    store: &store,
                    at: usize::try_from(at).unwrap(),
                })
            },
            &|_| {},
        )
        .now_or_never()
        .unwrap();
        (copied, store.into_inner(), copied_to.into_inner())
    }

    #[test]
    fn copies_the_stock_files_of_a_partition_in_the_order_of_their_paths() {
        let (vendor, first, second) = two_plain_files();
        let stock_files = [
            stock_file("b-stored-before", &second, first.len(), None),
            stock_file("a-stored-after", &first, 0, None),
        ];

        let (copied, store, copied_to) =
            copy_into_store(&vendor, &stock_files, first.len() + second.len());

        assert_eq!(copied.unwrap(), to_len(first.len() + second.len()));
        let in_path_order = [&stock_files[1], &stock_files[0]].map(|file| file.to.clone());
        assert_eq!(copied_to, in_path_order);
        assert_eq!(store, [first, second].concat());
    }

    #[test]
    fn a_stock_file_whose_span_the_release_lists_is_opened_by_its_inode_not_its_path() {
        let (vendor, _, second) = two_plain_files();
        let stock_files = [stock_file("no/such/path", &second, 0, Some(nid_of(1)))];

        let (copied, store, _) = copy_into_store(&vendor, &stock_files, second.len());

        assert_eq!(copied.unwrap(), to_len(second.len()));
        assert_eq!(store, second);
    }

    #[test]
    fn a_listed_inode_that_is_no_regular_file_misses_the_file_of_the_listed_path() {
        let (vendor, _, second) = two_plain_files();
        let stock_files = [stock_file("b-stored-before", &second, 0, Some(ROOT_NID))];

        let (copied, _, copied_to) = copy_into_store(&vendor, &stock_files, second.len());

        assert!(
            matches!(
                &copied,
                Err(ReleaseFilesError::StockImageFile(error)) if matches!(
                    &**error,
                    PackageError::FileMissing { path, .. } if path == "b-stored-before"
                )
            ),
            "{copied:?}"
        );
        assert!(copied_to.is_empty());
    }
}
