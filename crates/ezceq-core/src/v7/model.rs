use std::collections::BTreeMap;
use std::ops::Range;

use serde::{Serialize, Serializer};

// A fixed-size Rust array normally serializes as a tuple. Publish sequences so
// Python receives the same lists as a consumer of the JSON document.
pub(crate) fn list<S: Serializer, T: Serialize, const N: usize>(
    value: &[T; N],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    value.as_slice().serialize(serializer)
}

fn optional_list<S: Serializer, T: Serialize, const N: usize>(
    value: &Option<[T; N]>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    value
        .as_ref()
        .map(|array| array.as_slice())
        .serialize(serializer)
}

#[derive(Debug, Serialize)]
pub struct Attributes {
    pub layer: Option<u32>,
    pub system: Option<String>,
    pub system_number: Option<String>,
    pub part_number: Option<String>,
    pub representation: Option<Representation>,
    #[serde(serialize_with = "optional_list")]
    pub origin: Option<[f64; 3]>,
    #[serde(serialize_with = "optional_list")]
    pub main_axis: Option<[f64; 3]>,
    #[serde(serialize_with = "optional_list")]
    pub secondary_axis: Option<[f64; 3]>,
    #[serde(serialize_with = "optional_list")]
    pub joint_methods: Option<[i32; 4]>,
    pub estimate: NamedFields,
    pub class: Option<PartClass>,
    pub unsupported_reason: Option<&'static str>,
    pub topology_status: TopologyStatus,
    /// Four slots for ordinary shapes. None when their layout is unknown.
    #[serde(serialize_with = "optional_list")]
    pub ports: Option<[Port; 4]>,
    #[serde(flatten)]
    pub detail: Detail,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Detail {
    Pipe(Pipe),
    Duct(Duct),
}

#[derive(Debug, Serialize)]
pub struct Pipe {
    #[serde(serialize_with = "list")]
    pub code: [Option<String>; 3],
    pub manufacturer: Option<String>,
    pub usage: Option<String>,
    pub nominal_by_port: Option<Vec<Option<f64>>>,
    pub outside_diameter_by_port: Option<Vec<Option<f64>>>,
    pub mass_kg: Option<f64>,
    pub flow_l_min: Option<f64>,
    /// Signed rise/run from port 1 to 2 of a straight pipe.
    pub slope: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct Duct {
    #[serde(serialize_with = "list")]
    pub pattern: [Option<u32>; 2],
    pub dimensions: NamedFields,
    pub material: NamedFields,
    pub usage: Option<u32>,
    pub air_flow_m3_h: Option<f64>,
    #[serde(serialize_with = "optional_list")]
    pub thickness_by_port_2_to_4: Option<[f64; 3]>,
}

pub type NamedFields = BTreeMap<String, FieldValue>;

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum FieldValue {
    Number(f64),
    Integer(u32),
    Components(Vec<Option<f64>>),
    Text(String),
    Flag(bool),
    Unavailable,
}

#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Representation {
    Single,
    Double,
}

#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum PartClass {
    StraightPipe,
    PipeElbow,
    ConcentricReducer,
    PipeSocket,
    PipeTee,
    StraightRectangularDuct,
    RectangularDuctElbow,
    StraightOvalDuct,
    OvalDuctElbow,
    StraightRoundDuct,
    RoundDuctElbow,
    RoundDuctReducer,
    RoundDuctTee,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TopologyStatus {
    Standard,
    Partial,
    Unsupported,
}

#[derive(Debug, Serialize)]
pub struct Port {
    pub n: usize,
    #[serde(skip)]
    pub location: PortLocation,
    #[serde(flatten)]
    pub data: PortData,
}

#[derive(Debug)]
pub struct PortLocation {
    pub line: usize,
    pub item: usize,
    pub byte_range: Range<usize>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PortData {
    Unused,
    Open {
        #[serde(serialize_with = "list")]
        xyz: [f64; 3],
    },
    Referenced {
        #[serde(serialize_with = "list")]
        xyz: [f64; 3],
        target: String,
    },
    Invalid,
}

impl Port {
    pub fn xyz(&self) -> Option<[f64; 3]> {
        match &self.data {
            PortData::Open { xyz } | PortData::Referenced { xyz, .. } => Some(*xyz),
            _ => None,
        }
    }
}
