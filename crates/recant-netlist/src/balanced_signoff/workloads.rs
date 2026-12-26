//! Real workload stores. The FFT time-shares one scalar butterfly lane.
//! Its three example runs supply all 144 real and imaginary outputs across
//! the three stages, including the two saturation cases.

use crate::adiabatic::{AdiabaticFamily, AdiabaticNetlist};
use crate::adiabatic_lower::{lower_kernel, lower_module, lower_netlist};
use crate::kernels::{ADDER, BUTTERFLY_J, checked, interpret};
use crate::netlist::generate;
use recant_ast::runs::{Outcome, runs};
use recant_mir::ir::{Dir, Module};

pub(super) struct Workload {
    pub net: AdiabaticNetlist,
    pub inputs: Vec<Vec<u32>>,
    pub expected: Vec<Vec<u32>>,
}

fn parse(source: &str) -> Result<Module, String> {
    let program = recant_syntax::parse_checked(source).map_err(|e| format!("{e:?}"))?;
    recant_mir::lower::lower(&program).map_err(|e| format!("{e:?}"))
}

pub(super) fn lower(name: &str, family: AdiabaticFamily) -> Result<Workload, String> {
    let (module, net, inputs) = match name {
        "fft8_q15" => return fft(family),
        "fir" => {
            let m = parse(
                "a b c d y\nprocedure main\n y += a; y += b << 1; y += c + (c << 1); y += d << 2\n",
            )?;
            let net = lower_module(&m, 4, &[], family).map_err(|e| e.to_string())?;
            let mut inputs = vec![
                vec![0; 5],
                vec![15; 5],
                vec![1, 2, 3, 4, 0],
                vec![15, 14, 13, 12, 11],
            ];
            for tap in 0..4 {
                for value in 1..16 {
                    let mut input = vec![0; 5];
                    input[tap] = value;
                    inputs.push(input);
                }
            }
            (m, net, inputs)
        }
        "adder" | "complex_butterfly" => {
            let k = if name == "adder" { ADDER } else { BUTTERFLY_J };
            let (m, net) = lower_kernel(&k, family).map_err(|e| e.to_string())?;
            (m, net, (k.vectors)())
        }
        _ => return Err("unknown signoff workload".into()),
    };
    let reference = checked(&module)?;
    let mut expected = Vec::with_capacity(inputs.len());
    for input in &inputs {
        let mut output = interpret(&reference, Dir::Forward, input)?;
        if interpret(&reference, Dir::Backward, &output)? != *input {
            return Err(format!("{name} reference round trip failed"));
        }
        for word in &mut output {
            *word &= net.mask();
        }
        expected.push(output);
    }
    Ok(Workload {
        net,
        inputs,
        expected,
    })
}

const FFT: &str = include_str!("../../../../spec/lang/examples/scoped/fft8_q15.rc");

/// Route one butterfly component. Mode selects b ± c, the coefficient
/// (32767 or 23170), and the product sign. BK = K16 - BK modulo
/// 2^32 so flipping the sign also implements the bottom butterfly.
fn lane(b: [u32; 2], twiddle: usize, part: usize) -> (u32, u32, u32) {
    let [r, i] = b;
    match (twiddle, part) {
        (0, _) => (b[part], 0, 0),
        (1, 0) => (r, i, 2),
        (1, _) => (i, r, 3),
        (2, 0) => (i, 0, 0),
        (2, _) => (r, 0, 4),
        (3, 0) => (i, r, 3),
        _ => (i, r, 6),
    }
}

/// Lower the Q15 constants to shifts and adds. A Boolean times a word is
/// the word masked by its negation. The destination starts clear, so XOR
/// writes the same word as addition and gives a directly invertible output.
fn fft_lane() -> Result<Module, String> {
    let between = |left: &str, right: &str| {
        FFT.split_once(left)
            .and_then(|(_, tail)| tail.split_once(right))
            .map(|(body, _)| body)
            .ok_or("missing FFT procedure")
    };
    let constants = between("const BK", "const W0_RE")?;
    let procedures = between("procedure emit", "procedure bottom")?
        .replace("y +=", "y ^=")
        .replace("(h < LO) * (LO - h)", "((0 - (h < LO)) & (LO - h))")
        .replace("(HI < h) * (HI - h)", "((0 - (HI < h)) & (HI - h))");
    let v = "b + (c ^ (0 - (mode & 1))) + (mode & 1)";
    let even = "((v << 15) - v)";
    let odd = "(((v << 14) + (v << 12)) + ((v << 11) + (v << 9)) + ((v << 7) + (v << 1)))";
    let mask = "(0 - ((mode >> 1) & 1))";
    let product = format!("({even} & ({mask} ^ 0xFFFFFFFF)) | ({odd} & {mask})");
    let u = "BK + (p ^ (0 - ((mode >> 2) & 1))) + ((mode >> 2) & 1)";
    parse(&format!(
        "const BK{constants}
x0r b c mode p0r
procedure emit{procedures}
procedure main
  local v = {v} do
    local p = {product} do
      local u = {u} do
        call top(x0r, u, p0r)
      delocal u = {u}
    delocal p = {product}
  delocal v = {v}
"
    ))
}

/// The full program retains every intermediate store. Route each word
/// from this independent trace, checking all lane results against it in
/// the differential bench. No faulty early result can hide a later error.
fn fft(family: AdiabaticFamily) -> Result<Workload, String> {
    let full = parse(FFT)?;
    let reference = checked(&full)?;
    let module = fft_lane()?;
    let zero: Vec<_> = (5..module.vars.len()).collect();
    let graph = generate(&module, 32, &zero)?;
    let net = lower_netlist(&graph, family, "fft8_q15").map_err(|e| e.to_string())?;
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    for run in runs(FFT)? {
        let Outcome::Ok(expected) = run.want else {
            return Err("missing FFT reference".into());
        };
        if interpret(&reference, Dir::Forward, &run.start)? != expected
            || interpret(&reference, Dir::Backward, &expected)? != run.start
        {
            return Err("FFT reference round trip failed".into());
        }
        let store = &expected;
        for stage in 0..3 {
            let stride = 1 << stage;
            for output in 0..8usize {
                let index = |i: usize| {
                    if stage == 0 {
                        i.reverse_bits() >> (usize::BITS - 3)
                    } else {
                        i
                    }
                };
                let a = 16 * stage + 2 * index(output & !stride);
                let b = 16 * stage + 2 * index(output | stride);
                let twiddle = (output % stride) * 4 / stride;
                for part in 0..2 {
                    let (x, y, mode) = lane([store[b], store[b + 1]], twiddle, part);
                    let bottom = u32::from(output & stride != 0) << 2;
                    let mut input = vec![0; module.vars.len()];
                    input[..4].copy_from_slice(&[store[a + part], x, y, mode ^ bottom]);
                    let mut result = input.clone();
                    result[4] = store[16 * (stage + 1) + 2 * output + part];
                    inputs.push(input);
                    outputs.push(result);
                }
            }
        }
    }
    Ok(Workload {
        net,
        inputs,
        expected: outputs,
    })
}
