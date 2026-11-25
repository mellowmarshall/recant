//! Unit tests and tiny real-ngspice check for complete-OP `.ic` + `tran ... uic`
//! restarts (issue #803; `src/bank_slow_block_uic.rs`, `src/s2lal_tran.rs`,
//! `src/bank_slow_block_seg.rs`).

use recant_spice::asap7::{self, Case, Flavor};
use recant_spice::bank::{C_REF, Cx, Design, Load, ORDER, PICKS, QModel};
use recant_spice::bank_ballast::{self as bb, FinBallast};
use recant_spice::bank_ballast_deck as bbd;
use recant_spice::bank_card_key::sample_card;
use recant_spice::bank_cosim::{Drive, Pattern, Split, timing};
use recant_spice::bank_cosim_coupled::{Banked, coupled_deck};
use recant_spice::bank_even as be;
use recant_spice::bank_slow_block_seg::{self as seg, KeySpec, SEGMENT};
use recant_spice::bank_slow_block_uic::{self as uic, MAX_OP_DRIFT, UIC_TSTEP};
use recant_spice::bank_trace::Stage;
use recant_spice::clocks::TICKS;
use recant_spice::deck::Tools;
use recant_spice::devices::{Device, Pair};
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_run as cr;
use recant_spice::lal2_prefix as px;
use recant_spice::lal2_wire::Quantile;
use recant_spice::ngspice;
use recant_spice::s2lal_tran::{Run, col, steered_threads, steered_uic};
use recant_spice::vdd_flavor::Cond;

fn dummy_tools() -> Tools {
    Tools {
        ngspice: "ngspice".into(),
        lib_dir: "lib".into(),
        osdi: "b.osdi".into(),
        models: "m.lib".into(),
    }
}

#[test]
fn uic_store_key_preserves_default_and_separates_uic() {
    let t = timing(&px::PICKS[0]);
    let card = sample_card(1.80);
    let base = KeySpec {
        pattern: Pattern::Random,
        deck: "N0 a b c 0 nmos\n.ic v(a)=0.35\n",
        steps: 8192,
        tmax: t.cycle() / 8192.0,
        timing: &t,
        first: 16,
        cond: Cond::TYPICAL,
        bench: 0x803,
        model: &card,
        uic: false,
    };
    let with_uic = KeySpec { uic: true, ..base };

    let k_v1 = seg::key(&base).unwrap();
    let k_v1_w = seg::key_with(&base, false).unwrap();
    let k_v2 = seg::key_with(&base, true).unwrap();
    let k_uic_v1 = seg::key_with(&with_uic, false).unwrap();
    let k_uic_v2 = seg::key_with(&with_uic, true).unwrap();

    assert_eq!(k_v1, k_v1_w);
    assert_ne!(k_uic_v1, k_v1);
    assert_ne!(k_uic_v2, k_v2);
    assert_ne!(k_uic_v1, k_uic_v2);
    assert_eq!(seg::key(&with_uic).unwrap(), k_uic_v1);
}

#[test]
fn uic_flag_is_inactive_on_segment_zero() {
    assert!(!uic::active(false, false));
    assert!(!uic::active(false, true));
    assert!(!uic::active(true, false));
    assert!(uic::active(true, true));
}

#[test]
fn op_deck_has_threads_before_reset_stop_after_1_no_save_and_sentinels() {
    let tools = dummy_tools();
    let r = Run {
        title: "op-check",
        temp: 25.0,
        vdd: 0.7,
        tstop: 1.6e-6,
        tmax: 1.220703125e-11,
        saved: Some(&["v(a)".to_string()]),
    };
    let deck = uic::op_deck(&tools, &r, 4, "R1 a 0 100\n.ic v(a)=0.35\n");
    assert!(deck.contains(".options abstol=1e-15\nR1 a 0 100\n.ic v(a)=0.35\n"));
    let lines: Vec<&str> = deck.lines().collect();
    let at = |prefix: &str| {
        lines
            .iter()
            .position(|l| l.starts_with(prefix))
            .unwrap_or_else(|| panic!("missing `{prefix}` in:\n{deck}"))
    };
    assert!(!lines.iter().any(|l| l.starts_with("save ")));
    assert_eq!(lines[at("set num_threads=")], "set num_threads=4");
    assert!(at("set num_threads=") < at("reset"));
    assert!(at("reset") < at("stop after 1"));
    assert!(at("stop after 1") < at("tran "));
    assert!(at("tran ") < at("set numdgt=15"));
    assert!(at("set numdgt=15") < at("echo recant-op-begin"));
    assert!(at("echo recant-op-begin") < at("print allv"));
    assert!(at("print allv") < at("echo recant-op-end"));
    assert!(!lines[at("tran ")].contains(" uic"));
}

#[test]
fn parse_op_reads_between_sentinels_and_rejects_bad_input() {
    let raw = "\
noise = 999
v1#branch = -1e-3
Reference value :  0.00000e+00\rrecant-op-begin
mid#a = -1.23456789012345e-01
X1.M = 7.000000000000001e-01

bk0 = 3.500000000000000e-01
recant-op-end
after = 123
";
    let got = uic::parse_op(raw).unwrap();
    assert_eq!(
        got,
        vec![
            ("mid#a".to_string(), -1.23456789012345e-1),
            ("x1.m".to_string(), 7.000000000000001e-1),
            ("bk0".to_string(), 0.35),
        ]
    );
    // error cases
    assert!(uic::parse_op("a = 1.0\nrecant-op-end\n").is_err());
    assert!(uic::parse_op("recant-op-begin\na = 1.0\n").is_err());
    assert!(uic::parse_op("recant-op-begin\nrecant-op-end\n").is_err());
    assert!(uic::parse_op("recant-op-begin\na = 1.0\nA = 1.0\nrecant-op-end\n").is_err());
    assert!(uic::parse_op("recant-op-begin\na = NaN\nrecant-op-end\n").is_err());
    assert!(uic::parse_op("recant-op-begin\na = inf\nrecant-op-end\n").is_err());
    assert!(uic::parse_op("recant-op-begin\nv1#branch = 0.0\nrecant-op-end\n").is_err());
    assert!(uic::parse_op("recant-op-begin\ntime = 0.0\nrecant-op-end\n").is_err());
    assert!(uic::parse_op("recant-op-begin\nIndex time a\nrecant-op-end\n").is_err());
}

#[test]
fn merge_ic_emits_self_consistent_op_and_enforces_fidelity() {
    let body =
        "Vbal0 bk0 bs0 0\nR1 bs0 a0_0 10\nC1 bk0 0 1p\n.ic v(bk0)=0.1\n.nodeset v(a0_0)=0.2\n";
    let given = vec![("bk0".to_string(), 0.35), ("egp0".to_string(), 0.0)];
    let op = vec![
        ("bk0".to_string(), 0.35 + 2e-12),
        ("bs0".to_string(), 0.35 + 2e-12),
        ("a0_0".to_string(), 0.706123),
        ("vdd".to_string(), 0.7),
        ("egp0".to_string(), -1e-14),
    ];
    let (merged, drift) = uic::merge_ic(body, &given, &op).unwrap();
    assert!((drift - 2e-12).abs() < 1e-15, "drift {drift:e}");
    assert!(!merged.contains(".nodeset "));
    // one .ic per node using exact self-consistent OP values (bk0 == bs0 across 0 V meter)
    for (n, v) in [
        ("bk0", 0.35 + 2e-12),
        ("bs0", 0.35 + 2e-12),
        ("egp0", -1e-14),
        ("a0_0", 0.706123),
        ("vdd", 0.7),
    ] {
        let needle = format!("v({n})={v:e}");
        assert_eq!(merged.matches(&needle).count(), 1, "{needle} in:\n{merged}");
        assert_eq!(merged.matches(&format!("v({n})=")).count(), 1, "{n}");
    }
    // empty OP capture fails
    assert!(uic::merge_ic(body, &[], &[]).is_err());
    // missing listed node fails
    assert!(uic::merge_ic(body, &[("missing".to_string(), 0.1)], &op).is_err());
    // OP drift above limit fails
    let bad_op = vec![
        ("bk0".to_string(), 0.35 + MAX_OP_DRIFT * 2.0),
        ("egp0".to_string(), 0.0),
    ];
    assert!(uic::merge_ic(body, &given, &bad_op).is_err());
    // given_state appends zeroed ballast meters only when ballast is present
    let d = Design::new(
        PICKS[0],
        (
            Load {
                c: C_REF,
                tau: 1e-11,
            },
            Load { c: 0.0, tau: 1e-11 },
        ),
        QModel::Equal,
    );
    let split = Split {
        c_block: 7e-15,
        replicas: 100,
        rest: Load {
            c: C_REF - 0.7e-12,
            tau: 1e-11,
        },
    };
    let rails: Vec<Banked> = (0..TICKS)
        .map(|ph| Banked {
            ph,
            drive: Drive::locked(&d, &split, &[Cx::default(); ORDER + 1]),
            split,
            control: None,
            even: None,
        })
        .collect();
    let st = vec![("bk0".to_string(), 0.35)];
    assert_eq!(uic::given_state(&st, &rails, false).len(), 1);
    let with_bal = uic::given_state(&st, &rails, true);
    assert_eq!(with_bal.len(), 1 + 2 * TICKS);
    assert!(with_bal.contains(&("egp7".to_string(), 0.0)));
    assert!(with_bal.contains(&("egn0".to_string(), 0.0)));
}

#[test]
fn check_deck_rejects_forbidden_elements_ic_and_pulse() {
    let ok = "\
* L1 comment is fine, PULSE(0 1) in comment is fine
.ic v(a)=0.35
R1 pulse b 10 ; inline PULSE(0 1) IC=0.5 ddt(v(a)) comment is fine
C1 b 0 1f
V1 in 0 PWL(0 0 1n 0.7)
I1 0 dr0 SIN(0 1e-5 1e7 0 0 0)
Begp0 0 egp0 I=max(v(a),0)
+ +max(v(b),0)
";
    assert!(uic::check_deck(ok).is_ok());

    for bad in [
        "L1 a b 1n\n",
        "l1 a b 1n\n",
        "K1 L1 L2 0.9\n",
        "T1 a 0 b 0 Z0=50 TD=1n\n",
        "O1 a 0 b 0 ltra\n",
        "U1 a b 0 urc\n",
        "A1 [a] [b] d_buf\n",
        "S1 a b c 0 sw\n",
        "W1 a b V1 csw\n",
        "C1 a 0 1p IC=0.35\n",
        "C1 a 0 1p ic = 0.35\n",
        "C1 a 0 1p\n+ ic=0.35\n",
        "V1 in 0 PULSE(0 0.7 0 1p 1p 5n 10n)\n",
        "V1 in 0 pulse (0 0.7 0 1p 1p 5n 10n)\n",
        "B1 y 0 V=ddt(v(a))\n",
        "B2 y 0 I=idt (v(a))\n",
    ] {
        assert!(uic::check_deck(bad).is_err(), "should reject: {bad:?}");
    }
}

#[test]
fn check_deck_accepts_real_symtree_ballast_deck() {
    let stage = Stage::of_data().unwrap();
    let base = Design::new(
        PICKS[0],
        (
            Load {
                c: C_REF,
                tau: stage.tau,
            },
            Load {
                c: 0.0,
                tau: stage.tau,
            },
        ),
        QModel::Equal,
    );
    let d = be::with_traps(&base, 100e-15);
    let t = timing(&px::PICKS[0]);
    let pair = Pair {
        nmos: Device {
            model: "nmos_sram".into(),
            l: 2.1e-8,
            nfin: 1,
        },
        pmos: Device {
            model: "pmos_sram".into(),
            l: 2.1e-8,
            nfin: 1,
        },
    };
    let mut chain = seg::chain(Pattern::Random, false, (16, SEGMENT, 32)).unwrap();
    chain.symtree = true;
    chain.check().unwrap();
    let w = wiring(Quantile::Median).unwrap();
    let body = cr::deck(&chain, &pair, &t, Some(&w));
    let split = Split {
        c_block: 7e-15,
        replicas: 100,
        rest: Load {
            c: C_REF - 0.7e-12,
            tau: stage.tau,
        },
    };
    let rails: Vec<Banked> = (0..TICKS)
        .map(|ph| Banked {
            ph,
            drive: Drive::locked(&d, &split, &[Cx::default(); ORDER + 1]),
            split,
            control: None,
            even: None,
        })
        .collect();
    let fb = FinBallast::new(&bb::trace(), 32, &stage, (&pair.nmos, t.vdd)).unwrap();
    let red = fb.rails(&d, &rails).unwrap();
    let own = coupled_deck(&body, &d, &t, &red).unwrap();
    let patched = bbd::patch(&own, (&d, &t), &red, &fb, (16, SEGMENT));
    let mut names = seg::bank_states(&d, &red);
    names.extend(seg::block_states(&body));
    names.extend(bbd::ballast_states(&red, &fb));
    let st: seg::State = names.into_iter().map(|n| (n, 0.35)).collect();
    let mut restarted = seg::restart(&patched, &st);
    restarted.push_str(&bbd::meter_ic(&red));
    uic::check_deck(&restarted).unwrap();
}

#[test]
fn start_continuity_reads_uic_first_row_and_flags_jump() {
    let names = vec![
        "bk0".to_string(),
        "g_f0h".to_string(),
        "blm0_0d".to_string(),
    ];
    let prev = [
        ("bk0".to_string(), 0.706_123_456),
        ("g_f0h".to_string(), 0.350_000_000),
        ("blm0_0d".to_string(), 0.705_900_000),
    ];
    // uic first row at t = 1e-16 s: physical slew stays << 1e-6 V
    let clean_out = format!(
        "v(bk0)[0] = {:e}\nv(bk0)[n_end] = 7e-1\n\
         v(g_f0h)[0] = {:e}\nv(g_f0h)[n_end] = 3.5e-1\n\
         v(blm0_0d)[0] = {:e}\nv(blm0_0d)[n_end] = 7e-1\n",
        prev[0].1 + 5.8e-8,
        prev[1].1 - 3.4e-9,
        prev[2].1 + 3.1e-9
    );
    let (start, _) = seg::read_prints(&clean_out, &names).unwrap();
    let jump: f64 = prev
        .iter()
        .zip(&start)
        .map(|((_, a), (_, b))| (a - b).abs())
        .fold(0.0, f64::max);
    assert!(jump <= 1e-6, "clean uic start jump {jump:e}");

    // omitted-node uic glitch shows up immediately in Segment::start
    let glitch_out = clean_out.replace(&format!("{:e}", prev[0].1 + 5.8e-8), "7.128e-1");
    let (bad_start, _) = seg::read_prints(&glitch_out, &names).unwrap();
    let bad_jump = (prev[0].1 - bad_start[0].1).abs();
    assert!(
        bad_jump > 1e-3,
        "glitch must exceed 1e-6 V, got {bad_jump:e}"
    );
}

/// Tiny real-ngspice ASAP7 BSIM-CMG check: complete-OP `.ic` + `tran ... uic`
/// agrees with the non-`uic` run within `1e-6 V`, dropping `.ic v(vdd)` breaks
/// `uic`, and `ngspice::assert_budget_kept()` holds across all runs.
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn uic_complete_matches_baseline_on_tiny_bsimcmg_deck() {
    let cal = Case::load(&asap7::tools_dir(), Flavor::Sram, "TT")
        .unwrap()
        .tools((0.0, 0.0))
        .unwrap();
    let tools = &cal.tools;
    let nmos = Device {
        model: "nmos_sram".into(),
        l: 2.1e-8,
        nfin: 2,
    };
    let pmos = Device {
        model: "pmos_sram".into(),
        l: 2.1e-8,
        nfin: 2,
    };
    let mut body = String::new();
    body.push_str("Vin in 0 PWL(0 0.1 2n 0.1 3n 0.6 8n 0.6 9n 0.1 10n 0.1)\n");
    body.push_str("Rser in g1 50\n");
    body.push_str(&nmos.instance("n1", "m1", "g1", "0", "0"));
    body.push_str(&pmos.instance("p1", "m1", "g1", "vdd", "vdd"));
    body.push_str("Ctop vdd m1 2f\n");
    body.push_str("Cbot m1 0 2f\n");
    body.push_str("Rmid m1 g2 20\n");
    body.push_str(&nmos.instance("n2", "out", "g2", "0", "0"));
    body.push_str(&pmos.instance("p2", "out", "g2", "vdd", "vdd"));
    body.push_str("Vbal out out_m 0\n");
    body.push_str("Cload out_m 0 2f\n");
    // Deliberate 1 nV disagreement across ideal 0 V meter `Vbal out out_m 0`:
    // all-OP `.ic` (#805) resolves both ends to the exact OP voltage (gap <= 1e-14 V),
    // whereas mixed `given + OP` would keep the 1 nV KVL mismatch in `.ic`.
    let given = vec![
        ("m1".to_string(), 0.50),
        ("out".to_string(), 0.20),
        ("out_m".to_string(), 0.20 + 1e-9),
    ];
    let deck_base = seg::restart(&body, &given);

    let names = vec!["m1".to_string(), "out".to_string()];
    let steer = seg::prints(&names);
    let cols = vec![
        "time".to_string(),
        "v(m1)".to_string(),
        "v(out)".to_string(),
    ];
    let r = Run {
        title: "uic 803 tiny bsimcmg",
        temp: 25.0,
        vdd: 0.7,
        tstop: 10e-9,
        tmax: 1e-11,
        saved: None,
    };
    let est = 512 << 20;
    let ((tab_base, out_base), (_tab_uic, out_uic), (tab_bad, _), drift) =
        ngspice::sized(est, || {
            let base = steered_threads(tools, &r, 1, &deck_base, ("", &steer), &cols)?;
            let (full, drift) = uic::complete_deck(tools, &r, 1, &deck_base, &given)?;
            // 0 V meter `Vbal out out_m 0` must keep both ends equal in `.ic` (#805)
            let ic_val = |node: &str| -> f64 {
                let pfx = format!("v({node})=");
                full.lines()
                    .filter_map(|l| l.strip_prefix(".ic "))
                    .flat_map(str::split_whitespace)
                    .find_map(|w| w.strip_prefix(&pfx))
                    .and_then(|s| s.parse().ok())
                    .unwrap_or_else(|| panic!("missing {pfx} in:\n{full}"))
            };
            let meter_gap = (ic_val("out") - ic_val("out_m")).abs();
            assert!(
                meter_gap <= 1e-14,
                "0 V meter ends diverged in complete .ic: {meter_gap:e} V"
            );
            let uic_res = steered_uic(tools, &r, (1, UIC_TSTEP), &full, ("", &steer), &cols)?;
            // drop v(vdd)=... from .ic: Ctop to vdd must cause a large startup error
            let mut dropped = false;
            let stripped: String = full
                .lines()
                .filter_map(|line| {
                    if let Some(rest) = line.strip_prefix(".ic ") {
                        let kept: Vec<&str> = rest
                            .split_whitespace()
                            .filter(|w| {
                                if w.starts_with("v(vdd)=") {
                                    dropped = true;
                                    false
                                } else {
                                    true
                                }
                            })
                            .collect();
                        if kept.is_empty() {
                            None
                        } else {
                            Some(format!(".ic {}\n", kept.join(" ")))
                        }
                    } else {
                        Some(format!("{line}\n"))
                    }
                })
                .collect();
            assert!(dropped, "expected v(vdd) in complete .ic:\n{full}");
            let bad = steered_uic(tools, &r, (1, UIC_TSTEP), &stripped, ("", &steer), &cols)?;
            Ok::<_, String>((base, uic_res, bad, drift))
        })
        .unwrap();

    assert!(drift <= MAX_OP_DRIFT, "OP drift {drift:e}");
    let (base_start, base_end) = seg::read_prints(&out_base, &names).unwrap();
    let (uic_start, uic_end) = seg::read_prints(&out_uic, &names).unwrap();
    for (a, b) in base_start.iter().zip(&uic_start) {
        let d = (a.1 - b.1).abs();
        assert!(d <= 1e-6, "start {} diff {d:e} V", a.0);
    }
    for (a, b) in base_end.iter().zip(&uic_end) {
        let d = (a.1 - b.1).abs();
        assert!(d <= 1e-6, "end {} diff {d:e} V", a.0);
    }
    let m1_base = col(&tab_base, "v(m1)").unwrap();
    let m1_bad = col(&tab_bad, "v(m1)").unwrap();
    let bad_err = (m1_base[0] - m1_bad[0]).abs();
    assert!(
        bad_err > 1e-3,
        "dropping v(vdd) from .ic should fail badly, got {bad_err:e} V"
    );
    ngspice::assert_budget_kept();
}
