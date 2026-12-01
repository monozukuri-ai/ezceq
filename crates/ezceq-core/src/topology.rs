//! Resolve the directed CEQ part keys to undirected pairs of physical ports.
use std::collections::BTreeMap;

use serde::ser::SerializeSeq;
use serde::{Serialize, Serializer};

use crate::{Diagnostic, PartRecord, Port, PortData, Severity};

#[derive(Debug, Default, Serialize)]
pub struct Topology {
    pub port_slot_counts: PortSlotCounts,
    pub connections: Vec<Connection>,
    /// Definition lines for non-unique keys, shared by all referring ports.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub duplicate_ids: BTreeMap<String, Vec<usize>>,
}

#[derive(Debug, Default, Serialize)]
pub struct PortSlotCounts {
    pub unused: usize,
    pub open: usize,
    pub referenced: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub invalid: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Debug, Ord, PartialOrd, Eq, PartialEq, Serialize)]
pub struct Connection {
    pub a: Endpoint,
    pub b: Endpoint,
}

#[derive(Debug, Ord, PartialOrd, Eq, PartialEq)]
pub struct Endpoint {
    pub id: String,
    pub port: usize,
}

impl Endpoint {
    fn new(id: &str, port: usize) -> Self {
        Self {
            id: id.to_owned(),
            port,
        }
    }
}

// The public form is [part key, port number] in both JSON and Python.
impl Serialize for Endpoint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(2))?;
        seq.serialize_element(&self.id)?;
        seq.serialize_element(&self.port)?;
        seq.end()
    }
}

#[derive(Debug, Serialize)]
pub struct ReferenceDetail {
    pub source: Endpoint,
    pub target: String,
    /// Definition line if the target is unique among the framed records.
    pub target_line: Option<usize>,
    pub reverse_candidates: Vec<ReverseCandidate>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub competing_source_lines: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported_reason: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct ReverseCandidate {
    pub port: usize,
    pub line: usize,
    pub same_xyz: bool,
    /// Candidate minus source in drawing units. None if not representable with f64.
    #[serde(serialize_with = "crate::v7::model::list")]
    pub delta_xyz: [Option<f64>; 3],
}

fn ports(part: &PartRecord) -> Option<&[Port; 4]> {
    part.attributes.as_ref()?.ports.as_ref()
}

fn refers_to(port: &Port, id: &str) -> bool {
    matches!(&port.data, PortData::Referenced { target, .. } if target == id)
}

// number() has already validated these three fields as finite plain decimals.
// Normalize the written numbers so even decimals rounded to the same f64
// cannot accidentally create a connection.
fn decimal_key(field: &[u8]) -> (bool, &[u8], &[u8]) {
    let field = field.trim_ascii();
    let negative = field.starts_with(b"-");
    let digits = field
        .strip_prefix(b"-")
        .or_else(|| field.strip_prefix(b"+"))
        .unwrap_or(field);
    let mut parts = digits.splitn(2, |&b| b == b'.');
    let mut whole = parts.next().unwrap_or_default();
    let mut fraction = parts.next().unwrap_or_default();
    while let Some(rest) = whole.strip_prefix(b"0") {
        whole = rest;
    }
    while let Some(rest) = fraction.strip_suffix(b"0") {
        fraction = rest;
    }
    (
        negative && !(whole.is_empty() && fraction.is_empty()),
        whole,
        fraction,
    )
}

struct Resolver<'a> {
    parts: &'a [PartRecord],
    by_id: &'a BTreeMap<String, Vec<usize>>,
    bytes: &'a [u8],
    has_unparsed_tail: bool,
}

#[derive(Clone, Copy)]
enum Issue {
    MissingTarget,
    UnparsedTarget,
    DuplicateTarget,
    DuplicateSource,
    SelfReference,
    UnsupportedTarget,
    IncompletePorts,
    OneWay,
    DifferentCoordinates,
    AmbiguousPorts,
}

impl Issue {
    fn diagnostic(self) -> (&'static str, Severity, &'static str) {
        use Severity::{Error, Warning};
        match self {
            Self::MissingTarget => ("MISSING_TARGET", Error, "target part is missing"),
            Self::UnparsedTarget => (
                "TARGET_NOT_IN_PARSED_RECORDS",
                Warning,
                "target not found in the parsed prefix",
            ),
            Self::DuplicateTarget => (
                "AMBIGUOUS_TARGET",
                Error,
                "target part key has multiple definitions",
            ),
            Self::DuplicateSource => (
                "AMBIGUOUS_SOURCE",
                Error,
                "source part key has multiple definitions",
            ),
            Self::SelfReference => ("SELF_REFERENCE", Error, "port refers to its own part"),
            Self::UnsupportedTarget => (
                "UNSUPPORTED_TARGET",
                Warning,
                "target uses an unsupported port layout",
            ),
            Self::IncompletePorts => (
                "INCOMPLETE_PORTS",
                Warning,
                "invalid port data prevents checking one-to-one correspondence",
            ),
            Self::OneWay => (
                "ONE_WAY_REFERENCE",
                Warning,
                "target has no readable reference back to the source part",
            ),
            Self::DifferentCoordinates => (
                "COORDINATE_MISMATCH",
                Warning,
                "reverse references have different coordinates",
            ),
            Self::AmbiguousPorts => (
                "AMBIGUOUS_PORTS",
                Warning,
                "multiple reciprocal ports have the same coordinates",
            ),
        }
    }
}

impl<'a> Resolver<'a> {
    fn fields(&self, port: &Port) -> impl Iterator<Item = &'a [u8]> {
        self.bytes[port.location.byte_range.clone()].split(|&b| b == b',')
    }

    fn same_xyz(&self, left: &Port, right: &Port) -> bool {
        if left.xyz() != right.xyz() {
            return false;
        }
        let coordinates = |port: &Port| self.fields(port).take(3).map(decimal_key);
        coordinates(left).eq(coordinates(right))
    }

    // A malformed slot never supplies an edge. Its readable fields can still
    // rule it out as a competing endpoint for an independently valid pair.
    fn may_hide_match(&self, slots: &[Port; 4], target: &str, source: &Port) -> bool {
        slots
            .iter()
            .filter(|p| matches!(p.data, PortData::Invalid))
            .any(|p| {
                let mut fields = self.fields(p);
                let [Some(x), Some(y), Some(z), Some(key), None] =
                    std::array::from_fn(|_| fields.next())
                else {
                    return true;
                };
                let key = key.trim_ascii();
                if key == b"0" || (crate::reader::is_part_key(key) && key != target.as_bytes()) {
                    return false;
                }
                [x, y, z]
                    .into_iter()
                    .zip(self.fields(source))
                    .all(|(field, other)| {
                        std::str::from_utf8(field)
                            .ok()
                            .and_then(crate::v7::number)
                            .is_none()
                            || decimal_key(field) == decimal_key(other)
                    })
            })
    }

    fn competing<'p>(
        &'p self,
        slots: &'p [Port; 4],
        source: &'p Port,
        target: &'p str,
    ) -> impl Iterator<Item = &'p Port> {
        slots
            .iter()
            .filter(move |p| p.n != source.n && refers_to(p, target) && self.same_xyz(p, source))
    }

    fn peer(
        &self,
        part: &PartRecord,
        slots: &[Port; 4],
        source: &Port,
        target: &str,
    ) -> Result<usize, Issue> {
        let records = self.by_id.get(target).ok_or(if self.has_unparsed_tail {
            Issue::UnparsedTarget
        } else {
            Issue::MissingTarget
        })?;
        let [index] = records[..] else {
            return Err(Issue::DuplicateTarget);
        };
        if self.by_id[&part.id].len() != 1 {
            return Err(Issue::DuplicateSource);
        }
        if part.id == target {
            return Err(Issue::SelfReference);
        }
        let others = ports(&self.parts[index]).ok_or(Issue::UnsupportedTarget)?;
        if self.may_hide_match(slots, target, source)
            || self.may_hide_match(others, &part.id, source)
        {
            return Err(Issue::IncompletePorts);
        }
        let reverse = others.iter().filter(|p| refers_to(p, &part.id));
        let mut matches = reverse.clone().filter(|p| self.same_xyz(p, source));
        let Some(peer) = matches.next() else {
            return Err(if reverse.count() == 0 {
                Issue::OneWay
            } else {
                Issue::DifferentCoordinates
            });
        };
        if matches.next().is_some() || self.competing(slots, source, target).next().is_some() {
            return Err(Issue::AmbiguousPorts);
        }
        Ok(peer.n)
    }

    fn diagnostic(
        &self,
        issue: Issue,
        part: &PartRecord,
        slots: &[Port; 4],
        source: &Port,
        target: &str,
        xyz: &[f64; 3],
    ) -> Diagnostic {
        let target_part = self
            .by_id
            .get(target)
            .and_then(|indices| match indices[..] {
                [i] => Some(&self.parts[i]),
                _ => None,
            });
        let mut reverse_candidates = Vec::new();
        if let Some(others) = target_part.and_then(ports) {
            for p in others {
                if let PortData::Referenced {
                    target: back,
                    xyz: other_xyz,
                } = &p.data
                {
                    if back == &part.id {
                        let mut same_components = self
                            .fields(p)
                            .zip(self.fields(source))
                            .map(|(a, b)| decimal_key(a) == decimal_key(b));
                        let delta_xyz = std::array::from_fn(|i| {
                            let delta = other_xyz[i] - xyz[i];
                            let exact_zero = same_components.next() == Some(true);
                            (delta.is_finite() && (delta != 0.0 || exact_zero)).then_some(delta)
                        });
                        reverse_candidates.push(ReverseCandidate {
                            port: p.n,
                            line: p.location.line,
                            same_xyz: self.same_xyz(p, source),
                            delta_xyz,
                        });
                    }
                }
            }
        }
        let unsupported_reason = target_part.and_then(|part| match &part.attributes {
            Some(attributes) => attributes.unsupported_reason,
            None => Some("unsupported_type"),
        });
        let reference = ReferenceDetail {
            source: Endpoint::new(&part.id, source.n),
            target: target.to_owned(),
            target_line: target_part.map(|part| part.line),
            unsupported_reason,
            reverse_candidates,
            competing_source_lines: self
                .competing(slots, source, target)
                .map(|p| p.location.line)
                .collect(),
        };
        let (code, severity, message) = issue.diagnostic();
        Diagnostic {
            code,
            severity,
            line: source.location.line,
            item: Some(source.location.item),
            byte_range: source.location.byte_range.clone(),
            message: format!("{} port {} -> {target}: {message}", part.id, source.n),
            reference: Some(Box::new(reference)),
        }
    }
}

pub(crate) fn resolve(
    parts: &[PartRecord],
    by_id: &BTreeMap<String, Vec<usize>>,
    bytes: &[u8],
    has_unparsed_tail: bool,
    diagnostics: &mut Vec<Diagnostic>,
) -> Topology {
    let resolver = Resolver {
        parts,
        by_id,
        bytes,
        has_unparsed_tail,
    };
    let mut topology = Topology::default();
    for (id, indices) in by_id.iter().filter(|(_, indices)| indices.len() > 1) {
        topology
            .duplicate_ids
            .insert(id.clone(), indices.iter().map(|&i| parts[i].line).collect());
    }
    for part in parts {
        let Some(slots) = ports(part) else { continue };
        for port in slots {
            match &port.data {
                PortData::Unused => topology.port_slot_counts.unused += 1,
                PortData::Open { .. } => topology.port_slot_counts.open += 1,
                PortData::Invalid => topology.port_slot_counts.invalid += 1,
                PortData::Referenced { target, xyz } => {
                    topology.port_slot_counts.referenced += 1;
                    match resolver.peer(part, slots, port, target) {
                        // A confirmed pair is visited from both ends. Emit it in key order.
                        Ok(peer) if part.id < *target => topology.connections.push(Connection {
                            a: Endpoint::new(&part.id, port.n),
                            b: Endpoint::new(target, peer),
                        }),
                        Ok(_) => (),
                        Err(issue) => diagnostics
                            .push(resolver.diagnostic(issue, part, slots, port, target, xyz)),
                    }
                }
            }
        }
    }
    topology.connections.sort_unstable();
    topology
}
