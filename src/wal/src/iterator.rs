use crate::{WALEntry, WALError, frame::read_frame};
use bitcode::Decode;
use common::LogSequenceNumber;
use std::{
    fs::File,
    io::{BufReader, Seek, SeekFrom},
    marker::PhantomData,
};

// Reads WAL records one after another, starting at a given LSN.
pub struct WALIterator<T> {
    reader: BufReader<File>,
    current_position: LogSequenceNumber,
    file_len: u64,
    finished: bool,
    _record: PhantomData<T>,
}

impl<T> WALIterator<T> {
    // pos must be the start of a record, e.g. an LSN returned by append or a checkpoint.
    pub fn new(file: File, pos: LogSequenceNumber) -> crate::Result<Self> {
        let file_len = file.metadata()?.len();

        let mut reader = BufReader::new(file);
        reader.seek(SeekFrom::Start(pos.0))?;

        Ok(Self {
            reader,
            current_position: pos,
            file_len,
            finished: false,
            _record: PhantomData,
        })
    }
}

impl<T: for<'a> Decode<'a>> WALIterator<T> {
    fn read_next(&mut self) -> crate::Result<Option<WALEntry<T>>> {
        let Some((payload, record_end)) =
            read_frame(&mut self.reader, self.current_position.0, self.file_len)?
        else {
            return Ok(None);
        };

        let entry = bitcode::decode(&payload)
            .map_err(|_| WALError::UndecodableRecord(self.current_position))?;

        self.current_position = LogSequenceNumber(record_end);

        Ok(Some(entry))
    }
}

impl<T: for<'a> Decode<'a>> Iterator for WALIterator<T> {
    type Item = crate::Result<WALEntry<T>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }

        let result = self.read_next().transpose();

        if !matches!(result, Some(Ok(_))) {
            self.finished = true;
        }

        result
    }
}

#[cfg(test)]
#[path = "iterator_tests.rs"]
mod tests;
