use crate::{
    PageChange, WALEntry, WALError, WALIterator, WALRecord,
    frame::{FRAME_HEADER_SIZE, MAX_RECORD_SIZE, read_frame},
};
use bitcode::{Decode, Encode};
use common::LogSequenceNumber;
use std::{
    fs::{File, OpenOptions},
    io::{BufReader, Seek, SeekFrom, Write},
    marker::PhantomData,
    path::{Path, PathBuf},
};

// T is the type stored in WALRecord::Data, e.g. a page change defined by storage
pub struct WALManager<T> {
    path_to_file: PathBuf,
    file: File,
    // LSN of the next record, which is its byte position in the active file
    next_lsn: LogSequenceNumber,
    flushed_lsn: LogSequenceNumber,
    _record: PhantomData<T>,
}

// Physical WAL whose data records are changes of pages, used by storage
pub type PageWALManager = WALManager<PageChange>;

impl<T: Encode + for<'a> Decode<'a>> WALManager<T> {
    pub fn open<P: AsRef<Path>>(root: P) -> crate::Result<Self> {
        let exists = std::fs::exists(&root)?;
        let path = root.as_ref().to_path_buf();

        if !exists {
            return Err(WALError::WALDirectoryNotFound(path));
        }

        // The newest WAL file is the one with the greatest number
        let mut newest = None;

        for entry in std::fs::read_dir(&path)? {
            let entry = entry?;

            if !entry.file_type()?.is_file() {
                continue;
            }

            // Skip files that are not WAL files, e.g. a future LOCK or header file
            let Some(number) = entry.file_name().to_str().and_then(parse_wal_file_name) else {
                continue;
            };

            newest = newest.max(Some(number));
        }

        let path_to_file = path.join(wal_file_name(newest.unwrap_or(0)));

        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&path_to_file)?;

        let valid_end = find_valid_end(&file)?;

        if valid_end < file.metadata()?.len() {
            file.set_len(valid_end)?;
            file.sync_data()?;
        }

        let next_lsn = LogSequenceNumber(file.seek(SeekFrom::Start(valid_end))?);

        Ok(Self {
            path_to_file,
            file,
            next_lsn,
            flushed_lsn: next_lsn,
            _record: PhantomData,
        })
    }

    // Appends a record to the end of the active WAL file and returns its LSN.
    // The record is handed to the OS but not fsynced
    pub fn append(&mut self, record: WALRecord<T>) -> crate::Result<LogSequenceNumber> {
        let log_sequence_number = self.next_lsn;
        let entry = WALEntry {
            log_sequence_number,
            record,
        };

        let payload = bitcode::encode(&entry);

        if payload.is_empty() || payload.len() > MAX_RECORD_SIZE {
            return Err(WALError::InvalidRecordSize {
                size: payload.len(),
                max: MAX_RECORD_SIZE,
            });
        }

        // Both ends are checked before anything is written, so an overflow leaves
        // the file and next_lsn as they were
        let frame_len = FRAME_HEADER_SIZE
            .checked_add(payload.len())
            .ok_or_else(|| WALError::RecordOverflow {
                lsn: log_sequence_number,
                size: payload.len(),
            })?;
        let next_lsn = log_sequence_number
            .0
            .checked_add(frame_len as u64)
            .ok_or_else(|| WALError::RecordOverflow {
                lsn: log_sequence_number,
                size: payload.len(),
            })?;

        let mut frame = Vec::with_capacity(frame_len);
        frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        frame.extend_from_slice(&crc32fast::hash(&payload).to_le_bytes());
        frame.extend_from_slice(&payload);

        if let Err(e) = self.file.write_all(&frame) {
            let _ = self.file.set_len(log_sequence_number.0);
            let _ = self.file.seek(SeekFrom::Start(log_sequence_number.0));
            return Err(e.into());
        }

        self.next_lsn = LogSequenceNumber(next_lsn);
        Ok(log_sequence_number)
    }

    pub fn flush(&mut self, up_to: LogSequenceNumber) -> crate::Result<()> {
        if up_to < self.flushed_lsn {
            return Ok(());
        }

        self.file.sync_data()?;
        self.flushed_lsn = self.next_lsn;

        Ok(())
    }

    pub fn iter_from(&self, lsn: LogSequenceNumber) -> crate::Result<WALIterator<T>> {
        let handle = File::open(&self.path_to_file)?;

        WALIterator::new(handle, lsn)
    }
}

// Walks the records from the start of the file and returns the position right after
// the last valid one.
fn find_valid_end(file: &File) -> crate::Result<u64> {
    let file_len = file.metadata()?.len();

    let mut reader = BufReader::new(file);
    reader.seek(SeekFrom::Start(0))?;

    let mut position = 0;

    while let Some((_payload, record_end)) = read_frame(&mut reader, position, file_len)? {
        position = record_end;
    }

    Ok(position)
}

// WAL files are named "wal_<number>", zero-padded so they sort by name, e.g. "wal_0000000000"
fn wal_file_name(number: u64) -> String {
    format!("wal_{number:010}")
}

fn parse_wal_file_name(name: &str) -> Option<u64> {
    let number = name.strip_prefix("wal_")?.parse().ok()?;
    (wal_file_name(number) == name).then_some(number)
}

#[cfg(test)]
#[path = "manager_tests.rs"]
mod tests;
