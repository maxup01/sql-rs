use super::*;

// Temporary directory removed when dropped, so a failing test doesn't leave files behind.
// The test name keeps directories of tests running in parallel apart
struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("sql-rs-storage-{}-{name}", std::process::id()));

        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();

        Self(path)
    }

    fn create_file(&self, name: &str) -> File {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(self.0.join(name))
            .unwrap()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read_all(file: &File) -> Vec<u8> {
    let mut buf = vec![0u8; file.metadata().unwrap().len() as usize];
    file.read_exact_at(&mut buf, 0).unwrap();
    buf
}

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
    let read_only = File::open(dir.0.join("rel_1.0")).unwrap();

    assert!(zero_pages(&read_only, PAGE_SIZE as u64, 2).is_err());

    let content = read_all(&file);
    assert_eq!(content.len(), PAGE_SIZE);
    assert!(content.iter().all(|&b| b == 0xAB));
}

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
