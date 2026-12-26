#![doc = "End-to-end R-MIR forward and reverse zero-burn execution tests for Edition 2027 SIMD, fixed-point, and law/proof."]

use recant_mir::interp::run;
use recant_mir::ir::{Dir, FlagOp, Instr};

fn compile_zero_burn(src: &str) -> recant_mir::ir::Module {
    let program = recant_syntax::parse_checked(src).unwrap_or_else(|ds| panic!("{src}\n{ds:?}"));
    let mir = recant_mir::lower::lower(&program).unwrap_or_else(|e| panic!("lower: {e:?}"));
    for proc in &mir.procs {
        for block in &proc.blocks {
            for instr in &block.body {
                assert!(
                    !matches!(
                        instr,
                        Instr::Flag {
                            op: FlagOp::Burn | FlagOp::Unburn,
                            ..
                        }
                    ),
                    "unexpected burn instruction in {}: {instr:?}",
                    proc.name
                );
            }
        }
    }
    recant_mir::wf::check(&mir).unwrap_or_else(|e| panic!("wf: {e:?}"));
    mir
}

fn round_shift_ref(v: i128, s: u32) -> i128 {
    if s == 0 {
        v
    } else {
        (v >> s) + ((v >> (s - 1)) & 1)
    }
}

fn q16_mul_ref(a: i32, b: i32) -> i32 {
    round_shift_ref(i128::from(a) * i128::from(b), 16) as i32
}

fn q32_mul_ref(a: i64, b: i64) -> i64 {
    round_shift_ref(i128::from(a) * i128::from(b), 32) as i64
}

fn lcg_next(state: &mut u32) -> u32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *state
}

#[test]
fn fixed_q16_and_q32_lcg_vectors_match_workloads_lifting_exactly() {
    let src16 = r#"edition "2027"
left: q16
right: q16
gain: q16
fn main() {
  left += qmul(right, gain)
}
"#;
    let mod16 = compile_zero_burn(src16);
    let mut seed16 = 0x51A7_1616u32;
    for _ in 0..256 {
        let l = lcg_next(&mut seed16) as i32;
        let r = lcg_next(&mut seed16) as i32;
        let g = lcg_next(&mut seed16) as i32;
        let fwd = run_fwd_and_bwd(&mod16, &[l as u32, r as u32, g as u32], &[]);
        let want = l.wrapping_add(q16_mul_ref(r, g));
        assert_eq!(fwd[0] as i32, want, "q16 LCG mismatch for ({l}, {r}, {g})");
    }

    let src32 = r#"edition "2027"
left: q32
right: q32
gain: q32
fn main() {
  left += qmul(right, gain)
}
"#;
    let mod32 = compile_zero_burn(src32);
    let mut seed32 = 0x51A7_3232u32;
    for _ in 0..256 {
        let draw = |s: &mut u32| (i64::from(lcg_next(s)) << 32) | i64::from(lcg_next(s));
        let l = draw(&mut seed32);
        let r = draw(&mut seed32);
        let g = draw(&mut seed32);
        let vars = [
            l as u32,
            (l as u64 >> 32) as u32,
            r as u32,
            (r as u64 >> 32) as u32,
            g as u32,
            (g as u64 >> 32) as u32,
        ];
        let fwd = run_fwd_and_bwd(&mod32, &vars, &[]);
        let got = (u64::from(fwd[0]) | (u64::from(fwd[1]) << 32)) as i64;
        let want = l.wrapping_add(q32_mul_ref(r, g));
        assert_eq!(got, want, "q32 LCG mismatch for ({l}, {r}, {g})");
    }
}

fn run_fwd_and_bwd(module: &recant_mir::ir::Module, vars: &[u32], mem: &[u32]) -> Vec<u32> {
    let checked = recant_mir::wf::check(module).expect("wf");
    let mut store = vec![0u32; module.vars.len() + mem.len()];
    store[..vars.len()].copy_from_slice(vars);
    let mem_off = module.vars.len();
    store[mem_off..].copy_from_slice(mem);
    let fwd = run(&checked, Dir::Forward, 8192, 8192, &store).expect("forward run");
    let bwd = run(&checked, Dir::Backward, 8192, 8192, &fwd).expect("backward run");
    assert_eq!(
        bwd, store,
        "backward execution must exactly restore input state"
    );
    fwd
}

#[test]
fn simd_lane_ops_rotations_swaps_and_generics_exec_forward_and_reverse() {
    let src = r#"edition "2027"
v: simd<u32, 4>
w: simd<u32, 4>
b8: simd<u8, 8>
rot_k: u32
sw_i: u32
sw_j: u32

fn add_v<T, const N: usize>(dst: &mut simd<T, N>, rhs: &simd<T, N>) {
  dst += rhs
}

fn main() {
  cant add_v(&mut v, &w)
  v += splat(10)
  rotl_lanes(v, rot_k)
  swap_lanes(v, sw_i, sw_j)
  swap(v[0], v[3])
  b8 ^= splat(0x55)
  rotr_lanes(b8, 3)
}
"#;
    let module = compile_zero_burn(src);
    let mem_off = module.vars.len();
    for rot_k in 0u32..4 {
        for (sw_i, sw_j) in [(0, 2), (1, 1), (2, 3)] {
            let mem = [
                100, 200, 300, 400, 1, 2, 3, 4, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80,
            ];
            let fwd = run_fwd_and_bwd(&module, &[rot_k, sw_i, sw_j], &mem);
            let mut expect_v = [111u32, 212, 313, 414];
            expect_v.rotate_left(rot_k as usize);
            expect_v.swap(sw_i as usize, sw_j as usize);
            expect_v.swap(0, 3);
            assert_eq!(&fwd[mem_off..mem_off + 4], &expect_v);

            let mut expect_b8 = [0x45u32, 0x75, 0x65, 0x15, 0x05, 0x35, 0x25, 0xD5];
            expect_b8.rotate_right(3);
            assert_eq!(&fwd[mem_off + 8..mem_off + 16], &expect_b8);
        }
    }
}

#[test]
fn fixed_q16_qmul_and_casts_match_round_shift_exactly() {
    let src = r#"edition "2027"
dst: q16
x: q16
g: q16
wide: q32
back: q16

fn main() {
  dst += qmul(x, g)
  wide += x as q32
  back += wide as q16
}
"#;
    let checked = compile_zero_burn(src);
    let cases: &[(i32, i32, i32)] = &[
        (0, 65536, 32768),
        (100, 1, 32768),
        (100, -1, 32768),
        (100, -3, 32768),
        (0, -1, -32768),
        (12345, i32::MIN, 32768),
        (-54321, i32::MAX, -32768),
        (777, i32::MIN, i32::MIN),
        (-999, i32::MAX, i32::MAX),
        (0, 205_887, -131_072),
    ];
    for &(dst, x, g) in cases {
        let fwd = run_fwd_and_bwd(&checked, &[dst as u32, x as u32, g as u32, 0, 0, 0], &[]);
        let want_dst = dst.wrapping_add(q16_mul_ref(x, g));
        assert_eq!(
            fwd[0] as i32, want_dst,
            "q16 qmul mismatch for ({dst}, {x}, {g})"
        );
        let want_wide = i64::from(x) << 16;
        let got_wide = (u64::from(fwd[3]) | (u64::from(fwd[4]) << 32)) as i64;
        assert_eq!(got_wide, want_wide, "q16 -> q32 mismatch for {x}");
        assert_eq!(fwd[5] as i32, x, "q16 -> q32 -> q16 mismatch for {x}");
    }
}

#[test]
fn fixed_q32_qmul_and_tie_narrowing_match_round_shift_exactly() {
    let src = r#"edition "2027"
dst: q32
x: q32
g: q32
narrow: q16

fn main() {
  dst += qmul(x, g)
  narrow += x as q16
}
"#;
    let checked = compile_zero_burn(src);
    let half: i64 = 1i64 << 31;
    let cases: &[(i64, i64, i64)] = &[
        (0, 1i64 << 32, half),
        (42, 1, half),
        (42, -1, half),
        (42, -3, half),
        (0, 32768, 1i64 << 32),
        (0, -32768, 1i64 << 32),
        (0, -32769, 1i64 << 32),
        (123456789, i64::MIN, half),
        (-987654321, i64::MAX, -half),
        (7, i64::MIN, i64::MIN),
        (-7, i64::MAX, i64::MAX),
        (
            0x1234_5678_9ABC,
            -0x0001_2345_6789_ABCD,
            0x0000_0001_8000_0000,
        ),
    ];
    for &(dst, x, g) in cases {
        let vars = [
            dst as u32,
            (dst as u64 >> 32) as u32,
            x as u32,
            (x as u64 >> 32) as u32,
            g as u32,
            (g as u64 >> 32) as u32,
            0,
        ];
        let fwd = run_fwd_and_bwd(&checked, &vars, &[]);
        let got_dst = (u64::from(fwd[0]) | (u64::from(fwd[1]) << 32)) as i64;
        let want_dst = dst.wrapping_add(q32_mul_ref(x, g));
        assert_eq!(got_dst, want_dst, "q32 qmul mismatch for ({dst}, {x}, {g})");
        let want_narrow = round_shift_ref(i128::from(x), 16) as i32;
        assert_eq!(fwd[6] as i32, want_narrow, "q32 -> q16 mismatch for {x}");
    }
}

#[test]
fn law_and_proof_blocks_execute_forward_and_reverse_zero_burn() {
    let src = r#"edition "2027"
v: simd<u32, 4>
l: q16
r: q16
tag: u32

fn lift(a: &mut q16, b: &q16) {
  a += qmul(b, q16::from_raw(32768))
}

law simd_cycle(vec: &mut simd<u32, 4>) {
  rotl_lanes(vec, 1)
  rotl_lanes(vec, 3)
}

proof lift_inv for lift(a: &mut q16, b: &q16) {
  local snap: i32 = q16::to_raw(a) {
    cant lift(a, b)
    recant lift(a, b)
    assert q16::to_raw(a) == snap
  } delocal snap = q16::to_raw(a)
}

fn main() {
  cant simd_cycle(&mut v)
  cant lift_inv(&mut l, &r)
  tag += 1
}
"#;
    let module = compile_zero_burn(src);
    let mem_off = module.vars.len();
    let fwd = run_fwd_and_bwd(&module, &[65536, 196608, 0], &[10, 20, 30, 40]);
    assert_eq!(fwd[0], 65536);
    assert_eq!(fwd[1], 196608);
    assert_eq!(fwd[2], 1);
    assert_eq!(&fwd[mem_off..mem_off + 4], &[10, 20, 30, 40]);
}

#[test]
fn fixed_runtime_q32_from_raw_and_q16_from_int_i8_preserve_exact_sign() {
    let src = r#"edition "2027"
half_pos: q32
max_u32_pos: q32
half_neg: q32
neg_one: q32
one_pos: q32
in_i8: i8
out_q16: q16

fn main() {
  half_pos += q32::from_raw(2147483648)
  max_u32_pos += q32::from_raw(4294967295)
  half_neg += q32::from_raw(-2147483648)
  neg_one += q32::from_raw(-1)
  one_pos += q32::from_raw(4294967296)
  out_q16 += q16::from_int(in_i8)
}
"#;
    let module = compile_zero_burn(src);
    for &(raw_i8, want_q16) in &[
        (0x0000_00FFu32, (-1i32 << 16) as u32),
        (0x0000_0080u32, (-128i32 << 16) as u32),
        (0x0000_007Fu32, (127i32 << 16) as u32),
    ] {
        let mut vars = [0u32; 12];
        vars[10] = raw_i8;
        let fwd = run_fwd_and_bwd(&module, &vars, &[]);
        let rd64 = |idx: usize| u64::from(fwd[idx]) | (u64::from(fwd[idx + 1]) << 32);
        assert_eq!(
            rd64(0),
            0x0000_0000_8000_0000u64,
            "q32::from_raw(2147483648) must be +0.5"
        );
        assert_eq!(
            rd64(2),
            0x0000_0000_FFFF_FFFFu64,
            "q32::from_raw(4294967295) must stay positive"
        );
        assert_eq!(
            rd64(4),
            0xFFFF_FFFF_8000_0000u64,
            "q32::from_raw(-2147483648) must be -0.5"
        );
        assert_eq!(
            rd64(6),
            0xFFFF_FFFF_FFFF_FFFFu64,
            "q32::from_raw(-1) must be -1"
        );
        assert_eq!(
            rd64(8),
            0x0000_0001_0000_0000u64,
            "q32::from_raw(4294967296) must be +1.0"
        );
        assert_eq!(
            fwd[11], want_q16,
            "q16::from_int(i8={raw_i8:#x}) sign-extension mismatch"
        );
    }
}
