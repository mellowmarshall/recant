use crate::stdlib::{IIR_VARS, Kernel, Q16_CORNERS, RFC_KEY_COUNTER_NONCE, chacha_start};
use crate::support::example;
use recant_ast::corebend::{Exec, exec_all};
use recant_ast::runs::Outcome;

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn stdlib_kernels_hold_on_core_bend_forward_and_backward() {
    let mut execs = Vec::new();
    let mut add = |k: &Kernel, start: Vec<u32>| {
        let src = example(&format!("scoped/{}", k.file));
        let t =
            recant_ast::lower::lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers");
        let want = k.both_ways(&start);
        execs.push((
            k.file,
            want,
            Exec {
                procs: t.procs,
                prog: t.prog,
                inverse: false,
                and_back: true,
                fuel: k.fuel,
                budget: k.budget,
                start,
                vars: t.vars,
            },
        ));
    };
    let q16k = Kernel::new("q16_sat.rc", 0, 4, 0);
    for (i, &a) in Q16_CORNERS.iter().enumerate() {
        let b = Q16_CORNERS[(i * 7 + 3) % Q16_CORNERS.len()];
        add(&q16k, vec![a as u32, b as u32, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    let cha = Kernel::new("chacha20_block.rc", 0, 4, 9);
    let (key, counter, nonce) = RFC_KEY_COUNTER_NONCE;
    add(&cha, chacha_start(&key, counter, &nonce));
    let iirk = Kernel::new("iir_biquad_q14.rc", 12, 5, 3);
    for (c, x) in [
        (
            [0x2000, 0x4000, 0x2000, -29_491, 0x199A],
            [1000, 2000, -1000, 0],
        ),
        (
            [i16::MAX, i16::MAX, i16::MAX, i16::MIN, i16::MIN],
            [i16::MAX, i16::MAX, i16::MIN, i16::MIN],
        ),
        ([i16::MIN; 5], [i16::MIN; 4]),
    ] {
        let mut s: Vec<u32> = c.map(|v: i16| i32::from(v) as u32).to_vec();
        s.resize(IIR_VARS + 2, 0);
        s.extend(x.map(|v| i32::from(v) as u32));
        s.resize(IIR_VARS + 12, 0);
        add(&iirk, s);
    }
    let bit = Kernel::new("bitonic8.rc", 0, 4, 0);
    for n in 0..256u32 {
        let mut s: Vec<u32> = (0..8).map(|i| n >> i & 1).collect();
        s.push(0);
        add(&bit, s);
    }
    add(&bit, vec![7, 0xFFFF_FFFF, 3, 0x8000_0000, 0, 9, 1, 2, 0]);
    let root = crate::support::examples_dir().join("../../..");
    let core = std::fs::read_to_string(root.join("spec/core/core.bend")).expect("core.bend");
    let runs: Vec<Exec> = execs.iter().map(|(_, _, x)| x.clone()).collect();
    let got = exec_all(&core, &runs, "recant-cli-stdlib-bend").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got.len(), execs.len());
    for ((file, want, x), got) in execs.iter().zip(&got) {
        let name = format!("{file} {:x?}", x.start);
        assert_eq!(
            got[0],
            Outcome::Ok(want.clone()),
            "{name}: core.bend forward"
        );
        assert_eq!(
            got[1],
            Outcome::Ok(x.start.clone()),
            "{name}: core.bend inverse"
        );
    }
}
