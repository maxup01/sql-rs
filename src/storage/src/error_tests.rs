use super::*;
use std::{error::Error, io};

#[test]
fn io_error_message() {
    let error = StorageError::Io(io::Error::new(io::ErrorKind::Other, "disk is gone"));

    assert_eq!(error.to_string(), "io error: disk is gone");
}

#[test]
fn io_error_converts_with_question_mark() {
    fn fails() -> Result<()> {
        Err(io::Error::new(io::ErrorKind::NotFound, "missing"))?
    }

    let error = fails().unwrap_err();

    assert!(matches!(&error, StorageError::Io(e) if e.kind() == io::ErrorKind::NotFound));
}

#[test]
fn io_error_keeps_source() {
    let error = StorageError::from(io::Error::new(io::ErrorKind::Other, "disk is gone"));

    let source = error.source().expect("io error should have a source");
    assert_eq!(source.to_string(), "disk is gone");
}

#[test]
fn table_directory_not_found_message() {
    let error = StorageError::TableDirectoryNotFound(PathBuf::from("/data/users"));

    assert_eq!(
        error.to_string(),
        "table directory \"/data/users\" does not exist"
    );
}

#[test]
fn page_not_found_message() {
    let error = StorageError::PageNotFound {
        rel_id: RelationId(17),
        page: PageId(42),
    };

    assert_eq!(
        error.to_string(),
        "page 42 of relation id 17 does not exist"
    );
}

#[test]
fn invalid_extent_size_message() {
    let error = StorageError::InvalidExtentSize(0);

    assert_eq!(
        error.to_string(),
        "extent of 0 pages is invalid, it must be between 1 and pages per segment"
    );
}

#[test]
fn relation_full_message() {
    let error = StorageError::RelationFull(RelationId(1));

    assert_eq!(
        error.to_string(),
        "relation id 1 cannot have more pages, its page count would exceed u64::MAX"
    );
}

#[test]
fn errors_without_source() {
    let errors = [
        StorageError::TableDirectoryNotFound(PathBuf::from("/data")),
        StorageError::PageNotFound {
            rel_id: RelationId(1),
            page: PageId(0),
        },
        StorageError::InvalidExtentSize(0),
        StorageError::RelationFull(RelationId(1)),
    ];

    for error in errors {
        assert!(error.source().is_none(), "{error} should not have a source");
    }
}
