use ezceq_core::{
    read_ceq, CeqDocument, Detail, FieldValue, PartClass, PortData, ReadOptions, TextEncoding,
    TopologyStatus,
};

const MIXED: &[u8] = include_bytes!("../../../samples/synthetic/mixed-v7.ceq");
const FITTINGS: &[u8] = include_bytes!("../../../samples/synthetic/fittings-v7.ceq");
const CP932: ReadOptions = ReadOptions {
    encoding: TextEncoding::Cp932,
};

/// Modify a single complete source record, addressing fields by their spec item numbers.
fn modified(part: usize, edits: &[(usize, &[u8])]) -> Vec<u8> {
    let mut lines: Vec<_> = MIXED.split_inclusive(|&b| b == b'\n').collect();
    let edited: Vec<_> = edits
        .iter()
        .map(|(item, value)| (1 + 38 * part + item - 1, [*value, b"\r\n"].concat()))
        .collect();
    for (index, line) in &edited {
        lines[*index] = line;
    }
    lines.concat()
}

fn parsed(data: &[u8]) -> CeqDocument {
    read_ceq(data, &CP932).unwrap()
}

#[test]
fn mixed_pipe_and_duct_attributes() {
    let doc = parsed(MIXED);
    assert!(doc.diagnostics.is_empty());
    let straight = doc.parts[0].attributes.as_ref().unwrap();
    assert_eq!(straight.origin, Some([500., 0., 2005.]));
    assert_eq!(straight.system.as_deref(), Some("冷水送り"));
    let Detail::Pipe(pipe) = &straight.detail else {
        panic!("expected pipe")
    };
    assert_eq!(pipe.slope, Some(0.01));
    assert_eq!(pipe.usage.as_deref(), Some("A18"));
    assert_eq!(pipe.code[1].as_deref(), Some("01"));
    let ports = straight.ports.as_ref().unwrap();
    assert!(matches!(&ports[1].data, PortData::Referenced { target, .. } if target == "P00009"));
    assert!(matches!(ports[2].data, PortData::Unused));
    let reducer = doc.parts[2].attributes.as_ref().unwrap();
    let Detail::Pipe(pipe) = &reducer.detail else {
        panic!("expected pipe")
    };
    assert_eq!(
        pipe.nominal_by_port.as_deref(),
        Some([Some(50.), Some(25.)].as_slice())
    );
    assert_eq!(
        pipe.outside_diameter_by_port.as_deref(),
        Some([Some(60.5), None].as_slice())
    );
    for (index, key, expected) in [(1, "WA", 400.), (1, "HA", 200.), (3, "DA", 200.)] {
        let attrs = doc.parts[index].attributes.as_ref().unwrap();
        let Detail::Duct(duct) = &attrs.detail else {
            panic!("expected duct")
        };
        assert!(matches!(duct.dimensions.get(key), Some(FieldValue::Number(n)) if *n == expected));
    }
}

#[test]
fn material_codes_use_only_the_specified_ordinary_pipe_layouts() {
    use PartClass::*;
    for (code, class) in [
        ("A01/01/02", Some(StraightPipe)),
        ("A02/01/01", Some(StraightPipe)),
        ("A06/01/01", Some(StraightPipe)),
        ("A03/01/01", Some(StraightPipe)),
        ("A03/09/01", Some(StraightPipe)),
        ("B01/01/01", Some(PipeElbow)),
        ("B01/01/05", Some(PipeTee)),
        ("B03/01/01", Some(PipeElbow)),
        ("B03/01/02", Some(PipeElbow)),
        ("B03/01/03", Some(PipeSocket)),
        ("B03/01/04", Some(PipeTee)),
        ("B03/06/02", Some(PipeElbow)),
        ("B06/01/02", Some(PipeElbow)),
        // The Tfas sample uses a different size layout for this family-level code.
        ("A03/01/00", None),
        ("B03/01/05", None), // union
        ("B03/06/10", None), // drainage wye
        ("B01/02/01", Some(PipeElbow)),
        ("B01/02/02", Some(PipeElbow)),
        ("B01/02/05", Some(PipeTee)),
        ("B02/04/01", Some(PipeElbow)),
        ("B02/04/02", Some(PipeElbow)),
        ("B02/04/03", Some(PipeElbow)),
        ("B02/04/04", Some(ConcentricReducer)),
        ("B02/04/06", Some(PipeTee)),
        // The adjacent stainless code is an eccentric reducer.
        ("B02/04/05", None),
        ("A02/01/99", None),
    ] {
        let edits: Vec<_> = code
            .split('/')
            .zip(5..=7)
            .map(|(c, n)| (n, c.as_bytes()))
            .collect();
        let doc = parsed(&modified(0, &edits));
        let attrs = doc.parts[0].attributes.as_ref().unwrap();
        assert_eq!(attrs.class, class, "{code}");
        assert_eq!(attrs.ports.is_some(), class.is_some(), "{code}");
    }
}

#[test]
fn tfas_vlp_decodes_only_the_observed_two_end_layout() {
    let edits: &[(usize, &[u8])] = &[(5, b"A03"), (7, b"00"), (10, b""), (11, b"25"), (12, b"25")];
    let read = |exporter: &str, extra: &[(usize, &[u8])]| {
        let mut fields = edits.to_vec();
        fields.extend_from_slice(extra);
        let body = modified(0, &fields);
        let first = body.iter().position(|&c| c == b'\n').unwrap() + 1;
        let header = format!("3,50,7.0,012,D2P2,fixture,{exporter}\r\n");
        parsed(&[header.as_bytes(), &body[first..]].concat())
    };
    let tfas = "CADWe'll Tfas15 Build 3011";
    let doc = read(tfas, &[]);
    let attrs = doc.parts[0].attributes.as_ref().unwrap();
    assert_eq!(attrs.class, Some(PartClass::StraightPipe));
    let Detail::Pipe(pipe) = &attrs.detail else {
        panic!("expected pipe")
    };
    assert_eq!(
        pipe.nominal_by_port.as_deref(),
        Some([Some(25.); 2].as_slice())
    );
    assert_eq!(
        pipe.outside_diameter_by_port.as_deref(),
        Some([None; 2].as_slice())
    );
    assert_eq!(pipe.slope, Some(0.01));
    assert!(attrs.ports.as_ref().unwrap()[0].xyz().is_some());
    assert_eq!(doc.topology.connections.len(), 1);

    for (exporter, item, value) in [
        ("other exporter", 11, &b"25"[..]),
        (tfas, 8, b"1"),
        (tfas, 10, b"25,32"),
        (tfas, 11, b""),
        (tfas, 12, b"20"),
        (tfas, 12, b"25,32"),
        (tfas, 24, b"123"),
        (tfas, 30, b"0"),
        (tfas, 31, b"0,0,0,P00009"),
    ] {
        let doc = read(exporter, &[(item, value)]);
        let attrs = doc.parts[0].attributes.as_ref().unwrap();
        assert_eq!(
            attrs.unsupported_reason,
            Some("unmapped_code"),
            "{exporter}, item {item}"
        );
        assert!(attrs.ports.is_none());
    }
}

#[test]
fn pipe_elbow_and_tee_preserve_drawing_port_order() {
    let doc = parsed(FITTINGS);
    assert_eq!(doc.line_count, 77);
    assert!(doc.diagnostics.is_empty());
    let elbow = doc.parts[0].attributes.as_ref().unwrap();
    assert_eq!(elbow.class, Some(PartClass::PipeElbow));
    assert!(matches!(&elbow.estimate["ESN"], FieldValue::Text(s) if s == "機械室,東"));
    let tee = doc.parts[1].attributes.as_ref().unwrap();
    assert_eq!(tee.class, Some(PartClass::PipeTee));
    let ports = tee.ports.as_ref().unwrap();
    assert_eq!(ports[1].xyz(), Some([600., 100., 1800.]));
    assert_eq!(ports[2].xyz(), Some([500., 200., 1800.]));
    assert!(matches!(ports[3].data, PortData::Unused));
}

#[test]
fn special_header_and_unmapped_shapes_preserve_raw_without_inferred_ports() {
    for (part, edits, reason) in [
        (
            0,
            vec![
                (5, &b"B05"[..]),
                (7, &b"22"[..]),
                (10, b"200"),
                (11, b"100"),
                (12, b"50,25,1800,P00009,6.35,12.7,0,4"),
                (29, b"0"),
                (30, b"0"),
            ],
            "branch_header",
        ),
        (2, vec![(7, &b"99"[..])], "unmapped_code"),
        (1, vec![(6, &b"99"[..])], "unmapped_pattern"),
    ] {
        let data = modified(part, &edits);
        let doc = parsed(&data);
        assert!(!doc.has_errors());
        assert_eq!(doc.parts.len(), 4);
        let rec = &doc.parts[part];
        let attrs = rec.attributes.as_ref().unwrap();
        assert!(matches!(attrs.topology_status, TopologyStatus::Unsupported));
        assert!(attrs.ports.is_none() && attrs.class.is_none());
        assert_eq!(attrs.unsupported_reason, Some(reason));
        assert_eq!(doc.unsupported_counts[reason], 1);
        assert_eq!(
            doc.raw_record(rec.line).unwrap(),
            &data[rec.byte_range.clone()]
        );
        assert_eq!(doc.diagnostics[0].line, rec.line + 4);
    }
}

#[test]
fn single_line_unknown_size_and_unused_port_are_distinct() {
    let doc = parsed(&modified(
        0,
        &[(8, b"1"), (10, b"-1,"), (29, b"0,0,0,0"), (30, b"0,0,20,0")],
    ));
    // Both ends of P00001 are now open, while the reducer still points to it.
    assert_eq!(doc.diagnostics.len(), 1);
    assert_eq!(doc.diagnostics[0].code, "ONE_WAY_REFERENCE");
    let attrs = doc.parts[0].attributes.as_ref().unwrap();
    let Detail::Pipe(pipe) = &attrs.detail else {
        panic!("expected pipe")
    };
    assert_eq!(pipe.nominal_by_port.as_ref().unwrap(), &[None, Some(50.)]);
    assert!(pipe.slope.is_none()); // vertical
    let ports = attrs.ports.as_ref().unwrap();
    assert!(matches!(
        ports[0].data,
        PortData::Open { xyz: [0., 0., 0.] }
    ));
    assert!(matches!(ports[2].data, PortData::Unused));

    let doc = parsed(&modified(
        1,
        &[
            (26, b"1"),
            (7, b"HA=-1"),
            (24, b"WINDVELOCITY=1,FGK=1,MATERIAL=2"),
        ],
    ));
    let attrs = doc.parts[1].attributes.as_ref().unwrap();
    assert_eq!(attrs.class, Some(PartClass::StraightOvalDuct));
    let Detail::Duct(duct) = &attrs.detail else {
        panic!("expected duct")
    };
    assert!(matches!(duct.dimensions["HA"], FieldValue::Unavailable));
    assert!(doc.diagnostics.is_empty());
}

#[test]
fn named_values_and_bad_fields_preserve_source_positions() {
    let data = modified(
        1,
        &[
            (3, b"A\x81"),
            (8, b"WA=1e2"),
            (10, b"HA=500"),
            (11, b"XTEST=005"),
            (29, b"0,0,0,bad"),
        ],
    );
    let doc = parsed(&data);
    assert_eq!(doc.parts.len(), 4);
    assert!(doc.has_errors());
    let attrs = doc.parts[1].attributes.as_ref().unwrap();
    assert!(attrs.system.is_none());
    assert!(matches!(attrs.topology_status, TopologyStatus::Partial));
    assert!(matches!(
        attrs.ports.as_ref().unwrap()[1].data,
        PortData::Invalid
    ));
    let Detail::Duct(duct) = &attrs.detail else {
        panic!("expected duct")
    };
    assert!(matches!(duct.dimensions["HA"], FieldValue::Unavailable));
    assert!(matches!(duct.dimensions["XTEST"], FieldValue::Text(ref v) if v == "005"));
    let errors: Vec<_> = doc
        .diagnostics
        .iter()
        .map(|d| (d.code, d.item, d.line))
        .collect();
    for (code, item) in [
        ("INVALID_TEXT", 3),
        ("INVALID_FIELD", 8),
        ("DUPLICATE_KEY", 10),
        ("UNKNOWN_KEY", 11),
        ("INVALID_FIELD", 29),
    ] {
        assert!(errors.contains(&(code, Some(item), 39 + item)));
    }
    let bad = doc
        .diagnostics
        .iter()
        .find(|d| d.code == "INVALID_TEXT")
        .unwrap();
    assert_eq!(&data[bad.byte_range.clone()], b"\x81");
}

#[test]
fn acoustic_elbow_keeps_its_pattern_lining_and_two_end_sections() {
    for (material, class) in [
        (
            &b"MATERIAL=1,WINDVELOCITY=1,FGK=0"[..],
            PartClass::RectangularDuctElbow,
        ),
        (
            &b"MATERIAL=1,WINDVELOCITY=1,FGK=1"[..],
            PartClass::OvalDuctElbow,
        ),
    ] {
        let doc = parsed(&modified(
            1,
            &[
                (5, b"1"),
                (6, b"7"),
                (9, b"WB=350"),
                (10, b"HB=250"),
                (11, b"TW=25"),
                (12, b"TH=20"),
                (13, b"RA=90"),
                (24, material),
                (29, b"2350,1350,2400,0"),
            ],
        ));
        assert!(doc.diagnostics.is_empty());
        let attrs = doc.parts[1].attributes.as_ref().unwrap();
        assert_eq!(attrs.class, Some(class));
        let Detail::Duct(duct) = &attrs.detail else {
            panic!("expected duct")
        };
        assert_eq!(duct.pattern, [Some(1), Some(7)]);
        for (key, expected) in [
            ("WA", 400.),
            ("HA", 200.),
            ("WB", 350.),
            ("HB", 250.),
            ("TW", 25.),
            ("TH", 20.),
        ] {
            assert!(matches!(duct.dimensions[key], FieldValue::Number(n) if n == expected));
        }
        let ports = attrs.ports.as_ref().unwrap();
        assert_eq!(ports[0].xyz(), Some([2000., 1000., 2400.]));
        assert_eq!(ports[1].xyz(), Some([2350., 1350., 2400.]));
        assert!(matches!(ports[2].data, PortData::Unused));
        assert!(matches!(ports[3].data, PortData::Unused));
    }
}

#[test]
fn oval_flag_is_optional_but_conflicting_flags_are_diagnosed() {
    let doc = parsed(&modified(1, &[(24, b"MATERIAL=1,WINDVELOCITY=1")]));
    assert_eq!(
        doc.parts[1].attributes.as_ref().unwrap().class,
        Some(PartClass::StraightRectangularDuct)
    );
    let doc = parsed(&modified(1, &[(22, b"FGK=1")]));
    assert!(doc.parts[1].attributes.as_ref().unwrap().class.is_none());
    assert!(doc.diagnostics.iter().any(|d| d.code == "CONFLICTING_FGK"));
}

#[test]
fn openings_preserve_optional_values_and_comma_separated_coordinates() {
    let doc = parsed(&modified(
        1,
        &[
            (9, b"OPN=2"),
            (10, b"OP1=1,0,10,20,30,1,0,0,,,,125,"),
            (11, b"OP2=0,1,10,20,30,1,0,0,0,1,0,125,80"),
        ],
    ));
    assert!(doc.diagnostics.is_empty());
    let Detail::Duct(duct) = &doc.parts[1].attributes.as_ref().unwrap().detail else {
        panic!("expected duct")
    };
    let FieldValue::Components(round) = &duct.dimensions["OP1"] else {
        panic!("expected round opening")
    };
    assert_eq!(&round[8..], &[None, None, None, Some(125.), None]);
    let FieldValue::Components(rect) = &duct.dimensions["OP2"] else {
        panic!("expected rectangular opening")
    };
    assert_eq!(
        &rect[8..],
        &[Some(0.), Some(1.), Some(0.), Some(125.), Some(80.)]
    );
}

#[test]
fn round_fitting_patterns_have_distinct_classes_and_dimensions() {
    for (major, minor, class) in [
        (&b"11"[..], &b"1"[..], PartClass::RoundDuctElbow),
        (b"13", b"2", PartClass::RoundDuctReducer),
        (b"15", b"1", PartClass::RoundDuctTee),
    ] {
        let mut edits = vec![(5, major), (6, minor), (8, &b"DB=150"[..])];
        if class == PartClass::RoundDuctTee {
            edits.extend([
                (9, &b"DC=200"[..]),
                (30, b"3300,1250,2600,0"),
                (36, b"1,1,1,-1"),
                (37, b"0.5,0.5,0"),
            ]);
        }
        let doc = parsed(&modified(3, &edits));
        assert!(doc.diagnostics.is_empty());
        let attrs = doc.parts[3].attributes.as_ref().unwrap();
        assert_eq!(attrs.class, Some(class));
        let Detail::Duct(duct) = &attrs.detail else {
            panic!("expected duct")
        };
        assert!(matches!(duct.dimensions["DB"], FieldValue::Number(150.0)));
    }
}

#[test]
fn signed_slope_uses_the_xy_distance() {
    let doc = parsed(&modified(0, &[(29, b"10,10,100,0"), (30, b"13,14,99,0")]));
    let Detail::Pipe(pipe) = &doc.parts[0].attributes.as_ref().unwrap().detail else {
        panic!("expected pipe")
    };
    assert_eq!(pipe.slope, Some(-0.2));
}
