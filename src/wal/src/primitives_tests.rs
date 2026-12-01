use super::*;
use common::PAGE_SIZE;
use std::fmt::Debug;

// =============================================================================
// Helpers
// =============================================================================

// The encoded bytes below are the on-disk format of WAL records.
const PAGE_WRITE_BYTES: &[u8] = &[
    4, 0, 16, 0, 6, 7, 0, 4, 17, 6, 42, 128, 0, 4, 0, 222, 173, 190, 239,
];
const FULL_PAGE_BYTES: &[u8] = &[4, 0, 32, 0, 6, 7, 1, 4, 17, 6, 42, 8, 9, 171, 0];
const ALLOCATE_EXTENT_BYTES: &[u8] = &[4, 0, 48, 0, 6, 7, 2, 4, 17, 6, 64, 6, 8];
const COMMIT_BYTES: &[u8] = &[4, 0, 64, 1, 6, 7];
const CHECKPOINT_BYTES: &[u8] = &[4, 0, 80, 2, 4, 0, 16];

fn page_write_entry() -> WALEntry<PageChange> {
    WALEntry {
        log_sequence_number: LogSequenceNumber(4096),
        record: WALRecord::Data {
            transaction_id: TransactionId(7),
            change: PageChange::PageWrite {
                rel_id: RelationId(17),
                page: PageId(42),
                offset: 128,
                bytes: vec![0xDE, 0xAD, 0xBE, 0xEF],
            },
        },
    }
}

fn full_page_entry() -> WALEntry<PageChange> {
    WALEntry {
        log_sequence_number: LogSequenceNumber(8192),
        record: WALRecord::Data {
            transaction_id: TransactionId(7),
            change: PageChange::FullPage {
                rel_id: RelationId(17),
                page: PageId(42),
                image: vec![0xAB; 8],
            },
        },
    }
}

fn allocate_extent_entry() -> WALEntry<PageChange> {
    WALEntry {
        log_sequence_number: LogSequenceNumber(12288),
        record: WALRecord::Data {
            transaction_id: TransactionId(7),
            change: PageChange::AllocateExtent {
                rel_id: RelationId(17),
                first_page: PageId(64),
                n: 8,
            },
        },
    }
}

fn commit_entry() -> WALEntry<PageChange> {
    WALEntry {
        log_sequence_number: LogSequenceNumber(16384),
        record: WALRecord::Commit(TransactionId(7)),
    }
}

fn checkpoint_entry() -> WALEntry<PageChange> {
    WALEntry {
        log_sequence_number: LogSequenceNumber(20480),
        record: WALRecord::Checkpoint {
            redo_from: LogSequenceNumber(4096),
        },
    }
}

fn all_entries() -> Vec<(&'static str, WALEntry<PageChange>, &'static [u8])> {
    vec![
        ("page_write", page_write_entry(), PAGE_WRITE_BYTES),
        ("full_page", full_page_entry(), FULL_PAGE_BYTES),
        (
            "allocate_extent",
            allocate_extent_entry(),
            ALLOCATE_EXTENT_BYTES,
        ),
        ("commit", commit_entry(), COMMIT_BYTES),
        ("checkpoint", checkpoint_entry(), CHECKPOINT_BYTES),
    ]
}

// Wraps a page change in an entry, for tests that only care about the change
fn data_entry(change: PageChange) -> WALEntry<PageChange> {
    WALEntry {
        log_sequence_number: LogSequenceNumber(4096),
        record: WALRecord::Data {
            transaction_id: TransactionId(1),
            change,
        },
    }
}

// The types don't implement PartialEq, so values are compared by their Debug output,
// which shows every field
fn assert_same<T: Debug>(actual: &T, expected: &T) {
    assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
}

fn round_trip(entry: &WALEntry<PageChange>) -> WALEntry<PageChange> {
    bitcode::decode(&bitcode::encode(entry)).expect("encoded entry should decode")
}

// =============================================================================
// TransactionId
// =============================================================================

#[test]
fn transaction_id_compares_by_value() {
    assert_eq!(TransactionId(7), TransactionId(7));
    assert_ne!(TransactionId(7), TransactionId(8));
}

#[test]
fn transaction_id_can_be_used_as_key() {
    let mut committed = std::collections::HashSet::new();
    committed.insert(TransactionId(7));

    assert!(committed.contains(&TransactionId(7)));
    assert!(!committed.contains(&TransactionId(8)));
}

#[test]
fn transaction_id_largest_value_round_trips() {
    let entry = WALEntry::<PageChange> {
        log_sequence_number: LogSequenceNumber(4096),
        record: WALRecord::Commit(TransactionId(u64::MAX)),
    };

    assert_same(&round_trip(&entry), &entry);
}

// =============================================================================
// WALEntry
// =============================================================================

#[test]
fn previously_written_entries_still_decode() {
    for (name, expected, bytes) in all_entries() {
        let decoded: WALEntry<PageChange> =
            bitcode::decode(bytes).unwrap_or_else(|e| panic!("{name} could not be decoded: {e}"));

        assert_same(&decoded, &expected);
    }
}

#[test]
fn every_entry_round_trips() {
    for (_, entry, _) in all_entries() {
        assert_same(&round_trip(&entry), &entry);
    }
}

#[test]
fn entry_with_largest_lsn_round_trips() {
    let entry = WALEntry::<PageChange> {
        log_sequence_number: LogSequenceNumber(u64::MAX),
        record: WALRecord::Commit(TransactionId(1)),
    };

    assert_same(&round_trip(&entry), &entry);
}

#[test]
fn truncated_entries_do_not_decode() {
    // An entry cut short must fail to decode instead of turning into a different one
    for (name, _, bytes) in all_entries() {
        for len in 0..bytes.len() {
            let result: Result<WALEntry<PageChange>, _> = bitcode::decode(&bytes[..len]);

            assert!(result.is_err(), "{name} cut to {len} bytes decoded");
        }
    }
}

#[test]
fn entries_with_trailing_bytes_do_not_decode() {
    for (name, _, bytes) in all_entries() {
        let mut longer = bytes.to_vec();
        longer.push(0);

        let result: Result<WALEntry<PageChange>, _> = bitcode::decode(&longer);

        assert!(result.is_err(), "{name} with a trailing byte decoded");
    }
}

// =============================================================================
// WALRecord
// =============================================================================

#[test]
fn commit_format_is_unchanged() {
    assert_eq!(bitcode::encode(&commit_entry()), COMMIT_BYTES);
}

#[test]
fn checkpoint_format_is_unchanged() {
    assert_eq!(bitcode::encode(&checkpoint_entry()), CHECKPOINT_BYTES);
}

#[test]
fn every_record_kind_has_a_distinct_encoding() {
    let entries = all_entries();

    for (i, (name, _, bytes)) in entries.iter().enumerate() {
        for (other_name, _, other_bytes) in &entries[i + 1..] {
            assert_ne!(
                bytes, other_bytes,
                "{name} and {other_name} encode the same"
            );
        }
    }
}

#[test]
fn checkpoint_with_largest_redo_from_round_trips() {
    let entry = WALEntry::<PageChange> {
        log_sequence_number: LogSequenceNumber(4096),
        record: WALRecord::Checkpoint {
            redo_from: LogSequenceNumber(u64::MAX),
        },
    };

    assert_same(&round_trip(&entry), &entry);
}

#[test]
fn record_with_other_data_type_round_trips() {
    // WALManager is generic, so records must work with any data type, not only PageChange
    let entry = WALEntry {
        log_sequence_number: LogSequenceNumber(4096),
        record: WALRecord::Data {
            transaction_id: TransactionId(3),
            change: String::from("insert into users"),
        },
    };

    let decoded: WALEntry<String> = bitcode::decode(&bitcode::encode(&entry)).unwrap();

    assert_same(&decoded, &entry);
}

#[test]
fn unknown_record_kind_does_not_decode() {
    // The fourth byte of COMMIT_BYTES is the record variant, 0 to 2 are valid
    let mut bytes = COMMIT_BYTES.to_vec();
    bytes[3] = 3;

    let result: Result<WALEntry<PageChange>, _> = bitcode::decode(&bytes);

    assert!(result.is_err());
}

// =============================================================================
// PageChange
// =============================================================================

#[test]
fn page_write_format_is_unchanged() {
    assert_eq!(bitcode::encode(&page_write_entry()), PAGE_WRITE_BYTES);
}

#[test]
fn full_page_format_is_unchanged() {
    assert_eq!(bitcode::encode(&full_page_entry()), FULL_PAGE_BYTES);
}

#[test]
fn allocate_extent_format_is_unchanged() {
    assert_eq!(
        bitcode::encode(&allocate_extent_entry()),
        ALLOCATE_EXTENT_BYTES
    );
}

#[test]
fn page_write_with_empty_bytes_round_trips() {
    let entry = data_entry(PageChange::PageWrite {
        rel_id: RelationId(0),
        page: PageId(0),
        offset: 0,
        bytes: Vec::new(),
    });

    assert_same(&round_trip(&entry), &entry);
}

#[test]
fn page_write_with_largest_values_round_trips() {
    let entry = data_entry(PageChange::PageWrite {
        rel_id: RelationId(u32::MAX),
        page: PageId(u64::MAX),
        offset: u16::MAX,
        bytes: vec![u8::MAX],
    });

    assert_same(&round_trip(&entry), &entry);
}

#[test]
fn full_page_image_round_trips() {
    let image: Vec<u8> = (0..PAGE_SIZE).map(|i| (i % 251) as u8).collect();
    let entry = data_entry(PageChange::FullPage {
        rel_id: RelationId(1),
        page: PageId(1),
        image: image.clone(),
    });

    let decoded = round_trip(&entry);

    let WALRecord::Data {
        change: PageChange::FullPage {
            image: decoded_image,
            ..
        },
        ..
    } = decoded.record
    else {
        panic!("decoded record is not a full page: {decoded:?}");
    };
    assert_eq!(decoded_image, image);
}

#[test]
fn allocate_extent_with_largest_values_round_trips() {
    let entry = data_entry(PageChange::AllocateExtent {
        rel_id: RelationId(u32::MAX),
        first_page: PageId(u64::MAX),
        n: u64::MAX,
    });

    assert_same(&round_trip(&entry), &entry);
}

#[test]
fn unknown_page_change_kind_does_not_decode() {
    // The seventh byte of ALLOCATE_EXTENT_BYTES is the page change variant, 0 to 2 are valid
    let mut bytes = ALLOCATE_EXTENT_BYTES.to_vec();
    bytes[6] = 3;

    let result: Result<WALEntry<PageChange>, _> = bitcode::decode(&bytes);

    assert!(result.is_err());
}
