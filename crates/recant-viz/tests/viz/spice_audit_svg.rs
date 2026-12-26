//! End-to-end XML, JSON, dual-rail balance, and guard tests for `recant_viz::spice_audit_svg`.

use std::collections::BTreeMap;

use recant_spice::asap7::Flavor;
use recant_spice::audit::{AuditConfig, Violation, ViolationKind, audit_deck, audit_spice};
use recant_spice::clocks::Timing;
use recant_spice::devices::{Device, Pair};
use recant_spice::lal2::Family;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench::{self, Setup};
use recant_spice::s2lal_gates::Netlist;
use recant_spice::s2lal_load::Fanout;
use recant_viz::spice_audit_svg::{
    MAX_AUDIT_SIGNALS, MAX_AUDIT_VIOLATIONS, SPICE_AUDIT_JSON_SCHEMA, SpiceAuditSpec,
    SpiceAuditSvgError, render_spice_audit_bundle,
};

use crate::xml::parse;

fn asap7_setup(family: Family, flavor: Flavor) -> Setup {
    let (nm, pm) = flavor.models();
    Setup {
        pair: Pair {
            nmos: Device {
                model: nm,
                l: 20e-9,
                nfin: 1,
            },
            pmos: Device {
                model: pm,
                l: 20e-9,
                nfin: 1,
            },
        },
        temp: 25.0,
        gate_cap: 1.07e-16,
        fanout: Fanout::Buffer,
        family,
    }
}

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
fn clean_2lal_and_s2lal_decks_render_pass_cards_and_balanced_bars() {
    let timing = Timing::new(0.7, 1e-10);
    for (family, cell, label) in [
        (Family::Lal2, Cell::Buffer, "2LAL"),
        (Family::S2lal, Cell::Latch, "S2LAL"),
    ] {
        let setup = asap7_setup(family, Flavor::Sram);
        let deck = s2lal_bench::deck(&setup, cell, &timing, false, false);
        let cfg = AuditConfig::for_cell(family, cell);
        let report = audit_deck(&deck, &cfg);
        assert!(report.is_clean(), "{:?}", report.violations);

        let spec = SpiceAuditSpec::new(
            format!("{label} {} Structural Audit", cell.name()),
            label,
            report.clone(),
        );
        let b1 = render_spice_audit_bundle(&spec).expect("bundle 1");
        let b2 = render_spice_audit_bundle(&spec).expect("bundle 2");
        assert_eq!(b1, b2, "SPICE audit SVG/JSON must be byte-deterministic");

        let root = parse(&b1.svg).expect("strict audit SVG");
        assert_eq!(root.attr("data-view"), Some("spice-audit"));
        assert_eq!(root.attr("data-verdict"), Some("PASS"));
        assert_eq!(root.attr("data-violations"), Some("0"));
        assert!(root.all_text().contains("AUDIT PASS"));
        let rects = root.find("rect");
        assert!(
            rects
                .iter()
                .any(|r| r.attr("data-series") == Some("dual_rail_sym0_fets"))
        );

        let JVal::Obj(obj) = parse_json(&b1.json).expect("strict audit JSON") else {
            panic!("expected JSON object");
        };
        assert_eq!(
            obj.get("schema"),
            Some(&JVal::Str(SPICE_AUDIT_JSON_SCHEMA.to_string()))
        );
        assert_eq!(obj.get("verdict"), Some(&JVal::Str("PASS".to_string())));
        assert_eq!(obj.get("is_clean"), Some(&JVal::Bool(true)));
    }
}

#[test]
fn violated_2lal_and_s2lal_decks_render_fail_badges_counts_and_imbalance() {
    let setup = asap7_setup(Family::Lal2, Flavor::Sram);
    let timing = Timing::new(0.7, 1e-10);
    let deck = s2lal_bench::deck(&setup, Cell::Buffer, &timing, false, false);
    let broken = format!(
        "{}Vshort vdd 0 0\nN90 ph1 a0h n_float 0 nmos_sram L=2e-8 nfin=1\nN91 q0h a0h q0h 0 nmos_sram L=2e-8 nfin=1\n",
        deck.text
    );
    let report = audit_spice(&broken, &AuditConfig::asap7_lal2());
    assert!(!report.is_clean());
    assert!(report.count_kind(ViolationKind::ShortedRails) >= 1);
    assert!(report.count_kind(ViolationKind::FloatingNode) >= 1);
    assert!(report.count_kind(ViolationKind::DegenerateTransistor) >= 1);
    assert!(report.count_kind(ViolationKind::DualRailImbalance) >= 1);

    let spec = SpiceAuditSpec::new("Corrupted 2LAL Deck <test&1>\"'", "2LAL", report.clone());
    let bundle = render_spice_audit_bundle(&spec).expect("violated bundle");
    let root = parse(&bundle.svg).expect("strict violated SVG");
    assert_eq!(root.attr("data-verdict"), Some("FAIL"));
    assert_eq!(
        root.attr("data-violations"),
        Some(report.violations.len().to_string().as_str())
    );
    let text = root.all_text();
    assert!(text.contains("AUDIT FAIL"));
    assert!(text.contains("Corrupted 2LAL Deck <test&1>\"'"));

    let rects = root.find("rect");
    let shorted_bar = rects
        .iter()
        .find(|r| r.attr("data-series") == Some("shorted_rails"))
        .expect("shorted_rails bar");
    assert_eq!(
        shorted_bar
            .attr("data-source")
            .unwrap()
            .parse::<f64>()
            .unwrap() as usize,
        report.count_kind(ViolationKind::ShortedRails)
    );
    assert!(
        rects.iter().any(|r| r.attr("class") == Some("bar-imbal")),
        "expected imbalanced dual-rail bar highlight"
    );

    let JVal::Obj(obj) = parse_json(&bundle.json).expect("strict violated JSON") else {
        panic!("expected JSON object");
    };
    assert_eq!(obj.get("verdict"), Some(&JVal::Str("FAIL".to_string())));
    assert_eq!(obj.get("is_clean"), Some(&JVal::Bool(false)));
    let Some(JVal::Obj(sev)) = obj.get("severity") else {
        panic!("missing severity");
    };
    assert!(matches!(sev.get("critical"), Some(JVal::Num(n)) if *n >= 2.0));
    assert!(matches!(sev.get("high"), Some(JVal::Num(n)) if *n >= 1.0));
    assert!(matches!(sev.get("symmetry"), Some(JVal::Num(n)) if *n >= 1.0));
    let Some(JVal::Arr(dr_2lal)) = obj.get("dual_rail") else {
        panic!("missing dual_rail");
    };
    assert!(dr_2lal.iter().any(|item| matches!(
        item,
        JVal::Obj(m) if m.get("balanced") == Some(&JVal::Bool(false))
    )));

    let Some(JVal::Obj(vc)) = obj.get("violation_counts") else {
        panic!("missing violation_counts");
    };
    assert_eq!(
        vc.get("floating_node"),
        Some(&JVal::Num(
            report.count_kind(ViolationKind::FloatingNode) as f64
        ))
    );
    assert_eq!(
        vc.get("shorted_rails"),
        Some(&JVal::Num(
            report.count_kind(ViolationKind::ShortedRails) as f64
        ))
    );
    assert_eq!(
        vc.get("dual_rail_imbalance"),
        Some(&JVal::Num(
            report.count_kind(ViolationKind::DualRailImbalance) as f64
        ))
    );

    let s2_setup = asap7_setup(Family::S2lal, Flavor::Slvt);
    let mut s2_net = Netlist::new(&s2_setup.pair, false).of_family(Family::S2lal);
    Cell::Buffer.build(&mut s2_net);
    let s2_broken: String = s2_net
        .text()
        .lines()
        .filter(|l| !l.starts_with("N3 "))
        .map(|l| format!("{l}\n"))
        .collect();
    let s2_rep = audit_spice(&s2_broken, &AuditConfig::asap7_s2lal());
    assert!(!s2_rep.is_clean());
    let s2_bundle =
        render_spice_audit_bundle(&SpiceAuditSpec::new("S2LAL Quad Drop", "S2LAL", s2_rep))
            .expect("s2lal bundle");
    let s2_root = parse(&s2_bundle.svg).expect("strict s2lal svg");
    assert_eq!(s2_root.attr("data-verdict"), Some("FAIL"));
    let JVal::Obj(s2_obj) = parse_json(&s2_bundle.json).expect("strict s2lal json") else {
        panic!("expected json object");
    };
    let Some(JVal::Arr(dr)) = s2_obj.get("dual_rail") else {
        panic!("missing dual_rail");
    };
    assert!(dr.iter().any(|item| matches!(
        item,
        JVal::Obj(m) if m.get("quad_balanced") == Some(&JVal::Bool(false))
    )));
}

#[test]
fn guards_reject_empty_labels_inconsistent_counts_and_caps() {
    let setup = asap7_setup(Family::Lal2, Flavor::Sram);
    let mut net = Netlist::new(&setup.pair, false).of_family(Family::Lal2);
    Cell::Buffer.build(&mut net);
    let rep = audit_spice(net.text(), &AuditConfig::asap7_lal2());

    assert!(matches!(
        render_spice_audit_bundle(&SpiceAuditSpec::new("  ", "2LAL", rep.clone())),
        Err(SpiceAuditSvgError::EmptyLabel("title"))
    ));
    assert!(matches!(
        render_spice_audit_bundle(&SpiceAuditSpec::new("Ok", "", rep.clone())),
        Err(SpiceAuditSvgError::EmptyLabel("family_label"))
    ));

    let mut bad_counts = rep.clone();
    bad_counts.transistor_count += 3;
    assert!(matches!(
        render_spice_audit_bundle(&SpiceAuditSpec::new("Bad", "2LAL", bad_counts)),
        Err(SpiceAuditSvgError::InconsistentTransistorCounts { .. })
    ));

    let mut too_many_viols = rep.clone();
    too_many_viols.violations = vec![
        Violation {
            kind: ViolationKind::FloatingNode,
            subject: "n".to_string(),
            detail: "d".to_string(),
        };
        MAX_AUDIT_VIOLATIONS + 1
    ];
    assert!(matches!(
        render_spice_audit_bundle(&SpiceAuditSpec::new("Many", "2LAL", too_many_viols)),
        Err(SpiceAuditSvgError::TooManyViolations(_))
    ));

    let mut too_many_sigs = rep.clone();
    too_many_sigs.dual_rail = vec![too_many_sigs.dual_rail[0].clone(); MAX_AUDIT_SIGNALS + 1];
    assert!(matches!(
        render_spice_audit_bundle(&SpiceAuditSpec::new("Sigs", "2LAL", too_many_sigs)),
        Err(SpiceAuditSvgError::TooManySignals(_))
    ));

    let mut np_split = rep;
    np_split.dual_rail[0].symbol0_fets = 4;
    np_split.dual_rail[0].symbol1_fets = 4;
    np_split.dual_rail[0].symbol0_total_fins = 4;
    np_split.dual_rail[0].symbol1_total_fins = 4;
    np_split.dual_rail[0].symbol0_nmos = 3;
    np_split.dual_rail[0].symbol0_pmos = 1;
    np_split.dual_rail[0].symbol1_nmos = 2;
    np_split.dual_rail[0].symbol1_pmos = 2;
    np_split.dual_rail[0].quad_balanced = true;
    let np_bundle =
        render_spice_audit_bundle(&SpiceAuditSpec::new("NP Split Imbalance", "2LAL", np_split))
            .expect("np split bundle");
    let np_svg = parse(&np_bundle.svg).expect("strict np split svg");
    assert!(
        np_svg
            .find("rect")
            .iter()
            .any(|r| r.attr("class") == Some("bar-imbal"))
    );
    assert!(
        np_svg
            .find("text")
            .iter()
            .any(|t| t.attr("class") == Some("bal-bad") && !t.text.contains("OK"))
    );
    let JVal::Obj(np_obj) = parse_json(&np_bundle.json).expect("strict np split json") else {
        panic!("expected json object");
    };
    let Some(JVal::Arr(np_dr)) = np_obj.get("dual_rail") else {
        panic!("missing dual_rail");
    };
    assert!(matches!(
        &np_dr[0],
        JVal::Obj(m) if m.get("balanced") == Some(&JVal::Bool(false))
    ));
}
