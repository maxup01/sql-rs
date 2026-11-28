use super::*;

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
