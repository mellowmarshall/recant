//! Production `recant_workloads::sha256::compress` (#1173) lifted via the
//! fixed-array constant walk (`recant_lift::fixed`) on RV32IM LLVM IR at
//! `opt-level=2` (whole crate `debuginfo=0` and standalone `debuginfo=2`).
//! Verifies forward and backward R-MIR and PISA-T execution bit-exact against
//! native `recant_workloads::sha256::compress` across official FIPS 180-4 and
//! boundary vectors, clean ancilla recovery, zero `Burn`, near-miss refusals
//! by name, and semantic IR mutant detection.

use crate::sha256_ir;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::sha256;

const H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const TWO_BLOCK_MSG: &[u8] = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";

fn opt2_ir() -> &'static str {
    sha256_ir::whole_opt2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    sha256_ir::standalone_opt2_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lift_compress(ir: &str) -> Lifted {
    let sym = sha256_ir::compress(ir);
    recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("sha256::compress: {e}"))
}

fn hex(h: &[u32; 8]) -> String {
    h.iter().map(|w| format!("{w:08x}")).collect()
}

/// Run lifted `sha256::compress` on `(h, block)` forward and backward on R-MIR
/// and (when `compiled` is `Some`) on compiled PISA-T, checking ancilla
/// recovery, untouched `block` memory, and agreement between both engines.
fn run_block(
    l: &Lifted,
    checked: &Checked,
    compiled: Option<&Compiled>,
    h: &[u32; 8],
    block: &[u8; 64],
) -> [u32; 8] {
    let w = l.memory.as_ref().expect("wrapped data memory");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32, u32)> = arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    assert_eq!(named, [("h", 32, 32), ("block", 64, 32)]);
    assert!(w.memory.tables().is_empty(), "K folded to immediates");
    let mut mem = vec![0u32; w.msize() as usize];
    mem[..8].copy_from_slice(h);
    let b = arrays[1].base as usize;
    for (k, word) in block.chunks(4).enumerate() {
        mem[b + k] = u32::from_le_bytes(word.try_into().expect("4 bytes"));
    }
    let vars = w.module.vars.len();
    let mut start = w.store(l, &[]);
    start.extend_from_slice(&mem);
    let fuel = l.fuel();
    let end = run(checked, Dir::Forward, fuel, 64, &start).expect("R-MIR forward");
    assert_eq!(
        run(checked, Dir::Backward, fuel, 64, &end),
        Ok(start.clone()),
        "R-MIR backward restores exact start state"
    );
    assert_eq!(end[..8], *h, "input `h` kept in input slots");
    assert_eq!(
        end[8..24],
        mem[b..b + 16],
        "input `block` kept in input slots"
    );
    assert!(
        end[24..vars].iter().all(|&v| v == 0),
        "clean ancilla recovery across {} ancillas",
        vars - 24
    );
    assert_eq!(end[vars + 8..], start[vars + 8..], "only `h` changes");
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
    end[vars..vars + 8].try_into().expect("8 words")
}

fn digest(
    l: &Lifted,
    checked: &Checked,
    compiled: Option<&Compiled>,
    msg: &[u8],
    check_native: bool,
) -> String {
    let (mut h, mut want) = (H0, H0);
    for block in sha256::pad(msg) {
        h = run_block(l, checked, compiled, &h, &block);
        if check_native {
            sha256::compress(&mut want, &block);
            assert_eq!(h, want, "block parity for {msg:?}");
        }
    }
    hex(&h)
}

#[test]
fn sha256_compress_fixed_walk_lifts_and_runs_fips_180_4_on_both_engines() {
    let ir = opt2_ir();
    let sym = sha256_ir::compress(ir);
    let walked = recant_lift::fixed::walked(ir, &sym)
        .expect("fixed walk succeeds")
        .expect("fixed walk takes opt2 sha256::compress");
    let body = &walked[1..];
    assert_eq!(
        body.iter().filter(|l| l.ends_with(':')).count(),
        1,
        "single basic block"
    );
    for banned in ["alloca", " = phi ", "@llvm.memset", "@anon."] {
        assert!(
            !body.iter().any(|l| l.contains(banned)),
            "leftover {banned}"
        );
    }
    assert_eq!(
        body.iter()
            .filter(|l| l.contains("@llvm.bswap.i32"))
            .count(),
        16
    );
    assert_eq!(
        body.iter().filter(|l| l.contains("@llvm.fshl.i32")).count(),
        48 * 4 + 64 * 6
    );

    // Also verify debuginfo=2 lifts cleanly to the same shape.
    let ir_dbg = dbg2_ir();
    let sym_dbg = sha256_ir::compress(ir_dbg);
    let walked_dbg = recant_lift::fixed::walked(ir_dbg, &sym_dbg)
        .expect("dbg2 fixed walk succeeds")
        .expect("dbg2 fixed walk takes opt2 sha256::compress");
    assert_eq!(walked_dbg.len(), walked.len(), "dbg0 and dbg2 line count");
    let l = lift_compress(ir);
    let l_dbg = lift_compress(ir_dbg);
    assert_eq!(l_dbg.stats.llvm_instructions, l.stats.llvm_instructions);

    let w = l.memory.as_ref().expect("wrapped data memory");
    for m in [&l.module, &w.module] {
        assert!(!format!("{m:?}").contains("Burn"), "zero Burn");
    }
    let checked = recant_mir::wf::check(&w.module).expect("checked");
    let compiled = recant_backend::compile_mem(&checked, w.msize()).expect("PISA-T compiles");

    // Official FIPS 180-4 vectors: "", "abc" (B.1), two-block (B.2)
    assert_eq!(
        digest(&l, &checked, Some(&compiled), b"", true),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        digest(&l, &checked, Some(&compiled), b"abc", true),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        digest(&l, &checked, Some(&compiled), TWO_BLOCK_MSG, true),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );

    // Boundary (h, block) vectors: all-zero and all-ones
    for (h_in, blk) in [([0u32; 8], [0u8; 64]), ([u32::MAX; 8], [0xffu8; 64])] {
        let mut want = h_in;
        sha256::compress(&mut want, &blk);
        assert_eq!(run_block(&l, &checked, Some(&compiled), &h_in, &blk), want);
    }
}

#[test]
fn sha256_compress_fixed_near_misses_and_mutants() {
    let ir = opt2_ir();
    for m in sha256_ir::near_misses(ir) {
        let e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(e.contains(&m.names), "{}: {e}", m.what);
    }
    let abc_want = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let two_round = lift_compress(&sha256_ir::cut_rounds(ir, 2));
    let w2 = two_round.memory.as_ref().expect("wrapped data memory");
    let checked2 = recant_mir::wf::check(&w2.module).expect("checked");
    assert_ne!(
        digest(&two_round, &checked2, None, b"abc", false),
        abc_want,
        "2-round cut disagrees with 64-round FIPS 180-4"
    );
    for (what, m) in sha256_ir::mutants(ir) {
        let l = lift_compress(&m);
        let w = l.memory.as_ref().expect("wrapped data memory");
        let checked = recant_mir::wf::check(&w.module).expect("checked");
        assert_ne!(
            digest(&l, &checked, None, b"abc", false),
            abc_want,
            "{what}"
        );
    }
}
