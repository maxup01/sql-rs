use super::*;
use test_utils::TestDir;

// =============================================================================
// Helpers
// =============================================================================

fn read_all(file: &File) -> Vec<u8> {
    let mut buf = vec![0u8; file.metadata().unwrap().len() as usize];
    file.read_exact_at(&mut buf, 0).unwrap();
    buf
}

// =============================================================================
// PageBuf
// =============================================================================

// Segment files are opened with O_DIRECT, which rejects buffers that are not aligned on
// strict filesystems such as ext4 or xfs. tmpfs and btrfs accept them anyway, so the
// other tests would pass with unaligned buffers too

#[test]
fn page_buf_is_aligned_for_direct_io() {
    assert_eq!(std::mem::align_of::<PageBuf>(), DIRECT_IO_ALIGNMENT);
    assert_eq!(DIRECT_IO_ALIGNMENT, 4096);
}

#[test]
fn page_buf_is_exactly_one_page() {
    assert_eq!(std::mem::size_of::<PageBuf>(), PAGE_SIZE);
}

#[test]
fn page_size_is_multiple_of_direct_io_alignment() {
    // Page offsets in a segment are multiples of PAGE_SIZE, so they are aligned too
    assert_eq!(PAGE_SIZE % DIRECT_IO_ALIGNMENT, 0);
    assert_eq!(SEGMENT_SIZE % DIRECT_IO_ALIGNMENT, 0);
}

#[test]
fn page_bufs_on_stack_are_aligned() {
    let first = PageBuf([0; PAGE_SIZE]);
    let second = PageBuf([0; PAGE_SIZE]);

    assert_eq!(first.0.as_ptr() as usize % DIRECT_IO_ALIGNMENT, 0);
    assert_eq!(second.0.as_ptr() as usize % DIRECT_IO_ALIGNMENT, 0);
}

#[test]
fn zero_page_is_aligned_and_zeroed() {
    assert_eq!(ZERO_PAGE.0.as_ptr() as usize % DIRECT_IO_ALIGNMENT, 0);
    assert!(ZERO_PAGE.iter().all(|&b| b == 0));
}

#[test]
fn page_buf_derefs_to_its_bytes() {
    let mut buf = PageBuf([0; PAGE_SIZE]);

    buf[7] = 0xAB;

    assert_eq!(buf.0[7], 0xAB);
    assert_eq!(buf.len(), PAGE_SIZE);
}

// =============================================================================
// DiskManager::open
// =============================================================================

#[test]
fn open_fails_when_directory_does_not_exist() {
    let dir = TestDir::new("open_missing_directory");
    let missing = dir.path().join("missing");

    let error = DiskManager::open(&missing).err();

    assert!(matches!(error, Some(StorageError::TableDirectoryNotFound(path)) if path == missing));
}

#[test]
fn open_fails_when_root_is_a_file() {
    let dir = TestDir::new("open_root_is_file");
    dir.create_file("not_a_directory");

    let error = DiskManager::open(dir.path().join("not_a_directory")).err();

    assert!(matches!(error, Some(StorageError::Io(_))));
}

#[test]
fn open_empty_directory_has_no_pages() {
    let dir = TestDir::new("open_empty");

    let manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 0);
}

#[test]
fn open_counts_pages_of_segment() {
    let dir = TestDir::new("open_counts_pages");
    dir.create_file("rel_1.0")
        .set_len(3 * PAGE_SIZE as u64)
        .unwrap();

    let manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 3);
}

#[test]
fn open_ignores_partial_page() {
    // A partial page is left by a torn allocation and is never handed out
    let dir = TestDir::new("open_partial_page");
    dir.create_file("rel_1.0")
        .set_len(2 * PAGE_SIZE as u64 + 100)
        .unwrap();

    let manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 2);
}

#[test]
fn open_sums_pages_across_segments() {
    // set_len creates sparse files, so a full 1GB segment takes no real space
    let dir = TestDir::new("open_sums_segments");
    dir.create_file("rel_1.0")
        .set_len(SEGMENT_SIZE as u64)
        .unwrap();
    dir.create_file("rel_1.1")
        .set_len(2 * PAGE_SIZE as u64)
        .unwrap();

    let manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(
        manager.number_of_pages(RelationId(1)),
        PAGES_PER_SEGMENT as u64 + 2
    );
}

#[test]
fn open_counts_relations_separately() {
    let dir = TestDir::new("open_separate_relations");
    dir.create_file("rel_1.0")
        .set_len(PAGE_SIZE as u64)
        .unwrap();
    dir.create_file("rel_2.0")
        .set_len(4 * PAGE_SIZE as u64)
        .unwrap();

    let manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 1);
    assert_eq!(manager.number_of_pages(RelationId(2)), 4);
    assert_eq!(manager.number_of_pages(RelationId(3)), 0);
}

#[test]
fn open_ignores_files_that_are_not_segments() {
    let dir = TestDir::new("open_ignores_other_files");
    dir.create_file("LOCK").set_len(PAGE_SIZE as u64).unwrap();
    dir.create_file("rel_1.0.tmp")
        .set_len(PAGE_SIZE as u64)
        .unwrap();
    dir.create_file("rel_abc.0")
        .set_len(PAGE_SIZE as u64)
        .unwrap();

    let manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 0);
}

#[test]
fn open_ignores_directories_named_like_segments() {
    let dir = TestDir::new("open_ignores_directories");
    std::fs::create_dir(dir.path().join("rel_1.0")).unwrap();

    let manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 0);
}

#[test]
fn open_makes_existing_pages_readable() {
    let dir = TestDir::new("open_existing_readable");
    let file = dir.create_file("rel_1.0");
    file.write_all_at(&[0x11; PAGE_SIZE], 0).unwrap();
    file.write_all_at(&[0x22; PAGE_SIZE], PAGE_SIZE as u64)
        .unwrap();
    drop(file);

    let manager = DiskManager::open(dir.path()).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    manager
        .read_page(RelationId(1), PageId(1), &mut buf)
        .unwrap();
    assert!(buf.iter().all(|&b| b == 0x22));
}

#[test]
fn open_sees_pages_allocated_before_reopen() {
    let dir = TestDir::new("open_after_allocate");

    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_page(RelationId(1)).unwrap();
    manager.allocate_extent(RelationId(1), 4).unwrap();
    drop(manager);

    let manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 5);
}

// =============================================================================
// DiskManager::read_page
// =============================================================================

#[test]
fn read_page_reads_zeroed_allocated_page() {
    let dir = TestDir::new("read_page_zeroed");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    let page = manager.allocate_page(RelationId(1)).unwrap();

    let mut buf = PageBuf([0xFF; PAGE_SIZE]);
    manager.read_page(RelationId(1), page, &mut buf).unwrap();

    assert!(buf.iter().all(|&b| b == 0));
}

#[test]
fn read_page_reads_the_given_page() {
    let dir = TestDir::new("read_page_given_page");
    let file = dir.create_file("rel_1.0");
    for (i, byte) in [0x11u8, 0x22, 0x33].into_iter().enumerate() {
        file.write_all_at(&[byte; PAGE_SIZE], (i * PAGE_SIZE) as u64)
            .unwrap();
    }
    drop(file);
    let manager = DiskManager::open(dir.path()).unwrap();

    for (page, byte) in [(0, 0x11u8), (1, 0x22), (2, 0x33)] {
        let mut buf = PageBuf([0u8; PAGE_SIZE]);
        manager
            .read_page(RelationId(1), PageId(page), &mut buf)
            .unwrap();
        assert!(
            buf.iter().all(|&b| b == byte),
            "page {page} has wrong content"
        );
    }
}

#[test]
fn read_page_reads_whole_page_exactly() {
    // A pattern instead of one byte, so a shifted offset would show up
    let dir = TestDir::new("read_page_exact");
    let mut data = [0u8; 2 * PAGE_SIZE];
    for (i, byte) in data.iter_mut().enumerate() {
        *byte = (i % 251) as u8;
    }
    dir.create_file("rel_1.0").write_all_at(&data, 0).unwrap();
    let manager = DiskManager::open(dir.path()).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    manager
        .read_page(RelationId(1), PageId(1), &mut buf)
        .unwrap();

    assert_eq!(buf[..], data[PAGE_SIZE..]);
}

#[test]
fn read_page_reads_from_the_right_segment() {
    let dir = TestDir::new("read_page_right_segment");
    dir.create_file("rel_1.0")
        .set_len(SEGMENT_SIZE as u64)
        .unwrap();
    dir.create_file("rel_1.1")
        .write_all_at(&[0xAB; PAGE_SIZE], 0)
        .unwrap();
    let manager = DiskManager::open(dir.path()).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    manager
        .read_page(RelationId(1), PageId(PAGES_PER_SEGMENT as u64), &mut buf)
        .unwrap();

    assert!(buf.iter().all(|&b| b == 0xAB));
}

#[test]
fn read_page_keeps_relations_apart() {
    let dir = TestDir::new("read_page_relations_apart");
    dir.create_file("rel_1.0")
        .write_all_at(&[0x01; PAGE_SIZE], 0)
        .unwrap();
    dir.create_file("rel_2.0")
        .write_all_at(&[0x02; PAGE_SIZE], 0)
        .unwrap();
    let manager = DiskManager::open(dir.path()).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    manager
        .read_page(RelationId(2), PageId(0), &mut buf)
        .unwrap();

    assert!(buf.iter().all(|&b| b == 0x02));
}

#[test]
fn read_page_rejects_page_past_the_end() {
    let dir = TestDir::new("read_page_past_end");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_extent(RelationId(1), 2).unwrap();

    let mut buf = PageBuf([0xFF; PAGE_SIZE]);
    let error = manager.read_page(RelationId(1), PageId(2), &mut buf).err();

    assert!(matches!(
        error,
        Some(StorageError::PageNotFound {
            rel_id: RelationId(1),
            page: PageId(2)
        })
    ));
    assert!(buf.iter().all(|&b| b == 0xFF), "buffer was changed");
}

#[test]
fn read_page_rejects_relation_without_pages() {
    let dir = TestDir::new("read_page_no_pages");
    let manager = DiskManager::open(dir.path()).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    let error = manager.read_page(RelationId(1), PageId(0), &mut buf).err();

    assert!(matches!(
        error,
        Some(StorageError::PageNotFound {
            rel_id: RelationId(1),
            page: PageId(0)
        })
    ));
}

#[test]
fn read_page_rejects_partial_page() {
    // open does not count the partial page, so it cannot be read
    let dir = TestDir::new("read_page_partial");
    dir.create_file("rel_1.0")
        .set_len(PAGE_SIZE as u64 + 100)
        .unwrap();
    let manager = DiskManager::open(dir.path()).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    let error = manager.read_page(RelationId(1), PageId(1), &mut buf).err();

    assert!(matches!(error, Some(StorageError::PageNotFound { .. })));
}

#[test]
fn read_page_rejects_page_of_missing_segment_file() {
    // Only rel_1.1 exists, so open counts its pages but segment 0 has no file
    let dir = TestDir::new("read_page_missing_segment");
    dir.create_file("rel_1.1")
        .set_len(2 * PAGE_SIZE as u64)
        .unwrap();
    let manager = DiskManager::open(dir.path()).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    let error = manager.read_page(RelationId(1), PageId(0), &mut buf).err();

    assert!(matches!(
        error,
        Some(StorageError::PageNotFound {
            rel_id: RelationId(1),
            page: PageId(0)
        })
    ));
}

// =============================================================================
// DiskManager::write_page
// =============================================================================

#[test]
fn write_page_can_be_read_back() {
    let dir = TestDir::new("write_page_read_back");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    let page = manager.allocate_page(RelationId(1)).unwrap();

    let mut data = PageBuf([0u8; PAGE_SIZE]);
    for (i, byte) in data.iter_mut().enumerate() {
        *byte = (i % 251) as u8;
    }
    manager.write_page(RelationId(1), page, &data).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    manager.read_page(RelationId(1), page, &mut buf).unwrap();
    assert_eq!(buf.0, data.0);
}

#[test]
fn write_page_writes_only_the_given_page() {
    let dir = TestDir::new("write_page_only_given");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_extent(RelationId(1), 3).unwrap();

    manager
        .write_page(RelationId(1), PageId(1), &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();

    let content = std::fs::read(dir.path().join("rel_1.0")).unwrap();
    assert_eq!(content.len(), 3 * PAGE_SIZE);
    assert!(content[..PAGE_SIZE].iter().all(|&b| b == 0));
    assert!(content[PAGE_SIZE..2 * PAGE_SIZE].iter().all(|&b| b == 0xAB));
    assert!(content[2 * PAGE_SIZE..].iter().all(|&b| b == 0));
}

#[test]
fn write_page_overwrites_previous_content() {
    let dir = TestDir::new("write_page_overwrites");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    let page = manager.allocate_page(RelationId(1)).unwrap();

    manager
        .write_page(RelationId(1), page, &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();
    manager
        .write_page(RelationId(1), page, &PageBuf([0xCD; PAGE_SIZE]))
        .unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    manager.read_page(RelationId(1), page, &mut buf).unwrap();
    assert!(buf.iter().all(|&b| b == 0xCD));
}

#[test]
fn write_page_writes_pages_found_by_open() {
    let dir = TestDir::new("write_page_found_by_open");
    dir.create_file("rel_1.0")
        .set_len(2 * PAGE_SIZE as u64)
        .unwrap();
    let mut manager = DiskManager::open(dir.path()).unwrap();

    manager
        .write_page(RelationId(1), PageId(1), &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();

    let content = std::fs::read(dir.path().join("rel_1.0")).unwrap();
    assert!(content[PAGE_SIZE..].iter().all(|&b| b == 0xAB));
}

#[test]
fn write_page_writes_to_the_right_segment() {
    let dir = TestDir::new("write_page_right_segment");
    dir.create_file("rel_1.0")
        .set_len(SEGMENT_SIZE as u64)
        .unwrap();
    let mut manager = DiskManager::open(dir.path()).unwrap();
    let page = manager.allocate_page(RelationId(1)).unwrap();

    manager
        .write_page(RelationId(1), page, &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();

    // The first page of rel_1.1, so it is at offset 0 of that file
    let content = std::fs::read(dir.path().join("rel_1.1")).unwrap();
    assert_eq!(content.len(), PAGE_SIZE);
    assert!(content.iter().all(|&b| b == 0xAB));

    let mut last_of_first = PageBuf([0xFF; PAGE_SIZE]);
    manager
        .read_page(
            RelationId(1),
            PageId(PAGES_PER_SEGMENT as u64 - 1),
            &mut last_of_first,
        )
        .unwrap();
    assert!(last_of_first.iter().all(|&b| b == 0));
}

#[test]
fn write_page_persists_after_reopen() {
    let dir = TestDir::new("write_page_reopen");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    let page = manager.allocate_page(RelationId(1)).unwrap();
    manager
        .write_page(RelationId(1), page, &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();
    manager.sync().unwrap();
    drop(manager);

    let manager = DiskManager::open(dir.path()).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    manager.read_page(RelationId(1), page, &mut buf).unwrap();
    assert!(buf.iter().all(|&b| b == 0xAB));
}

#[test]
fn write_page_rejects_page_past_the_end() {
    let dir = TestDir::new("write_page_past_end");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_extent(RelationId(1), 2).unwrap();

    let error = manager
        .write_page(RelationId(1), PageId(2), &PageBuf([0xAB; PAGE_SIZE]))
        .err();

    assert!(matches!(
        error,
        Some(StorageError::PageNotFound {
            rel_id: RelationId(1),
            page: PageId(2)
        })
    ));
    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.0")).unwrap().len(),
        2 * PAGE_SIZE as u64
    );
    assert_eq!(manager.number_of_pages(RelationId(1)), 2);
}

#[test]
fn write_page_rejects_relation_without_pages() {
    let dir = TestDir::new("write_page_no_pages");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let error = manager
        .write_page(RelationId(1), PageId(0), &PageBuf([0xAB; PAGE_SIZE]))
        .err();

    assert!(matches!(
        error,
        Some(StorageError::PageNotFound {
            rel_id: RelationId(1),
            page: PageId(0)
        })
    ));
    assert!(!dir.path().join("rel_1.0").exists());
    assert!(manager.files.is_empty());
}

#[test]
fn write_page_marks_segment_unsynced() {
    let dir = TestDir::new("write_page_unsynced");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    let page = manager.allocate_page(RelationId(1)).unwrap();
    manager.sync().unwrap();

    manager
        .write_page(RelationId(1), page, &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();

    assert!(manager.unsynced.contains(&(RelationId(1), 0)));
}

#[test]
fn write_page_rejected_does_not_mark_unsynced() {
    let dir = TestDir::new("write_page_rejected_unsynced");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let _ = manager.write_page(RelationId(1), PageId(0), &PageBuf([0xAB; PAGE_SIZE]));

    assert!(manager.unsynced.is_empty());
}

// =============================================================================
// DiskManager::allocate_page
// =============================================================================

#[test]
fn allocate_page_returns_consecutive_page_ids() {
    let dir = TestDir::new("allocate_page_consecutive");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    for expected in 0..3 {
        assert_eq!(
            manager.allocate_page(RelationId(1)).unwrap(),
            PageId(expected)
        );
    }
}

#[test]
fn allocate_page_starts_at_zero_for_each_relation() {
    let dir = TestDir::new("allocate_page_per_relation");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_extent(RelationId(1), 3).unwrap();

    assert_eq!(manager.allocate_page(RelationId(2)).unwrap(), PageId(0));
}

#[test]
fn allocate_page_creates_segment_file() {
    let dir = TestDir::new("allocate_page_creates_file");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    manager.allocate_page(RelationId(1)).unwrap();

    let metadata = std::fs::metadata(dir.path().join("rel_1.0")).unwrap();
    assert_eq!(metadata.len(), PAGE_SIZE as u64);
}

#[test]
fn allocate_page_returns_zeroed_page() {
    let dir = TestDir::new("allocate_page_zeroed");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let page = manager.allocate_page(RelationId(1)).unwrap();

    let mut buf = PageBuf([0xFF; PAGE_SIZE]);
    manager.read_page(RelationId(1), page, &mut buf).unwrap();
    assert!(buf.iter().all(|&b| b == 0));
}

#[test]
fn allocate_page_returns_writable_page() {
    let dir = TestDir::new("allocate_page_writable");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let page = manager.allocate_page(RelationId(1)).unwrap();
    manager
        .write_page(RelationId(1), page, &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    manager.read_page(RelationId(1), page, &mut buf).unwrap();
    assert!(buf.iter().all(|&b| b == 0xAB));
}

#[test]
fn allocate_page_continues_after_existing_pages() {
    let dir = TestDir::new("allocate_page_after_existing");
    let file = dir.create_file("rel_1.0");
    file.write_all_at(&[0xAB; 2 * PAGE_SIZE], 0).unwrap();
    drop(file);
    let mut manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.allocate_page(RelationId(1)).unwrap(), PageId(2));

    let content = std::fs::read(dir.path().join("rel_1.0")).unwrap();
    assert_eq!(content.len(), 3 * PAGE_SIZE);
    assert!(content[..2 * PAGE_SIZE].iter().all(|&b| b == 0xAB));
    assert!(content[2 * PAGE_SIZE..].iter().all(|&b| b == 0));
}

#[test]
fn allocate_page_overwrites_partial_page() {
    // The partial page is not counted by open, so the new page takes its place
    let dir = TestDir::new("allocate_page_partial_page");
    let file = dir.create_file("rel_1.0");
    file.write_all_at(&[0xAB; PAGE_SIZE + 100], 0).unwrap();
    drop(file);
    let mut manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.allocate_page(RelationId(1)).unwrap(), PageId(1));

    let content = std::fs::read(dir.path().join("rel_1.0")).unwrap();
    assert_eq!(content.len(), 2 * PAGE_SIZE);
    assert!(content[PAGE_SIZE..].iter().all(|&b| b == 0));
}

#[test]
fn allocate_page_moves_to_next_segment_when_full() {
    let dir = TestDir::new("allocate_page_next_segment");
    dir.create_file("rel_1.0")
        .set_len(SEGMENT_SIZE as u64)
        .unwrap();
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let page = manager.allocate_page(RelationId(1)).unwrap();

    assert_eq!(page, PageId(PAGES_PER_SEGMENT as u64));
    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.0")).unwrap().len(),
        SEGMENT_SIZE as u64
    );
    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.1")).unwrap().len(),
        PAGE_SIZE as u64
    );
}

#[test]
fn allocate_page_marks_segment_unsynced() {
    let dir = TestDir::new("allocate_page_unsynced");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    manager.allocate_page(RelationId(1)).unwrap();

    assert!(manager.unsynced.contains(&(RelationId(1), 0)));
}

#[test]
fn allocate_page_failure_changes_nothing() {
    // Without the root directory the segment file cannot be created
    let dir = TestDir::new("allocate_page_failure");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    std::fs::remove_dir_all(dir.path()).unwrap();

    let error = manager.allocate_page(RelationId(1)).err();

    assert!(matches!(error, Some(StorageError::Io(_))));
    assert!(manager.files.is_empty());
    assert!(manager.unsynced.is_empty());
    assert_eq!(manager.number_of_pages(RelationId(1)), 0);
}

#[test]
fn allocate_page_allocates_last_page_below_u64_max() {
    // The page count u64::MAX - 1 leaves room for exactly one page, PageId(u64::MAX - 1)
    let dir = TestDir::new("allocate_page_last_page");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.page_numbers.insert(RelationId(1), u64::MAX - 1);

    let page = manager.allocate_page(RelationId(1)).unwrap();

    assert_eq!(page, PageId(u64::MAX - 1));
    assert_eq!(manager.number_of_pages(RelationId(1)), u64::MAX);
}

#[test]
fn allocate_page_rejects_full_relation() {
    let dir = TestDir::new("allocate_page_full");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.page_numbers.insert(RelationId(1), u64::MAX);

    let error = manager.allocate_page(RelationId(1)).err();

    assert!(matches!(
        error,
        Some(StorageError::RelationFull(RelationId(1)))
    ));
    assert_eq!(manager.number_of_pages(RelationId(1)), u64::MAX);
    assert!(manager.files.is_empty());
    assert!(manager.unsynced.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

// =============================================================================
// DiskManager::can_allocate_extent
// =============================================================================

#[test]
fn can_allocate_extent_rejects_zero_pages() {
    let dir = TestDir::new("can_allocate_extent_zero");
    let manager = DiskManager::open(dir.path()).unwrap();

    assert!(!manager.can_allocate_extent(RelationId(1), 0));
}

#[test]
fn can_allocate_extent_accepts_one_page_up_to_a_segment() {
    let dir = TestDir::new("can_allocate_extent_valid");
    let manager = DiskManager::open(dir.path()).unwrap();

    assert!(manager.can_allocate_extent(RelationId(1), 1));
    assert!(manager.can_allocate_extent(RelationId(1), PAGES_PER_SEGMENT as u64));
}

#[test]
fn can_allocate_extent_rejects_more_than_a_segment() {
    let dir = TestDir::new("can_allocate_extent_too_large");
    let manager = DiskManager::open(dir.path()).unwrap();

    assert!(!manager.can_allocate_extent(RelationId(1), PAGES_PER_SEGMENT as u64 + 1));
    assert!(!manager.can_allocate_extent(RelationId(1), u64::MAX));
}

#[test]
fn can_allocate_extent_rejects_extent_overflowing_page_count() {
    let dir = TestDir::new("can_allocate_extent_overflow");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.page_numbers.insert(RelationId(1), u64::MAX - 1);

    // u64::MAX - 1 + 1 is still a valid page count, + 2 overflows
    assert!(manager.can_allocate_extent(RelationId(1), 1));
    assert!(!manager.can_allocate_extent(RelationId(1), 2));
}

#[test]
fn can_allocate_extent_does_not_allocate() {
    let dir = TestDir::new("can_allocate_extent_no_allocation");
    let manager = DiskManager::open(dir.path()).unwrap();

    assert!(manager.can_allocate_extent(RelationId(1), 4));

    assert_eq!(manager.number_of_pages(RelationId(1)), 0);
    assert!(manager.files.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

// =============================================================================
// DiskManager::allocate_extent
// =============================================================================

#[test]
fn allocate_extent_returns_first_page_of_extent() {
    let dir = TestDir::new("allocate_extent_first_page");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(
        manager.allocate_extent(RelationId(1), 3).unwrap(),
        PageId(0)
    );
    assert_eq!(
        manager.allocate_extent(RelationId(1), 2).unwrap(),
        PageId(3)
    );
    assert_eq!(manager.allocate_page(RelationId(1)).unwrap(), PageId(5));
}

#[test]
fn allocate_extent_starts_at_zero_for_each_relation() {
    let dir = TestDir::new("allocate_extent_per_relation");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_extent(RelationId(1), 3).unwrap();

    assert_eq!(
        manager.allocate_extent(RelationId(2), 2).unwrap(),
        PageId(0)
    );
}

#[test]
fn allocate_extent_writes_zeroed_pages() {
    let dir = TestDir::new("allocate_extent_zeroed");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let first = manager.allocate_extent(RelationId(1), 4).unwrap();

    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.0")).unwrap().len(),
        4 * PAGE_SIZE as u64
    );
    for page in first.0..first.0 + 4 {
        let mut buf = PageBuf([0xFF; PAGE_SIZE]);
        manager
            .read_page(RelationId(1), PageId(page), &mut buf)
            .unwrap();
        assert!(buf.iter().all(|&b| b == 0), "page {page} is not zeroed");
    }
}

#[test]
fn allocate_extent_of_one_page_acts_like_allocate_page() {
    let dir = TestDir::new("allocate_extent_one_page");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(
        manager.allocate_extent(RelationId(1), 1).unwrap(),
        PageId(0)
    );
    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.0")).unwrap().len(),
        PAGE_SIZE as u64
    );
}

#[test]
fn allocate_extent_continues_after_existing_pages() {
    let dir = TestDir::new("allocate_extent_after_existing");
    let file = dir.create_file("rel_1.0");
    file.write_all_at(&[0xAB; 2 * PAGE_SIZE], 0).unwrap();
    drop(file);
    let mut manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(
        manager.allocate_extent(RelationId(1), 3).unwrap(),
        PageId(2)
    );

    let content = std::fs::read(dir.path().join("rel_1.0")).unwrap();
    assert_eq!(content.len(), 5 * PAGE_SIZE);
    assert!(content[..2 * PAGE_SIZE].iter().all(|&b| b == 0xAB));
    assert!(content[2 * PAGE_SIZE..].iter().all(|&b| b == 0));
}

#[test]
fn allocate_extent_rejects_invalid_sizes() {
    let dir = TestDir::new("allocate_extent_invalid_sizes");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    let too_big = PAGES_PER_SEGMENT as u64 + 1;

    let zero = manager.allocate_extent(RelationId(1), 0).err();
    let over = manager.allocate_extent(RelationId(1), too_big).err();

    assert!(matches!(zero, Some(StorageError::InvalidExtentSize(0))));
    assert!(matches!(over, Some(StorageError::InvalidExtentSize(n)) if n == too_big));
    assert!(!dir.path().join("rel_1.0").exists());
    assert!(manager.files.is_empty());
    assert!(manager.unsynced.is_empty());
}

#[test]
fn allocate_extent_splits_across_segments() {
    // Two pages are left in the sparse first segment, the other three go to rel_1.1
    let dir = TestDir::new("allocate_extent_split");
    dir.create_file("rel_1.0")
        .set_len(SEGMENT_SIZE as u64 - 2 * PAGE_SIZE as u64)
        .unwrap();
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let first = manager.allocate_extent(RelationId(1), 5).unwrap();

    assert_eq!(first, PageId(PAGES_PER_SEGMENT as u64 - 2));
    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.0")).unwrap().len(),
        SEGMENT_SIZE as u64
    );
    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.1")).unwrap().len(),
        3 * PAGE_SIZE as u64
    );
    assert_eq!(
        manager.number_of_pages(RelationId(1)),
        PAGES_PER_SEGMENT as u64 + 3
    );
}

#[test]
fn allocate_extent_starts_new_segment_when_full() {
    let dir = TestDir::new("allocate_extent_new_segment");
    dir.create_file("rel_1.0")
        .set_len(SEGMENT_SIZE as u64)
        .unwrap();
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let first = manager.allocate_extent(RelationId(1), 3).unwrap();

    assert_eq!(first, PageId(PAGES_PER_SEGMENT as u64));
    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.0")).unwrap().len(),
        SEGMENT_SIZE as u64
    );
    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.1")).unwrap().len(),
        3 * PAGE_SIZE as u64
    );
}

#[test]
fn allocate_extent_marks_every_touched_segment_unsynced() {
    let dir = TestDir::new("allocate_extent_unsynced");
    dir.create_file("rel_1.0")
        .set_len(SEGMENT_SIZE as u64 - PAGE_SIZE as u64)
        .unwrap();
    let mut manager = DiskManager::open(dir.path()).unwrap();

    manager.allocate_extent(RelationId(1), 2).unwrap();

    assert_eq!(manager.unsynced.len(), 2);
    assert!(manager.unsynced.contains(&(RelationId(1), 0)));
    assert!(manager.unsynced.contains(&(RelationId(1), 1)));
}

#[test]
fn allocate_extent_rolls_back_earlier_segment_when_next_fails() {
    // The first part fits in rel_1.0, but rel_1.1 is a directory, so it cannot be opened
    let dir = TestDir::new("allocate_extent_rollback");
    let start = SEGMENT_SIZE as u64 - 2 * PAGE_SIZE as u64;
    dir.create_file("rel_1.0").set_len(start).unwrap();
    std::fs::create_dir(dir.path().join("rel_1.1")).unwrap();
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let error = manager.allocate_extent(RelationId(1), 5).err();

    assert!(matches!(error, Some(StorageError::Io(_))));
    assert_eq!(
        std::fs::metadata(dir.path().join("rel_1.0")).unwrap().len(),
        start
    );
    assert_eq!(
        manager.number_of_pages(RelationId(1)),
        PAGES_PER_SEGMENT as u64 - 2
    );
    assert!(manager.unsynced.is_empty());
}

#[test]
fn allocate_extent_failure_changes_nothing() {
    // Without the root directory the segment file cannot be created
    let dir = TestDir::new("allocate_extent_failure");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    std::fs::remove_dir_all(dir.path()).unwrap();

    let error = manager.allocate_extent(RelationId(1), 3).err();

    assert!(matches!(error, Some(StorageError::Io(_))));
    assert!(manager.files.is_empty());
    assert!(manager.unsynced.is_empty());
    assert_eq!(manager.number_of_pages(RelationId(1)), 0);
}

#[test]
fn allocate_extent_fills_relation_up_to_u64_max() {
    let dir = TestDir::new("allocate_extent_up_to_max");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.page_numbers.insert(RelationId(1), u64::MAX - 3);

    let first = manager.allocate_extent(RelationId(1), 3).unwrap();

    assert_eq!(first, PageId(u64::MAX - 3));
    assert_eq!(manager.number_of_pages(RelationId(1)), u64::MAX);
}

#[test]
fn allocate_extent_rejects_extent_past_u64_max() {
    // One page would still fit, but the extent is all or nothing
    let dir = TestDir::new("allocate_extent_past_max");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.page_numbers.insert(RelationId(1), u64::MAX - 1);

    let error = manager.allocate_extent(RelationId(1), 2).err();

    assert!(matches!(
        error,
        Some(StorageError::RelationFull(RelationId(1)))
    ));
    assert_eq!(manager.number_of_pages(RelationId(1)), u64::MAX - 1);
    assert!(manager.files.is_empty());
    assert!(manager.unsynced.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

// =============================================================================
// DiskManager::sync
// =============================================================================

#[test]
fn sync_with_nothing_unsynced_is_ok() {
    let dir = TestDir::new("sync_nothing");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    assert!(manager.unsynced.is_empty());
    manager.sync().unwrap();
    manager.sync().unwrap();
}

#[test]
fn sync_does_not_mark_segments_found_by_open() {
    // Files found by open were already on disk, so there is nothing to sync
    let dir = TestDir::new("sync_open");
    dir.create_file("rel_1.0")
        .set_len(2 * PAGE_SIZE as u64)
        .unwrap();

    let manager = DiskManager::open(dir.path()).unwrap();

    assert!(manager.unsynced.is_empty());
}

#[test]
fn sync_clears_unsynced_segments() {
    let dir = TestDir::new("sync_clears");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    let page = manager.allocate_page(RelationId(1)).unwrap();
    manager
        .write_page(RelationId(1), page, &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();

    manager.sync().unwrap();

    assert!(manager.unsynced.is_empty());
}

#[test]
fn sync_clears_every_segment_and_relation() {
    let dir = TestDir::new("sync_clears_all");
    dir.create_file("rel_1.0")
        .set_len(SEGMENT_SIZE as u64 - PAGE_SIZE as u64)
        .unwrap();
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_extent(RelationId(1), 2).unwrap();
    manager.allocate_page(RelationId(2)).unwrap();
    assert_eq!(manager.unsynced.len(), 3);

    manager.sync().unwrap();

    assert!(manager.unsynced.is_empty());
}

#[test]
fn sync_keeps_files_open_and_usable() {
    let dir = TestDir::new("sync_keeps_files");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    let page = manager.allocate_page(RelationId(1)).unwrap();

    manager.sync().unwrap();

    assert_eq!(manager.files.len(), 1);
    manager
        .write_page(RelationId(1), page, &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();
    assert!(manager.unsynced.contains(&(RelationId(1), 0)));
}

#[test]
fn sync_keeps_written_data() {
    let dir = TestDir::new("sync_keeps_data");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_extent(RelationId(1), 2).unwrap();
    manager
        .write_page(RelationId(1), PageId(1), &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();

    manager.sync().unwrap();

    let content = std::fs::read(dir.path().join("rel_1.0")).unwrap();
    assert_eq!(content.len(), 2 * PAGE_SIZE);
    assert!(content[..PAGE_SIZE].iter().all(|&b| b == 0));
    assert!(content[PAGE_SIZE..].iter().all(|&b| b == 0xAB));
}

// =============================================================================
// DiskManager::number_of_pages
// =============================================================================

#[test]
fn number_of_pages_is_zero_for_unknown_relation() {
    let dir = TestDir::new("number_of_pages_unknown");
    let manager = DiskManager::open(dir.path()).unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 0);
    assert_eq!(manager.number_of_pages(RelationId(u32::MAX)), 0);
}

#[test]
fn number_of_pages_grows_with_allocate_page() {
    let dir = TestDir::new("number_of_pages_allocate_page");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    for expected in 1..=3 {
        manager.allocate_page(RelationId(1)).unwrap();
        assert_eq!(manager.number_of_pages(RelationId(1)), expected);
    }
}

#[test]
fn number_of_pages_grows_with_allocate_extent() {
    let dir = TestDir::new("number_of_pages_allocate_extent");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    manager.allocate_extent(RelationId(1), 4).unwrap();
    assert_eq!(manager.number_of_pages(RelationId(1)), 4);

    manager.allocate_page(RelationId(1)).unwrap();
    manager.allocate_extent(RelationId(1), 2).unwrap();
    assert_eq!(manager.number_of_pages(RelationId(1)), 7);
}

#[test]
fn number_of_pages_counts_pages_in_next_segment() {
    // A sparse full first segment, so the next page goes to rel_1.1
    let dir = TestDir::new("number_of_pages_next_segment");
    dir.create_file("rel_1.0")
        .set_len(SEGMENT_SIZE as u64)
        .unwrap();
    let mut manager = DiskManager::open(dir.path()).unwrap();

    manager.allocate_page(RelationId(1)).unwrap();

    assert_eq!(
        manager.number_of_pages(RelationId(1)),
        PAGES_PER_SEGMENT as u64 + 1
    );
    assert!(dir.path().join("rel_1.1").is_file());
}

#[test]
fn number_of_pages_is_separate_per_relation() {
    let dir = TestDir::new("number_of_pages_per_relation");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    manager.allocate_extent(RelationId(1), 3).unwrap();
    manager.allocate_page(RelationId(2)).unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 3);
    assert_eq!(manager.number_of_pages(RelationId(2)), 1);
    assert_eq!(manager.number_of_pages(RelationId(3)), 0);
}

#[test]
fn number_of_pages_does_not_change_on_write_page() {
    let dir = TestDir::new("number_of_pages_write_page");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_extent(RelationId(1), 2).unwrap();

    manager
        .write_page(RelationId(1), PageId(1), &PageBuf([0xAB; PAGE_SIZE]))
        .unwrap();

    assert_eq!(manager.number_of_pages(RelationId(1)), 2);
}

#[test]
fn number_of_pages_does_not_change_on_invalid_extent() {
    let dir = TestDir::new("number_of_pages_invalid_extent");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.allocate_page(RelationId(1)).unwrap();

    assert!(manager.allocate_extent(RelationId(1), 0).is_err());
    assert!(
        manager
            .allocate_extent(RelationId(1), PAGES_PER_SEGMENT as u64 + 1)
            .is_err()
    );

    assert_eq!(manager.number_of_pages(RelationId(1)), 1);
}

#[test]
fn number_of_pages_does_not_change_on_failed_allocation() {
    // Without the root directory the segment file cannot be created
    let dir = TestDir::new("number_of_pages_failed_allocation");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    std::fs::remove_dir_all(dir.path()).unwrap();

    assert!(manager.allocate_page(RelationId(1)).is_err());
    assert!(manager.allocate_extent(RelationId(1), 2).is_err());

    assert_eq!(manager.number_of_pages(RelationId(1)), 0);
}

// =============================================================================
// DiskManager::segment_file
// =============================================================================

#[test]
fn segment_file_creates_missing_file_when_asked() {
    let dir = TestDir::new("segment_file_creates");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let file = manager.segment_file(RelationId(1), 0, true).unwrap();

    assert_eq!(file.metadata().unwrap().len(), 0);
    assert!(dir.path().join("rel_1.0").is_file());
    assert!(manager.files.contains_key(&(RelationId(1), 0)));
}

#[test]
fn segment_file_fails_on_missing_file_without_create() {
    let dir = TestDir::new("segment_file_missing");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let error = manager.segment_file(RelationId(1), 0, false).err();

    assert!(matches!(error, Some(StorageError::Io(e)) if e.kind() == io::ErrorKind::NotFound));
    assert!(!dir.path().join("rel_1.0").exists());
    assert!(!manager.files.contains_key(&(RelationId(1), 0)));
}

#[test]
fn segment_file_opens_existing_file_without_create() {
    // The file appears after open, so it is not cached yet
    let dir = TestDir::new("segment_file_opens_existing");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    dir.create_file("rel_1.0")
        .write_all_at(&[0xAB; PAGE_SIZE], 0)
        .unwrap();

    manager.segment_file(RelationId(1), 0, false).unwrap();

    let content = std::fs::read(dir.path().join("rel_1.0")).unwrap();
    assert!(content.iter().all(|&b| b == 0xAB));
    assert!(manager.files.contains_key(&(RelationId(1), 0)));
}

#[test]
fn segment_file_does_not_truncate_existing_file() {
    let dir = TestDir::new("segment_file_no_truncate");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    dir.create_file("rel_1.0")
        .write_all_at(&[0xAB; PAGE_SIZE], 0)
        .unwrap();

    manager.segment_file(RelationId(1), 0, true).unwrap();

    let content = std::fs::read(dir.path().join("rel_1.0")).unwrap();
    assert_eq!(content.len(), PAGE_SIZE);
    assert!(content.iter().all(|&b| b == 0xAB));
}

#[test]
fn segment_file_returns_cached_handle() {
    let dir = TestDir::new("segment_file_cached");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    manager.segment_file(RelationId(1), 0, true).unwrap();

    // With the file gone from disk, only the cached handle can be returned
    std::fs::remove_file(dir.path().join("rel_1.0")).unwrap();

    assert!(manager.segment_file(RelationId(1), 0, false).is_ok());
    assert_eq!(manager.files.len(), 1);
}

#[test]
fn segment_file_returns_handles_opened_by_open() {
    let dir = TestDir::new("segment_file_from_open");
    dir.create_file("rel_1.0");
    let mut manager = DiskManager::open(dir.path()).unwrap();
    std::fs::remove_file(dir.path().join("rel_1.0")).unwrap();

    assert!(manager.segment_file(RelationId(1), 0, false).is_ok());
}

#[test]
fn segment_file_handle_is_readable_and_writable() {
    let dir = TestDir::new("segment_file_read_write");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    let file = manager.segment_file(RelationId(1), 0, true).unwrap();
    file.write_all_at(&PageBuf([0xCD; PAGE_SIZE]).0, 0).unwrap();

    let mut buf = PageBuf([0u8; PAGE_SIZE]);
    file.read_exact_at(&mut buf.0, 0).unwrap();
    assert!(buf.iter().all(|&b| b == 0xCD));
}

#[test]
fn segment_file_keeps_segments_and_relations_apart() {
    let dir = TestDir::new("segment_file_apart");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    manager
        .segment_file(RelationId(1), 0, true)
        .unwrap()
        .write_all_at(&PageBuf([0x01; PAGE_SIZE]).0, 0)
        .unwrap();
    manager
        .segment_file(RelationId(1), 1, true)
        .unwrap()
        .write_all_at(&PageBuf([0x02; PAGE_SIZE]).0, 0)
        .unwrap();
    manager
        .segment_file(RelationId(2), 0, true)
        .unwrap()
        .write_all_at(&PageBuf([0x03; PAGE_SIZE]).0, 0)
        .unwrap();

    assert_eq!(manager.files.len(), 3);
    for (name, byte) in [("rel_1.0", 0x01), ("rel_1.1", 0x02), ("rel_2.0", 0x03)] {
        let content = std::fs::read(dir.path().join(name)).unwrap();
        assert!(
            content.iter().all(|&b| b == byte),
            "{name} has wrong content"
        );
    }
}

#[test]
fn segment_file_does_not_change_page_count() {
    let dir = TestDir::new("segment_file_page_count");
    let mut manager = DiskManager::open(dir.path()).unwrap();

    manager
        .segment_file(RelationId(1), 0, true)
        .unwrap()
        .write_all_at(&PageBuf([0; PAGE_SIZE]).0, 0)
        .unwrap();

    // Only allocate_page and allocate_extent hand out pages
    assert_eq!(manager.number_of_pages(RelationId(1)), 0);
}

// =============================================================================
// zero_pages
// =============================================================================

#[test]
fn zero_pages_writes_one_page_to_empty_file() {
    let dir = TestDir::new("zero_pages_one_page");
    let file = dir.create_file("rel_1.0");

    zero_pages(&file, 0, 1).unwrap();

    let content = read_all(&file);
    assert_eq!(content.len(), PAGE_SIZE);
    assert!(content.iter().all(|&b| b == 0));
}

#[test]
fn zero_pages_writes_many_pages() {
    let dir = TestDir::new("zero_pages_many_pages");
    let file = dir.create_file("rel_1.0");

    zero_pages(&file, 0, 3).unwrap();

    let content = read_all(&file);
    assert_eq!(content.len(), 3 * PAGE_SIZE);
    assert!(content.iter().all(|&b| b == 0));
}

#[test]
fn zero_pages_with_zero_count_does_nothing() {
    let dir = TestDir::new("zero_pages_zero_count");
    let file = dir.create_file("rel_1.0");

    zero_pages(&file, 0, 0).unwrap();

    assert_eq!(file.metadata().unwrap().len(), 0);
}

#[test]
fn zero_pages_appends_without_touching_existing_pages() {
    let dir = TestDir::new("zero_pages_appends");
    let file = dir.create_file("rel_1.0");
    file.write_all_at(&[0xAB; PAGE_SIZE], 0).unwrap();

    zero_pages(&file, PAGE_SIZE as u64, 2).unwrap();

    let content = read_all(&file);
    assert_eq!(content.len(), 3 * PAGE_SIZE);
    assert!(content[..PAGE_SIZE].iter().all(|&b| b == 0xAB));
    assert!(content[PAGE_SIZE..].iter().all(|&b| b == 0));
}

#[test]
fn zero_pages_returns_error_and_keeps_length_when_write_fails() {
    let dir = TestDir::new("zero_pages_write_fails");
    let file = dir.create_file("rel_1.0");
    file.write_all_at(&[0xAB; PAGE_SIZE], 0).unwrap();

    // Writing through a read-only handle fails on the first page
    let read_only = File::open(dir.path().join("rel_1.0")).unwrap();

    assert!(zero_pages(&read_only, PAGE_SIZE as u64, 2).is_err());

    let content = read_all(&file);
    assert_eq!(content.len(), PAGE_SIZE);
    assert!(content.iter().all(|&b| b == 0xAB));
}

// =============================================================================
// segment_name
// =============================================================================

#[test]
fn formats_segment_name() {
    assert_eq!(segment_name(RelationId(17), 0), "rel_17.0");
    assert_eq!(segment_name(RelationId(3), 12), "rel_3.12");
}

#[test]
fn formats_zero_ids() {
    assert_eq!(segment_name(RelationId(0), 0), "rel_0.0");
}

#[test]
fn formats_largest_ids() {
    assert_eq!(
        segment_name(RelationId(u32::MAX), u64::MAX),
        "rel_4294967295.18446744073709551615"
    );
}

#[test]
fn formats_without_padding() {
    assert_eq!(segment_name(RelationId(7), 5), "rel_7.5");
    assert_eq!(segment_name(RelationId(100), 1000), "rel_100.1000");
}

#[test]
fn distinct_segments_have_distinct_names() {
    assert_ne!(
        segment_name(RelationId(1), 11),
        segment_name(RelationId(11), 1)
    );
    assert_ne!(
        segment_name(RelationId(17), 0),
        segment_name(RelationId(17), 1)
    );
    assert_ne!(
        segment_name(RelationId(17), 0),
        segment_name(RelationId(18), 0)
    );
}

// =============================================================================
// parse_segment_name
// =============================================================================

#[test]
fn parses_valid_segment_name() {
    assert_eq!(parse_segment_name("rel_17.0"), Some((RelationId(17), 0)));
    assert_eq!(parse_segment_name("rel_0.3"), Some((RelationId(0), 3)));
}

#[test]
fn parses_largest_ids() {
    let name = format!("rel_{}.{}", u32::MAX, u64::MAX);

    assert_eq!(
        parse_segment_name(&name),
        Some((RelationId(u32::MAX), u64::MAX))
    );
}

#[test]
fn parses_what_segment_name_produces() {
    let name = segment_name(RelationId(42), 7);

    assert_eq!(parse_segment_name(&name), Some((RelationId(42), 7)));
}

#[test]
fn rejects_missing_prefix() {
    assert_eq!(parse_segment_name("17.0"), None);
    assert_eq!(parse_segment_name("table_17.0"), None);
    assert_eq!(parse_segment_name("REL_17.0"), None);
}

#[test]
fn rejects_missing_dot() {
    assert_eq!(parse_segment_name("rel_17"), None);
    assert_eq!(parse_segment_name("rel_"), None);
}

#[test]
fn rejects_empty_parts() {
    assert_eq!(parse_segment_name("rel_.0"), None);
    assert_eq!(parse_segment_name("rel_17."), None);
    assert_eq!(parse_segment_name("rel_."), None);
}

#[test]
fn rejects_non_numeric_parts() {
    assert_eq!(parse_segment_name("rel_abc.0"), None);
    assert_eq!(parse_segment_name("rel_17.abc"), None);
    assert_eq!(parse_segment_name("rel_-1.0"), None);
    assert_eq!(parse_segment_name("rel_17.0 "), None);
}

#[test]
fn rejects_extra_suffix() {
    assert_eq!(parse_segment_name("rel_17.0.tmp"), None);
    assert_eq!(parse_segment_name("rel_17.0.1"), None);
}

#[test]
fn rejects_overflowing_ids() {
    let relation_overflow = format!("rel_{}.0", u32::MAX as u64 + 1);
    let segment_overflow = format!("rel_17.{}", u64::MAX as u128 + 1);

    assert_eq!(parse_segment_name(&relation_overflow), None);
    assert_eq!(parse_segment_name(&segment_overflow), None);
}
