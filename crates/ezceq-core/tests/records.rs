use ezceq_core::{read_ceq, CeqDocument, CeqError, ReadOptions, TextEncoding};
use serde_json::{json, Value};

const SAMPLE: &[u8] = include_bytes!("../../../samples/synthetic/mixed-v7.ceq");
const EXPECTED: &str = include_str!("../../../samples/synthetic/mixed-v7.expected.json");
const CP932: ReadOptions = ReadOptions {
    encoding: TextEncoding::Cp932,
};

fn record_lines() -> Vec<Vec<u8>> {
    SAMPLE
        .split_inclusive(|&b| b == b'\n')
        .map(<[u8]>::to_vec)
        .collect()
}

fn diagnostic_codes(doc: &CeqDocument) -> Vec<&str> {
    doc.diagnostics.iter().map(|d| d.code).collect()
}

#[test]
fn reads_fixture_in_file_order_with_exact_source_ranges() {
    let expected: Value = serde_json::from_str(EXPECTED).unwrap();
    let doc = read_ceq(SAMPLE, &CP932).unwrap();
    assert_eq!(json!(doc.header), expected["header"]);
    assert_eq!(
        json!(doc.actual_counts),
        expected["header"]["declared_counts"]
    );
    assert_eq!(doc.line_count, 153);
    assert!(doc.diagnostics.is_empty());
    assert!(doc.unparsed_range.is_none());
    let lines = record_lines();
    assert_eq!(doc.parts.len(), 4);
    for (index, part) in doc.parts.iter().enumerate() {
        let expect = &expected["parts"][index];
        assert_eq!(part.id, expect["id"]);
        assert_eq!(part.block, expect["block"]);
        assert_eq!(json!(part.line), expect["line"]);
        assert_eq!(part.end_flag, Some(u8::from(index < 3)));
        let record = lines[part.line - 1..part.line - 1 + 38].concat();
        assert_eq!(&SAMPLE[part.byte_range.clone()], record);
        assert_eq!(doc.raw_record(part.line).unwrap(), record);
    }
    assert!(doc.raw_record(3).is_none());
}

#[test]
fn missing_and_extra_empty_fields_stop_at_the_first_uncertain_record() {
    for insert in [false, true] {
        let mut lines = record_lines();
        assert_eq!(lines[42], b"\r\n");
        if insert {
            lines.insert(42, b"\r\n".to_vec());
        } else {
            lines.remove(42);
        }
        let input = lines.concat();
        let doc = read_ceq(&input, &CP932).unwrap();
        assert_eq!(doc.line_count, lines.len());
        assert_eq!(doc.parts.len(), 1);
        assert_eq!(
            doc.unparsed_range,
            Some(lines[..39].concat().len()..input.len())
        );
        assert!(diagnostic_codes(&doc).contains(&"RECORD_ALIGNMENT"));
        assert!(diagnostic_codes(&doc).contains(&"COUNT_MISMATCH"));
    }
}

#[test]
fn partial_last_record_and_invalid_first_definition_are_not_counted() {
    let mut lines = record_lines();
    lines.pop();
    let doc = read_ceq(&lines.concat(), &CP932).unwrap();
    assert_eq!(doc.parts.len(), 3);
    assert!(diagnostic_codes(&doc).contains(&"INCOMPLETE_RECORD"));
    assert_eq!(doc.diagnostics[0].line, 116);
    lines[1] = b"P00001\r\n".to_vec();
    let doc = read_ceq(&lines.concat(), &CP932).unwrap();
    assert!(doc.parts.is_empty());
    assert_eq!(doc.diagnostics[0].code, "INVALID_DEFINITION");
}

#[test]
fn malformed_second_definition_keeps_the_complete_first_record() {
    let mut lines = record_lines();
    lines[39] = b"0\r\n".to_vec();
    let data = lines.concat();
    let doc = read_ceq(&data, &CP932).unwrap();
    assert_eq!(doc.parts.len(), 1);
    assert_eq!(doc.diagnostics[0].code, "INVALID_DEFINITION");
    assert_eq!(doc.diagnostics[0].line, 40);
    assert_eq!(
        doc.unparsed_range,
        Some(lines[..39].concat().len()..data.len())
    );
}

#[test]
fn checks_final_flags_and_counts_independently_of_framing() {
    let mut lines = record_lines();
    lines[0] = b"0,1,7.0,003,D3P1,,\r\n".to_vec();
    lines[38] = b"0\r\n".to_vec();
    lines[76] = b"9\r\n".to_vec();
    lines[152] = b"1\r\n".to_vec();
    let doc = read_ceq(&lines.concat(), &CP932).unwrap();
    assert_eq!(doc.parts.len(), 4);
    assert!(doc.has_errors());
    let diagnostics: Vec<_> = doc.diagnostics.iter().map(|d| (d.code, d.line)).collect();
    assert_eq!(
        diagnostics,
        [
            ("EARLY_END_FLAG", 39),
            ("INVALID_END_FLAG", 77),
            ("MISSING_FINAL_FLAG", 153),
            ("COUNT_MISMATCH", 1),
            ("COUNT_MISMATCH", 1)
        ]
    );
}

#[test]
fn preserves_unknown_types_and_repeated_short_keys() {
    let mut lines = record_lines();
    lines[0] = b"3,50,7.0,001,D1P2X1,,\r\n".to_vec();
    lines[39][0] = b'X';
    lines[77][..6].copy_from_slice(b"P00001");
    let data = lines.concat();
    let doc = read_ceq(&data, &CP932).unwrap();
    assert_eq!(doc.parts.len(), 4);
    assert_eq!(doc.parts[1].status, "unsupported_type");
    assert_eq!(doc.actual_counts[&'X'], 1);
    assert_eq!(doc.raw_record(40).unwrap(), lines[39..77].concat());
    assert_eq!(
        diagnostic_codes(&doc),
        [
            "UNSUPPORTED_TYPE",
            "DUPLICATE_ID",
            "MISSING_TARGET",
            "AMBIGUOUS_TARGET"
        ]
    );
    assert_eq!(doc.topology.duplicate_ids["P00001"], [2, 78]);
    assert!(doc.topology.connections.is_empty());
}

#[test]
fn preserves_line_ranges_for_lf_and_an_unterminated_final_flag() {
    let mut data = SAMPLE.to_vec();
    data.retain(|&b| b != b'\r');
    data.pop();
    let doc = read_ceq(&data, &CP932).unwrap();
    assert!(!doc.has_errors());
    assert_eq!(doc.line_count, 153);
    assert_eq!(doc.parts.len(), 4);
    assert_eq!(doc.parts[3].byte_range.end, data.len());
    assert!(doc.raw_record(116).unwrap().ends_with(b"\n0"));
    assert_eq!(
        diagnostic_codes(&doc),
        ["LF_LINE_ENDING", "MISSING_FINAL_NEWLINE"]
    );
}

#[test]
fn header_errors_and_unsupported_versions_are_distinct() {
    for input in [
        b"".as_slice(),
        b"1,50,7.0",
        b"0,50,7.0,001,,,CAD,EXTRA",
        b"4,50,7.0,001,,,CAD",
        b"1,0,7.0,001,,,CAD",
        b"1,1000,7.0,001,,,CAD",
        b"1,50,7.0,01,,,CAD",
        b"1,50,7.0,001,,,CAD\rP00001",
        b"1,50,7.0,001,D1D1,,CAD",
        b"1,50,7.0,001,1P,,CAD",
        b"1,50,7.0,001,D,,CAD",
        b"1,50,7.0,001,P9999999999999999999999999,,CAD",
    ] {
        assert!(
            matches!(read_ceq(input, &CP932), Err(CeqError::InvalidHeader { .. })),
            "{input:?}"
        );
    }
    assert!(
        matches!(read_ceq(b"0,1,6.1,001,,,CAD", &CP932), Err(CeqError::UnsupportedVersion(v)) if v=="6.1")
    );
    let empty = read_ceq(b"3,50,7.0,001,,,CAD\r\n", &CP932).unwrap();
    assert!(empty.parts.is_empty() && empty.diagnostics.is_empty());
}
