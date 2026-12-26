use crate::emit;
use crate::tests_soundness::compile_strict;
use recant_mir::interp::{self, Stop};
use recant_mir::ir::{Dir, Module};
use recant_mir::{parse, wf};
use std::path::Path;
use std::process::Command;

/// The CLI supplies the current Edition 2027 lowering without adding a
/// front-end dependency to the emitter. Check and interpret that same MIR.
fn lower(name: &str) -> Module {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../recant-workloads/src/native_bench")
        .join(format!("{name}.rc"));
    let out = Command::new("cargo")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "run",
            "--quiet",
            "--locked",
            "-p",
            "recant-cli",
            "--bin",
            "recant",
            "--",
            "mir",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    parse::parse(std::str::from_utf8(&out.stdout).unwrap()).expect("parse R-MIR")
}

fn compare(bin: &Path, c: &wf::Checked<'_>, dir: Dir, words: &[u32]) -> Result<Vec<u32>, Stop> {
    let expected = interp::run(c, dir, 128, 128, words);
    let mut cmd = Command::new(bin);
    if dir == Dir::Backward {
        cmd.arg("--backward");
    }
    let store = words
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let out = cmd.args(["--store", &store]).output().unwrap();
    let (status, line) = match &expected {
        Ok(end) => (0, format!("{end:?}")),
        Err(stop) => (3, format!("stop {stop}")),
    };
    assert_eq!(out.status.code(), Some(status), "{dir:?} {store}: {out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        line,
        "{dir:?} {store}"
    );
    expected
}

fn parity(m: &Module, msize: u32, inputs: &[Vec<u32>]) -> String {
    let checked = wf::check(m).expect("valid kernel");
    let c = emit(m, msize).expect("emitted C");
    let (src, bin) = compile_strict("native", &c, &["-O3"]);
    for input in inputs {
        let forward = compare(&bin, &checked, Dir::Forward, input).unwrap();
        assert_eq!(
            compare(&bin, &checked, Dir::Backward, &forward).unwrap(),
            *input
        );
    }
    std::fs::remove_file(src).unwrap();
    std::fs::remove_file(bin).unwrap();
    c.split_once("#define RC_NVARS")
        .unwrap()
        .1
        .split_once("static int rc_usage(")
        .unwrap()
        .0
        .into()
}

fn vectors(n: usize, scratch: usize) -> Vec<Vec<u32>> {
    let edges = [
        u32::MAX,
        0,
        1,
        0x80000000,
        0x7fffffff,
        0x8000,
        0x12345678,
        0xfffffffd,
    ];
    (0..edges.len())
        .map(|k| {
            let mut words = vec![0; scratch];
            words.extend((0..n).map(|i| edges[(k + i) % edges.len()]));
            words
        })
        .collect()
}

#[test]
fn fixed_products_round_and_wrap_like_mir() {
    let mut fir = vectors(9, 0);
    fir.push(vec![
        u32::MAX,
        1,
        u32::MAX,
        0xfffffffd,
        0,
        32768,
        32768,
        32768,
        0,
    ]);
    let c = parity(&lower("fir"), 0, &fir);
    assert_eq!(c.matches(" * ").count(), 8, "{c}");
    assert_eq!(c.matches("+ 32768u").count(), 8);
    let mut wide = vectors(6, 0);
    wide.push(vec![u32::MAX, u32::MAX, 1, 0, 0x80000000, 0]);
    wide.push(vec![0, 0, u32::MAX, u32::MAX, 0x80000000, 0]);
    wide.push(vec![0, 0, 3, 0, 0xffffffff, 0xffffffff]);
    let c = parity(&lower("q32"), 0, &wide);
    assert_eq!(c.matches(" * ").count(), 2, "{c}");
    assert_eq!(c.matches("rc_smulhi64(").count(), 2);
}

#[test]
fn simd_cycles_and_counted_updates_restore_scratch() {
    let simd = lower("simd");
    let c = parity(&simd, 8, &vectors(8, simd.vars.len()));
    assert_eq!(c.matches("const uint32_t rc_w =").count(), 2, "{c}");
    assert_eq!(c.matches("rc_a =").count(), 0);
    assert_eq!(c.matches("RC_ASSERT(").count(), 2, "{c}");
    assert!(c.contains("m[0u] = m[0u] + m[4u];"));
    assert!(c.contains("m[0u] = m[0u] - m[4u];"));
    let prefix = lower("prefix");
    let c = parity(&prefix, 16, &vectors(16, prefix.vars.len()));
    assert!(!c.contains("rc_w =") && !c.contains("^= 0u;"), "{c}");
    assert_eq!(c.matches("RC_RANGE(").count(), 2);
}

#[test]
fn arx_complementary_shifts_evaluate_the_sum_once() {
    let c = parity(&lower("arx"), 0, &vectors(4, 0));
    assert_eq!(c.matches("rc_rotl(").count(), 4, "{c}");
    assert_eq!(c.matches(" + ").count(), 4);
}

fn one_expr(e: &str) -> Module {
    parse::parse(&format!(
        "vars x y z\n\nproc main\nbegin(%0, %1, %2)\n  %3 := %0 += {e}\n  end(%3, %1, %2)\n"
    ))
    .unwrap()
}

#[test]
fn word_identities_and_rotate_near_misses() {
    for e in [
        "(%1 + (4294967295 + 1))",
        "(0 + %1)",
        "(%1 - 0)",
        "(1 * %1)",
        "(%1 * 1)",
        "(%1 << (3 - 3))",
        "(%1 >> (2 - 2))",
        "(%1 >>$ 0)",
    ] {
        let m = one_expr(e);
        let c = emit(&m, 0).unwrap();
        assert!(
            c.contains("v[0] += v[1];") && c.contains("v[0] -= v[1];"),
            "{e}"
        );
    }
    for e in [
        "(0 - %1)",
        "((%1 << 3) | (%2 >> 29))",
        "((%1 << 3) | (%1 >> 28))",
    ] {
        let c = parity(&one_expr(e), 0, &vectors(3, 0));
        assert!(!c.contains("rc_rotl("), "{c}");
    }
}

#[test]
fn annihilation_keeps_partial_operation_traps() {
    for op in ["/", "%", "/$", "%$"] {
        let m = one_expr(&format!("((%1 {op} %2) * 0)"));
        let checked = wf::check(&m).unwrap();
        let (src, bin) = compile_strict("traps", &emit(&m, 0).unwrap(), &[]);
        for dir in [Dir::Forward, Dir::Backward] {
            assert_eq!(compare(&bin, &checked, dir, &[5, 11, 0]), Err(Stop::Assert));
            assert_eq!(
                compare(&bin, &checked, dir, &[5, 11, 3]).unwrap(),
                [5, 11, 3]
            );
        }
        std::fs::remove_file(src).unwrap();
        std::fs::remove_file(bin).unwrap();
    }
}

#[test]
fn late_scratch_check_cannot_hide_an_earlier_memory_stop() {
    let m = lower("simd");
    let checked = wf::check(&m).unwrap();
    for (size, stop) in [(8, Stop::Assert), (4, Stop::Mem)] {
        let (src, bin) = compile_strict("order", &emit(&m, size).unwrap(), &[]);
        let mut input = vec![0; m.vars.len() + size as usize];
        input[2] = 1;
        for dir in [Dir::Forward, Dir::Backward] {
            assert_eq!(compare(&bin, &checked, dir, &input), Err(stop));
        }
        std::fs::remove_file(src).unwrap();
        std::fs::remove_file(bin).unwrap();
    }
}

#[test]
fn exchange_patterns_require_closed_cycles_and_disjoint_loads() {
    let module = |body: &str| {
        parse::parse(&format!(
            "vars x t\n\nproc main\nbegin(%0, %1)\n{body}\n  end(%6, %5)\n"
        ))
        .unwrap()
    };
    let inputs = vectors(5, 0);
    for i in [0, 1] {
        let m = module(&format!(
            "  %2 := %0 ^= mem {i}\n  %3 := %1 <=> mem 0\n  %4 := %3 += %2\n  %5 := %4 <=> mem 0\n  %6 := %2 ^= mem {i}"
        ));
        let c = parity(&m, 3, &inputs);
        assert!(!c.contains("m[0u] = m[0u] + m["), "{c}");
    }
    for (second, last) in [(2, 0), (2, 1), (0, 2)] {
        let m = module(&format!(
            "  %2 := %1 <=> mem 0\n  %3 := %2 <=> mem {second}\n  %4 := %3 <=> mem {last}\n  %5 := %4 += 7\n  %6 := %0 ^= %5"
        ));
        let c = parity(&m, 3, &inputs);
        assert_eq!(c.contains("m[2u] = rc_w"), last == 0, "{c}");
    }
}

#[test]
fn counted_offsets_require_both_a_lower_and_an_upper_bound() {
    use crate::bounds::Bounds;
    use crate::vars::Vars;
    use recant_mir::ir::{BinOp, Expr, Value};
    let m = one_expr("%1");
    let vars = Vars::of(&m.main, 3).unwrap();
    let offset = |n| {
        Expr::Bin(
            BinOp::Sub,
            Box::new(Expr::Val(Value(1))),
            Box::new(Expr::Lit(n)),
        )
    };
    let mut bounds = Bounds::new();
    bounds.push_range(1, 1, 16);
    assert!(!bounds.in_range(&offset(0), &vars, 16));
    assert!(bounds.in_range(&offset(1), &vars, 16));
    assert!(!bounds.in_range(&offset(2), &vars, 16));
}
