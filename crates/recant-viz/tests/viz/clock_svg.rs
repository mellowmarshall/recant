//! End-to-end XML, JSON, provenance, and guard tests for `recant_viz::clock_svg`.

use std::collections::BTreeMap;

use recant_sim::presets_asap7;
use recant_viz::clock_svg::{
    CLOCK_SVG_JSON_SCHEMA, ClockDiagramSpec, ClockProtocol, ClockProvenance, ClockSvgError,
    ClockWaveShape, MAX_CLOCK_SAMPLES, MAX_SWEEP_PLOT_POINTS, build_clock_timeline,
    render_clock_bundle, render_clock_json, render_clock_svg,
};

use crate::xml::parse;

#[derive(Debug, PartialEq)]
enum JVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(BTreeMap<String, JVal>),
}

struct JReader<'a> {
    s: &'a [u8],
    at: usize,
}

impl JReader<'_> {
    fn skip_ws(&mut self) {
        while self.at < self.s.len() && matches!(self.s[self.at], b' ' | b'\n' | b'\r' | b'\t') {
            self.at += 1;
        }
    }

    fn parse_str(&mut self) -> Result<String, String> {
        if self.s.get(self.at) != Some(&b'"') {
            return Err("expected '\"'".to_string());
        }
        self.at += 1;
        let mut out = String::new();
        while self.at < self.s.len() {
            let b = self.s[self.at];
            self.at += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = *self.s.get(self.at).ok_or("eof in escape")?;
                    self.at += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(
                                self.s.get(self.at..self.at + 4).ok_or("short \\u")?,
                            )
                            .map_err(|_| "bad utf8")?;
                            let code = u32::from_str_radix(hex, 16).map_err(|_| "bad hex")?;
                            self.at += 4;
                            out.push(char::from_u32(code).ok_or("bad scalar")?);
                        }
                        _ => return Err("unknown JSON escape".to_string()),
                    }
                }
                c if c < 0x20 => return Err("unescaped control char".to_string()),
                _ => {
                    let tail =
                        std::str::from_utf8(&self.s[self.at - 1..]).map_err(|_| "bad utf8")?;
                    let ch = tail.chars().next().ok_or("empty tail")?;
                    self.at += ch.len_utf8() - 1;
                    out.push(ch);
                }
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_val(&mut self) -> Result<JVal, String> {
        self.skip_ws();
        let b = *self.s.get(self.at).ok_or("unexpected eof")?;
        match b {
            b'"' => Ok(JVal::Str(self.parse_str()?)),
            b'{' => {
                self.at += 1;
                let mut map = BTreeMap::new();
                self.skip_ws();
                if self.s.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Ok(JVal::Obj(map));
                }
                loop {
                    self.skip_ws();
                    let k = self.parse_str()?;
                    self.skip_ws();
                    if self.s.get(self.at) != Some(&b':') {
                        return Err("expected ':'".to_string());
                    }
                    self.at += 1;
                    let v = self.parse_val()?;
                    if map.insert(k.clone(), v).is_some() {
                        return Err(format!("duplicate key {k}"));
                    }
                    self.skip_ws();
                    match self.s.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(JVal::Obj(map));
                        }
                        _ => return Err("expected ',' or '}'".to_string()),
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut arr = Vec::new();
                self.skip_ws();
                if self.s.get(self.at) == Some(&b']') {
                    self.at += 1;
                    return Ok(JVal::Arr(arr));
                }
                loop {
                    arr.push(self.parse_val()?);
                    self.skip_ws();
                    match self.s.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(JVal::Arr(arr));
                        }
                        _ => return Err("expected ',' or ']'".to_string()),
                    }
                }
            }
            b't' if self.s[self.at..].starts_with(b"true") => {
                self.at += 4;
                Ok(JVal::Bool(true))
            }
            b'f' if self.s[self.at..].starts_with(b"false") => {
                self.at += 5;
                Ok(JVal::Bool(false))
            }
            b'n' if self.s[self.at..].starts_with(b"null") => {
                self.at += 4;
                Ok(JVal::Null)
            }
            _ => {
                let start = self.at;
                while self.at < self.s.len()
                    && matches!(
                        self.s[self.at],
                        b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
                    )
                {
                    self.at += 1;
                }
                let tok = std::str::from_utf8(&self.s[start..self.at]).map_err(|_| "bad num")?;
                let v = tok
                    .parse::<f64>()
                    .map_err(|_| format!("invalid num {tok:?}"))?;
                if !v.is_finite() {
                    return Err(format!("non-finite num {tok:?}"));
                }
                Ok(JVal::Num(v))
            }
        }
    }
}

fn parse_json(text: &str) -> Result<JVal, String> {
    let mut r = JReader {
        s: text.as_bytes(),
        at: 0,
    };
    let val = r.parse_val()?;
    r.skip_ws();
    if r.at == r.s.len() {
        Ok(val)
    } else {
        Err("trailing JSON tokens".to_string())
    }
}

#[test]
fn eight_phase_s2lal_and_four_phase_2lal_render_strict_svg_json_and_windows() {
    let cases = [
        (
            ClockDiagramSpec::s2lal_8phase_asap7(10.0e6, ClockWaveShape::Trapezoidal).unwrap(),
            ClockProtocol::S2lalEightPhase,
            8usize,
        ),
        (
            ClockDiagramSpec::s2lal_8phase_asap7(10.0e6, ClockWaveShape::FlatTopHarmonic).unwrap(),
            ClockProtocol::S2lalEightPhase,
            8usize,
        ),
        (
            ClockDiagramSpec::lal2_4phase_asap7(10.0e6, ClockWaveShape::Trapezoidal).unwrap(),
            ClockProtocol::Lal2FourPhase,
            4usize,
        ),
        (
            ClockDiagramSpec::lal2_4phase_asap7(10.0e6, ClockWaveShape::Sinusoidal).unwrap(),
            ClockProtocol::Lal2FourPhase,
            4usize,
        ),
    ];

    for (spec, proto, want_phases) in cases {
        let b1 = render_clock_bundle(&spec).expect("bundle 1");
        let b2 = render_clock_bundle(&spec).expect("bundle 2");
        assert_eq!(b1, b2, "clock SVG and JSON must be byte-deterministic");
        assert_eq!(b1.timeline.phases.len(), want_phases);

        let root = parse(&b1.svg).expect("strict well-formed clock SVG");
        assert_eq!(root.name, "svg");
        assert_eq!(root.attr("data-view"), Some("clock-timing"));
        assert_eq!(root.attr("data-protocol"), Some(proto.as_str()));
        assert_eq!(
            root.attr("data-provenance"),
            Some("[UNCALIBRATED / ANALYTICAL]")
        );
        let text = root.all_text();
        assert!(text.contains("[UNCALIBRATED / ANALYTICAL]"));
        for w in ["EVAL", "HOLD / PARK", "RECOVER", "IDLE"] {
            assert!(text.contains(w), "missing window label {w}");
        }
        let rects = root.find("rect");
        for kind in ["eval", "hold_park", "recover", "idle"] {
            assert!(
                rects.iter().any(|r| r.attr("data-window") == Some(kind)),
                "missing data-window={kind}"
            );
        }
        let circles = root.find("circle");
        let eta_pts: Vec<f64> = circles
            .iter()
            .filter(|c| c.attr("data-series") == Some("charge_recovery_eta"))
            .map(|c| c.attr("data-source").unwrap().parse::<f64>().unwrap())
            .collect();
        assert_eq!(eta_pts.len(), spec.sweep.points.len());
        for (got, pt) in eta_pts.iter().zip(&spec.sweep.points) {
            assert_eq!(got.to_bits(), pt.charge_recovery_efficiency.to_bits());
        }

        let JVal::Obj(obj) = parse_json(&b1.json).expect("strict clock JSON") else {
            panic!("expected JSON object");
        };
        assert_eq!(
            obj.get("schema"),
            Some(&JVal::Str(CLOCK_SVG_JSON_SCHEMA.to_string()))
        );
        assert_eq!(obj.get("calibrated"), Some(&JVal::Bool(false)));
        assert_eq!(obj.get("phase_count"), Some(&JVal::Num(want_phases as f64)));
        assert_eq!(
            obj.get("vdd_v"),
            Some(&JVal::Num(presets_asap7::NOM_VOLTAGE_V))
        );
        assert!(matches!(obj.get("phases"), Some(JVal::Arr(p)) if p.len() == want_phases));
        assert!(matches!(obj.get("windows"), Some(JVal::Arr(w)) if w.len() == 4));
    }
}

#[test]
fn calibrated_provenance_banner_and_xml_escaping_round_trip() {
    let mut spec =
        ClockDiagramSpec::s2lal_8phase_asap7(10.0e6, ClockWaveShape::Sinusoidal).unwrap();
    spec.title = "Clock <8-ph> & \"calibrated\" 'view'".to_string();
    spec.provenance = ClockProvenance::Calibrated {
        source: "stage2-10MHz <gate closed> & SPICE".to_string(),
    };
    let bundle = render_clock_bundle(&spec).expect("calibrated bundle");
    let root = parse(&bundle.svg).expect("escaped clock SVG");
    assert_eq!(root.attr("data-provenance"), Some("[CALIBRATED]"));
    let text = root.all_text();
    assert!(text.contains("[CALIBRATED]"));
    assert!(!text.contains("UNCALIBRATED"));
    assert!(text.contains("Clock <8-ph> & \"calibrated\" 'view'"));

    let JVal::Obj(obj) = parse_json(&bundle.json).expect("escaped clock JSON") else {
        panic!("expected JSON object");
    };
    assert_eq!(obj.get("calibrated"), Some(&JVal::Bool(true)));
    assert_eq!(
        obj.get("provenance"),
        Some(&JVal::Str("[CALIBRATED]".to_string()))
    );
    assert_eq!(
        obj.get("title"),
        Some(&JVal::Str(
            "Clock <8-ph> & \"calibrated\" 'view'".to_string()
        ))
    );
}

#[test]
fn guards_refuse_nan_inf_empty_and_oversized_clock_inputs() {
    let base = ClockDiagramSpec::lal2_4phase_asap7(10.0e6, ClockWaveShape::Trapezoidal).unwrap();

    let mut bad_title = base.clone();
    bad_title.title = "  ".to_string();
    assert!(matches!(
        build_clock_timeline(&bad_title),
        Err(ClockSvgError::EmptyLabel("title"))
    ));

    let mut zero_samples = base.clone();
    zero_samples.samples_per_cycle = 0;
    assert!(matches!(
        build_clock_timeline(&zero_samples),
        Err(ClockSvgError::InvalidSampleCount(0))
    ));

    let mut huge_samples = base.clone();
    huge_samples.samples_per_cycle = MAX_CLOCK_SAMPLES + 1;
    assert!(matches!(
        build_clock_timeline(&huge_samples),
        Err(ClockSvgError::InvalidSampleCount(_))
    ));

    let mut nan_flat = base.clone();
    nan_flat.flat_fraction = f64::NAN;
    assert!(matches!(
        build_clock_timeline(&nan_flat),
        Err(ClockSvgError::InvalidFlatFraction)
    ));

    let mut nan_vdd = base.clone();
    nan_vdd.config.vdd_v = f64::INFINITY;
    assert!(matches!(
        build_clock_timeline(&nan_vdd),
        Err(ClockSvgError::NonFiniteOrInvalidMetric(_))
    ));

    let mut empty_sweep = base.clone();
    empty_sweep.sweep.points.clear();
    assert!(matches!(
        build_clock_timeline(&empty_sweep),
        Err(ClockSvgError::InvalidSweepLength(0))
    ));

    let mut huge_sweep = base.clone();
    huge_sweep.sweep.points = vec![base.sweep.points[0]; MAX_SWEEP_PLOT_POINTS + 1];
    assert!(matches!(
        build_clock_timeline(&huge_sweep),
        Err(ClockSvgError::InvalidSweepLength(_))
    ));

    let mut nan_pt = base.clone();
    nan_pt.sweep.points[0].total_loss_j = f64::NAN;
    assert!(matches!(
        render_clock_bundle(&nan_pt),
        Err(ClockSvgError::NonFiniteOrInvalidMetric(_))
    ));

    let mut tl = build_clock_timeline(&base).unwrap();
    tl.spec.sweep.points[0].charge_recovery_efficiency = f64::NAN;
    assert!(render_clock_svg(&tl).is_err());
    assert!(render_clock_json(&tl).is_err());

    let mut neg_non_ad = base.clone();
    neg_non_ad.sweep.points[0].non_adiabatic_loss_j = -1e-15;
    assert!(matches!(
        render_clock_bundle(&neg_non_ad),
        Err(ClockSvgError::NonFiniteOrInvalidMetric(_))
    ));

    let mut tl_wave = build_clock_timeline(&base).unwrap();
    tl_wave.phases[0].volts[0] = f64::INFINITY;
    assert!(render_clock_svg(&tl_wave).is_err());
    assert!(render_clock_json(&tl_wave).is_err());

    let mut tl_no_win = build_clock_timeline(&base).unwrap();
    tl_no_win.windows.clear();
    assert!(render_clock_svg(&tl_no_win).is_err());
    assert!(render_clock_json(&tl_no_win).is_err());
}
