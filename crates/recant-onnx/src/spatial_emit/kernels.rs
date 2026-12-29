//! Word arithmetic shared by both spatial pipelines.

use super::circuit::Island;
use std::fmt::Write;

/// Emit the same threshold function as the single-core ROM search.
/// Counting crossed steps embeds every threshold as a literal. Flipping
/// the sign bit turns the signed ordering into unsigned ordering.
impl Island {
    pub fn quantizer(&mut self, name: &str, table: &[i32]) {
        let mut body = String::from("q -= 128\n");
        for group in table.chunk_by(|a, b| a == b) {
            let key = group[0] as u32 ^ 0x8000_0000;
            let _ = write!(body, "q += ((acc ^ 0x80000000) >= {key}) as u32");
            if group.len() > 1 {
                let _ = write!(body, " * {}", group.len());
            }
            body.push('\n');
        }
        self.function(name, &body);
    }

    pub fn arithmetic(&mut self) {
        self.scalar("acc");
        self.scalar("q");
    }
}

pub(crate) fn tap(body: &mut String, dst: &str, x: &str, weight: i32) {
    if weight != 0 {
        let op = if weight < 0 { "-=" } else { "+=" };
        match weight.unsigned_abs() {
            1 => {
                let _ = writeln!(body, "{dst} {op} {x}");
            }
            magnitude if magnitude.is_power_of_two() => {
                let _ = writeln!(body, "{dst} {op} {x} << {}", magnitude.trailing_zeros());
            }
            magnitude => {
                let _ = writeln!(body, "{dst} {op} {x} * {magnitude}");
            }
        }
    }
}

/// First maximum wins. Comparing sign-flipped words also handles exact
/// i32 logits whose difference would overflow.
pub(crate) fn winner(values: &[String], i: usize) -> String {
    values
        .iter()
        .enumerate()
        .filter(|(j, _)| *j != i)
        .map(|(j, other)| {
            let op = if j < i { ">" } else { ">=" };
            format!("(({} ^ 0x80000000) {op} ({other} ^ 0x80000000))", values[i])
        })
        .collect::<Vec<_>>()
        .join(" && ")
}

/// The wrapped positive overflow lands in the lowest delta bytes,
/// and negative overflow lands in the highest -delta bytes. Those ranges
/// identify each inverse branch without keeping a carry bit.
pub(super) fn couple(body: &mut String, dst: &str, delta: &str) {
    let x = format!("({dst} as i32)");
    let d = format!("({delta} as i32)");
    let _ = writeln!(body, "{dst} += {delta}");
    let _ = writeln!(
        body,
        "if {x} >$ 127 {{ {dst} -= 256 }} fi ({d} >$ 0) && ({x} <$ ({d} - 128))"
    );
    let _ = writeln!(
        body,
        "if {x} <$ -128 {{ {dst} += 256 }} fi ({d} <$ 0) && ({x} >$ (127 + {d}))"
    );
}

#[test]
fn signed_taps_match_exact_linear_in_both_directions() {
    use crate::emit::ProcWriter;
    use crate::emit_conv::write_folded_tap;
    use crate::linear::{LinearLayer, LinearRequant, emit_layers, eval_layer};
    use crate::spatial_map::Arch;
    use recant_backend::exec::Outcome;
    use recant_emu::machine::Dir;
    use recant_mir::ir::{BinOp, Expr, Instr, MemOp, ShiftOp};
    use recant_mir::{cost, lower, wf};

    let int8_weights = vec![-128, -64, -4, -3, -2, -1, 0, 1, 2, 3, 4, 64, 127];
    let extreme_weights = [-(1i32 << 30), 1i32 << 30, i32::MIN];
    let all_weights: Vec<i32> = int8_weights
        .iter()
        .copied()
        .chain(extreme_weights)
        .collect();
    let layer = LinearLayer {
        w: int8_weights.clone(),
        k: 1,
        n: int8_weights.len(),
        tokens: 1,
        bias: vec![0; int8_weights.len()],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    let dense = emit_layers(std::slice::from_ref(&layer), false).unwrap();

    let folded_extreme_src = {
        let mut src = String::from("x y0 y1 y2 acc t\n");
        for (idx, &w) in extreme_weights.iter().enumerate() {
            let mut mpw = ProcWriter::start(&mut src, format_args!("tap_{idx}"));
            write_folded_tap(&mut mpw, "x", idx, w as u32);
            mpw.finish();
        }
        let mut main = ProcWriter::start(&mut src, format_args!("main"));
        for idx in 0..extreme_weights.len() {
            main.stmt(format_args!("call tap_{idx}"));
            main.stmt(format_args!("y{idx} += acc"));
            main.stmt(format_args!("uncall tap_{idx}"));
        }
        main.finish();
        src
    };

    let mut island = Island::default();
    island.scalar("x");
    let mut body = String::new();
    for (dst, &w) in island
        .tensor("y", all_weights.len())
        .iter()
        .zip(&all_weights)
    {
        tap(&mut body, dst, "x", w);
    }
    island.function("project", &body);
    let mut spatial = String::from("edition \"2028\"\n");
    island.render(&mut spatial, "Linear", Arch::TwoLal);
    spatial.push_str("fn main() { cant Linear::project() }\n");

    let lower_checked = |src: &str| {
        let m = lower::lower(&recant_syntax::parse_checked(src).unwrap()).unwrap();
        let erased = cost::class("erased_bits").unwrap();
        assert_eq!(cost::infer(&m).main.unwrap().0[erased], 0);
        m
    };
    let dense_m = lower_checked(&dense.source);
    let extreme_m = lower_checked(&folded_extreme_src);
    let spatial_m = lower_checked(&spatial);

    let non_pow2 = |w: i32| w != 0 && !w.unsigned_abs().is_power_of_two();
    let expected_dense_muls = int8_weights.iter().filter(|&&w| non_pow2(w)).count();
    let dense_muls: usize = dense_m
        .procs
        .iter()
        .filter(|p| p.name.starts_with("mac0_0_"))
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .filter(|i| matches!(i, Instr::Update { e, .. } if e.any_bin(|op| op == BinOp::Mul)))
        .count();
    assert_eq!(dense_muls, expected_dense_muls);
    for (idx, &w) in extreme_weights.iter().enumerate() {
        let proc = extreme_m
            .procs
            .iter()
            .find(|p| p.name == format!("tap_{idx}"))
            .unwrap();
        let k = w.unsigned_abs().trailing_zeros();
        assert_eq!(proc.blocks[0].body.len(), 1);
        assert!(matches!(
            &proc.blocks[0].body[0],
            Instr::Update { e: Expr::Shift(ShiftOp::Left, inner, sh), .. }
            if matches!(&**inner, Expr::Val(_)) && *sh == k
        ));
        assert!(
            !proc.blocks[0]
                .body
                .iter()
                .any(|i| matches!(i, Instr::Mem { op: MemOp::Xor, .. }))
        );
    }
    let proj = spatial_m
        .procs
        .iter()
        .find(|p| p.name == "Linear::project")
        .unwrap();
    let spatial_muls = proj.blocks[0]
        .body
        .iter()
        .filter(|i| matches!(i, Instr::Update { e, .. } if e.any_bin(|op| op == BinOp::Mul)))
        .count();
    let spatial_shifts = proj.blocks[0]
        .body
        .iter()
        .filter(|i| {
            matches!(
                i,
                Instr::Update {
                    e: Expr::Shift(ShiftOp::Left, _, _),
                    ..
                }
            )
        })
        .count();
    assert_eq!(spatial_muls, expected_dense_muls);
    assert_eq!(
        spatial_shifts,
        all_weights
            .iter()
            .filter(|&&w| w.unsigned_abs() > 1 && w.unsigned_abs().is_power_of_two())
            .count()
    );

    let compile = |m: &recant_mir::ir::Module, words| {
        recant_backend::compile_mem(&wf::check(m).unwrap(), words).unwrap()
    };
    let linear = compile(&dense_m, dense.rom.words.len() as u32);
    let extreme = compile(&extreme_m, 0);
    let taps = compile(&spatial_m, 0);
    for x in (-128..=127).chain([i32::MIN, i32::MIN + 1, i32::MAX]) {
        assert_eq!((x as u32).wrapping_mul(i32::MIN as u32), (x as u32) << 31);
        assert_eq!(((x as u32) << 31).wrapping_neg(), (x as u32) << 31);
        let y = eval_layer(&layer, &[x]);
        let products = layer
            .w
            .iter()
            .map(|w| w.wrapping_mul(x))
            .collect::<Vec<_>>();
        assert_eq!(y, products);
        let start = dense.layout.store(&[x], &dense.rom);
        let mut end = start.clone();
        for (slot, &v) in end[dense.layout.output.clone()].iter_mut().zip(&y) {
            *slot = v as u32;
        }
        let ex_before = vec![x as u32, 0, 0, 0, 0, 0];
        let mut ex_after = vec![x as u32];
        ex_after.extend(extreme_weights.iter().map(|w| w.wrapping_mul(x) as u32));
        ex_after.extend([0, 0]);
        let mut initial = vec![0; all_weights.len() + 1];
        initial[0] = x as u32;
        let mut expected = vec![x as u32];
        expected.extend(all_weights.iter().map(|w| w.wrapping_mul(x) as u32));
        for (code, before, after) in [
            (&linear, start, end),
            (&extreme, ex_before, ex_after),
            (&taps, initial, expected),
        ] {
            let run = |words: &[u32], dir| match code.run(code.load(words, dir), 100_000) {
                Outcome::Done(v) => v,
                other => panic!("{other:?}"),
            };
            let forward = run(&before, Dir::Forward);
            assert_eq!(forward, after, "x = {x}");
            assert_eq!(run(&forward, Dir::Backward), before);
        }
    }
}
