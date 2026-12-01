//! BE-Bridge Ver.7.0, chapters 3 and 4. All item numbers below are one-based.
pub mod model;
mod named;

use crate::reader::Line;
use crate::{Diagnostic, Severity, TextEncoding};
use model::*;

struct Fields<'a, 'src> {
    lines: &'a [Line<'src>],
    encoding: TextEncoding,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl Fields<'_, '_> {
    fn report(
        &mut self,
        item: usize,
        code: &'static str,
        severity: Severity,
        msg: impl Into<String>,
    ) {
        self.diagnostics
            .push(self.lines[item - 1].diagnostic(code, severity, Some(item), msg));
    }

    fn text(&mut self, item: usize) -> Option<String> {
        let line = self.lines[item - 1];
        match self.encoding.decode(line.content()) {
            Ok(value) => Some(value),
            Err(pos) => {
                let mut diag = line.diagnostic(
                    "INVALID_TEXT",
                    Severity::Error,
                    Some(item),
                    "invalid bytes for selected text encoding",
                );
                let offset = diag.byte_range.start + pos;
                diag.byte_range = offset..offset + 1;
                self.diagnostics.push(diag);
                None
            }
        }
    }

    fn field<T>(
        &mut self,
        item: usize,
        expected: &str,
        parse: impl FnOnce(&str) -> Option<T>,
    ) -> Option<T> {
        let value = self.lines[item - 1].content();
        if let Some(result) = std::str::from_utf8(value)
            .ok()
            .filter(|s| s.is_ascii())
            .and_then(|s| parse(s.trim()))
        {
            return Some(result);
        }
        self.report(
            item,
            "INVALID_FIELD",
            Severity::Error,
            format!("expected {expected}"),
        );
        None
    }

    fn token(&mut self, item: usize) -> Option<String> {
        self.field(item, "an alphanumeric code", |s| {
            (!s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| s.to_owned())
        })
    }

    fn axis(&mut self, item: usize, pipe: bool) -> Option<[f64; 3]> {
        if pipe && self.lines[item - 1].content() == b"0" {
            return None;
        }
        self.field(item, "three vector components", xyz)
    }

    fn ports(&mut self, first: usize) -> [Port; 4] {
        std::array::from_fn(|i| {
            let data = self
                .field(first + i, "0 or X,Y,Z,target", parse_port)
                .unwrap_or(PortData::Invalid);
            Port {
                n: i + 1,
                location: self.lines[first + i - 1].port_location(first + i),
                data,
            }
        })
    }
}

pub(crate) fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    if !text
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.'))
    {
        return None;
    }
    text.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn array<T, const N: usize>(text: &str, parse: impl Fn(&str) -> Option<T>) -> Option<[T; N]> {
    let mut fields = text.split(',');
    let values: [Option<T>; N] = std::array::from_fn(|_| parse(fields.next()?.trim()));
    if fields.next().is_some() || values.iter().any(Option::is_none) {
        return None;
    }
    Some(values.map(Option::unwrap))
}

fn xyz(text: &str) -> Option<[f64; 3]> {
    array(text, number)
}

fn parse_port(text: &str) -> Option<PortData> {
    if text == "0" {
        return Some(PortData::Unused);
    }
    let (coords, target) = text.rsplit_once(',')?;
    let xyz = xyz(coords)?;
    let target = target.trim();
    if target == "0" {
        return Some(PortData::Open { xyz });
    }
    crate::reader::is_part_key(target.as_bytes()).then(|| PortData::Referenced {
        xyz,
        target: target.to_owned(),
    })
}

fn pipe_class(code: &[Option<String>; 3]) -> Option<PartClass> {
    use PartClass::*;
    match code.each_ref().map(|s| s.as_deref()) {
        [Some("A01"), Some("01"), Some("01" | "02")]
        | [Some("A02" | "A06"), Some("01"), Some("01")]
        | [Some("A03"), Some("01" | "09"), Some("01")] => Some(StraightPipe),
        [Some("B01"), Some("01" | "05"), Some("01")]
        | [Some("B01"), Some("02"), Some("01" | "02")]
        | [Some("B02"), Some("04"), Some("01" | "02" | "03")]
        | [Some("B03"), Some("01"), Some("01" | "02")]
        | [Some("B03"), Some("06"), Some("02")]
        | [Some("B06"), Some("01"), Some("02")] => Some(PipeElbow),
        [Some("B01"), Some("05"), Some("07")] | [Some("B02"), Some("04"), Some("04")] => {
            Some(ConcentricReducer)
        }
        [Some("B03"), Some("01"), Some("03")] => Some(PipeSocket),
        [Some("B01"), Some("05"), Some("09")]
        | [Some("B01"), Some("01" | "02"), Some("05")]
        | [Some("B02"), Some("04"), Some("06")]
        | [Some("B03"), Some("01"), Some("04")] => Some(PipeTee),
        _ => None,
    }
}

fn duct_class(pattern: [Option<u32>; 2], fgk: Option<u8>) -> Option<PartClass> {
    use PartClass::*;
    match (pattern, fgk?) {
        ([Some(3), Some(1)], 0) => Some(StraightRectangularDuct),
        ([Some(1), Some(1 | 7)], 0) => Some(RectangularDuctElbow),
        ([Some(3), Some(1)], 1) => Some(StraightOvalDuct),
        ([Some(1), Some(1 | 7)], 1) => Some(OvalDuctElbow),
        ([Some(13), Some(1)], 0) => Some(StraightRoundDuct),
        ([Some(13), Some(2)], 0) => Some(RoundDuctReducer),
        ([Some(11), Some(1)], 0) => Some(RoundDuctElbow),
        ([Some(15), Some(1)], 0) => Some(RoundDuctTee),
        _ => None,
    }
}

fn slope(ports: &[Port; 4]) -> Option<f64> {
    let [x, y, z] = ports[0].xyz()?;
    let [x2, y2, z2] = ports[1].xyz()?;
    let dx = (x2 - x).abs();
    let dy = (y2 - y).abs();
    let scale = dx.max(dy);
    if scale == 0.0 || !scale.is_finite() {
        return None;
    }
    // Scale the horizontal components before squaring to avoid overflow.
    let aspect = dx.min(dy) / scale;
    let ratio = ((z2 - z) / (1.0 + aspect * aspect).sqrt()) / scale;
    ratio.is_finite().then_some(ratio)
}

struct PipeSizes {
    nominal: Vec<Option<f64>>,
    outside: Vec<Option<f64>>,
}

/// The Tfas 15 Build 3011 VLP straight pipe has a blank item 10, then two
/// bare nominal diameters in items 11 and 12. Neither value is an outside diameter.
fn tfas_lined_pipe_sizes(
    f: &Fields,
    exporter: &str,
    code: &[Option<String>; 3],
) -> Option<PipeSizes> {
    if exporter != "CADWe'll Tfas15 Build 3011"
        || code.each_ref().map(|s| s.as_deref()) != [Some("A03"), Some("01"), Some("00")]
    {
        return None;
    }
    let item = |n: usize| f.lines[n - 1].content().trim_ascii();
    if item(8) != b"0"
        || !item(10).is_empty()
        || item(11) != item(12)
        || !(13..=24).all(|n| item(n) == b"0")
        || item(29) == b"0"
        || item(30) == b"0"
        || item(31) != b"0"
        || item(32) != b"0"
    {
        return None;
    }
    let nominal = number(std::str::from_utf8(item(11)).ok()?).filter(|&n| n > 0.0)?;
    Some(PipeSizes {
        nominal: vec![Some(nominal); 2],
        outside: vec![None; 2],
    })
}

fn pipe_sizes(f: &mut Fields, single: bool, ports: &[Port; 4]) -> PipeSizes {
    let mut sizes = PipeSizes {
        nominal: Vec::new(),
        outside: Vec::new(),
    };
    let mut used = 0;
    for (i, port) in ports.iter().enumerate() {
        let item = 10 + i;
        let padding = f.lines[item - 1].content() == b"0";
        if !padding || !matches!(port.data, PortData::Unused) {
            used = i + 1;
        }
        let (nominal, outside) = if padding {
            (None, None)
        } else {
            f.field(
                item,
                "nominal diameter and optional outside diameter",
                |s| {
                    if single && s == "-1" {
                        return Some((None, None));
                    }
                    let (nominal, outside) = s.split_once(',')?;
                    let size = |s: &str| match number(s)? {
                        -1.0 if single => Some(None),
                        v if v > 0.0 => Some(Some(v)),
                        _ => None,
                    };
                    Some((
                        size(nominal)?,
                        if outside.trim().is_empty() {
                            None
                        } else {
                            size(outside)?
                        },
                    ))
                },
            )
            .unwrap_or_default()
        };
        sizes.nominal.push(nominal);
        sizes.outside.push(outside);
    }
    sizes.nominal.truncate(used);
    sizes.outside.truncate(used);
    for item in 14..=24 {
        if f.lines[item - 1].content() != b"0" {
            f.report(
                item,
                "EXTRA_PIPE_DIMENSION",
                Severity::Warning,
                "additional data in an ordinary pipe dimension slot",
            );
        }
    }
    sizes
}

struct Shape {
    detail: Detail,
    class: Option<PartClass>,
    unsupported_reason: Option<&'static str>,
    ports: Option<[Port; 4]>,
}

struct Items {
    representation: usize,
    main_axis: usize,
    origin: usize,
    joint_methods: usize,
    estimate: usize,
}
const PIPE_ITEMS: Items = Items {
    representation: 8,
    main_axis: 26,
    origin: 28,
    joint_methods: 33,
    estimate: 37,
};
const DUCT_ITEMS: Items = Items {
    representation: 26,
    main_axis: 32,
    origin: 27,
    joint_methods: 36,
    estimate: 23,
};

fn pipe_shape(f: &mut Fields, single: bool, exporter: &str) -> Shape {
    let code = [5, 6, 7].map(|item| f.token(item));
    let tfas_sizes = tfas_lined_pipe_sizes(f, exporter, &code);
    let class = if tfas_sizes.is_some() {
        Some(PartClass::StraightPipe)
    } else {
        pipe_class(&code)
    };
    let reason = if class.is_some() {
        None
    } else {
        match code.each_ref().map(|s| s.as_deref()) {
            [Some("B05"), Some("01"), Some("22")] => Some("branch_header"),
            _ => Some("unmapped_code"),
        }
    };
    let ports = class.map(|_| f.ports(29));
    let sizes = tfas_sizes.or_else(|| ports.as_ref().map(|ports| pipe_sizes(f, single, ports)));
    let (nominal_by_port, outside_diameter_by_port) = match sizes {
        Some(sizes) => (Some(sizes.nominal), Some(sizes.outside)),
        None => (None, None),
    };
    let slope = if class == Some(PartClass::StraightPipe) {
        ports.as_ref().and_then(slope)
    } else {
        None
    };
    let detail = Pipe {
        code,
        nominal_by_port,
        outside_diameter_by_port,
        slope,
        manufacturer: f.token(9),
        usage: f.token(35),
        mass_kg: f.field(34, "a mass in kg", number).filter(|&n| n != 0.0),
        flow_l_min: f.field(36, "a flow in L/min", number).filter(|&n| n != 0.0),
    };
    Shape {
        detail: Detail::Pipe(detail),
        class,
        unsupported_reason: reason,
        ports,
    }
}

fn duct_shape(f: &mut Fields, single: bool) -> Shape {
    let pattern = [5, 6].map(|item| f.field(item, "a numeric duct pattern", |s| s.parse().ok()));
    let dimensions = named::dimensions(f, single);
    let material = named::assignments(f, 24, named::Kind::Material);
    let fgk = named::duct_kind(f, &material, &dimensions);
    let class = duct_class(pattern, fgk);
    let ports = class.map(|_| f.ports(28));
    let detail = Duct {
        pattern,
        dimensions,
        material,
        usage: f.field(34, "a numeric duct usage", |s| s.parse().ok()),
        air_flow_m3_h: f
            .field(35, "an airflow in m3/h", number)
            .filter(|&n| n != 0.0),
        thickness_by_port_2_to_4: f.field(37, "three sheet thicknesses", xyz),
    };
    Shape {
        detail: Detail::Duct(detail),
        class,
        unsupported_reason: class.is_none().then_some("unmapped_pattern"),
        ports,
    }
}

pub(crate) fn read(
    kind: char,
    lines: &[Line],
    encoding: TextEncoding,
    exporter: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Attributes> {
    let items = match kind {
        'P' => PIPE_ITEMS,
        'D' => DUCT_ITEMS,
        _ => return None,
    };
    let mut f = Fields {
        lines,
        encoding,
        diagnostics,
    };
    let layer = f.field(2, "a positive layer number", |s| {
        s.parse::<u32>().ok().filter(|&n| n != 0)
    });
    let system = f.text(3).filter(|s| !s.is_empty());
    let system_number = f
        .field(4, "digits or an empty system number", |s| {
            s.bytes().all(|b| b.is_ascii_digit()).then(|| s.to_owned())
        })
        .filter(|s| !s.is_empty());
    let representation = f.field(
        items.representation,
        "0 (double) or 1 (single)",
        |s| match s {
            "0" => Some(Representation::Double),
            "1" => Some(Representation::Single),
            _ => None,
        },
    );
    let single = representation == Some(Representation::Single);
    let shape = match kind {
        'P' => pipe_shape(&mut f, single, exporter),
        _ => duct_shape(&mut f, single),
    };
    if let Some(reason) = shape.unsupported_reason {
        f.report(
            5,
            "UNSUPPORTED_SHAPE",
            Severity::Warning,
            format!("{reason}: ordinary port layout not interpreted"),
        );
    }
    let topology_status = match &shape.ports {
        None => TopologyStatus::Unsupported,
        Some(p) if p.iter().any(|p| matches!(p.data, PortData::Invalid)) => TopologyStatus::Partial,
        _ => TopologyStatus::Standard,
    };
    let joint_methods = shape.ports.as_ref().and_then(|_| {
        f.field(items.joint_methods, "four joint method codes", |s| {
            array(s, |v| v.parse().ok())
        })
    });
    Some(Attributes {
        layer,
        system,
        system_number,
        representation,
        detail: shape.detail,
        class: shape.class,
        unsupported_reason: shape.unsupported_reason,
        topology_status,
        ports: shape.ports,
        part_number: f.text(25).filter(|s| !s.is_empty()),
        main_axis: f.axis(items.main_axis, kind == 'P'),
        secondary_axis: f.axis(items.main_axis + 1, kind == 'P'),
        origin: f.field(items.origin, "three coordinates", xyz),
        joint_methods,
        estimate: named::assignments(&mut f, items.estimate, named::Kind::Estimate),
    })
}
