//! Named fields in the Ver.7.0 duct dimensions, material and estimation items.
use super::model::{FieldValue, NamedFields};
use super::{number, Fields};
use crate::Severity;

fn key_value(field: &str) -> Option<(&str, &str)> {
    let (key, value) = field.split_once('=')?;
    let key = key.trim();
    if !key.as_bytes().first()?.is_ascii_uppercase()
        || !key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return None;
    }
    Some((key, value.trim()))
}

fn insert(
    f: &mut Fields,
    item: usize,
    fields: &mut NamedFields,
    key: &str,
    value: Option<FieldValue>,
) {
    if fields.contains_key(key) {
        f.report(
            item,
            "DUPLICATE_KEY",
            Severity::Error,
            format!("multiple values for {key}"),
        );
        fields.insert(key.into(), FieldValue::Unavailable);
    } else {
        if value.is_none() {
            f.report(
                item,
                "INVALID_FIELD",
                Severity::Error,
                format!("invalid value for {key}"),
            );
        }
        fields.insert(key.into(), value.unwrap_or(FieldValue::Unavailable));
    }
}

fn extra(f: &mut Fields, item: usize, key: &str, value: &str) -> FieldValue {
    f.report(
        item,
        "UNKNOWN_KEY",
        Severity::Warning,
        format!("preserved unrecognized key {key}"),
    );
    FieldValue::Text(value.to_owned())
}

fn indexed(key: &str, prefix: &str) -> bool {
    key.strip_prefix(prefix).is_some_and(|s| {
        matches!(
            s,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "10"
        )
    })
}

// Opening flags, offset XYZ, two directional XYZs, width and height (p.26).
// Round openings omit the width axis and end with a diameter and an empty field.
fn opening(raw: &str) -> Option<FieldValue> {
    let fields: Vec<_> = raw.splitn(14, ',').map(str::trim).collect();
    if fields.len() != 13 || !matches!(fields[0], "0" | "1") || !matches!(fields[1], "0" | "1") {
        return None;
    }
    let round = fields[0] == "1";
    let mut values = Vec::with_capacity(13);
    for (i, s) in fields.iter().enumerate() {
        if round && matches!(i, 8..=10 | 12) {
            if !s.is_empty() {
                return None;
            }
            values.push(None);
        } else {
            values.push(Some(number(s)?));
        }
    }
    Some(FieldValue::Components(values))
}

pub(super) fn dimensions(f: &mut Fields, single: bool) -> NamedFields {
    let mut fields = NamedFields::new();
    for item in 7..=22 {
        if f.lines[item - 1].content() == b"0" {
            continue;
        }
        let Some(line) = f.text(item) else { continue };
        let Some((key, raw)) = key_value(&line) else {
            f.report(
                item,
                "INVALID_FIELD",
                Severity::Error,
                "expected KEY=value or 0 in duct dimensions",
            );
            continue;
        };
        let value =
            match key {
                "WA" | "WB" | "WC" | "WD" | "HA" | "HB" | "HC" | "HD" | "DA" | "DB" | "DC"
                | "DD" => number(raw).and_then(|v| match v {
                    -1.0 if single => Some(FieldValue::Unavailable),
                    n if n >= 0.0 => Some(FieldValue::Number(n)),
                    _ => None,
                }),
                "NA" | "NB" | "NC" | "LA" | "LB" | "LC" | "RA" | "RB" | "RC" | "RD" | "RI"
                | "RIA" | "RIB" | "RIC" | "RID" | "RO" | "SB" | "SD" | "TW" | "TH" | "ZA"
                | "LX" | "LY" | "LXB" | "LXC" | "LXD" | "LYB" | "LYC" | "LYD" | "BX" | "BY"
                | "BZ" | "BOX" | "BOZ" | "EBW" | "EBH" | "EBL" | "FG" | "FGH" | "TD" | "FGS"
                | "FGSB" | "FGSC" => number(raw).map(FieldValue::Number),
                "OPN" | "CPN" => raw.parse().ok().map(FieldValue::Integer),
                "FGK" => duct_kind_value(raw),
                "EBN" => Some(FieldValue::Text(raw.to_owned())),
                key if indexed(key, "OP") => opening(raw),
                key if indexed(key, "CP") => raw
                    .split(',')
                    .map(|s| number(s).map(Some))
                    .collect::<Option<Vec<_>>>()
                    .filter(|values| values.len() % 3 == 0)
                    .map(FieldValue::Components),
                _ => Some(extra(f, item, key, raw)),
            };
        insert(f, item, &mut fields, key, value);
    }
    fields
}

fn duct_kind_value(raw: &str) -> Option<FieldValue> {
    match raw {
        "0" => Some(FieldValue::Integer(0)),
        "1" => Some(FieldValue::Integer(1)),
        _ => None,
    }
}

/// FGK is described both with material (item 24) and in the shape diagrams.
/// Omission means rectangular for the rectangular/oval pattern family.
pub(super) fn duct_kind(
    f: &mut Fields,
    material: &NamedFields,
    dimensions: &NamedFields,
) -> Option<u8> {
    let flag = |fields: &NamedFields| match fields.get("FGK") {
        None => Some(None),
        Some(FieldValue::Integer(0)) => Some(Some(0)),
        Some(FieldValue::Integer(1)) => Some(Some(1)),
        _ => None,
    };
    match (flag(material)?, flag(dimensions)?) {
        (Some(a), Some(b)) if a != b => {
            f.report(
                24,
                "CONFLICTING_FGK",
                Severity::Error,
                "material and dimension FGK disagree",
            );
            None
        }
        (a, b) => Some(a.or(b).unwrap_or(0)),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Estimate,
    Material,
}

fn quoted(raw: &str) -> Option<String> {
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    let mut result = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '"' && chars.next() != Some('"') {
            return None;
        }
        result.push(ch);
    }
    Some(result)
}

pub(super) fn assignments(f: &mut Fields, item: usize, kind: Kind) -> NamedFields {
    let mut fields = NamedFields::new();
    let Some(line) = f.text(item) else {
        return fields;
    };
    // Split only outside quoted names. Commas in ESN and ECN are part of the name.
    let mut in_quotes = false;
    let entries = line.split(|c| {
        if c == '"' {
            in_quotes = !in_quotes;
        }
        c == ',' && !in_quotes
    });
    for entry in entries {
        let Some((key, raw)) = key_value(entry) else {
            f.report(
                item,
                "INVALID_FIELD",
                Severity::Error,
                "expected a named assignment",
            );
            continue;
        };
        let value = match (kind, key) {
            (Kind::Estimate, "ESC") => (!raw.is_empty()).then(|| FieldValue::Text(raw.to_owned())),
            (Kind::Estimate, "ECC") => Some(FieldValue::Text(raw.to_owned())),
            (Kind::Estimate, "ESN" | "ECN") => quoted(raw).map(FieldValue::Text),
            (Kind::Estimate, "EI" | "EP") => match raw {
                "0" => Some(FieldValue::Flag(false)),
                "1" => Some(FieldValue::Flag(true)),
                _ => None,
            },
            (Kind::Material, "MATERIAL" | "WINDVELOCITY") => {
                raw.parse::<u32>().ok().map(FieldValue::Integer)
            }
            (Kind::Material, "FGK") => duct_kind_value(raw),
            _ => Some(extra(f, item, key, raw)),
        };
        insert(f, item, &mut fields, key, value);
    }
    let required: &[&str] = match kind {
        Kind::Estimate => &["ESC", "EI", "EP"],
        Kind::Material => &["MATERIAL", "WINDVELOCITY"],
    };
    for &key in required {
        if !fields.contains_key(key) {
            f.report(
                item,
                "MISSING_KEY",
                Severity::Error,
                format!("missing {key}"),
            );
        }
    }
    fields
}
