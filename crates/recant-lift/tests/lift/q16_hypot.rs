//! Production `recant_workloads::q16::{add,sub,narrow,mul}` and
//! `recant_workloads::cordic::hypot` (#1193) on RV32IM LLVM IR from the whole
//! `recant-workloads` library (`opt-level=1`, `debuginfo=0`) and standalone
//! `q16.rs` + `cordic.rs` (`debuginfo=2`). Verifies forward and backward
//! bit-exact execution on BOTH R-MIR and compiled PISA-T against native Rust
//! across `Ok` and `Err(Overflow)` inputs, clean ancilla recovery, zero `Burn`,
//! sound near-miss refusals by name, and semantic IR mutant detection.

use crate::cordic_ir;
use crate::key_gen_ir;
use crate::q16_hypot_ir;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::cordic;
use recant_workloads::q16::{self, ONE, Q16Error};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    cordic_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lift_fn(ir: &str, sym: &str) -> Lifted {
    recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("{sym}: {e}"))
}

fn run_scalar(
    l: &Lifted,
    checked: &Checked,
    compiled: Option<&Compiled>,
    inputs: &[u32],
) -> Vec<u32> {
    assert!(l.memory.is_none(), "pure scalar lifted program");
    let start = l.store(inputs);
    let fuel = l.fuel();
    let end = run(checked, Dir::Forward, fuel, 64, &start).expect("R-MIR forward");
    assert_eq!(
        run(checked, Dir::Backward, fuel, 64, &end),
        Ok(start.clone()),
        "R-MIR backward restores exact start state"
    );
    for (idx, &val) in inputs.iter().enumerate() {
        assert_eq!(end[idx], val, "input {idx} stays unchanged");
    }
    for (idx, &v) in end.iter().enumerate() {
        let is_io = idx < l.inputs.len() || l.outputs.contains(&idx);
        if !is_io {
            assert_eq!(v, 0, "clean ancilla recovery at var {idx}");
        }
    }
    if let Some(pisa) = compiled {
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match pisa.run(pisa.load(from, dir), 20_000_000) {
                Outcome::Done(got) => assert_eq!(got, to, "PISA-T {dir:?}"),
                other => panic!("PISA-T {dir:?}: {other:?}"),
            }
        }
    }
    l.outputs.iter().map(|&slot| end[slot]).collect()
}

/// Decode `Result<i32, Q16Error>` from `[tag: i8, err_code: i8, ok_val: i32]`
/// and verify canonical zero refinement on inactive variant payloads.
fn decode_result(words: &[u32]) -> Result<i32, Q16Error> {
    assert_eq!(
        words.len(),
        3,
        "Result<i32, Q16Error> returns [tag, err, val]"
    );
    match words[0] {
        0 => {
            assert_eq!(words[1], 0, "inactive Err payload refines to 0");
            Ok(words[2] as i32)
        }
        1 => {
            assert_eq!(words[2], 0, "inactive Ok payload refines to 0");
            match words[1] {
                0 => Err(Q16Error::Overflow),
                1 => Err(Q16Error::DivisionByZero),
                2 => Err(Q16Error::NotPositiveDefinite),
                other => panic!("unexpected Q16Error discriminant {other}"),
            }
        }
        other => panic!("unexpected Result discriminant {other}"),
    }
}

fn words_i128(v: i128) -> [u32; 4] {
    let u = v as u128;
    [
        u as u32,
        (u >> 32) as u32,
        (u >> 64) as u32,
        (u >> 96) as u32,
    ]
}

#[test]
fn q16_and_hypot_lift_and_run_bit_exact_on_both_engines() {
    let ir = ir();
    let ir_dbg = dbg2_ir();

    let l_add = lift_fn(ir, &q16_hypot_ir::q16_add(ir));
    let l_sub = lift_fn(ir, &q16_hypot_ir::q16_sub(ir));
    let l_narrow = lift_fn(ir, &q16_hypot_ir::q16_narrow(ir));
    let l_mul = lift_fn(ir, &q16_hypot_ir::q16_mul(ir));
    let l_hypot = lift_fn(ir, &q16_hypot_ir::cordic_hypot(ir));

    let dbg_lifts = [
        (
            "q16::add",
            &l_add,
            lift_fn(ir_dbg, &q16_hypot_ir::q16_add(ir_dbg)),
            2,
        ),
        (
            "q16::sub",
            &l_sub,
            lift_fn(ir_dbg, &q16_hypot_ir::q16_sub(ir_dbg)),
            2,
        ),
        (
            "q16::narrow",
            &l_narrow,
            lift_fn(ir_dbg, &q16_hypot_ir::q16_narrow(ir_dbg)),
            4,
        ),
        (
            "q16::mul",
            &l_mul,
            lift_fn(ir_dbg, &q16_hypot_ir::q16_mul(ir_dbg)),
            2,
        ),
        (
            "cordic::hypot",
            &l_hypot,
            lift_fn(ir_dbg, &q16_hypot_ir::cordic_hypot(ir_dbg)),
            2,
        ),
    ];
    for (name, l, l_dbg, in_words) in dbg_lifts {
        assert_eq!(l.inputs.len(), in_words, "{name} input words");
        assert_eq!(l.outputs.len(), 3, "{name} Result<i32, Q16Error> words");
        assert!(l.memory.is_none(), "{name} pure scalar");
        assert_eq!(
            l_dbg.stats.llvm_instructions, l.stats.llvm_instructions,
            "{name} dbg0 vs dbg2 instruction count"
        );
        assert!(
            !format!("{:?}", l.module).contains("Burn"),
            "{name} zero Burn"
        );
    }

    let c_add = l_add.checked().expect("add checked");
    let p_add = recant_backend::compile(&c_add).expect("add compiles");
    let c_sub = l_sub.checked().expect("sub checked");
    let p_sub = recant_backend::compile(&c_sub).expect("sub compiles");
    let c_narrow = l_narrow.checked().expect("narrow checked");
    let p_narrow = recant_backend::compile(&c_narrow).expect("narrow compiles");
    let c_mul = l_mul.checked().expect("mul checked");
    let p_mul = recant_backend::compile(&c_mul).expect("mul compiles");
    let c_hypot = l_hypot.checked().expect("hypot checked");
    let p_hypot = recant_backend::compile(&c_hypot).expect("hypot compiles");

    // 1. q16::add and q16::sub (Ok + Err boundaries)
    let add_sub_cases = [
        (0, 0),
        (ONE, ONE),
        (ONE, -ONE),
        (-ONE, -ONE),
        (123_456, -789_012),
        (i32::MAX, 0),
        (i32::MAX, 1),
        (i32::MAX, -1),
        (i32::MIN, 0),
        (i32::MIN, -1),
        (i32::MIN, 1),
        (i32::MIN, i32::MIN),
        (i32::MAX, i32::MAX),
        (i32::MAX, i32::MIN),
        (i32::MIN, i32::MAX),
    ];
    for &(a, b) in &add_sub_cases {
        let got_add = decode_result(&run_scalar(
            &l_add,
            &c_add,
            Some(&p_add),
            &[a as u32, b as u32],
        ));
        assert_eq!(got_add, q16::add(a, b), "q16::add({a}, {b})");
        let got_sub = decode_result(&run_scalar(
            &l_sub,
            &c_sub,
            Some(&p_sub),
            &[a as u32, b as u32],
        ));
        assert_eq!(got_sub, q16::sub(a, b), "q16::sub({a}, {b})");
    }

    // 2. q16::narrow (i128 -> Result<i32, Q16Error>)
    let narrow_cases: [i128; 13] = [
        0,
        1,
        -1,
        i128::from(ONE),
        i128::from(-ONE),
        i128::from(i32::MIN),
        i128::from(i32::MAX),
        i128::from(i32::MAX) + 1,
        i128::from(i32::MIN) - 1,
        1i128 << 64,
        -(1i128 << 64),
        i128::MIN,
        i128::MAX,
    ];
    for &v in &narrow_cases {
        let got = decode_result(&run_scalar(
            &l_narrow,
            &c_narrow,
            Some(&p_narrow),
            &words_i128(v),
        ));
        assert_eq!(got, q16::narrow(v), "q16::narrow({v})");
    }

    // 3. q16::mul (half-up ties including negative ties + overflow boundaries)
    let mul_cases = [
        (0, 0),
        (ONE, ONE),
        (ONE, -ONE),
        (-ONE, -ONE),
        (1, 32_768),             // +0.5 LSB tie -> rounds up to 1
        (-1, 32_768),            // -0.5 LSB tie -> rounds toward +inf to 0!
        (-3, 32_768),            // -1.5 LSB tie -> rounds toward +inf to -1!
        (3, 32_768),             // +1.5 LSB tie -> rounds toward +inf to 2!
        (1, 32_767),             // just below +0.5 LSB -> 0
        (-1, 32_769),            // just below -0.5 LSB -> -1
        (181 * ONE, 181 * ONE),  // 32761.0 < 32768 (near i32::MAX Ok)
        (182 * ONE, 182 * ONE),  // 33124.0 >= 32768 (positive overflow Err)
        (-182 * ONE, 182 * ONE), // -33124.0 < -32768 (negative overflow Err)
        (i32::MIN, ONE),         // exact -32768.0 -> Ok(i32::MIN)
        (i32::MIN, -ONE),        // +32768.0 -> Err(Overflow)
        (i32::MAX, ONE),         // Ok(i32::MAX)
        (i32::MAX, -ONE),        // Ok(-i32::MAX)
        (i32::MIN, i32::MIN),    // Err(Overflow)
        (i32::MAX, i32::MAX),    // Err(Overflow)
        (i32::MIN, 32_768),      // -16384.0 -> Ok
    ];
    for &(a, b) in &mul_cases {
        let got = decode_result(&run_scalar(
            &l_mul,
            &c_mul,
            Some(&p_mul),
            &[a as u32, b as u32],
        ));
        assert_eq!(got, q16::mul(a, b), "q16::mul({a}, {b})");
    }

    // 4. cordic::hypot (origin, axes, Pythagorean triples, quadrants, near-overflow Ok, Err)
    let hypot_cases = [
        (0, 0),
        (ONE, 0),
        (-ONE, 0),
        (0, ONE),
        (0, -ONE),
        (3 * ONE, 4 * ONE),
        (-3 * ONE, 4 * ONE),
        (-5 * ONE, -12 * ONE),
        (5 * ONE, -12 * ONE),
        (23_000 * ONE, 23_000 * ONE), // ~32526.9 < 32768 -> Ok
        (i32::MAX, 0),                // Ok
        (0, i32::MAX),                // Ok
        (i32::MAX, i32::MAX),         // Err(Overflow)
        (i32::MIN, 0),                // +32768.0 -> Err(Overflow)
        (0, i32::MIN),                // +32768.0 -> Err(Overflow)
        (i32::MIN, i32::MIN),         // Err(Overflow)
        (24_000 * ONE, 24_000 * ONE), // ~33941.1 -> Err(Overflow)
    ];
    for &(x, y) in &hypot_cases {
        let got = decode_result(&run_scalar(
            &l_hypot,
            &c_hypot,
            Some(&p_hypot),
            &[x as u32, y as u32],
        ));
        assert_eq!(got, cordic::hypot(x, y), "cordic::hypot({x}, {y})");
    }
}

#[test]
fn q16_and_hypot_near_misses_and_mutants() {
    let ir = ir();
    for m in q16_hypot_ir::near_misses(ir) {
        let e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(e.contains(&m.names), "{}: {e}", m.what);
    }

    for m in q16_hypot_ir::mutants(ir) {
        let l = lift_fn(&m.ir, &m.sym);
        let c = l.checked().expect("mutant checked");
        let differs = match m.fn_name {
            "q16::add" => [(ONE, ONE), (i32::MAX, 1)].iter().any(|&(a, b)| {
                let got = run_scalar(&l, &c, None, &[a as u32, b as u32]);
                let want = q16::add(a, b);
                match (got[0], want) {
                    (0, Ok(v)) => got[2] as i32 != v,
                    (1, Err(_)) => false,
                    _ => true,
                }
            }),
            "q16::sub" => [(2 * ONE, ONE)].iter().any(|&(a, b)| {
                decode_result(&run_scalar(&l, &c, None, &[a as u32, b as u32])) != q16::sub(a, b)
            }),
            "q16::narrow" => [
                i128::from(i32::MIN) - 1,
                i128::from(i32::MIN),
                i128::from(i32::MAX),
                i128::from(i32::MAX) + 1,
            ]
            .iter()
            .any(|&v| decode_result(&run_scalar(&l, &c, None, &words_i128(v))) != q16::narrow(v)),
            "q16::mul" => [(ONE, ONE), (1, 32_768), (-3, 32_768)]
                .iter()
                .any(|&(a, b)| {
                    decode_result(&run_scalar(&l, &c, None, &[a as u32, b as u32]))
                        != q16::mul(a, b)
                }),
            "cordic::hypot" => [(i32::MIN, 0), (i32::MAX, 0), (3 * ONE, 4 * ONE)]
                .iter()
                .any(|&(x, y)| {
                    decode_result(&run_scalar(&l, &c, None, &[x as u32, y as u32]))
                        != cordic::hypot(x, y)
                }),
            other => panic!("unexpected mutant target {other}"),
        };
        assert!(differs, "mutant `{}` must disagree with native", m.what);
    }
}
