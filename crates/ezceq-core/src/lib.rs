//! Structural reader for BE-Bridge Ver.7.0 CEQ files.

mod encoding;
mod header;
mod reader;
mod topology;
mod v7;

pub use encoding::TextEncoding;
pub use header::Header;
pub use reader::{read_ceq, CeqDocument, Diagnostic, PartRecord, Severity};
pub use topology::{
    Connection, Endpoint, PortSlotCounts, ReferenceDetail, ReverseCandidate, Topology,
};
pub use v7::model::*;

pub struct ReadOptions {
    pub encoding: TextEncoding,
}

#[derive(Debug, thiserror::Error)]
pub enum CeqError {
    #[error("invalid CEQ header at line 1, byte {offset}: {reason}")]
    InvalidHeader { offset: usize, reason: &'static str },
    #[error("unsupported CEQ version {0:?} at line 1 (expected 7.0)")]
    UnsupportedVersion(String),
}
