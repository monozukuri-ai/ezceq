use std::collections::BTreeMap;

use serde::Serialize;

use crate::{CeqError, TextEncoding};

#[derive(Debug, Serialize)]
pub struct Header {
    pub paper_size: String,
    pub scale_denominator: u16,
    pub version: String,
    pub vendor_version: String,
    pub declared_counts: BTreeMap<char, usize>,
    pub comment: String,
    pub exporter: String,
}

#[derive(Clone, Copy)]
struct Field<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Field<'a> {
    fn invalid(self, reason: &'static str) -> CeqError {
        CeqError::InvalidHeader {
            offset: self.offset,
            reason,
        }
    }

    fn token(self) -> Result<&'a str, CeqError> {
        let token = self.bytes.trim_ascii();
        if !token.is_ascii() {
            return Err(self.invalid("expected an ASCII field"));
        }
        Ok(std::str::from_utf8(token).expect("ASCII token"))
    }

    fn text(self, encoding: TextEncoding) -> Result<String, CeqError> {
        encoding
            .decode(self.bytes)
            .map_err(|pos| CeqError::InvalidHeader {
                offset: self.offset + pos,
                reason: "invalid text for the selected encoding",
            })
    }
}

impl Header {
    pub(crate) fn parse(line: &[u8], encoding: TextEncoding) -> Result<Self, CeqError> {
        if let Some(offset) = line.iter().position(|&b| b == b'\r') {
            return Err(CeqError::InvalidHeader {
                offset,
                reason: "unexpected carriage return inside the header",
            });
        }
        let fields: Vec<_> = line
            .splitn(8, |&b| b == b',')
            .scan(0, |offset, bytes| {
                let field = Field {
                    bytes,
                    offset: *offset,
                };
                *offset += bytes.len() + 1;
                Some(field)
            })
            .collect();
        let [paper, scale, version, vendor, counts, comment, exporter] = fields.as_slice() else {
            return Err(CeqError::InvalidHeader {
                offset: 0,
                reason: "expected seven comma-separated fields",
            });
        };
        let version_text = version.token()?;
        if version_text != "7.0" {
            if version_text
                .split_once('.')
                .is_some_and(|(a, b)| digits(a) && digits(b) && b.len() == 1)
            {
                return Err(CeqError::UnsupportedVersion(version_text.to_owned()));
            }
            return Err(version.invalid("expected a version such as 7.0"));
        }
        let paper_code = paper.token()?;
        if !matches!(paper_code, "0" | "1" | "2" | "3") {
            return Err(paper.invalid("paper size must be 0 through 3"));
        }
        let scale_text = scale.token()?;
        let scale_denominator = scale_text
            .parse::<u16>()
            .ok()
            .filter(|v| digits(scale_text) && (1..=999).contains(v))
            .ok_or_else(|| scale.invalid("scale denominator must be 1 through 999"))?;
        let vendor_version = vendor.token()?;
        if vendor_version.len() != 3 || !digits(vendor_version) {
            return Err(vendor.invalid("vendor version must have three digits"));
        }
        Ok(Self {
            paper_size: format!("A{paper_code}"),
            scale_denominator,
            version: version_text.to_owned(),
            vendor_version: vendor_version.to_owned(),
            declared_counts: parse_counts(*counts)?,
            comment: comment.text(encoding)?,
            exporter: exporter.text(encoding)?,
        })
    }
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn parse_counts(field: Field<'_>) -> Result<BTreeMap<char, usize>, CeqError> {
    let mut rest = field.token()?;
    let mut counts = BTreeMap::new();
    while !rest.is_empty() {
        let kind = rest.as_bytes()[0];
        if !kind.is_ascii_uppercase() {
            return Err(field.invalid("expected a part type in counts"));
        }
        rest = &rest[1..];
        let end = rest.bytes().take_while(u8::is_ascii_digit).count();
        let count = rest[..end]
            .parse()
            .map_err(|_| field.invalid("invalid part count"))?;
        if counts.insert(char::from(kind), count).is_some() {
            return Err(field.invalid("duplicate type in declared counts"));
        }
        rest = &rest[end..];
    }
    Ok(counts)
}
