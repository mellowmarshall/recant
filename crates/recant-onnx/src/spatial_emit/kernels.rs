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
    use crate::linear::{LinearLayer, LinearRequant, emit_layers, eval_layer};
    use crate::spatial_map::Arch;
    use recant_backend::exec::Outcome;
    use recant_emu::machine::Dir;
    use recant_mir::{lower, wf};

    let layer = LinearLayer {
        w: vec![-128, -2, -1, 0, 1, 2, 127],
        k: 1,
        n: 7,
        tokens: 1,
        bias: vec![0; 7],
        za: 0,
        zw: 0,
        zy: 0,
        requant: LinearRequant::Exact,
    };
    let dense = emit_layers(std::slice::from_ref(&layer), false).unwrap();
    let mut island = Island::default();
    island.scalar("x");
    let mut body = String::new();
    for (dst, w) in island
        .tensor("y", layer.n + 1)
        .iter()
        .zip(layer.w.iter().copied().chain([i32::MIN]))
    {
        tap(&mut body, dst, "x", w);
    }
    island.function("project", &body);
    let mut spatial = String::from("edition \"2028\"\n");
    island.render(&mut spatial, "Linear", Arch::TwoLal);
    spatial.push_str("fn main() { cant Linear::project() }\n");
    let compile = |src: &str, words| {
        let m = lower::lower(&recant_syntax::parse_checked(src).unwrap()).unwrap();
        recant_backend::compile_mem(&wf::check(&m).unwrap(), words).unwrap()
    };
    let linear = compile(&dense.source, dense.rom.words.len() as u32);
    let taps = compile(&spatial, 0);
    for x in (-128..=127).chain([i32::MIN, i32::MIN + 1, i32::MAX]) {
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
        let mut initial = vec![0; layer.n + 2];
        initial[0] = x as u32;
        let mut expected = vec![x as u32];
        expected.extend(y.iter().map(|&v| v as u32));
        expected.push(i32::MIN.wrapping_mul(x) as u32);
        for (code, before, after) in [(&linear, start, end), (&taps, initial, expected)] {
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
