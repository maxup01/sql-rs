use super::*;
use std::io::Cursor;

// Frames are written out by hand as len u32 | crc u32 | payload, little-endian.
// The checksums were computed outside of this crate, with Python's zlib.crc32

// len 5 | crc32("hello") = 0x3610A686 | "hello"
const HELLO_FRAME: [u8; 13] = [
    5, 0, 0, 0, 0x86, 0xA6, 0x10, 0x36, b'h', b'e', b'l', b'l', b'o',
];

// len 3 | crc32([1, 2, 3]) = 0x55BC801D | [1, 2, 3]
const ONE_TWO_THREE_FRAME: [u8; 11] = [3, 0, 0, 0, 0x1D, 0x80, 0xBC, 0x55, 1, 2, 3];

// =============================================================================
// Format
// =============================================================================

// The frame layout is part of the on-disk WAL format. If one of these tests fails,
// WAL files written before the change can no longer be read

#[test]
fn header_size_is_unchanged() {
    assert_eq!(FRAME_HEADER_SIZE, 8);
}

#[test]
fn max_record_size_is_unchanged() {
    assert_eq!(MAX_RECORD_SIZE, 32_768);
}

#[test]
fn reads_little_endian_header() {
    let mut reader = Cursor::new(ONE_TWO_THREE_FRAME);

    let result = read_frame(&mut reader, 0, 11).unwrap();

    assert_eq!(result, Some((vec![1, 2, 3], 11)));
}

#[test]
fn rejects_big_endian_header() {
    let bytes = [0, 0, 0, 3, 0x55, 0xBC, 0x80, 0x1D, 1, 2, 3];
    let mut reader = Cursor::new(bytes);

    let result = read_frame(&mut reader, 0, 11).unwrap();

    assert_eq!(result, None);
}

// =============================================================================
// Valid frames
// =============================================================================

#[test]
fn reads_payload_and_next_position() {
    let mut reader = Cursor::new(HELLO_FRAME);

    let result = read_frame(&mut reader, 0, 13).unwrap();

    assert_eq!(result, Some((b"hello".to_vec(), 13)));
}

#[test]
fn reads_one_byte_payload() {
    // len 1 | crc32([0xAB]) = 0x930695ED | [0xAB]
    let bytes = [1, 0, 0, 0, 0xED, 0x95, 0x06, 0x93, 0xAB];
    let mut reader = Cursor::new(bytes);

    let result = read_frame(&mut reader, 0, 9).unwrap();

    assert_eq!(result, Some((vec![0xAB], 9)));
}

#[test]
fn reads_payload_of_max_record_size() {
    // len 32768 | crc32 of 32768 bytes of 0xAB = 0xB8063EF7 | payload
    let mut bytes = vec![0x00, 0x80, 0x00, 0x00, 0xF7, 0x3E, 0x06, 0xB8];
    bytes.extend(vec![0xAB; 32_768]);
    let mut reader = Cursor::new(&bytes);

    let (payload, next) = read_frame(&mut reader, 0, 32_776).unwrap().unwrap();

    assert_eq!(payload, vec![0xAB; 32_768]);
    assert_eq!(next, 32_776);
}

#[test]
fn reads_frame_at_non_zero_position() {
    // ONE_TWO_THREE_FRAME starts at 13, right after HELLO_FRAME
    let bytes = [HELLO_FRAME.as_slice(), &ONE_TWO_THREE_FRAME].concat();
    let mut reader = Cursor::new(&bytes);
    reader.set_position(13);

    let result = read_frame(&mut reader, 13, 24).unwrap();

    assert_eq!(result, Some((vec![1, 2, 3], 24)));
}

#[test]
fn reads_consecutive_frames_without_seeking() {
    // read_frame leaves the reader right after the frame, where the next one starts
    let bytes = [HELLO_FRAME.as_slice(), &ONE_TWO_THREE_FRAME].concat();
    let mut reader = Cursor::new(&bytes);

    let first = read_frame(&mut reader, 0, 24).unwrap();
    assert_eq!(first, Some((b"hello".to_vec(), 13)));
    assert_eq!(reader.position(), 13);

    let second = read_frame(&mut reader, 13, 24).unwrap();
    assert_eq!(second, Some((vec![1, 2, 3], 24)));
    assert_eq!(reader.position(), 24);

    let end = read_frame(&mut reader, 24, 24).unwrap();
    assert_eq!(end, None);
}

// =============================================================================
// End of the log
// =============================================================================

#[test]
fn empty_log_has_no_frame() {
    let mut reader = Cursor::new([]);

    let result = read_frame(&mut reader, 0, 0).unwrap();

    assert_eq!(result, None);
}

#[test]
fn position_at_end_has_no_frame() {
    let mut reader = Cursor::new(HELLO_FRAME);
    reader.set_position(13);

    let result = read_frame(&mut reader, 13, 13).unwrap();

    assert_eq!(result, None);
}

#[test]
fn partial_header_is_not_a_frame() {
    for len in 1..8 {
        let mut reader = Cursor::new(&HELLO_FRAME[..len]);

        let result = read_frame(&mut reader, 0, len as u64).unwrap();

        assert_eq!(result, None, "header cut to {len} bytes was read");
    }
}

#[test]
fn partial_payload_is_not_a_frame() {
    // A torn write: the header made it to disk but not the whole payload
    for len in 8..13 {
        let mut reader = Cursor::new(&HELLO_FRAME[..len]);

        let result = read_frame(&mut reader, 0, len as u64).unwrap();

        assert_eq!(result, None, "frame cut to {len} bytes was read");
    }
}

#[test]
fn zeroed_tail_is_not_a_frame() {
    // e.g. space the file system allocated but the write never filled
    let bytes = [HELLO_FRAME.as_slice(), &[0; 64]].concat();
    let mut reader = Cursor::new(&bytes);
    reader.set_position(13);

    let result = read_frame(&mut reader, 13, 77).unwrap();

    assert_eq!(result, None);
}

#[test]
fn frame_past_file_len_is_not_read() {
    // Only file_len counts, even when the reader has more bytes
    let mut reader = Cursor::new(HELLO_FRAME);

    let result = read_frame(&mut reader, 0, 12).unwrap();

    assert_eq!(result, None);
}

// =============================================================================
// Invalid frames
// =============================================================================

#[test]
fn rejects_zero_length() {
    let bytes = [
        0, 0, 0, 0, 0x86, 0xA6, 0x10, 0x36, b'h', b'e', b'l', b'l', b'o',
    ];
    let mut reader = Cursor::new(bytes);

    let result = read_frame(&mut reader, 0, 13).unwrap();

    assert_eq!(result, None);
}

#[test]
fn rejects_length_over_max_record_size() {
    // len 32769 | crc32 of 32769 bytes of 0xAB = 0xB067F46C | payload.
    // The whole payload is there and its checksum is right, only the size is too big
    let mut bytes = vec![0x01, 0x80, 0x00, 0x00, 0x6C, 0xF4, 0x67, 0xB0];
    bytes.extend(vec![0xAB; 32_769]);
    let mut reader = Cursor::new(&bytes);

    let result = read_frame(&mut reader, 0, 32_777).unwrap();

    assert_eq!(result, None);
}

#[test]
fn rejects_garbage_length() {
    // A huge len must be rejected before a buffer of that size is allocated
    let bytes = [
        0xFF, 0xFF, 0xFF, 0xFF, 0x86, 0xA6, 0x10, 0x36, b'h', b'e', b'l', b'l', b'o',
    ];
    let mut reader = Cursor::new(bytes);

    let result = read_frame(&mut reader, 0, 13).unwrap();

    assert_eq!(result, None);
}

#[test]
fn rejects_shorter_length() {
    // len says 4 of the 5 bytes, so the checksum of "hello" doesn't match "hell"
    let bytes = [
        4, 0, 0, 0, 0x86, 0xA6, 0x10, 0x36, b'h', b'e', b'l', b'l', b'o',
    ];
    let mut reader = Cursor::new(bytes);

    let result = read_frame(&mut reader, 0, 13).unwrap();

    assert_eq!(result, None);
}

#[test]
fn rejects_changed_payload() {
    for i in 8..13 {
        let mut bytes = HELLO_FRAME;
        bytes[i] ^= 0x01;
        let mut reader = Cursor::new(bytes);

        let result = read_frame(&mut reader, 0, 13).unwrap();

        assert_eq!(result, None, "payload with byte {i} changed was read");
    }
}

#[test]
fn rejects_changed_checksum() {
    for i in 4..8 {
        let mut bytes = HELLO_FRAME;
        bytes[i] ^= 0x01;
        let mut reader = Cursor::new(bytes);

        let result = read_frame(&mut reader, 0, 13).unwrap();

        assert_eq!(result, None, "checksum with byte {i} changed was read");
    }
}

#[test]
fn stops_at_first_invalid_frame() {
    // The second frame's payload is damaged, so reading stops there even though
    // a valid frame follows it
    let mut bytes = [
        HELLO_FRAME.as_slice(),
        &ONE_TWO_THREE_FRAME,
        &ONE_TWO_THREE_FRAME,
    ]
    .concat();
    bytes[13 + 8] ^= 0x01;
    let mut reader = Cursor::new(&bytes);

    let first = read_frame(&mut reader, 0, 35).unwrap();
    let second = read_frame(&mut reader, 13, 35).unwrap();

    assert_eq!(first, Some((b"hello".to_vec(), 13)));
    assert_eq!(second, None);
}

// =============================================================================
// I/O errors
// =============================================================================

#[test]
fn reader_shorter_than_file_len_is_an_error() {
    // file_len promises bytes the reader cannot give, which is an I/O problem, not a torn frame
    let mut reader = Cursor::new(&HELLO_FRAME[..6]);

    let error = read_frame(&mut reader, 0, 13).unwrap_err();

    assert!(matches!(error, WALError::Io(e) if e.kind() == std::io::ErrorKind::UnexpectedEof));
}

// =============================================================================
// Overflow
// =============================================================================

#[test]
fn header_ending_past_u64_max_is_an_error() {
    // position + 8 would overflow, e.g. for an LSN taken from a damaged checkpoint
    let mut reader = Cursor::new(HELLO_FRAME);

    let error = read_frame(&mut reader, u64::MAX - 3, u64::MAX).unwrap_err();

    assert!(matches!(
        error,
        WALError::RecordOverflow { lsn, size: 8 } if lsn == LogSequenceNumber(u64::MAX - 3)
    ));
}

#[test]
fn payload_ending_past_u64_max_is_an_error() {
    // The header fits below u64::MAX, but its 5 byte payload would end past it
    let mut reader = Cursor::new(HELLO_FRAME);

    let error = read_frame(&mut reader, u64::MAX - 10, u64::MAX).unwrap_err();

    assert!(matches!(
        error,
        WALError::RecordOverflow { lsn, size: 5 } if lsn == LogSequenceNumber(u64::MAX - 10)
    ));
}

#[test]
fn frame_ending_exactly_at_u64_max_is_read() {
    let mut reader = Cursor::new(HELLO_FRAME);

    let result = read_frame(&mut reader, u64::MAX - 13, u64::MAX).unwrap();

    assert_eq!(result, Some((b"hello".to_vec(), u64::MAX)));
}
