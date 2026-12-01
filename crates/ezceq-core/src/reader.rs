use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use serde::Serialize;

use crate::{
    Attributes, CeqError, Header, PortLocation, ReadOptions, ReferenceDetail, TextEncoding,
    Topology,
};

const RECORD_LINES: usize = 38;

#[derive(Debug, Serialize)]
pub struct CeqDocument {
    pub schema_version: u8,
    pub encoding: TextEncoding,
    pub header: Header,
    pub line_count: usize,
    pub parts: Vec<PartRecord>,
    pub actual_counts: BTreeMap<char, usize>,
    pub unsupported_counts: BTreeMap<&'static str, usize>,
    #[serde(flatten)]
    pub topology: Topology,
    pub diagnostics: Vec<Diagnostic>,
    pub unparsed_range: Option<Range<usize>>,
    #[serde(skip)]
    source: Vec<u8>,
}

impl CeqDocument {
    /// Original 38 lines, including their original line endings.
    pub fn raw_record(&self, start_line: usize) -> Option<&[u8]> {
        let index = self
            .parts
            .binary_search_by_key(&start_line, |part| part.line)
            .ok()?;
        self.source.get(self.parts[index].byte_range.clone())
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }
}

#[derive(Debug, Serialize)]
pub struct PartRecord {
    pub id: String,
    pub block: String,
    pub kind: char,
    pub line: usize,
    pub byte_range: Range<usize>,
    pub end_flag: Option<u8>,
    pub status: &'static str,
    #[serde(flatten)]
    pub attributes: Option<Attributes>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Debug, Serialize)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub line: usize,
    pub item: Option<usize>,
    pub byte_range: Range<usize>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<Box<ReferenceDetail>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Line<'a> {
    raw: &'a [u8],
    number: usize,
    offset: usize,
}

impl Line<'_> {
    pub(crate) fn content(&self) -> &[u8] {
        self.raw
            .strip_suffix(b"\r\n")
            .or_else(|| self.raw.strip_suffix(b"\n"))
            .unwrap_or(self.raw)
    }

    fn end(&self) -> usize {
        self.offset + self.raw.len()
    }

    pub(crate) fn port_location(&self, item: usize) -> PortLocation {
        PortLocation {
            line: self.number,
            item,
            byte_range: self.offset..self.end(),
        }
    }

    pub(crate) fn diagnostic(
        &self,
        code: &'static str,
        severity: Severity,
        item: Option<usize>,
        message: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic {
            code,
            severity,
            line: self.number,
            item,
            byte_range: self.offset..self.end(),
            message: message.into(),
            reference: None,
        }
    }
}

pub(crate) fn is_part_key(value: &[u8]) -> bool {
    value.len() == 6 && value[0].is_ascii_uppercase() && value[1..].iter().all(u8::is_ascii_digit)
}

fn is_definition(value: &[u8]) -> bool {
    value.len() == 20
        && is_part_key(&value[..6])
        && value[6..8]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && value[8..].iter().all(u8::is_ascii_digit)
}

/// Read a byte stream once in physical-line order. Header errors are fatal;
/// errors in a recognizable document are attached to the partial result.
pub fn read_ceq(data: &[u8], options: &ReadOptions) -> Result<CeqDocument, CeqError> {
    let mut offset = 0;
    let mut line_count = 0;
    let mut bare_lf = None;
    let mut unterminated = None;
    let mut lines = data
        .split_inclusive(|&b| b == b'\n')
        .map(|raw| {
            line_count += 1;
            let line = Line {
                raw,
                number: line_count,
                offset,
            };
            if !raw.ends_with(b"\n") {
                unterminated = Some(line);
            } else if !raw.ends_with(b"\r\n") {
                bare_lf.get_or_insert(line);
            }
            offset += raw.len();
            line
        })
        .peekable();

    let first = lines.next().ok_or(CeqError::InvalidHeader {
        offset: 0,
        reason: "empty file",
    })?;
    let header = Header::parse(first.content(), options.encoding)?;
    let mut doc = CeqDocument {
        schema_version: 1,
        encoding: options.encoding,
        header,
        line_count: 0,
        parts: Vec::new(),
        actual_counts: BTreeMap::new(),
        unsupported_counts: BTreeMap::new(),
        topology: Topology::default(),
        diagnostics: Vec::new(),
        unparsed_range: None,
        source: data.to_vec(),
    };

    let mut by_id: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut group = Vec::with_capacity(RECORD_LINES);
    let mut next = lines.next();
    while let Some(start) = next {
        group.clear();
        group.push(start);
        group.extend(lines.by_ref().take(RECORD_LINES - 1));
        next = lines.next();
        let after_next = lines.peek().copied();
        match read_record(&group, next, after_next, &mut doc.diagnostics) {
            Ok(mut part) => {
                // Header::parse accepts version 7.0 only. Decode attributes only after
                // confirming the complete record, so a corrupt field cannot shift later parts.
                part.attributes = crate::v7::read(
                    part.kind,
                    &group,
                    options.encoding,
                    &doc.header.exporter,
                    &mut doc.diagnostics,
                );
                let unsupported = match &part.attributes {
                    Some(attributes) => attributes.unsupported_reason,
                    None => Some("unsupported_type"),
                };
                if let Some(reason) = unsupported {
                    *doc.unsupported_counts.entry(reason).or_default() += 1;
                }
                let records = by_id.entry(part.id.clone()).or_default();
                if !records.is_empty() {
                    doc.diagnostics.push(start.diagnostic(
                        "DUPLICATE_ID",
                        Severity::Error,
                        Some(1),
                        format!("repeated part key {}", part.id),
                    ));
                }
                records.push(doc.parts.len());
                *doc.actual_counts.entry(part.kind).or_default() += 1;
                doc.parts.push(part);
            }
            Err(diagnostic) => {
                doc.diagnostics.push(diagnostic);
                doc.unparsed_range = Some(start.offset..data.len());
                // Account for all physical lines even when framing has stopped.
                lines.for_each(drop);
                break;
            }
        }
    }
    doc.line_count = line_count;
    if let Some(line) = bare_lf {
        doc.diagnostics.push(line.diagnostic(
            "LF_LINE_ENDING",
            Severity::Warning,
            None,
            "expected CRLF; first bare LF",
        ));
    }
    if let Some(line) = unterminated {
        doc.diagnostics.push(line.diagnostic(
            "MISSING_FINAL_NEWLINE",
            Severity::Warning,
            None,
            "final line has no terminator",
        ));
    }
    let kinds: BTreeSet<_> = doc
        .header
        .declared_counts
        .keys()
        .chain(doc.actual_counts.keys())
        .collect();
    for kind in kinds {
        let declared = doc.header.declared_counts.get(kind).copied().unwrap_or(0);
        let actual = doc.actual_counts.get(kind).copied().unwrap_or(0);
        if declared != actual {
            doc.diagnostics.push(first.diagnostic(
                "COUNT_MISMATCH",
                Severity::Error,
                None,
                format!("{kind}: declared {declared}, framed {actual}"),
            ));
        }
    }
    doc.topology = crate::topology::resolve(
        &doc.parts,
        &by_id,
        data,
        doc.unparsed_range.is_some(),
        &mut doc.diagnostics,
    );
    Ok(doc)
}

fn read_record(
    group: &[Line<'_>],
    next: Option<Line<'_>>,
    after_next: Option<Line<'_>>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<PartRecord, Diagnostic> {
    let start = group[0];
    if !is_definition(start.content()) {
        return Err(start.diagnostic(
            "INVALID_DEFINITION",
            Severity::Error,
            Some(1),
            "invalid part definition at record boundary",
        ));
    }
    if group.len() != RECORD_LINES {
        return Err(start.diagnostic(
            "INCOMPLETE_RECORD",
            Severity::Error,
            Some(1),
            format!("expected 38 lines, found {}", group.len()),
        ));
    }
    let last = group[RECORD_LINES - 1];
    let flag = match last.content() {
        b"0" => Some(0),
        b"1" => Some(1),
        _ => None,
    };
    // A missing/extra field can bring the following definition into this
    // record, or push this record's flag into the next one's first line.
    if let Some(next) = next {
        let displaced_flag = matches!(next.content(), b"0" | b"1")
            && after_next.is_none_or(|line| is_definition(line.content()));
        if !is_definition(next.content())
            && (flag.is_none()
                || displaced_flag
                || group[1..].iter().any(|l| is_definition(l.content())))
        {
            return Err(last.diagnostic(
                "RECORD_ALIGNMENT",
                Severity::Error,
                Some(38),
                "cannot confirm the 38-line record boundary",
            ));
        }
    }
    match flag {
        None => diagnostics.push(last.diagnostic(
            "INVALID_END_FLAG",
            Severity::Error,
            Some(38),
            "end flag must be 0 or 1",
        )),
        Some(0) if next.is_some() => diagnostics.push(last.diagnostic(
            "EARLY_END_FLAG",
            Severity::Error,
            Some(38),
            "final flag before end of file",
        )),
        Some(1) if next.is_none() => diagnostics.push(last.diagnostic(
            "MISSING_FINAL_FLAG",
            Severity::Error,
            Some(38),
            "continuation flag at end of file",
        )),
        _ => {}
    }
    let block = std::str::from_utf8(start.content()).expect("ASCII definition");
    let kind = char::from(block.as_bytes()[0]);
    let status = if matches!(kind, 'P' | 'D') {
        "framed"
    } else {
        diagnostics.push(start.diagnostic(
            "UNSUPPORTED_TYPE",
            Severity::Warning,
            Some(1),
            format!("preserved raw record for type {kind}"),
        ));
        "unsupported_type"
    };
    Ok(PartRecord {
        id: block[..6].to_owned(),
        block: block.to_owned(),
        kind,
        line: start.number,
        byte_range: start.offset..last.end(),
        end_flag: flag,
        status,
        attributes: None,
    })
}
