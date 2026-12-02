use super::*;
use std::{error::Error, io};

#[test]
fn io_error_message() {
    let error = WALError::Io(io::Error::new(io::ErrorKind::Other, "disk is gone"));

    assert_eq!(error.to_string(), "io error: disk is gone");
}

#[test]
fn io_error_converts_with_question_mark() {
    fn fails() -> Result<()> {
        Err(io::Error::new(io::ErrorKind::NotFound, "missing"))?
    }

    let error = fails().unwrap_err();

    assert!(matches!(&error, WALError::Io(e) if e.kind() == io::ErrorKind::NotFound));
}

#[test]
fn io_error_keeps_source() {
    let error = WALError::from(io::Error::new(io::ErrorKind::Other, "disk is gone"));

    let source = error.source().expect("io error should have a source");
    assert_eq!(source.to_string(), "disk is gone");
}

#[test]
fn wal_directory_not_found_message() {
    let error = WALError::WALDirectoryNotFound(PathBuf::from("/data/wal"));

    assert_eq!(
        error.to_string(),
        "wal directory \"/data/wal\" does not exist"
    );
}

#[test]
fn invalid_record_size_message() {
    let error = WALError::InvalidRecordSize {
        size: 40_000,
        max: 32_768,
    };

    assert_eq!(
        error.to_string(),
        "wal record of 40000 bytes is invalid, it must be between 1 and 32768 bytes"
    );
}

#[test]
fn invalid_record_size_message_for_empty_record() {
    let error = WALError::InvalidRecordSize {
        size: 0,
        max: 32_768,
    };

    assert_eq!(
        error.to_string(),
        "wal record of 0 bytes is invalid, it must be between 1 and 32768 bytes"
    );
}

#[test]
fn undecodable_record_message() {
    let error = WALError::UndecodableRecord(LogSequenceNumber(1024));

    assert_eq!(
        error.to_string(),
        "wal record at lsn 1024 has a valid checksum but could not be decoded"
    );
}

#[test]
fn record_overflow_message() {
    let error = WALError::RecordOverflow {
        lsn: LogSequenceNumber(u64::MAX - 5),
        size: 5,
    };

    assert_eq!(
        error.to_string(),
        "wal record of 5 bytes at lsn 18446744073709551610 does not fit, its end would overflow"
    );
}

#[test]
fn errors_without_source() {
    let errors = [
        WALError::WALDirectoryNotFound(PathBuf::from("/data/wal")),
        WALError::InvalidRecordSize {
            size: 0,
            max: 32_768,
        },
        WALError::UndecodableRecord(LogSequenceNumber(0)),
        WALError::RecordOverflow {
            lsn: LogSequenceNumber(0),
            size: 5,
        },
    ];

    for error in errors {
        assert!(error.source().is_none(), "{error} should not have a source");
    }
}
