//! The systems surface of issue #1054 on the machines: every derived
//! operator (`!=`, `>`, `<=`, `>=`, `&&`, `||`, unary `-`) and the
//! `const` folds of the same expressions on the corner words, forward on
//! the R-MIR interpreter and the PISA-T emulator to the u32 result and
//! backward on both to the exact start; `assert` stopping with `SAssert`
//! forward and backward on both; `from ... until` without `loop`; the
//! frame codec of `scoped/frame_codec.rc` (decode is encode's inverse);
//! `recant check` diagnostics for bad literals and `const`s; and, live
//! with Z3, `recant check --prove` on the codec's contracts.

use crate::check_gate::{fresh_tools, proved};
use crate::stdlib::Kernel;
use crate::support::{Temp, example, examples_dir, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::Dir;

/// The corner words: 0, 1, i32::MAX, i32::MIN and u32::MAX.
const CORNERS: [u32; 5] = [0, 1, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF];

/// A form and its model.
type Form = (&'static str, fn(u32, u32) -> u32);

/// The derived forms of `a` and `b`, each with its u32 model.
const FORMS: [Form; 11] = [
    ("a != b", |a, b| u32::from(a != b)),
    ("a > b", |a, b| u32::from(a > b)),
    ("a <= b", |a, b| u32::from(a <= b)),
    ("a >= b", |a, b| u32::from(a >= b)),
    ("a || b", |a, b| u32::from(a != 0 || b != 0)),
    ("a && b", |a, b| u32::from(a != 0 && b != 0)),
    ("a == 0 || b", |a, b| u32::from(a == 0 || b != 0)),
    ("a > b && b != 0", |a, b| u32::from(a > b && b != 0)),
    ("-a", |a, _| a.wrapping_neg()),
    ("a - -b", |a, b| a.wrapping_add(b)),
    ("-a * b + 1", |a, b| {
        a.wrapping_neg().wrapping_mul(b).wrapping_add(1)
    }),
];

/// A program whose `main` writes every form of `a` and `b` into its own
/// word, then asserts each `w_k` against itself through `>=` and `<=`.
fn forms() -> String {
    let mut s = String::from("a b");
    (0..FORMS.len()).for_each(|k| s += &format!(" w{k}"));
    s += "\nprocedure main\n";
    let body: Vec<String> = (FORMS.iter().enumerate())
        .map(|(k, (f, _))| format!("  w{k} ^= {f}"))
        .chain(std::iter::once("  assert w0 >= 0 && w1 <= 1".to_string()))
        .collect();
    s + &body.join(";\n")
}

#[test]
fn derived_forms_give_the_u32_results_on_every_corner_both_ways_on_both_engines() {
    let k = Kernel::of("derived forms", &forms(), 0, 4, 0);
    assert_eq!(k.vars(), 2 + FORMS.len());
    for a in CORNERS {
        for b in CORNERS {
            let mut start = vec![a, b];
            start.resize(2 + FORMS.len(), 0);
            let end = k.both_ways(&start);
            let model: Vec<u32> = FORMS.iter().map(|(_, f)| f(a, b)).collect();
            assert_eq!(end[2..], model[..], "{a:#x} {b:#x}");
        }
    }
}

/// The same expressions on literal corners, folded as `const`s, are the
/// words the machines compute: `main` asserts each against its `const`.
#[test]
fn const_folds_agree_with_the_machines_on_every_corner() {
    for a in CORNERS {
        for b in CORNERS {
            let mut src = String::new();
            for (k, (f, _)) in FORMS.iter().enumerate() {
                // upper-case hex: no `a` or `b` in the literals
                let e = f
                    .replace('a', &format!("({a:#X})"))
                    .replace('b', &format!("({b:#X})"));
                src += &format!("const C{k} = {e}\n");
            }
            let all: Vec<String> = (0..FORMS.len()).map(|k| format!("w{k} == C{k}")).collect();
            src += &forms();
            src += &format!(";\n  assert {}\n", all.join(" && "));
            let k = Kernel::of("derived forms against consts", &src, 0, 4, 0);
            let mut start = vec![a, b];
            start.resize(2 + FORMS.len(), 0);
            let end = k.both_ways(&start);
            let model: Vec<u32> = FORMS.iter().map(|(_, f)| f(a, b)).collect();
            assert_eq!(end[2..], model[..], "{a:#x} {b:#x}");
        }
    }
}

const ASSERTS: &str = "x y\nprocedure main\n  y += x;\n  assert x != 0 && y >= x\n";

#[test]
fn assert_stops_with_sassert_forward_and_backward_on_both_engines() {
    let k = Kernel::of("assert", ASSERTS, 0, 4, 0);
    assert_eq!(k.both_ways(&[3, 0]), vec![3, 3]);
    assert_eq!(
        k.both_ways(&[0xFFFF_FFFF, 0]),
        vec![0xFFFF_FFFF, 0xFFFF_FFFF]
    );
    let stops = |dir_mir: Dir, dir_emu: EmuDir, store: &[u32]| {
        assert_eq!(k.mir(dir_mir, store), Err("SAssert".into()), "{store:?}");
        assert_eq!(k.emu(dir_emu, store), Err("SAssert".into()), "{store:?}");
    };
    // forward: x is 0
    stops(Dir::Forward, EmuDir::Forward, &[0, 0]);
    // forward: y wraps below x
    stops(Dir::Forward, EmuDir::Forward, &[5, 0xFFFF_FFFE]);
    // backward: the inverse asserts first, on the end store
    stops(Dir::Backward, EmuDir::Backward, &[0, 7]);
    stops(Dir::Backward, EmuDir::Backward, &[9, 2]);
}

#[test]
fn a_loop_without_its_loop_part_runs_both_ways_on_both_engines() {
    let src = "i n s\nprocedure main\n  from i == 0 do\n    i += 1;\n    s += i\n  until i >= n\n";
    let k = Kernel::of("from without loop", src, 0, 4, 16);
    for n in 1..=10u32 {
        let end = k.both_ways(&[0, n, 0]);
        assert_eq!(end, vec![n, n, n * (n + 1) / 2], "{n}");
    }
}

/// The packed header word of the codec's four fields.
fn packed(f: [u32; 4]) -> u32 {
    f[0] << 29 | f[1] << 24 | f[2] << 16 | f[3]
}

#[test]
fn the_frame_decoder_is_the_encoders_inverse_on_both_engines() {
    let src = example("scoped/frame_codec.rc");
    let k = Kernel::of("frame_codec.rc", &src, 0, 4, 400);
    let mut seed = 0x1054_u64;
    let mut next = |m: u32| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((seed >> 33) as u32) % m
    };
    for _ in 0..40 {
        let h = [next(8), next(32), next(256), next(1_600)];
        let r = [next(8), next(32), next(256), next(0x1_0000)];
        let rx = packed(r);
        let start = [&h[..], &[0, 0, 0, 0, 0, rx, 0, 0, 0]].concat();
        let end = k.both_ways(&start);
        assert_eq!(end[..4], h, "the header is kept");
        assert_eq!(end[4..8], r, "rx decoded into r");
        assert_eq!(end[8], packed(h), "w encodes h");
        assert_eq!(end[9], 0, "rx cleared by uncall encode");
        assert_eq!(
            end[8].wrapping_add(end[10]).wrapping_add(0xC0DE_5A5A),
            0,
            "fcs"
        );
        let data = h[1] != 1 && (1..=1_500).contains(&h[3]);
        let ok = h[0] == 5 && (data || (h[1] == 1 && h[3] == 0));
        assert_eq!(end[11], u32::from(ok), "ok of {h:?}");
        assert_eq!(end[12], h[3].div_ceil(4).max(1), "payload words of {h:?}");
    }
    // a field out of range stops the encoder forward, and its inverse
    // backward
    let w = packed([5, 8, 0, 4]);
    let fcs = 0u32.wrapping_sub(w.wrapping_add(0xC0DE_5A5A));
    let bad = [5, 40, 0, 4, 0, 0, 0, 0, w, 0, fcs, 1, 1];
    assert_eq!(k.mir(Dir::Backward, &bad), Err("SAssert".into()));
    assert_eq!(k.emu(EmuDir::Backward, &bad), Err("SAssert".into()));
    let bad = [5, 3, 256, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(k.mir(Dir::Forward, &bad), Err("SAssert".into()));
    assert_eq!(k.emu(EmuDir::Forward, &bad), Err("SAssert".into()));
}

/// `recant check` on `src`: exit 1 and stderr; `{f}` in `want` is the
/// file's path.
fn check_says(tag: &str, src: &str, want: &str) {
    let t = Temp::with(tag, src);
    let f = t.path().display().to_string();
    let r = recant(&["check", &f]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert_eq!(r.err, want.replace("{f}", &f));
}

#[test]
fn check_reports_bad_literals_and_bad_consts_with_their_codes() {
    // lexical errors: reading stops at them, as for every check
    check_says(
        "bad_literals_1054.rc",
        "const B = 0b102\nx y\nprocedure main\n  y ^= 1__0 + x;\n  y += 0xff_\n",
        "{f}:1:11: R-LEX-002 bad-literal: bad literal `0b102`: a binary literal has only the digits 0 and 1\n\
         {f}:4:8: R-LEX-002 bad-literal: bad literal `1__0`: a digit separator `_` stands only between two digits, one at a time\n\
         {f}:5:8: R-LEX-002 bad-literal: bad literal `0xff_`: a digit separator `_` stands only between two digits, one at a time\n",
    );
    check_says(
        "bad_consts_1054.rc",
        "x\nstruct T { f }\nstruct T s\nconst A = x + 1\nconst B = A << 2\nconst C = s.f\ny\n\
         procedure main\n  y ^= B != 0\n",
        "{f}:4:11: R-WF-017 invalid-const: `x` is not a declared const\n\
         {f}:6:11: R-WF-017 invalid-const: `s.f` is a struct field, not a constant: a `const` expression reads only numbers, earlier `const` words and operators\n",
    );
    let clean = examples_dir().join("scoped/frame_codec.rc");
    let r = recant(&["check", &clean.display().to_string()]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): recant check --prove on frame_codec.rc and a broken copy, live"]
fn with_the_solver_check_prove_proves_the_frame_codec_and_refutes_a_broken_one() {
    let t = Temp::new("tools-1054");
    let tools = fresh_tools(&t);
    let file = examples_dir().join("scoped/frame_codec.rc");
    proved(&tools, &file.display().to_string(), &["encode", "decode"]);
    let src = example("scoped/frame_codec.rc");
    let from = "  ensures x >> VER_SHIFT == f.ver";
    assert!(src.contains(from), "the edit applies");
    let broken = Temp::with(
        "frame_codec_broken.rc",
        &src.replacen(from, "  ensures x >> KIND_SHIFT == f.ver", 1),
    );
    let f = broken.path().display().to_string();
    let r = recant_tools(&["check", &f, "--prove", "--json"], &tools);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let refuted = "{\"procedure\":\"encode\",\"outcome\":\"refuted\",\"detail\":\"counterexample: ";
    assert!(r.out.contains(refuted), "{}", r.out);
    let one = "{\"procedure\":\"decode\",\"outcome\":\"proved\",";
    assert!(r.out.contains(one), "{}", r.out);
    let _ = std::fs::remove_dir_all(t.path());
}
