use crate::WALError;
use common::{LogSequenceNumber, PAGE_SIZE};
use std::io::Read;

// Each record is written as: len u32 | crc u32 | payload, little-endian,
// where len is the size of the payload and crc is its checksum
pub(crate) const FRAME_HEADER_SIZE: usize = 8;

// Largest payload a record may have
pub(crate) const MAX_RECORD_SIZE: usize = 2 * PAGE_SIZE;

// Reads the frame starting at position, where the reader must already be.
// Returns its payload and the position of the next frame, or None when there is
// no valid frame at position, which is the end of the valid log.
// A frame whose end would overflow u64 is an error, since no valid log can lead there
pub(crate) fn read_frame(
    reader: &mut impl Read,
    position: u64,
    file_len: u64,
) -> crate::Result<Option<(Vec<u8>, u64)>> {
    let header_end =
        position
            .checked_add(FRAME_HEADER_SIZE as u64)
            .ok_or(WALError::RecordOverflow {
                lsn: LogSequenceNumber(position),
                size: FRAME_HEADER_SIZE,
            })?;

    if header_end > file_len {
        return Ok(None);
    }

    let mut len_bytes = [0u8; 4];
    reader.read_exact(&mut len_bytes)?;

    let mut crc_bytes = [0u8; 4];
    reader.read_exact(&mut crc_bytes)?;

    let len = u32::from_le_bytes(len_bytes) as usize;
    let crc = u32::from_le_bytes(crc_bytes);

    if len == 0 || len > MAX_RECORD_SIZE {
        return Ok(None);
    }

    let record_end = header_end
        .checked_add(len as u64)
        .ok_or(WALError::RecordOverflow {
            lsn: LogSequenceNumber(position),
            size: len,
        })?;

    if record_end > file_len {
        return Ok(None);
    }

    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;

    if crc32fast::hash(&payload) != crc {
        return Ok(None);
    }

    Ok(Some((payload, record_end)))
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
