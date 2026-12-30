use crate::support::z3;
use recant_mir::{ir::Module, wf};
use recant_smt::cert::{Certificate, Cex};
use recant_smt::ed2027_cert::{self as ed, Config, Ed2027CertReport, Fixed, Outcome};
use recant_smt::model::Val;
use recant_syntax::parse;

const SIMD: &str = r#"edition "2027"
v: simd<secret u32, 4>
k: u32
fn main() {
  v += splat(k)
  v[1] ^= k
  rotl_lanes(v, 1)
  swap_lanes(v, 0, 2)
  rotr_lanes(v, 2)
}
"#;

const LAWS: &str = r#"edition "2027"
x: q16
y: q16
z: q32
fn mix(a: &mut q16, b: &q16) {
  a ^= b
}
law twice(a: &mut q16, b: &q16) {
  cant mix(a, b)
  cant mix(a, b)
}
proof undo for mix(a: &mut q16, b: &q16) {
  local snap: i32 = q16::to_raw(a) {
    cant mix(a, b)
    recant mix(a, b)
    assert q16::to_raw(a) == snap
  } delocal snap = q16::to_raw(a)
}
fn main() {
  cant twice(&mut x, &y)
  cant undo(&mut x, &y)
  x += y
  z -= q32::from_raw(2147483648)
}
"#;

fn lower(src: &str) -> Module {
    recant_mir::lower::lower(&parse(src).unwrap()).unwrap()
}

fn run(src: &str, config: &Config) -> Ed2027CertReport {
    ed::verify(&z3(), src, parse, "fixture", config).unwrap()
}

fn proved(report: &Ed2027CertReport, names: &[&str]) {
    for &name in names {
        assert!(
            report
                .checks
                .iter()
                .any(|(claim, o)| claim == name && *o == Outcome::Proved),
            "{name} failed {report:?}"
        );
    }
}

fn refuted(cert: Certificate) -> Cex {
    let Outcome::Refuted(cex) = ed::decide(&z3(), &cert).unwrap() else {
        panic!("expected a concrete counterexample for {}", cert.name);
    };
    assert!(!cex.is_empty());
    cex
}

fn word(cex: &Cex, name: &str) -> u64 {
    let Val::Bv(value) = cex.iter().find(|(k, _)| k == name).unwrap().1 else {
        panic!("expected a word")
    };
    value as u64
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn simd_round_trip_c99_gates_and_secret_lanes() {
    let config = Config {
        msize: 4,
        zero: &[1, 2, 3, 4, 5, 6],
        secret_lanes: &[0, 1, 2, 3],
        ..Config::default()
    };
    let r = run(SIMD, &config);
    proved(&r, &["round_trip", "c99", "netlist", "L8"]);
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn law_proof_and_fixed_point_arithmetic() {
    let r = run(
        LAWS,
        &Config {
            zero: &[4],
            ..Config::default()
        },
    );
    proved(&r, &["round_trip", "c99", "netlist"]);
}

fn product(f: Fixed) -> String {
    let ty = if f == Fixed::Q16 { "q16" } else { "q32" };
    format!("edition \"2027\"\na: {ty}\nb: {ty}\nout: {ty}\nfn main() {{ out ^= qmul(a,b) }}\n")
}

fn check_product(f: Fixed) {
    let src = product(f);
    let r = run(
        &src,
        &Config {
            fixed: Some(f),
            ..Config::default()
        },
    );
    proved(&r, &["round_trip", "c99", "qmul"]);
    assert_eq!(r.checks[2].0, "netlist");
    match f {
        Fixed::Q16 => {
            assert!(
                matches!(&r.checks[2].1, Outcome::Proved | Outcome::Unknown(_)),
                "unexpected Q16 netlist outcome: {:?}",
                r.checks[2]
            );
            let p = parse(&src).unwrap();
            let m = recant_mir::lower::lower(&p).unwrap();
            let c = wf::check(&m).unwrap();
            let net = ed::emit_netlist(&p, &c, 0, &[]).unwrap();
            let vectors = vec![
                vec![0, 0, 0],
                vec![0x0001_0000, 0x0001_0000, 0],
                vec![0xFFFF_0000, 0x0002_0000, 0x1234_5678],
                vec![0x0000_8000, 0x0001_0000, 0xFFFF_FFFF],
                vec![0x8000_0000, 0xFFFF_0000, 0x0000_0001],
                vec![0x7FFF_FFFF, 0x7FFF_FFFF, 0xDEAD_BEEF],
                vec![0x8000_0000, 0x8000_0000, 0xCAFE_BABE],
                vec![0x1234_5678, 0x9ABC_DEF1, 0x55AA_33CC],
            ];
            net.verify(&m, &vectors).unwrap();
        }
        Fixed::Q32 => {
            assert!(
                matches!(&r.checks[2].1, Outcome::Unsupported(reason) if reason.contains("64-bit")),
                "unexpected Q32 netlist outcome: {:?}",
                r.checks[2]
            );
        }
    }
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn q16_signed_product() {
    check_product(Fixed::Q16);
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn q32_signed_product() {
    check_product(Fixed::Q32);
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn backward_c99_products_require_the_rounding_bit() {
    for (format, bias, frac) in [(Fixed::Q16, "+ 32768u", 16), (Fixed::Q32, "+ 1u", 32)] {
        let m = lower(&product(format));
        let c = wf::check(&m).unwrap();
        let mut emitted = recant_cgen::emit(&m, 0).unwrap();
        let backward = emitted.rfind("void rc_main_b(").unwrap();
        let at = backward + emitted[backward..].find(bias).unwrap();
        emitted.replace_range(at..at + bias.len(), "+ 0u");
        let config = Config {
            fixed: Some(format),
            ..Config::default()
        };
        let cex = refuted(ed::c99(&c, &emitted, &config).unwrap());
        let a = word(&cex, "b0");
        let b = word(&cex, if format == Fixed::Q16 { "b1" } else { "b2" });
        assert_ne!((a * b) & (1 << (frac - 1)), 0);
    }
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn truncating_products_have_concrete_rounding_witnesses() {
    for (format, frac) in [(Fixed::Q16, 16), (Fixed::Q32, 32)] {
        let m = lower(&product(format));
        let c = wf::check(&m).unwrap();
        let mut cert = ed::qmul(&c, format).unwrap();
        assert!(cert.query.starts_with("(set-logic QF_BV)"));
        let width = 4 * frac;
        let bias = format!("(_ bv{} {width}))", 1u64 << (frac - 1));
        let mut replaced = 0;
        cert.query = cert
            .query
            .lines()
            .map(|line| {
                let line = if line.starts_with("(define-fun round_bias") {
                    assert!(line.ends_with(&bias));
                    replaced += 1;
                    line.replace(&bias, &format!("(_ bv0 {width}))"))
                } else {
                    line.to_owned()
                };
                line + "\n"
            })
            .collect();
        assert_eq!(replaced, 2);
        let lhs = if frac == 16 {
            "(assert (= x0 (_ bv1 32)))"
        } else {
            "(assert (= x0 (_ bv1 32)))\n(assert (= x1 (_ bv0 32)))"
        };
        cert.query = cert
            .query
            .replace("(check-sat)", &format!("{lhs}\n(check-sat)"));
        let cex = refuted(cert);
        let (a, b) = if frac == 16 {
            (
                i128::from(word(&cex, "x0") as i32),
                i128::from(word(&cex, "x1") as i32),
            )
        } else {
            let wide = |lo, hi| i128::from((word(&cex, lo) | (word(&cex, hi) << 32)) as i64);
            (wide("x0", "x1"), wide("x2", "x3"))
        };
        assert_ne!((a * b) >> frac, (a * b + (1i128 << (frac - 1))) >> frac);
    }
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn trace_refutes_secret_branches_and_addresses() {
    for body in ["if v[0] == 0 { out += 1 }", "out ^= v[v[0] & 1]"] {
        let source =
            format!("edition \"2027\"\nv: simd<u32, 2>\nout: u32\nfn main() {{ {body} }}\n");
        assert!(parse(&source.replace("simd<u32", "simd<secret u32")).is_err());
        let m = lower(&source);
        let c = wf::check(&m).unwrap();
        let cert = ed::noninterference(&c, 2, &[0, 1]).unwrap();
        assert!(cert.query.starts_with("(set-logic QF_ABV)"));
        let cex = refuted(cert);
        let (a, b) = (word(&cex, "left0"), word(&cex, "right0"));
        if body.starts_with("if") {
            assert_ne!(a == 0, b == 0);
        } else {
            assert_ne!(a & 1, b & 1);
        }
    }
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn backward_c99_and_both_gate_halves_are_checked() {
    let source = "edition \"2027\"\nx: q16\ny: q16\nfn main() { x += y }\n";
    let p = parse(source).unwrap();
    let m = lower(source);
    let c = wf::check(&m).unwrap();
    let emitted = recant_cgen::emit(&m, 0).unwrap();
    let bad = emitted.replacen("v[0] -= v[1];", "v[0] += v[1];", 1);
    assert_ne!(bad, emitted);
    let cex = refuted(ed::c99(&c, &bad, &Config::default()).unwrap());
    assert_ne!((word(&cex, "b1") as u32).wrapping_mul(2), 0);
    for backward in [false, true] {
        let mut net = ed::emit_netlist(&p, &c, 0, &[]).unwrap();
        let bits = if backward { &mut net.end } else { &mut net.mid };
        bits[0][31] = !bits[0][31];
        refuted(ed::netlist(&c, &net, 0, &[]).unwrap());
    }
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn invalid_layout_and_wrong_edition_fail_closed() {
    let config = Config {
        msize: 4,
        secret_lanes: &[4],
        ..Config::default()
    };
    let r = run(SIMD, &config);
    assert!(matches!(&r.checks[3].1, Outcome::Unsupported(_)));
    assert!(
        ed::verify(
            &z3(),
            &SIMD.replace("2027", "2026"),
            parse,
            "wrong",
            &config
        )
        .is_err()
    );
    assert!(
        ed::verify(
            &z3(),
            "edition \"2027\"\nfn main() {",
            parse,
            "bad",
            &config
        )
        .is_err()
    );
}

#[test]
fn report_escapes_json_and_markdown() {
    let hostile = "|\u{60}\r\n\\\"\t\0\u{1f}λ";
    let r = Ed2027CertReport {
        name: hostile.into(),
        checks: vec![
            ("invert".into(), Outcome::Proved),
            (
                "L8".into(),
                Outcome::Refuted(Cex::new(vec![(hostile.into(), Val::Bv(u128::MAX))])),
            ),
            ("netlist".into(), Outcome::Unsupported(hostile.into())),
            ("c99".into(), Outcome::Unknown(hostile.into())),
            (hostile.into(), Outcome::Vacuous),
        ],
    };
    let json = r.to_json();
    assert_eq!(json, r.to_json());
    assert!(json.contains(r#"\r\n\\\"\t\u0000\u001fλ"#));
    assert!(!json.chars().any(|c| c < ' '));
    let md = r.to_markdown();
    assert_eq!(md, r.to_markdown());
    assert!(!md.contains(['\r', '\u{60}']));
    assert_eq!(md.lines().count(), 9);
    assert_eq!(md.matches("&#124;&#96;&#13;&#10;").count(), 5);
    println!("{json}");
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn combined_edition_fixture_restores_every_word_and_lane() {
    let source = include_str!("../../../../spec/lang/ed2027/simd_fixed_law.rc");
    let m = lower(source);
    let c = wf::check(&m).unwrap();
    let cert = ed::round_trip(&c, 12).unwrap();
    assert!(cert.query.starts_with("(set-logic QF_ABV)"));
    assert_eq!(ed::decide(&z3(), &cert).unwrap(), Outcome::Proved);
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn corrupt_simd_gate_outputs_are_observable() {
    let src = SIMD.replace("splat(k)", "splat(1)");
    let p = parse(&src).unwrap();
    let m = lower(&src);
    let c = wf::check(&m).unwrap();
    let zero = [1, 2, 3, 4, 5, 6];
    let mut net = ed::emit_netlist(&p, &c, 4, &zero).unwrap();
    let lane = m.vars.len();
    net.mid[lane][31] = !net.mid[lane][31];
    let cex = refuted(ed::netlist(&c, &net, 4, &zero).unwrap());
    assert!(cex.iter().any(|(k, _)| k == "lane0"));
}

#[test]
#[ignore = "needs Z3: Edition 2027 certificates"]
fn public_choice_and_inactive_secret_address_do_not_leak() {
    let src = r#"edition "2027"
v: simd<u32, 2>
out: u32
k: u32
fn main() {
  if k == 0 {
    out ^= v[0]
  } else {
    out ^= v[1]
  }
  if 0 == 1 {
    out ^= v[v[0] & 1]
  }
}
"#;
    let m = lower(src);
    let c = wf::check(&m).unwrap();
    assert_eq!(
        ed::decide(&z3(), &ed::noninterference(&c, 2, &[0, 1]).unwrap()).unwrap(),
        Outcome::Proved
    );
}
