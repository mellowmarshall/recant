//! The R-MIR encoding against the R-MIR interpreter, on the real programs:
//! for concrete start stores, the solver's values of the encoded run (does
//! it end, and with which store) are the interpreter's, forward and
//! backward. The LLVM encoding against native execution of the fixture's
//! functions. Needs Z3 (scripts/smt/setup.sh).

use crate::support::{as_main, demangled, examples, ir, lifted, solved, targets, words};
use crate::target32::target32_ir::KERNELS32;
use recant_lift_kernels as k;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::Dir;
use recant_mir::wf::{self, Checked};
use recant_smt::model::{Response, Val, responses};
use recant_smt::rmir::{Target, encode};
use recant_smt::smtlib::{Script, Sort, eq, lit};
use recant_smt::{llvm_ir, llvm_walk};

/// Compare the encoding of `target` of `c` with the interpreter on
/// `starts`, in both directions; gives the number of runs compared.
fn agree(what: &str, c: &Checked, target: Target, starts: &[Vec<u32>]) -> usize {
    let m = c.module();
    let alone = as_main(m, target);
    let ci = wf::check(&alone).expect("the procedure alone is checked");
    let mut s = Script::new();
    let x: Vec<String> = (0..m.vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let mut shown = Vec::new();
    let mut fuel = 0;
    for dir in [Dir::Forward, Dir::Backward] {
        let r = encode(&mut s, c, target, dir, &x).unwrap_or_else(|e| panic!("{what}: {e}"));
        fuel = fuel.max(r.fuel);
        let ok = s.define("ok", Sort::Bool, &r.ok);
        let ws: Vec<String> = r
            .store
            .iter()
            .map(|w| s.define("o", Sort::Bv(32), w))
            .collect();
        shown.push((dir, ok, ws));
    }
    let names: Vec<String> = shown
        .iter()
        .flat_map(|(_, ok, ws)| std::iter::once(ok.clone()).chain(ws.iter().cloned()))
        .collect();
    let mut q = s.text().to_string();
    for st in starts {
        q.push_str("(push 1)\n");
        for (xi, v) in x.iter().zip(st) {
            q.push_str(&format!("(assert {})\n", eq(xi, &lit(32, u64::from(*v)))));
        }
        q.push_str(&format!(
            "(check-sat)\n(get-value ({}))\n(pop 1)\n",
            names.join(" ")
        ));
    }
    let ans = solved(&q).unwrap_or_else(|e| panic!("{what}: {e}"));
    let rs = responses(&ans.stdout).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(rs.len(), 2 * starts.len(), "{what}: {}", ans.stdout);
    let mut compared = 0;
    for (st, pair) in starts.iter().zip(rs.chunks(2)) {
        let [Response::Status(sat), Response::Values(vals)] = pair else {
            panic!("{what}: {pair:?}");
        };
        assert_eq!(sat, "sat", "{what}{st:x?}: a concrete start is satisfiable");
        let mut at = 0;
        for (dir, _, ws) in &shown {
            let solver_ok = vals[at].1 == Val::Bool(true);
            let solver_ws: Vec<Val> = vals[at + 1..at + 1 + ws.len()]
                .iter()
                .map(|v| v.1)
                .collect();
            at += 1 + ws.len();
            match run(&ci, *dir, fuel, 0, st) {
                Ok(end) => {
                    assert!(
                        solver_ok,
                        "{what}{st:x?} {dir:?}: the interpreter ends, the encoding stops"
                    );
                    let end: Vec<Val> = end.iter().map(|w| Val::Bv(u128::from(*w))).collect();
                    assert_eq!(solver_ws, end, "{what}{st:x?} {dir:?}: the end store");
                }
                Err(Stop::Assert) => {
                    assert!(
                        !solver_ok,
                        "{what}{st:x?} {dir:?}: the interpreter stops, the encoding ends"
                    )
                }
                Err(e) => {
                    panic!("{what}{st:x?} {dir:?}: the interpreter stops with {e} at fuel {fuel}")
                }
            }
            compared += 1;
        }
    }
    compared
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn rmir_encoding_agrees_with_the_interpreter() {
    let (mut procs, mut runs) = (0, 0);
    for ex in examples() {
        let c = wf::check(&ex.module).expect("checked");
        let n = ex.module.vars.len();
        let w = words(16 * n + 1, 7);
        for (name, target) in targets(&c) {
            let mut s = Script::new();
            let x: Vec<String> = (0..n)
                .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
                .collect();
            if encode(&mut s, &c, target, Dir::Forward, &x).is_err() {
                continue;
            }
            let mut starts: Vec<Vec<u32>> = match target {
                Target::Main => ex.runs.iter().map(|r| r.start.clone()).collect(),
                Target::Proc(_) => Vec::new(),
            };
            starts.extend(w.chunks_exact(n).take(16).map(<[u32]>::to_vec));
            runs += agree(&format!("{} {name}", ex.file), &c, target, &starts);
            procs += 1;
        }
    }
    for (sym, l) in lifted() {
        let c = l.checked().expect("checked");
        let n = l.inputs.len();
        let w = words(16 * n + 1, 11);
        let starts: Vec<Vec<u32>> = w.chunks_exact(n).take(16).map(|a| l.store(a)).collect();
        let mut s = Script::new();
        let x: Vec<String> = (0..l.module.vars.len())
            .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
            .collect();
        if encode(&mut s, &c, Target::Main, Dir::Forward, &x).is_err() {
            continue;
        }
        runs += agree(&demangled(&sym), &c, Target::Main, &starts);
        procs += 1;
    }
    println!("encoder: {procs} procedures, {runs} runs agree with the interpreter");
    assert!(procs >= 20, "{procs} procedures");
}

/// The LLVM reading's result on `args`, from the solver.
fn llvm_result(ir_text: &str, sym: &str, args: &[u32]) -> u64 {
    let f = llvm_ir::read(ir_text, sym).expect("read");
    let mut s = Script::new();
    let r = llvm_walk::encode(&mut s, &f, "p").expect("encoded");
    for ((p, a), q) in r.params.iter().zip(args).zip(&f.params) {
        s.assert(&eq(p, &lit(q.width, u64::from(*a))));
    }
    for (n, t) in &r.pre {
        s.assert_named(n, t);
    }
    s.raw(&format!("(check-sat)\n(get-value ({}))", r.rets[0]));
    let ans = solved(s.text()).expect("z3");
    match responses(&ans.stdout).expect("answers").as_slice() {
        [Response::Status(sat), Response::Values(v)] if sat == "sat" => match v[0].1 {
            Val::Bv(b) => u64::try_from(b).expect("a 64-bit word"),
            Val::Bool(_) => panic!("a word"),
        },
        other => panic!("{sym}{args:x?}: {other:?}"),
    }
}

fn symbol(ir_text: &str, path: &str) -> String {
    llvm_ir::defines(ir_text)
        .into_iter()
        .find(|s| demangled(s) == path)
        .unwrap_or_else(|| panic!("no {path}"))
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn llvm_encoding_agrees_with_native_execution() {
    let w = words(48, 3);
    for (tag, ir_text) in [("x86_64", ir::ir_host()), ("rv32im", KERNELS32)] {
        let (qa, qd, crc) = (
            symbol(ir_text, "kernels::qr_a"),
            symbol(ir_text, "kernels::qr_d"),
            symbol(ir_text, "kernels::crc32_byte"),
        );
        let (signed, narrow, minmax) = (
            symbol(ir_text, "kernels::ops_signed"),
            symbol(ir_text, "kernels::ops_narrow"),
            symbol(ir_text, "kernels::ops_minmax"),
        );
        for a in w.as_chunks::<4>().0.iter().take(6) {
            assert_eq!(
                llvm_result(ir_text, &qa, a),
                u64::from(k::qr_a(a[0], a[1], a[2], a[3])),
                "{tag} qr_a"
            );
            assert_eq!(
                llvm_result(ir_text, &qd, a),
                u64::from(k::qr_d(a[0], a[1], a[2], a[3])),
                "{tag} qr_d"
            );
            let byte = a[1] & 0xff;
            assert_eq!(
                llvm_result(ir_text, &crc, &[a[0], byte]),
                u64::from(k::crc32_byte(a[0], byte as u8)),
                "{tag} crc32_byte"
            );
            let want = k::ops_signed(a[0] as i32, a[1] as i32, a[2]) as u32;
            assert_eq!(
                llvm_result(ir_text, &signed, &a[..3]),
                u64::from(want),
                "{tag} ops_signed"
            );
            let args = [a[0] & 0xff, a[1] & 0xffff, a[2]];
            let want = k::ops_narrow(args[0] as u8, args[1] as u16 as i16, args[2]) as u16;
            assert_eq!(
                llvm_result(ir_text, &narrow, &args),
                u64::from(want),
                "{tag} ops_narrow"
            );
            let args = [a[0] & 0xff, a[1] & 0xff, a[2] & 0xffff, a[3] & 0xffff];
            let want = k::ops_minmax(
                args[0] as u8 as i8,
                args[1] as u8 as i8,
                args[2] as u16,
                args[3] as u16,
            );
            assert_eq!(
                llvm_result(ir_text, &minmax, &args),
                u64::from(want),
                "{tag} ops_minmax"
            );
        }
    }
}
