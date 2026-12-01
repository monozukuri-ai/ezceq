use ezceq_core::{read_ceq, CeqDocument, Diagnostic, ReadOptions, TextEncoding};
use serde_json::{json, Value};

const MIXED: &[u8] = include_bytes!("../../../samples/synthetic/mixed-v7.ceq");
const EXPECTED: &str = include_str!("../../../samples/synthetic/mixed-v7.expected.json");
const FITTINGS: &[u8] = include_bytes!("../../../samples/synthetic/fittings-v7.ceq");

fn read(input: &[u8]) -> CeqDocument {
    read_ceq(
        input,
        &ReadOptions {
            encoding: TextEncoding::Cp932,
        },
    )
    .unwrap()
}

// Physical lines 30/31 and 106/107 contain the two pipes' first and second ports.
fn edited(edits: &[(usize, &str)]) -> Vec<u8> {
    let mut lines: Vec<_> = MIXED
        .split_inclusive(|&b| b == b'\n')
        .map(|l| l.to_vec())
        .collect();
    for &(line, value) in edits {
        lines[line - 1] = [value.as_bytes(), b"\r\n"].concat();
    }
    lines.concat()
}

fn at(doc: &CeqDocument, line: usize) -> &Diagnostic {
    doc.diagnostics
        .iter()
        .find(|d| d.line == line && d.reference.is_some())
        .unwrap()
}

#[test]
fn fixture_has_one_undirected_connection_and_separate_raw_slot_counts() {
    let doc = read(MIXED);
    let want: Value = serde_json::from_str(EXPECTED).unwrap();
    assert!(doc.diagnostics.is_empty());
    assert_eq!(
        json!(doc.topology.port_slot_counts),
        want["port_slot_counts"]
    );
    assert_eq!(json!(doc.topology.connections), want["connections"]);

    let doc = read(FITTINGS);
    assert!(doc.diagnostics.is_empty() && doc.topology.connections.is_empty());
    assert_eq!(
        json!(doc.topology.port_slot_counts),
        json!({"unused":3,"open":5,"referenced":0})
    );
}

#[test]
fn forward_backward_and_several_connections_sort_by_part_key_and_port() {
    let input = edited(&[
        (30, "+012.,0.0,-0.00,P00009"),
        (107, "12.0,-00,+.0,P00001"),
        (68, "40,50,60,D00042"),
        (143, "40,50,60,D00025"),
    ]);
    let expected = json!([
        {"a":["D00025",2],"b":["D00042",1]},
        {"a":["P00001",1],"b":["P00009",2]},
        {"a":["P00001",2],"b":["P00009",1]}
    ]);
    let mut lines = input.split_inclusive(|&b| b == b'\n');
    let mut reordered = lines.next().unwrap().to_vec();
    let records: Vec<_> = lines.collect();
    for (i, group) in records.chunks_exact(38).rev().enumerate() {
        reordered.extend(group[..37].concat());
        reordered.extend(if i == 3 { b"0\r\n" } else { b"1\r\n" });
    }
    for file in [input, reordered] {
        let doc = read(&file);
        assert!(doc.diagnostics.is_empty());
        assert_eq!(json!(doc.topology.connections), expected);
    }
}

#[test]
fn one_way_and_proximity_never_create_edges() {
    let doc = read(&edited(&[(106, "1000,0,2010,0")]));
    assert!(!doc.has_errors() && doc.topology.connections.is_empty());
    let diag = at(&doc, 31);
    assert_eq!(diag.code, "ONE_WAY_REFERENCE");
    let r = diag.reference.as_ref().unwrap();
    assert_eq!(r.target_line, Some(78));
    assert!(r.reverse_candidates.is_empty());
    assert_eq!(doc.topology.port_slot_counts.referenced, 1);

    let doc = read(&edited(&[(31, "1000,0,2010,0"), (106, "1000,0,2010,0")]));
    assert!(doc.diagnostics.is_empty() && doc.topology.connections.is_empty());
}

#[test]
fn dangling_and_unparsed_target_are_distinguished_at_the_source_line() {
    let input = edited(&[(31, "1000,0,2010,P99999")]);
    let doc = read(&input);
    let d = at(&doc, 31);
    assert_eq!((d.code, d.item), ("MISSING_TARGET", Some(30)));
    assert_eq!(&input[d.byte_range.clone()], b"1000,0,2010,P99999\r\n");
    let r = d.reference.as_ref().unwrap();
    assert_eq!(r.target, "P99999");
    assert!(r.target_line.is_none() && doc.has_errors());
    assert!(doc.topology.connections.is_empty());

    // Truncate before P00009 has a complete record. Its definition is not indexed.
    let prefix: Vec<_> = MIXED
        .split_inclusive(|&b| b == b'\n')
        .take(79)
        .flatten()
        .copied()
        .collect();
    let doc = read(&prefix);
    assert!(doc.unparsed_range.is_some() && doc.topology.connections.is_empty());
    assert_eq!(at(&doc, 31).code, "TARGET_NOT_IN_PARSED_RECORDS");
}

#[test]
fn mismatch_preserves_reverse_port_line_and_signed_xyz_difference() {
    let doc = read(&edited(&[(106, "999,0.5,2010.25,P00001")]));
    assert!(doc.topology.connections.is_empty() && !doc.has_errors());
    for (line, reverse_line, delta) in [(31, 106, [-1., 0.5, 0.25]), (106, 31, [1., -0.5, -0.25])] {
        let d = at(&doc, line);
        assert_eq!(d.code, "COORDINATE_MISMATCH");
        let candidates = &d.reference.as_ref().unwrap().reverse_candidates;
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].line, reverse_line);
        assert_eq!(candidates[0].delta_xyz, delta.map(Some));
        assert!(!candidates[0].same_xyz);
    }
    // Distinct written coordinates that produce the same binary64 value.
    let doc = read(&edited(&[(106, "1000.00000000000000001,0,2010,P00001")]));
    assert!(doc.topology.connections.is_empty());
    let d = at(&doc, 31);
    assert_eq!(d.code, "COORDINATE_MISMATCH");
    assert_eq!(
        d.reference.as_ref().unwrap().reverse_candidates[0].delta_xyz,
        [None, Some(0.0), Some(0.0)]
    );
}

#[test]
fn same_coordinate_competition_blocks_the_pair_in_both_directions() {
    let doc = read(&edited(&[(107, "1000,0,2010,P00001")]));
    assert!(doc.topology.connections.is_empty());
    assert_eq!(doc.topology.port_slot_counts.referenced, 3);
    assert_eq!(doc.diagnostics.len(), 3);
    assert!(doc.diagnostics.iter().all(|d| d.code == "AMBIGUOUS_PORTS"));
    let reverse = &at(&doc, 31).reference.as_ref().unwrap().reverse_candidates;
    assert_eq!(
        reverse
            .iter()
            .map(|p| (p.port, p.line, p.same_xyz))
            .collect::<Vec<_>>(),
        [(1, 106, true), (2, 107, true)]
    );
    assert_eq!(
        at(&doc, 106)
            .reference
            .as_ref()
            .unwrap()
            .competing_source_lines,
        [107]
    );
    assert_eq!(
        at(&doc, 107)
            .reference
            .as_ref()
            .unwrap()
            .competing_source_lines,
        [106]
    );
}

#[test]
fn duplicate_part_definitions_are_not_disambiguated_by_coordinates() {
    let doc = read(&edited(&[
        (116, "D00025ZZ202611220930"),
        (31, "1000,0,2010,D00025"),
        (67, "1000,0,2010,P00001"),
        (106, "1000,0,2010,0"),
    ]));
    assert!(doc.has_errors() && doc.topology.connections.is_empty());
    assert_eq!(doc.topology.duplicate_ids["D00025"], [40, 116]);
    assert_eq!(at(&doc, 31).code, "AMBIGUOUS_TARGET");
    assert!(at(&doc, 31)
        .reference
        .as_ref()
        .unwrap()
        .target_line
        .is_none());
    assert_eq!(at(&doc, 67).code, "AMBIGUOUS_SOURCE");
    assert_eq!(
        at(&doc, 67).reference.as_ref().unwrap().target_line,
        Some(2)
    );
}

#[test]
fn unsupported_invalid_and_self_references_are_not_connections() {
    let unsupported = read(&edited(&[(82, "B05"), (83, "01"), (84, "22")]));
    assert!(!unsupported.has_errors() && unsupported.topology.connections.is_empty());
    assert_eq!(
        json!(unsupported.topology.port_slot_counts),
        json!({"unused":6,"open":5,"referenced":1})
    );
    let d = at(&unsupported, 31);
    assert_eq!(d.code, "UNSUPPORTED_TARGET");
    assert_eq!(
        d.reference.as_ref().unwrap().unsupported_reason,
        Some("branch_header")
    );

    let invalid = read(&edited(&[(107, "1000,0,bad,P00001")]));
    assert!(invalid.has_errors() && invalid.topology.connections.is_empty());
    assert_eq!(invalid.topology.port_slot_counts.invalid, 1);
    assert_eq!(at(&invalid, 31).code, "INCOMPLETE_PORTS");

    let own = read(&edited(&[(31, "1000,0,2010,P00001")]));
    assert!(own.has_errors() && own.topology.connections.is_empty());
    assert_eq!(at(&own, 31).code, "SELF_REFERENCE");
}
