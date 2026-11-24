//! Nonzero-difference branch conditions (#769): an `X` (the condition,
//! negated as the plan says) of `!(a == b)` with no zero side is computed
//! into the condition register as `a ^ b`, its two parts in turn, with no
//! `SLTUX` and no temporary; `a ^ b` is nonzero exactly when `X` holds.
//! `== 0` comparisons keep their forms (the `xor_not` zero boundary). An
//! `until a == b` loop defers its return part out-of-line so its exit
//! falls through and `X` is `!(a == b)`, which branches on `a ^ b` too
//! (#770). Each program equals the R-MIR interpreter forward and
//! backward and runs in fewer steps than its `(a ^ b) == 0` twin.

use recant_backend::exec::Outcome;
use recant_backend::{At, Compiled, compile_mem};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::lower::lower;
use recant_mir::wf;

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).unwrap_or_else(|e| panic!("{e:?}\n{src}"))
}

fn build(src: &str, msize: u32) -> (Module, Compiled) {
    let m = module(src);
    let p = compile_mem(&wf::check(&m).expect("well formed"), msize)
        .unwrap_or_else(|e| panic!("{e}\n{src}"));
    (m, p)
}

/// The instances of the head and tail steps (the condition code).
fn cond_insts(p: &Compiled) -> impl Iterator<Item = &recant_backend::rules::Inst> {
    p.steps
        .iter()
        .filter(|s| matches!(s.at, At::Head | At::Tail))
        .flat_map(|s| &s.insts)
}

/// Does instance `i` write an `SLTUX` (alone or in a composite rule)?
fn sltux(i: &recant_backend::rules::Inst) -> bool {
    i.text().is_some_and(|t| t.contains("SLTUX"))
}

/// Some condition step has an `XOR` into the condition register.
fn branches_on_xor(p: &Compiled, label: &str) {
    let cond = p.layout.cond();
    assert!(
        cond_insts(p).any(|i| i.rule == "xor" && i.regs[0] == cond),
        "{label}: no XOR into {cond}:\n{}",
        p.asm
    );
}

/// The program's steps from `s` in `dir`, and the outcome.
fn steps(p: &Compiled, s: &[u32], dir: EmuDir) -> (Outcome, u64) {
    let mut n = 0u64;
    let out = p.run_seen(p.load(s, dir), 1_000_000, |_| n += 1);
    (out, n)
}

/// The program equals the interpreter from each start, forward and then
/// backward from the end; the total steps of every run.
fn agrees(m: &Module, p: &Compiled, starts: &[Vec<u32>], label: &str) -> u64 {
    let c = wf::check(m).expect("well formed");
    let mut total = 0;
    for s in starts {
        let end = run(&c, Dir::Forward, 64, 64, s).unwrap_or_else(|e| panic!("{label}: {e:?}"));
        let (got, n) = steps(p, s, EmuDir::Forward);
        assert_eq!(got, Outcome::Done(end.clone()), "{label} forward {s:x?}");
        let back = run(&c, Dir::Backward, 64, 64, &end).expect("runs backward");
        assert_eq!(&back, s, "{label}: the interpreter's inverse");
        let (got, k) = steps(p, &end, EmuDir::Backward);
        assert_eq!(got, Outcome::Done(back), "{label} backward {end:x?}");
        total += n + k;
    }
    total
}

/// The `SLTUX` instances of the condition steps.
fn sltuxes(p: &Compiled) -> usize {
    cond_insts(p).filter(|i| sltux(i)).count()
}

/// `src` passes parity and branches on `a ^ b`, and its twin (each `!(u ==
/// v)` and `u == v` written `!((u ^ v) == 0)`, `(u ^ v) == 0` by `twin`)
/// has more `SLTUX` instances and runs the same starts in more steps;
/// the number of `SLTUX` instances left.
fn fewer_steps_than_twin(
    src: &str,
    twin: &str,
    msize: u32,
    starts: &[Vec<u32>],
    label: &str,
) -> usize {
    let (m, p) = build(src, msize);
    branches_on_xor(&p, label);
    let n = agrees(&m, &p, starts, label);
    let (tm, tp) = build(twin, msize);
    assert!(
        sltuxes(&tp) > sltuxes(&p),
        "{label}: the twin keeps its SLTUX:\n{}",
        tp.asm
    );
    let t = agrees(&tm, &tp, starts, label);
    assert!(n < t, "{label}: {n} steps, the twin {t}");
    println!("{label}: {n} steps, the twin {t}");
    sltuxes(&p)
}

fn pairs(extra: &[u32]) -> Vec<Vec<u32>> {
    let words = [0u32, 1, 7, 0x8000_0000, u32::MAX, 0x1234_5678];
    let mut out = Vec::new();
    for a in words {
        for b in [0u32, 1, 7, u32::MAX, 0x1234_5678] {
            let mut s = vec![a, b, 0];
            s.extend_from_slice(extra);
            out.push(s);
        }
    }
    out
}

const IF_NE: &str = "a b y\nprocedure main\n  if !(a == b) then y += 1 else y += 2 fi !(a == b)\n";
const IF_NE_TWIN: &str =
    "a b y\nprocedure main\n  if !((a ^ b) == 0) then y += 1 else y += 2 fi !((a ^ b) == 0)\n";
const IF_EQ: &str = "a b y\nprocedure main\n  if a == b then y += 1 else y += 2 fi a == b\n";
const IF_EQ_TWIN: &str =
    "a b y\nprocedure main\n  if (a ^ b) == 0 then y += 1 else y += 2 fi (a ^ b) == 0\n";

#[test]
fn ifs_on_a_nonzero_difference_branch_on_xor_in_fewer_steps() {
    assert_eq!(
        fewer_steps_than_twin(IF_NE, IF_NE_TWIN, 0, &pairs(&[]), "if !(a == b)"),
        0
    );
    assert_eq!(
        fewer_steps_than_twin(IF_EQ, IF_EQ_TWIN, 0, &pairs(&[]), "if a == b"),
        0
    );
    // inverted through `uncall`
    let inv = |s: &str| s.replace("procedure main", "procedure f") + "procedure main\n  uncall f\n";
    let starts: Vec<Vec<u32>> = pairs(&[])
        .into_iter()
        .map(|mut s| {
            s[2] = 9;
            s
        })
        .collect();
    assert_eq!(
        fewer_steps_than_twin(
            &inv(IF_EQ),
            &inv(IF_EQ_TWIN),
            0,
            &starts,
            "uncall if a == b"
        ),
        0
    );
    // `x == x` is always true: `x ^ x` is 0, and `X` (its negation) never holds
    let (m, p) = build(
        "x y\nprocedure main\n  if x == x then y += 1 else y += 2 fi x == x\n",
        0,
    );
    branches_on_xor(&p, "x == x");
    agrees(
        &m,
        &p,
        &[vec![0, 0], vec![5, 0], vec![u32::MAX, 3]],
        "x == x",
    );
}

#[test]
fn loop_entries_on_literals_branch_on_xor() {
    // `from i == k`: a small literal is one `XORI`, a high-half literal its
    // two halves and a rotate; the starts enter with `i == k`
    for (k, label) in [(5u32, "from i == 5"), (0x1234_5678, "from i == 0x12345678")] {
        let body = |c: &str| {
            format!(
                "i n s\nprocedure main\n  from {c} do\n    i += 1;\n    s += i\n  loop\n    skip\n  until i == n\n"
            )
        };
        let starts = vec![vec![k, k.wrapping_add(1), 0], vec![k, k.wrapping_add(4), 3]];
        let src = body(&format!("i == {k}"));
        let twin = body(&format!("(i ^ {k}) == 0"));
        fewer_steps_than_twin(&src, &twin, 0, &starts, label);
    }
}

#[test]
fn an_until_exit_defers_its_return_and_branches_on_xor() {
    // `until a == b` with no zero side defers the loop's return part
    // out-of-line (#770): the exit falls through, so `X` is `!(i == n)`,
    // lowered as `i ^ n` with no `SLTUX`. Against its `(i ^ n) == 0` twin
    // (a zero comparison: the jump layout and its `SLTUX` stay), each
    // continuing iteration saves 9 steps (15 -> 6) both ways and the exit
    // 11 (16 -> 5); both loops run like the interpreter
    for (c, n) in [
        ("i == n", Some(6)),
        ("i == 10", Some(0)),
        ("i == 305419896", None),
    ] {
        let body = |c: &str| {
            format!(
                "i n s\nprocedure main\n  from i == 0 do\n    i += 1;\n    s += i\n  loop\n    skip\n  until {c}\n"
            )
        };
        let src = body(c);
        let (m, p) = build(&src, 0);
        assert_eq!(sltuxes(&p), 0, "{c}:\n{}", p.asm);
        let Some(n) = n else {
            branches_on_xor(&p, c);
            continue;
        };
        let (l, r) = c.split_once(" == ").expect("an equality");
        let twin = body(&format!("({l} ^ {r}) == 0"));
        fewer_steps_than_twin(&src, &twin, 0, &[vec![0, n, 0]], c);
        let iters = if n == 0 { 10 } else { u64::from(n) };
        let ours = agrees(&m, &p, &[vec![0, n, 0]], c);
        let (tm, tp) = build(&twin, 0);
        let theirs = agrees(&tm, &tp, &[vec![0, n, 0]], c);
        assert_eq!(
            theirs - ours,
            2 * (9 * (iters - 1) + 11),
            "{c}: {ours} vs {theirs}"
        );
    }
}

#[test]
fn memory_park_and_spilled_modules_branch_on_xor() {
    // a memory-backed module (the stop discipline names the condition's values)
    let mem = "a b y\nprocedure main\n  if !(a == b) then y ^= m[0] else y ^= m[1] fi !(a == b)\n";
    let mem_twin = mem.replace("!(a == b)", "!((a ^ b) == 0)");
    let starts = pairs(&[10, 20]);
    assert_eq!(
        fewer_steps_than_twin(mem, &mem_twin, 2, &starts, "memory"),
        0
    );
    // park and wake around the branch
    let park = "a b y c\nprocedure main\n  parkz c;\n  if !(a == b) then y += 1 else y += 2 fi !(a == b);\n  wakez c\n";
    let park_twin = park.replace("!(a == b)", "!((a ^ b) == 0)");
    assert_eq!(
        fewer_steps_than_twin(park, &park_twin, 0, &pairs(&[0]), "park"),
        0
    );
    // spilled words-only layouts (`Mode::Uncompute`),
    // and a side with more live temporaries than the pool (`Mode::Keep`)
    let pad: Vec<String> = (0..30).map(|i| format!("w{i}")).collect();
    let padded = |cond: &str| {
        format!(
            "{} a b y\nprocedure main\n  if {cond} then y += 1 else y += 2 fi {cond}\n",
            pad.join(" ")
        )
    };
    let fill = |s: Vec<u32>| (0..30).map(|i| 100 + i).chain(s).collect::<Vec<u32>>();
    let starts: Vec<Vec<u32>> = pairs(&[]).into_iter().map(fill).collect();
    let (m, p) = build(&padded("!(a == b)"), 0);
    assert!(p.layout.is_spilled(), "{}", p.asm);
    let twin = padded("!((a ^ b) == 0)");
    assert_eq!(
        fewer_steps_than_twin(&padded("!(a == b)"), &twin, 0, &starts, "spilled"),
        0
    );
    agrees(&m, &p, &starts, "spilled");
    let keep = "((0 - (a & b)) & ((b ^ ((a < b) * (a ^ b))) & ((b ^ ((a == b) * (0 ^ b))) & ((((a < b) * (a + 3)) ^ 1) & ((a + 1) & ((b + 2) & ((a ^ 3) & (b ^ 4))))))))";
    let src = padded(&format!("!({keep} == b)"));
    let (_, p) = build(&src, 0);
    assert!(p.asm.contains("temporary slots"), "Mode::Keep:\n{}", p.asm);
    let twin = padded(&format!("!(({keep} ^ b) == 0)"));
    fewer_steps_than_twin(&src, &twin, 0, &starts, "spilled keep");
}
