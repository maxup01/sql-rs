use super::*;
use crate::{PageChange, TransactionId, WALRecord};
use common::{PageId, RelationId};
use std::{fs::OpenOptions, io::Write, path::PathBuf};

// Frames are written out by hand as len u32 | crc u32 | payload, little-endian.
// Payloads are bitcode-encoded WALEntry<PageChange> whose LSN is the frame's position,
// as WALManager::append writes them. Checksums were computed with Python's zlib.crc32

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

// Temporary directory removed when dropped, so a failing test doesn't leave files behind.
// The test name keeps directories of tests running in parallel apart
struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sql-rs-wal-{}-{name}", std::process::id()));

        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();

        Self(path)
    }

    // Writes bytes to a new WAL file and opens it the way WALManager::iter_from does
    fn wal_file(&self, bytes: &[u8]) -> File {
        let path = self.0.join("wal_0000000000");
        std::fs::write(&path, bytes).unwrap();
        File::open(path).unwrap()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// =============================================================================
// Reading entries
// =============================================================================

#[test]
fn reads_all_entries_in_order() {
    let dir = TestDir::new("iterator_all_entries");
    let file = dir.wal_file(&[COMMIT_FRAME.as_slice(), &EXTENT_FRAME, &CHECKPOINT_FRAME].concat());
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    assert!(matches!(
        iterator.next(),
        Some(Ok(WALEntry {
            log_sequence_number: LogSequenceNumber(0),
            record: WALRecord::Commit(TransactionId(7)),
        }))
    ));
    assert!(matches!(
        iterator.next(),
        Some(Ok(WALEntry {
            log_sequence_number: LogSequenceNumber(13),
            record: WALRecord::Data {
                transaction_id: TransactionId(7),
                change: PageChange::AllocateExtent {
                    rel_id: RelationId(1),
                    first_page: PageId(0),
                    n: 4,
                },
            },
        }))
    ));
    assert!(matches!(
        iterator.next(),
        Some(Ok(WALEntry {
            log_sequence_number: LogSequenceNumber(33),
            record: WALRecord::Checkpoint {
                redo_from: LogSequenceNumber(0),
            },
        }))
    ));
    assert!(iterator.next().is_none());
}

#[test]
fn collects_into_result_of_vec() {
    let dir = TestDir::new("iterator_collect");
    let file = dir.wal_file(&[COMMIT_FRAME.as_slice(), &EXTENT_FRAME, &CHECKPOINT_FRAME].concat());
    let iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    let entries = iterator.collect::<crate::Result<Vec<_>>>().unwrap();

    let lsns: Vec<u64> = entries.iter().map(|e| e.log_sequence_number.0).collect();
    assert_eq!(lsns, [0, 13, 33]);
}

#[test]
fn starts_at_given_lsn() {
    let dir = TestDir::new("iterator_starts_at_lsn");
    let file = dir.wal_file(&[COMMIT_FRAME.as_slice(), &EXTENT_FRAME, &CHECKPOINT_FRAME].concat());
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(13)).unwrap();

    assert!(matches!(
        iterator.next(),
        Some(Ok(WALEntry {
            log_sequence_number: LogSequenceNumber(13),
            ..
        }))
    ));
    assert!(matches!(
        iterator.next(),
        Some(Ok(WALEntry {
            log_sequence_number: LogSequenceNumber(33),
            ..
        }))
    ));
    assert!(iterator.next().is_none());
}

#[test]
fn starts_at_last_entry() {
    let dir = TestDir::new("iterator_starts_at_last");
    let file = dir.wal_file(&[COMMIT_FRAME.as_slice(), &EXTENT_FRAME, &CHECKPOINT_FRAME].concat());
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(33)).unwrap();

    assert!(matches!(
        iterator.next(),
        Some(Ok(WALEntry {
            log_sequence_number: LogSequenceNumber(33),
            ..
        }))
    ));
    assert!(iterator.next().is_none());
}

// =============================================================================
// End of the log
// =============================================================================

#[test]
fn empty_file_has_no_entries() {
    let dir = TestDir::new("iterator_empty");
    let file = dir.wal_file(&[]);
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    assert!(iterator.next().is_none());
}

#[test]
fn starting_at_end_has_no_entries() {
    let dir = TestDir::new("iterator_start_at_end");
    let file = dir.wal_file(&[COMMIT_FRAME.as_slice(), &EXTENT_FRAME, &CHECKPOINT_FRAME].concat());
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(46)).unwrap();

    assert!(iterator.next().is_none());
}

#[test]
fn starting_past_end_has_no_entries() {
    let dir = TestDir::new("iterator_start_past_end");
    let file = dir.wal_file(&COMMIT_FRAME);
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(1000)).unwrap();

    assert!(iterator.next().is_none());
}

#[test]
fn stops_at_torn_last_frame() {
    // The checkpoint frame lost its last byte, as after a crash during the write
    let dir = TestDir::new("iterator_torn_tail");
    let file = dir.wal_file(
        &[
            COMMIT_FRAME.as_slice(),
            &EXTENT_FRAME,
            &CHECKPOINT_FRAME[..12],
        ]
        .concat(),
    );
    let iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    let lsns: Vec<u64> = iterator.map(|e| e.unwrap().log_sequence_number.0).collect();

    assert_eq!(lsns, [0, 13]);
}

#[test]
fn stops_at_damaged_frame_before_valid_ones() {
    let dir = TestDir::new("iterator_damaged_frame");
    let mut damaged = EXTENT_FRAME;
    damaged[10] ^= 0x01;
    let file = dir.wal_file(&[COMMIT_FRAME.as_slice(), &damaged, &CHECKPOINT_FRAME].concat());
    let iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    let lsns: Vec<u64> = iterator.map(|e| e.unwrap().log_sequence_number.0).collect();

    assert_eq!(lsns, [0]);
}

#[test]
fn stays_finished_after_end() {
    let dir = TestDir::new("iterator_stays_finished");
    let file = dir.wal_file(&COMMIT_FRAME);
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    assert!(iterator.next().is_some());
    assert!(iterator.next().is_none());
    assert!(iterator.next().is_none());
    assert!(iterator.next().is_none());
}

#[test]
fn does_not_see_frames_appended_after_creation() {
    // The file length is read once in new, so later appends are not part of this iteration
    let dir = TestDir::new("iterator_later_appends");
    let file = dir.wal_file(&COMMIT_FRAME);
    let iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    OpenOptions::new()
        .append(true)
        .open(dir.0.join("wal_0000000000"))
        .unwrap()
        .write_all(&EXTENT_FRAME)
        .unwrap();

    let lsns: Vec<u64> = iterator.map(|e| e.unwrap().log_sequence_number.0).collect();

    assert_eq!(lsns, [0]);
}

// =============================================================================
// Errors
// =============================================================================

#[test]
fn undecodable_frame_is_an_error_with_its_lsn() {
    let dir = TestDir::new("iterator_undecodable");
    let file = dir.wal_file(&[COMMIT_FRAME.as_slice(), &UNDECODABLE_FRAME].concat());
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    assert!(matches!(iterator.next(), Some(Ok(_))));
    assert!(matches!(
        iterator.next(),
        Some(Err(WALError::UndecodableRecord(LogSequenceNumber(13))))
    ));
}

#[test]
fn stops_after_undecodable_frame() {
    // A valid frame after the undecodable one is never returned
    let dir = TestDir::new("iterator_stops_after_undecodable");
    let file = dir.wal_file(&[UNDECODABLE_FRAME.as_slice(), &COMMIT_FRAME].concat());
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    assert!(matches!(iterator.next(), Some(Err(_))));
    assert!(iterator.next().is_none());
    assert!(iterator.next().is_none());
}

#[test]
fn collect_fails_on_undecodable_frame() {
    let dir = TestDir::new("iterator_collect_undecodable");
    let file = dir.wal_file(&[COMMIT_FRAME.as_slice(), &UNDECODABLE_FRAME].concat());
    let iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    let result = iterator.collect::<crate::Result<Vec<_>>>();

    assert!(matches!(
        result,
        Err(WALError::UndecodableRecord(LogSequenceNumber(13)))
    ));
}

#[test]
fn file_shrunk_after_creation_is_an_io_error() {
    // The file is shorter than the length read in new, so the frame cannot be read whole
    let dir = TestDir::new("iterator_shrunk_file");
    let file = dir.wal_file(&[COMMIT_FRAME.as_slice(), &EXTENT_FRAME].concat());
    let mut iterator = WALIterator::<PageChange>::new(file, LogSequenceNumber(0)).unwrap();

    OpenOptions::new()
        .write(true)
        .open(dir.0.join("wal_0000000000"))
        .unwrap()
        .set_len(20)
        .unwrap();

    assert!(matches!(iterator.next(), Some(Ok(_))));
    assert!(matches!(iterator.next(), Some(Err(WALError::Io(_)))));
    assert!(iterator.next().is_none());
}
