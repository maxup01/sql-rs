use super::*;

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
