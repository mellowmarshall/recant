//! `aes128::inv_sbox` (#987) on its real program: the RV32IM IR of the
//! whole `recant-workloads` library, where the inverse S-box is the
//! inverse affine map then `ginv` (FIPS-197 §5.3.2), the same loop shape
//! as `sbox`. The lifted program runs forward and backward on R-MIR and
//! PISA-T bit-exact against the native function on all 256 bytes, and
//! composed with the lifted `sbox` it is the identity both ways. The IR
//! mutants with affine constant `4` and with rotation `2` in place of `3`
//! lift to programs the 256-byte sweep catches.

use crate::key_gen_ir;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::aes128;

/// The affine constant of the inverse map, as the IR writes it.
const AFFINE: &str = "= xor i8 %_3, 5";
/// The rotation by 3 of the inverse map, as the IR writes it.
const ROTL3: &str = "@llvm.fshl.i8(i8 %a, i8 %a, i8 3)";

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn sym(ir: &str, func: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "aes128", func)
}

/// The lifted byte function `l` on all 256 bytes, each run forward and
/// backward on R-MIR and PISA-T (each backward run giving back the
/// start, each PISA-T end the R-MIR one): the 256 results and the
/// least and most forward R-MIR activation steps and PISA-T
/// instructions, as recant-meter counts them.
fn sweep(l: &Lifted) -> (Vec<u8>, [(u64, u64); 2]) {
    assert!(l.memory.is_none(), "no data memory");
    assert_eq!((l.inputs.as_slice(), l.outputs.len()), (&[8][..], 1));
    let c = l.checked().expect("checked");
    let p = recant_backend::compile(&c).expect("compiles");
    let xs: Vec<u32> = (0..=255u32).collect();
    let results = recant_meter::par::each(&xs, |&x| {
        let start = l.store(&[x]);
        let (end, w) = recant_meter::measure(|| run(&c, Dir::Forward, FUEL, 64, &start));
        let end = end.expect("runs forward");
        assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
        let r = w.get(recant_meter::Unit::Interp);
        let mut e = 0;
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            let (o, w) = recant_meter::measure(|| p.run(p.load(from, dir), 20_000_000));
            match o {
                Outcome::Done(m) => assert_eq!(m, to, "PISA-T {dir:?} on {x:#04x}"),
                o => panic!("PISA-T {dir:?} on {x:#04x}: {o:?}"),
            }
            if dir == EmuDir::Forward {
                e = w.get(recant_meter::Unit::Emu);
            }
        }
        (u8::try_from(end[l.outputs[0]]).expect("a byte"), r, e)
    });
    let (mut out, mut rmir, mut pisa) = (Vec::with_capacity(256), (u64::MAX, 0), (u64::MAX, 0));
    for (b, r, e) in results {
        out.push(b);
        rmir = (rmir.0.min(r), rmir.1.max(r));
        pisa = (pisa.0.min(e), pisa.1.max(e));
    }
    (out, [(rmir.0, pisa.0), (rmir.1, pisa.1)])
}

#[test]
fn inv_sbox_lifts_and_matches_native_on_all_256_bytes() {
    let ir = ir();
    let body = key_gen_ir::body(ir, &sym(ir, "inv_sbox"));
    for needle in [AFFINE, ROTL3] {
        assert_eq!(body.matches(needle).count(), 1, "{needle}");
    }
    let inv = recant_lift::lift(ir, &sym(ir, "inv_sbox"))
        .unwrap_or_else(|e| panic!("aes128::inv_sbox: {e}"));
    let fwd =
        recant_lift::lift(ir, &sym(ir, "sbox")).unwrap_or_else(|e| panic!("aes128::sbox: {e}"));
    let (got, steps) = sweep(&inv);
    let (s, _) = sweep(&fwd);
    for x in 0..=255u8 {
        let i = usize::from(x);
        assert_eq!(got[i], aes128::inv_sbox(x), "{x:#04x}");
        assert_eq!(s[i], aes128::sbox(x), "{x:#04x}");
        assert_eq!(got[usize::from(s[i])], x, "inv_sbox(sbox({x:#04x}))");
        assert_eq!(s[usize::from(got[i])], x, "sbox(inv_sbox({x:#04x}))");
    }
    for (a, want) in [(0x63, 0x00), (0x00, 0x52), (0x16, 0xff), (0xca, 0x10)] {
        assert_eq!(got[a], want, "FIPS-197 Figure 14 at {a:#04x}");
    }
    println!(
        "aes128::inv_sbox: R-MIR {}..{} steps, PISA-T {}..{} steps",
        steps[0].0, steps[1].0, steps[0].1, steps[1].1
    );
}

#[test]
fn inv_sbox_mutants_lift_to_programs_the_256_byte_sweep_catches() {
    let ir = ir();
    let inv = sym(ir, "inv_sbox");
    for (what, needle, to) in [
        ("affine constant 4", AFFINE, "= xor i8 %_3, 4"),
        ("rotation 2", ROTL3, "@llvm.fshl.i8(i8 %a, i8 %a, i8 2)"),
    ] {
        let mutant = key_gen_ir::edit(ir, &inv, needle, |l| l.replacen(needle, to, 1));
        let l = recant_lift::lift(&mutant, &inv).expect("the mutant lifts");
        let (got, _) = sweep(&l);
        let wrong = (0..=255u8)
            .filter(|&x| got[usize::from(x)] != aes128::inv_sbox(x))
            .count();
        println!("aes128::inv_sbox {what}: {wrong} of 256 bytes wrong");
        assert!(wrong > 0, "{what} is caught");
    }
}
