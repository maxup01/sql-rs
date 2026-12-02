use super::*;
use crate::TransactionId;
use common::{PageId, RelationId};
use test_utils::TestDir;

// Checksums were computed with Python's zlib.crc32

// At 0..13: WALEntry { lsn 0, Commit(TransactionId(7)) }
const COMMIT_FRAME: [u8; 13] = [5, 0, 0, 0, 0xAF, 0x5A, 0x9E, 0x80, 6, 0, 1, 6, 7];

// At 13..33: WALEntry { lsn 13, Data { TransactionId(7), AllocateExtent { RelationId(1), PageId(0), 4 } } }
const EXTENT_FRAME: [u8; 20] = [
    12, 0, 0, 0, 0xD7, 0x18, 0x91, 0x63, 6, 13, 0, 6, 7, 2, 4, 1, 6, 0, 6, 4,
];

// At 33..46: WALEntry { lsn 33, Checkpoint { redo_from: 0 } }
const CHECKPOINT_FRAME: [u8; 13] = [5, 0, 0, 0, 0x0E, 0xB9, 0x32, 0x04, 6, 33, 2, 6, 0];

// A frame with a valid checksum whose payload [0xFF] is not a WALEntry
const UNDECODABLE_FRAME: [u8; 9] = [1, 0, 0, 0, 0x00, 0x00, 0x00, 0xFF, 0xFF];

// =============================================================================
// WALManager::open
// =============================================================================

#[test]
fn open_fails_when_directory_does_not_exist() {
    let dir = TestDir::new("open_missing_directory");
    let missing = dir.path().join("missing");

    let error = PageWALManager::open(&missing).err();

    assert!(matches!(error, Some(WALError::WALDirectoryNotFound(path)) if path == missing));
    assert!(!missing.exists());
}

#[test]
fn open_fails_when_root_is_a_file() {
    let dir = TestDir::new("open_root_is_file");
    std::fs::write(dir.path().join("not_a_directory"), []).unwrap();

    let error = PageWALManager::open(dir.path().join("not_a_directory")).err();

    assert!(matches!(error, Some(WALError::Io(_))));
}

#[test]
fn open_creates_first_wal_file_in_empty_directory() {
    let dir = TestDir::new("open_empty");

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.path_to_file, dir.path().join("wal_0000000000"));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        []
    );
    assert_eq!(manager.next_lsn, LogSequenceNumber(0));
    assert_eq!(manager.flushed_lsn, LogSequenceNumber(0));
}

#[test]
fn open_continues_after_last_valid_frame() {
    let dir = TestDir::new("open_valid_log");
    let log = [COMMIT_FRAME.as_slice(), &EXTENT_FRAME, &CHECKPOINT_FRAME].concat();
    std::fs::write(dir.path().join("wal_0000000000"), &log).unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.next_lsn, LogSequenceNumber(46));
    assert_eq!(manager.flushed_lsn, LogSequenceNumber(46));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        log
    );
}

#[test]
fn open_places_cursor_at_next_lsn() {
    // append writes at the cursor, so it must be where the next frame starts
    let dir = TestDir::new("open_cursor");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME].concat(),
    )
    .unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!((&manager.file).stream_position().unwrap(), 33);
}

#[test]
fn open_cuts_torn_last_frame() {
    // The checkpoint frame lost its last byte, as after a crash during the write
    let dir = TestDir::new("open_torn_tail");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [
            COMMIT_FRAME.as_slice(),
            &EXTENT_FRAME,
            &CHECKPOINT_FRAME[..12],
        ]
        .concat(),
    )
    .unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.next_lsn, LogSequenceNumber(33));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME].concat()
    );
}

#[test]
fn open_cuts_partial_header() {
    let dir = TestDir::new("open_partial_header");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME[..5]].concat(),
    )
    .unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.next_lsn, LogSequenceNumber(13));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        COMMIT_FRAME
    );
}

#[test]
fn open_cuts_zeroed_tail() {
    let dir = TestDir::new("open_zeroed_tail");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &[0; 64]].concat(),
    )
    .unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.next_lsn, LogSequenceNumber(13));
    assert_eq!(
        std::fs::metadata(dir.path().join("wal_0000000000"))
            .unwrap()
            .len(),
        13
    );
}

#[test]
fn open_cuts_everything_after_damaged_frame() {
    // The checkpoint frame is valid, but it comes after a damaged one, so it is cut too
    let dir = TestDir::new("open_damaged_frame");
    let mut damaged = EXTENT_FRAME;
    damaged[10] ^= 0x01;
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &damaged, &CHECKPOINT_FRAME].concat(),
    )
    .unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.next_lsn, LogSequenceNumber(13));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        COMMIT_FRAME
    );
}

#[test]
fn open_cuts_whole_file_when_first_frame_is_damaged() {
    let dir = TestDir::new("open_damaged_first_frame");
    let mut damaged = COMMIT_FRAME;
    damaged[0] = 0;
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [damaged.as_slice(), &EXTENT_FRAME].concat(),
    )
    .unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.next_lsn, LogSequenceNumber(0));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        []
    );
}

#[test]
fn open_keeps_undecodable_frame_with_valid_checksum() {
    // open only checks frames, decoding is left to the iterator
    let dir = TestDir::new("open_undecodable");
    let log = [COMMIT_FRAME.as_slice(), &UNDECODABLE_FRAME].concat();
    std::fs::write(dir.path().join("wal_0000000000"), &log).unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.next_lsn, LogSequenceNumber(22));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        log
    );
}

#[test]
fn open_twice_gives_the_same_state() {
    let dir = TestDir::new("open_twice");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME[..7]].concat(),
    )
    .unwrap();

    let first = PageWALManager::open(dir.path()).unwrap();
    let first_lsn = first.next_lsn;
    drop(first);
    let second = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(first_lsn, LogSequenceNumber(13));
    assert_eq!(second.next_lsn, first_lsn);
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        COMMIT_FRAME
    );
}

// =============================================================================
// WALManager::open choosing the WAL file
// =============================================================================

#[test]
fn open_uses_wal_file_with_greatest_number() {
    let dir = TestDir::new("open_newest_file");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME].concat(),
    )
    .unwrap();
    std::fs::write(dir.path().join("wal_0000000002"), COMMIT_FRAME).unwrap();
    std::fs::write(dir.path().join("wal_0000000001"), []).unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.path_to_file, dir.path().join("wal_0000000002"));
    assert_eq!(manager.next_lsn, LogSequenceNumber(13));
}

#[test]
fn open_compares_wal_file_numbers_not_names() {
    // Past 10 digits the padding no longer helps: "wal_9999999999" sorts after
    // "wal_10000000000" as text, but the second one is the newer file
    let dir = TestDir::new("open_numeric_order");
    std::fs::write(dir.path().join("wal_9999999999"), []).unwrap();
    std::fs::write(dir.path().join("wal_10000000000"), COMMIT_FRAME).unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.path_to_file, dir.path().join("wal_10000000000"));
    assert_eq!(manager.next_lsn, LogSequenceNumber(13));
}

#[test]
fn open_ignores_wal_files_with_non_padded_names() {
    // "wal_10", "wal_007" and "wal_+7" are not names WALManager writes, so they don't count
    let dir = TestDir::new("open_non_padded_names");
    std::fs::write(dir.path().join("wal_10"), COMMIT_FRAME).unwrap();
    std::fs::write(dir.path().join("wal_007"), COMMIT_FRAME).unwrap();
    std::fs::write(dir.path().join("wal_+7"), COMMIT_FRAME).unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.path_to_file, dir.path().join("wal_0000000000"));
    assert_eq!(manager.next_lsn, LogSequenceNumber(0));
    assert!(!dir.path().join("wal_0000000010").exists());
    assert_eq!(
        std::fs::read(dir.path().join("wal_10")).unwrap(),
        COMMIT_FRAME
    );
}

#[test]
fn open_ignores_files_that_are_not_wal_files() {
    let dir = TestDir::new("open_ignores_other_files");
    std::fs::write(dir.path().join("LOCK"), []).unwrap();
    std::fs::write(dir.path().join("wal_0000000005.tmp"), []).unwrap();
    std::fs::write(dir.path().join("wal_abc"), []).unwrap();
    std::fs::write(dir.path().join("rel_1.0"), []).unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.path_to_file, dir.path().join("wal_0000000000"));
    assert!(dir.path().join("wal_0000000000").is_file());
}

#[test]
fn open_ignores_directories_named_like_wal_files() {
    let dir = TestDir::new("open_ignores_directories");
    std::fs::create_dir(dir.path().join("wal_0000000005")).unwrap();

    let manager = PageWALManager::open(dir.path()).unwrap();

    assert_eq!(manager.path_to_file, dir.path().join("wal_0000000000"));
}

#[test]
fn open_does_not_touch_older_wal_files() {
    // Only the newest file is checked and cut, older ones are left as they are
    let dir = TestDir::new("open_older_files_untouched");
    let older = [COMMIT_FRAME.as_slice(), &EXTENT_FRAME[..7]].concat();
    std::fs::write(dir.path().join("wal_0000000000"), &older).unwrap();
    std::fs::write(dir.path().join("wal_0000000001"), COMMIT_FRAME).unwrap();

    PageWALManager::open(dir.path()).unwrap();

    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        older
    );
}

// =============================================================================
// WALManager::append
// =============================================================================

#[test]
fn append_writes_hand_written_frames() {
    // The frames append writes must match the hand-written ones byte for byte,
    // including the LSN inside each entry
    let dir = TestDir::new("append_frames");
    let mut manager = PageWALManager::open(dir.path()).unwrap();

    manager.append(WALRecord::Commit(TransactionId(7))).unwrap();
    manager
        .append(WALRecord::Data {
            transaction_id: TransactionId(7),
            change: PageChange::AllocateExtent {
                rel_id: RelationId(1),
                first_page: PageId(0),
                n: 4,
            },
        })
        .unwrap();
    manager
        .append(WALRecord::Checkpoint {
            redo_from: LogSequenceNumber(0),
        })
        .unwrap();

    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME, &CHECKPOINT_FRAME].concat()
    );
}

#[test]
fn append_returns_lsn_of_each_record() {
    let dir = TestDir::new("append_returns_lsn");
    let mut manager = PageWALManager::open(dir.path()).unwrap();

    let first = manager.append(WALRecord::Commit(TransactionId(7))).unwrap();
    let second = manager
        .append(WALRecord::Data {
            transaction_id: TransactionId(7),
            change: PageChange::AllocateExtent {
                rel_id: RelationId(1),
                first_page: PageId(0),
                n: 4,
            },
        })
        .unwrap();
    let third = manager
        .append(WALRecord::Checkpoint {
            redo_from: LogSequenceNumber(0),
        })
        .unwrap();

    assert_eq!(first, LogSequenceNumber(0));
    assert_eq!(second, LogSequenceNumber(13));
    assert_eq!(third, LogSequenceNumber(33));
    assert_eq!(manager.next_lsn, LogSequenceNumber(46));
}

#[test]
fn append_continues_after_existing_log() {
    let dir = TestDir::new("append_after_existing");
    std::fs::write(dir.path().join("wal_0000000000"), COMMIT_FRAME).unwrap();
    let mut manager = PageWALManager::open(dir.path()).unwrap();

    let lsn = manager
        .append(WALRecord::Data {
            transaction_id: TransactionId(7),
            change: PageChange::AllocateExtent {
                rel_id: RelationId(1),
                first_page: PageId(0),
                n: 4,
            },
        })
        .unwrap();

    assert_eq!(lsn, LogSequenceNumber(13));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME].concat()
    );
}

#[test]
fn append_overwrites_torn_tail_cut_by_open() {
    let dir = TestDir::new("append_after_torn_tail");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &CHECKPOINT_FRAME[..9]].concat(),
    )
    .unwrap();
    let mut manager = PageWALManager::open(dir.path()).unwrap();

    let lsn = manager
        .append(WALRecord::Data {
            transaction_id: TransactionId(7),
            change: PageChange::AllocateExtent {
                rel_id: RelationId(1),
                first_page: PageId(0),
                n: 4,
            },
        })
        .unwrap();

    assert_eq!(lsn, LogSequenceNumber(13));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME].concat()
    );
}

#[test]
fn append_is_readable_after_reopen() {
    let dir = TestDir::new("append_reopen");
    let mut manager = PageWALManager::open(dir.path()).unwrap();
    manager.append(WALRecord::Commit(TransactionId(7))).unwrap();
    manager.append(WALRecord::Commit(TransactionId(8))).unwrap();
    drop(manager);

    let manager = PageWALManager::open(dir.path()).unwrap();
    let entries = manager
        .iter_from(LogSequenceNumber(0))
        .unwrap()
        .collect::<crate::Result<Vec<_>>>()
        .unwrap();

    assert_eq!(manager.next_lsn, LogSequenceNumber(26));
    assert!(matches!(
        entries.as_slice(),
        [
            WALEntry {
                log_sequence_number: LogSequenceNumber(0),
                record: WALRecord::Commit(TransactionId(7)),
            },
            WALEntry {
                log_sequence_number: LogSequenceNumber(13),
                record: WALRecord::Commit(TransactionId(8)),
            },
        ]
    ));
}

#[test]
fn append_does_not_flush() {
    // Appended records are only handed to the OS, flush makes them durable
    let dir = TestDir::new("append_no_flush");
    let mut manager = PageWALManager::open(dir.path()).unwrap();

    manager.append(WALRecord::Commit(TransactionId(7))).unwrap();

    assert_eq!(manager.flushed_lsn, LogSequenceNumber(0));
}

#[test]
fn append_rejects_record_over_max_record_size() {
    let dir = TestDir::new("append_too_big");
    std::fs::write(dir.path().join("wal_0000000000"), COMMIT_FRAME).unwrap();
    let mut manager = PageWALManager::open(dir.path()).unwrap();

    let error = manager
        .append(WALRecord::Data {
            transaction_id: TransactionId(7),
            change: PageChange::FullPage {
                rel_id: RelationId(1),
                page: PageId(0),
                image: (0..32_768).map(|i| i as u8).collect(),
            },
        })
        .err();

    assert!(matches!(
        error,
        Some(WALError::InvalidRecordSize { size, max: 32_768 }) if size > 32_768
    ));
    assert_eq!(manager.next_lsn, LogSequenceNumber(13));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        COMMIT_FRAME
    );
}

#[test]
fn append_after_rejected_record_uses_same_lsn() {
    let dir = TestDir::new("append_after_rejected");
    let mut manager = PageWALManager::open(dir.path()).unwrap();
    let _ = manager.append(WALRecord::Data {
        transaction_id: TransactionId(7),
        change: PageChange::FullPage {
            rel_id: RelationId(1),
            page: PageId(0),
            image: (0..32_768).map(|i| i as u8).collect(),
        },
    });

    let lsn = manager.append(WALRecord::Commit(TransactionId(7))).unwrap();

    assert_eq!(lsn, LogSequenceNumber(0));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        COMMIT_FRAME
    );
}

#[test]
fn append_failed_write_keeps_lsn() {
    // A read-only handle in place of the WAL file makes the write fail
    let dir = TestDir::new("append_write_fails");
    let mut manager = PageWALManager::open(dir.path()).unwrap();
    manager.file = File::open(dir.path().join("wal_0000000000")).unwrap();

    let error = manager.append(WALRecord::Commit(TransactionId(7))).err();

    assert!(matches!(error, Some(WALError::Io(_))));
    assert_eq!(manager.next_lsn, LogSequenceNumber(0));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        []
    );
}

#[test]
fn append_rejects_record_whose_end_overflows_lsn() {
    // Any frame is longer than 5 bytes, so its end would be past u64::MAX
    let dir = TestDir::new("append_lsn_overflow");
    let mut manager = PageWALManager::open(dir.path()).unwrap();
    manager.next_lsn = LogSequenceNumber(u64::MAX - 5);

    let error = manager.append(WALRecord::Commit(TransactionId(7))).err();

    assert!(matches!(
        error,
        Some(WALError::RecordOverflow { lsn, size }) if lsn == LogSequenceNumber(u64::MAX - 5) && size > 0
    ));
    assert_eq!(manager.next_lsn, LogSequenceNumber(u64::MAX - 5));
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        []
    );
}

// =============================================================================
// WALManager::flush
// =============================================================================

#[test]
fn flush_makes_appended_record_durable() {
    let dir = TestDir::new("flush_appended");
    let mut manager = PageWALManager::open(dir.path()).unwrap();
    let lsn = manager.append(WALRecord::Commit(TransactionId(7))).unwrap();

    manager.flush(lsn).unwrap();

    assert_eq!(manager.flushed_lsn, LogSequenceNumber(13));
}

// =============================================================================
// WALManager::iter_from
// =============================================================================

#[test]
fn iter_from_returns_iterator_starting_at_given_lsn() {
    let dir = TestDir::new("iter_from_given_lsn");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME, &CHECKPOINT_FRAME].concat(),
    )
    .unwrap();
    let manager = PageWALManager::open(dir.path()).unwrap();

    // The annotation fails to compile if iter_from returns another type
    let mut iterator: WALIterator<PageChange> = manager.iter_from(LogSequenceNumber(13)).unwrap();

    // The position is private to the iterator, so it is checked by the first entry
    assert!(matches!(
        iterator.next(),
        Some(Ok(WALEntry {
            log_sequence_number: LogSequenceNumber(13),
            ..
        }))
    ));
}

// =============================================================================
// find_valid_end
// =============================================================================

#[test]
fn find_valid_end_of_empty_file_is_zero() {
    let dir = TestDir::new("find_valid_end_empty");
    std::fs::write(dir.path().join("wal_0000000000"), []).unwrap();
    let file = File::open(dir.path().join("wal_0000000000")).unwrap();

    assert_eq!(find_valid_end(&file).unwrap(), 0);
}

#[test]
fn find_valid_end_of_valid_log_is_file_end() {
    let dir = TestDir::new("find_valid_end_valid");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME, &CHECKPOINT_FRAME].concat(),
    )
    .unwrap();
    let file = File::open(dir.path().join("wal_0000000000")).unwrap();

    assert_eq!(find_valid_end(&file).unwrap(), 46);
}

#[test]
fn find_valid_end_stops_before_torn_last_frame() {
    let dir = TestDir::new("find_valid_end_torn");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [
            COMMIT_FRAME.as_slice(),
            &EXTENT_FRAME,
            &CHECKPOINT_FRAME[..12],
        ]
        .concat(),
    )
    .unwrap();
    let file = File::open(dir.path().join("wal_0000000000")).unwrap();

    assert_eq!(find_valid_end(&file).unwrap(), 33);
}

#[test]
fn find_valid_end_stops_before_partial_header() {
    let dir = TestDir::new("find_valid_end_partial_header");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME[..5]].concat(),
    )
    .unwrap();
    let file = File::open(dir.path().join("wal_0000000000")).unwrap();

    assert_eq!(find_valid_end(&file).unwrap(), 13);
}

#[test]
fn find_valid_end_stops_before_zeroed_tail() {
    let dir = TestDir::new("find_valid_end_zeroed_tail");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &[0; 64]].concat(),
    )
    .unwrap();
    let file = File::open(dir.path().join("wal_0000000000")).unwrap();

    assert_eq!(find_valid_end(&file).unwrap(), 13);
}

#[test]
fn find_valid_end_stops_at_first_damaged_frame() {
    // The checkpoint frame after the damaged one is valid, but it is not reached
    let dir = TestDir::new("find_valid_end_damaged");
    let mut damaged = EXTENT_FRAME;
    damaged[10] ^= 0x01;
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &damaged, &CHECKPOINT_FRAME].concat(),
    )
    .unwrap();
    let file = File::open(dir.path().join("wal_0000000000")).unwrap();

    assert_eq!(find_valid_end(&file).unwrap(), 13);
}

#[test]
fn find_valid_end_counts_undecodable_frame_with_valid_checksum() {
    // Only frames are checked, the payload is never decoded
    let dir = TestDir::new("find_valid_end_undecodable");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &UNDECODABLE_FRAME].concat(),
    )
    .unwrap();
    let file = File::open(dir.path().join("wal_0000000000")).unwrap();

    assert_eq!(find_valid_end(&file).unwrap(), 22);
}

#[test]
fn find_valid_end_reads_from_start_wherever_the_cursor_is() {
    let dir = TestDir::new("find_valid_end_cursor");
    std::fs::write(
        dir.path().join("wal_0000000000"),
        [COMMIT_FRAME.as_slice(), &EXTENT_FRAME].concat(),
    )
    .unwrap();
    let mut file = File::open(dir.path().join("wal_0000000000")).unwrap();
    file.seek(SeekFrom::Start(20)).unwrap();

    assert_eq!(find_valid_end(&file).unwrap(), 33);
}

#[test]
fn find_valid_end_does_not_change_the_file() {
    // Cutting the tail is up to open, find_valid_end only reads
    let dir = TestDir::new("find_valid_end_read_only");
    let log = [COMMIT_FRAME.as_slice(), &EXTENT_FRAME[..7]].concat();
    std::fs::write(dir.path().join("wal_0000000000"), &log).unwrap();
    let file = File::open(dir.path().join("wal_0000000000")).unwrap();

    assert_eq!(find_valid_end(&file).unwrap(), 13);
    assert_eq!(
        std::fs::read(dir.path().join("wal_0000000000")).unwrap(),
        log
    );
}

// =============================================================================
// wal_file_name
// =============================================================================

#[test]
fn wal_file_name_pads_number_to_ten_digits() {
    assert_eq!(wal_file_name(0), "wal_0000000000");
    assert_eq!(wal_file_name(42), "wal_0000000042");
    assert_eq!(wal_file_name(9_999_999_999), "wal_9999999999");
}

#[test]
fn wal_file_name_does_not_cut_longer_numbers() {
    assert_eq!(wal_file_name(10_000_000_000), "wal_10000000000");
    assert_eq!(wal_file_name(u64::MAX), "wal_18446744073709551615");
}

// =============================================================================
// parse_wal_file_name
// =============================================================================

#[test]
fn parses_padded_name() {
    assert_eq!(parse_wal_file_name("wal_0000000000"), Some(0));
    assert_eq!(parse_wal_file_name("wal_0000000001"), Some(1));
    assert_eq!(parse_wal_file_name("wal_0000000042"), Some(42));
}

#[test]
fn parses_name_of_exactly_ten_digits() {
    assert_eq!(parse_wal_file_name("wal_9999999999"), Some(9_999_999_999));
}

#[test]
fn parses_name_longer_than_ten_digits() {
    // Numbers that need more than 10 digits are written without padding
    assert_eq!(parse_wal_file_name("wal_10000000000"), Some(10_000_000_000));
    assert_eq!(
        parse_wal_file_name("wal_18446744073709551615"),
        Some(u64::MAX)
    );
}

#[test]
fn rejects_name_without_padding() {
    assert_eq!(parse_wal_file_name("wal_0"), None);
    assert_eq!(parse_wal_file_name("wal_10"), None);
    assert_eq!(parse_wal_file_name("wal_000000010"), None);
}

#[test]
fn rejects_name_with_too_much_padding() {
    assert_eq!(parse_wal_file_name("wal_00000000010"), None);
    assert_eq!(parse_wal_file_name("wal_010000000000"), None);
}

#[test]
fn rejects_name_with_sign() {
    assert_eq!(parse_wal_file_name("wal_+000000010"), None);
    assert_eq!(parse_wal_file_name("wal_-000000010"), None);
}

#[test]
fn rejects_missing_or_wrong_prefix() {
    assert_eq!(parse_wal_file_name("0000000000"), None);
    assert_eq!(parse_wal_file_name("WAL_0000000000"), None);
    assert_eq!(parse_wal_file_name("log_0000000000"), None);
    assert_eq!(parse_wal_file_name("wal0000000000"), None);
}

#[test]
fn rejects_empty_or_non_numeric_number() {
    assert_eq!(parse_wal_file_name("wal_"), None);
    assert_eq!(parse_wal_file_name("wal_abc"), None);
    assert_eq!(parse_wal_file_name("wal_00000000ab"), None);
    assert_eq!(parse_wal_file_name("wal_0000000000 "), None);
    assert_eq!(parse_wal_file_name(" wal_0000000000"), None);
}

#[test]
fn rejects_extra_suffix() {
    // e.g. a temporary or backup file next to a WAL file
    assert_eq!(parse_wal_file_name("wal_0000000000.tmp"), None);
    assert_eq!(parse_wal_file_name("wal_0000000000.bak"), None);
}

#[test]
fn rejects_number_that_overflows() {
    assert_eq!(parse_wal_file_name("wal_18446744073709551616"), None);
}

#[test]
fn rejects_other_database_files() {
    assert_eq!(parse_wal_file_name("rel_1.0"), None);
    assert_eq!(parse_wal_file_name("LOCK"), None);
    assert_eq!(parse_wal_file_name(""), None);
}
