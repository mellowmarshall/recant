//! The register limits, the out-of-order link error, and the static
//! inverses of the straight-line operations, run on the emulator.

use recant_backend::exec::Outcome;
use recant_backend::op::{Op, inverse};
use recant_backend::{Compiled, Error, compile, regs};
use recant_emu::encoding::{decode, encode};
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir as EmuDir, Machine, Res, Trap};
use recant_emu::step::run as emu_run;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Instr as MirInstr, Link, Module};
use recant_mir::{lower::lower, wf};

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

/// `n` variables `v0 ..` and a main body.
fn program(n: usize, body: &str) -> String {
    let vars: Vec<String> = (0..n).map(|i| format!("v{i}")).collect();
    format!("{}\nprocedure main\n  {body}\n", vars.join(" "))
}

/// Run `c` (compiled from `checked`) from `start` forward, and from the
/// end backward, and compare both with R-MIR.
fn agrees_both_ways(checked: &wf::Checked, c: &Compiled, start: &[u32]) {
    let end = run(checked, Dir::Forward, 64, 64, start).unwrap_or_else(|e| panic!("{e}"));
    let fwd = c.run(c.load(start, EmuDir::Forward), 1_000_000);
    assert_eq!(fwd, Outcome::Done(end.clone()), "forward from {start:x?}");
    let back = run(checked, Dir::Backward, 64, 64, &end);
    assert_eq!(back.as_deref(), Ok(start), "R-MIR back");
    let bwd = c.run(c.load(&end, EmuDir::Backward), 1_000_000);
    assert_eq!(bwd, Outcome::Done(start.to_vec()), "backward from {end:x?}");
}

/// Is variable `i` in a frame word of `c`?
fn in_frame(c: &Compiled, i: usize) -> bool {
    matches!(c.layout.home(i), regs::Home::Word(_))
}

/// 28 variables fit in registers (r1..r28, condition register r29); with
/// 29 the last ones live in the frame, and the program runs as in R-MIR.
#[test]
fn variables_past_28_live_in_the_frame() {
    let ok = module(&program(28, "v27 += v0"));
    let c = compile(&wf::check(&ok).expect("checked")).expect("28 fit");
    assert!(!c.layout.is_spilled() && !in_frame(&c, 27));
    let mut start = vec![0; 28];
    (start[0], start[27]) = (5, 7);
    let mut end = start.clone();
    end[27] = 12;
    let m = c.load(&start, EmuDir::Forward);
    assert_eq!(c.run(m, 1000), Outcome::Done(end));
    let big = module(&program(29, "v28 += v0; v27 ^= v28 + v1; v28 <=> v0"));
    let checked = wf::check(&big).expect("checked");
    let c = compile(&checked).expect("29 compile");
    assert!(c.layout.is_spilled() && in_frame(&c, 28) && !in_frame(&c, 0));
    let start: Vec<u32> = (0..29).map(|i| 0x0101_0101 * i + 3).collect();
    agrees_both_ways(&checked, &c, &start);
}

/// `MAX_VARS` variables compile (the last in the frame's last word, at the
/// end of the reach of `main`'s `ADDI r30, F`) and run as in R-MIR; one
/// more is `TooManyVariables`.
#[test]
fn at_most_max_vars_compile() {
    let n = regs::MAX_VARS;
    let body = format!("v{} += v0 * v{}; v0 <=> v{}", n - 1, n - 2, n - 1);
    let m = module(&program(n, &body));
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("MAX_VARS compile");
    assert!(in_frame(&c, n - 1));
    let mut start = vec![0; n];
    (start[0], start[n - 2], start[n - 1]) = (6, 7, 1);
    agrees_both_ways(&checked, &c, &start);
    let big = module(&program(n + 1, "v0 += 1"));
    let err = compile(&wf::check(&big).expect("checked")).unwrap_err();
    assert_eq!(err, Error::TooManyVariables { vars: n + 1 });
}

/// `(v1 + v2) * (v3 + v4)` holds two temporaries at once: with 26
/// variables r28 and r29 hold them; with 27 only r29 is left, so the
/// program spills, and runs as in R-MIR, as an update and as an `if`
/// condition.
#[test]
fn temporaries_past_r29_spill() {
    let body = "v0 += (v1 + v2) * (v3 + v4)";
    let m = module(&program(26, body));
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("26 variables leave r28 and r29");
    assert!(!c.layout.is_spilled());
    let start: Vec<u32> = (0..26).map(|i| 3 * i + 1).collect();
    agrees_both_ways(&checked, &c, &start);
    let cond = "if (v1 + v2) * (v3 + v4) == 0 then v0 += 1 else skip fi v0 == 1";
    for body in [body, cond] {
        let m = module(&program(27, body));
        let checked = wf::check(&m).expect("checked");
        let c = compile(&checked).expect("spills");
        assert!(c.layout.is_spilled(), "{body}");
        for k in [0, 1, 0xffff_fffe] {
            let mut start: Vec<u32> = (0..27u32).map(|i| (3 * i).wrapping_add(k)).collect();
            start[0] = 0;
            agrees_both_ways(&checked, &c, &start);
        }
    }
}

/// An expression nested 40 deep (more temporaries than any registers
/// hold, so they are kept to the end of the code and spilled to the
/// frame's temporary slots), in an update of a recursive procedure that is
/// called and uncalled, and as the entry condition and exit assertion of
/// an `if`, with variables in the frame: as in R-MIR both ways, both arms
/// taken (the arm is the parity of the expression, read from R-MIR on a
/// one-line program), and the stack still holds its 4095 calls above the
/// frame.
#[test]
fn deep_expressions_spill_their_temporaries() {
    let mut e = "x".to_string();
    for k in 0..40 {
        e = match k % 4 {
            0 => format!("(({e} | y) & (z + {k}))"),
            1 => format!("(({e} ^ z) * (y | {k}))"),
            2 => format!("(({e} << 3) | (y < {k}))"),
            _ => format!("(({e} - y) & !(z == {k}))"),
        };
    }
    let pad: Vec<String> = (0..24).map(|i| format!("w{i}")).collect();
    let src = format!(
        "{} n x y z acc
procedure p
  acc ^= {e};
  if n == 0 then acc += 1 else n -= 1; call p; n += 1 fi n == 0
procedure main
  call p;
  if ({e} & 1) == 0 then acc += 1 else acc -= 1 fi ({e} & 1) == 0;
  y rotl= acc;
  uncall p
",
        pad.join(" ")
    );
    let m = module(&src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    assert!(c.layout.is_spilled() && in_frame(&c, 24) && in_frame(&c, 28));
    assert!(c.asm.contains("temporary slots"), "{}", &c.asm[..300]);
    let probe = module(&format!("x y z t\nprocedure main\n  t ^= {e} & 1\n"));
    let probe = wf::check(&probe).expect("checked");
    let mut arms = [0, 0];
    for k in 0..12u32 {
        let (x, y, z) = (0x9e37_79b9u32.wrapping_mul(k + 1), k * 7, !k << 9);
        let mut start = vec![0; 29];
        start[24..28].copy_from_slice(&[k % 4, x, y, z]);
        agrees_both_ways(&checked, &c, &start);
        let parity = run(&probe, Dir::Forward, 4, 0, &[x, y, z, 0]).expect("runs")[3];
        arms[parity as usize] += 1;
    }
    assert!(arms[0] > 0 && arms[1] > 0, "both arms: {arms:?}");
    // the stack: depth 4094 finishes, 4095 stops with TMem
    for n in [4094, 4095] {
        let mut start = vec![0; 29];
        start[24] = n;
        let want = run(&checked, Dir::Forward, 10_000, 0, &start);
        assert!(want.is_ok(), "R-MIR finishes at depth {n}");
        match c.run(c.load(&start, EmuDir::Forward), 50_000_000) {
            Outcome::Done(s) if n == 4094 => assert_eq!(Ok(s), want),
            Outcome::Trap(Trap::TMem, _) if n == 4095 => {}
            got => panic!("depth {n}: {:?}", std::mem::discriminant(&got)),
        }
    }
}

/// A well-formed module whose end, or a call's arguments, pass the store
/// in another order than the registers hold it does not compile.
#[test]
fn an_out_of_order_link_is_an_error() {
    let mut m = module("x y\nprocedure main\n  x += y\n");
    let last = m.main.blocks.last_mut().expect("a block");
    if let Link::Ends(vs) = &mut last.tail {
        vs.swap(0, 1);
    }
    let err = compile(&wf::check(&m).expect("still well formed")).unwrap_err();
    let main = Error::OutOfOrder {
        proc: "main".into(),
    };
    assert_eq!(err, main);
    let mut m = module("x y\nprocedure p\n  x += y\nprocedure main\n  call p\n");
    for i in m.main.blocks.iter_mut().flat_map(|b| &mut b.body) {
        if let MirInstr::Call { args, .. } = i {
            args.swap(0, 1);
        }
    }
    let err = compile(&wf::check(&m).expect("still well formed")).unwrap_err();
    assert_eq!(err, main);
}

/// `n` copies of the statement `s`, separated by `;`.
fn fill(n: usize, s: &str) -> String {
    vec![s; n].join(";\n  ")
}

/// Compile `src`, with `edit` applied to the lowered module first.
fn compiled(src: &str, edit: fn(&mut Module)) -> Result<Compiled, Error> {
    let mut m = module(src);
    edit(&mut m);
    compile(&wf::check(&m).expect("checked"))
}

/// The `BNZ` offsets of a compiled program.
fn bnz_offsets(c: &Compiled) -> Vec<i64> {
    let words = c.program.machine.prog.iter().map(|w| decode(*w));
    let offs = words.filter_map(|i| match i {
        Instr::Bnz { off, .. } => Some(i64::from(off as i16)),
        _ => None,
    });
    offs.collect()
}

/// For each offset kind, the filler count `n` that makes its extreme
/// offset exactly `limit` (measured at `n` = 1; each filler is one
/// instruction): that program compiles and runs forward to `end(n)` and
/// back, and one filler more is `TooFar`.
fn exact_limit(
    what: &str,
    src: fn(usize) -> String,
    edit: fn(&mut Module),
    offset: fn(&Compiled) -> i64,
    limit: i64,
    start: &[u32],
    end: fn(usize) -> Vec<u32>,
) {
    let one = compiled(&src(1), edit).expect("compiles");
    let step = limit.signum();
    let n = ((limit - offset(&one)) * step + 1) as usize;
    let c = compiled(&src(n), edit).unwrap_or_else(|e| panic!("{what} at {limit}: {e}"));
    assert_eq!(offset(&c), limit, "{what}");
    assert_eq!(
        c.run(c.load(start, EmuDir::Forward), 1_000_000),
        Outcome::Done(end(n))
    );
    let back = c.run(c.load(&end(n), EmuDir::Backward), 1_000_000);
    assert_eq!(back, Outcome::Done(start.to_vec()), "{what}: back");
    let err = compiled(&src(n + 1), edit).unwrap_err();
    assert!(
        matches!(err, Error::TooFar { .. }),
        "{what} past {limit}: {err}"
    );
}

/// The offset fields are used to their exact limits: a call/return
/// offset (`ADDI r31`) and a forward `BNZ` of 32767 compile and run, 32768
/// is `TooFar`; a backward `BNZ` of -32768 compiles and runs, -32769 is
/// `TooFar`. (The assembler takes an `ADDI` immediate up to 65535 and
/// sign-extends it, so `compile` checks the link offsets itself.)
#[test]
fn offset_fields_are_used_to_their_exact_limits() {
    exact_limit(
        "link",
        |n| {
            format!(
                "x y\nprocedure p\n  y += 1\nprocedure main\n  call p;\n  {}\n",
                fill(n, "x += 1")
            )
        },
        |_| {},
        |c| {
            let at = |l: &str| i64::from(c.program.labels[l]);
            let callee = recant_backend::Target::Proc(0, recant_mir::ir::Dir::Forward);
            at(&callee.exit()) - at(&recant_backend::Target::Main.site(0))
        },
        32767,
        &[0, 0],
        |n| vec![n as u32, 1],
    );
    exact_limit(
        "forward branch",
        |n| {
            format!(
                "x y\nprocedure main\n  if x == 0 then {} else skip fi y == {n}\n",
                fill(n, "y += 1")
            )
        },
        |_| {},
        |c| bnz_offsets(c).into_iter().max().unwrap_or(0),
        32767,
        &[1, 0],
        |_| vec![1, 0],
    );
    // the code after the loop laid out before the loop (block order is
    // layout only), so the loop exit's BNZ jumps backward over the body
    exact_limit(
        "backward branch",
        |n| {
            format!(
                "i x\nprocedure main\n  from i == 0 do i += 1; {} loop skip until i == 1\n",
                fill(n, "x += 1")
            )
        },
        |m| {
            let after = m.main.blocks.pop().expect("the block after the loop");
            m.main.blocks.insert(1, after);
        },
        |c| bnz_offsets(c).into_iter().min().unwrap_or(0),
        -32768,
        &[0, 0],
        |n| vec![1, n as u32],
    );
}

/// The stack holds 4095 active calls of procedures that call (data words
/// 1 ..= 4095; word 0 is never used): a recursion of depth 4094 finishes
/// as in R-MIR, one level deeper stops with `TMem`.
#[test]
fn the_stack_holds_4095_calls() {
    let src = "n k
procedure p
  if n == 0 then k += 1 else n -= 1; call p; n += 1 fi n == 0
procedure main
  call p
";
    let m = module(src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    assert_eq!(regs::DATA_WORDS, 4096);
    for n in [4094, 4095] {
        let want = run(&checked, Dir::Forward, 5000, 0, &[n, 0]);
        assert_eq!(want, Ok(vec![n, 1]), "R-MIR finishes at depth {n}");
        match c.run(c.load(&[n, 0], EmuDir::Forward), 5_000_000) {
            Outcome::Done(s) if n == 4094 => assert_eq!(s, vec![n, 1]),
            Outcome::Trap(Trap::TMem, _) if n == 4095 => {}
            got => panic!("depth {n}: {got:?}"),
        }
    }
}

fn r(n: u32) -> Reg {
    Reg::from_bits(n)
}

/// Run `ops` from registers `regs` (r1, r2, ...) to their `HALT`.
fn exec(ops: &[Op], regs: &[u32]) -> Machine {
    let mut prog: Vec<u32> = ops.iter().flat_map(|o| o.instrs()).map(encode).collect();
    prog.push(encode(Instr::Halt));
    let mut m = Machine::new(prog, 32, 0);
    for (i, w) in regs.iter().enumerate() {
        m.set_reg(r(i as u32 + 1), *w);
    }
    match emu_run(1000, Res::Run(m)) {
        Res::Stop(Trap::THalt, m) => m,
        other => panic!("{ops:?}: {other:?}"),
    }
}

/// Every operation changes its target on these registers, and its inverse
/// gives the registers back.
#[test]
fn every_operation_is_undone_by_its_inverse() {
    let (d, a, b) = (r(1), r(2), r(3));
    let ops = [
        Op::Add(d, a),
        Op::Sub(d, a),
        Op::Xor(d, a),
        Op::Neg(d),
        Op::Addi(d, -5),
        Op::Addi(d, 32767),
        Op::Addi(d, i16::MIN),
        Op::Xori(d, 0xbeef),
        Op::Andx(d, a, b),
        Op::Orx(d, a, b),
        Op::Mac(d, a, b),
        Op::Sltux(d, b, a),
        Op::Shift {
            d,
            a,
            left: true,
            sh: 3,
        },
        Op::Shift {
            d,
            a,
            left: false,
            sh: 3,
        },
        Op::Rot {
            d,
            left: true,
            sh: 7,
        },
        Op::Rot {
            d,
            left: false,
            sh: 7,
        },
        Op::Swap(d, a),
        Op::CondRot {
            c: r(4),
            d,
            left: true,
            sh: 8,
        },
        Op::CondRot {
            c: r(4),
            d,
            left: false,
            sh: 8,
        },
    ];
    let regs = [0x1234_5678, 0x0f0f_0003, 0x0000_0005, 0];
    let start = exec(&[], &regs).regs;
    for op in ops {
        let once = exec(&[op], &regs).regs;
        assert_ne!(once, start, "{op:?} changes something");
        let mut both = vec![op];
        both.extend(inverse(&[op]));
        assert_eq!(exec(&both, &regs).regs, start, "{op:?} then its inverse");
    }
    // a rotation under a nonzero condition does not happen
    let skip = Op::CondRot {
        c: r(2),
        d,
        left: true,
        sh: 8,
    };
    assert_eq!(exec(&[skip], &regs).regs, start);
}

/// Only an assertion's `TCome` reads as `Outcome::Assert`: a `TCome` on the
/// condition register's `BNZ` forward, or on its `CBNZ` backward (a BR the
/// compiled code never sets), is a plain trap.
#[test]
fn only_an_assertion_trap_reads_as_assert() {
    let m = module("x\nprocedure main\n  if x == 0 then x += 1 else skip fi x == 1\n");
    let c = compile(&wf::check(&m).expect("checked")).expect("compiles");
    let at = |f: fn(&Instr) -> bool| {
        let words = &c.program.machine.prog;
        let i = words.iter().position(|w| f(&decode(*w)));
        i.expect("the instruction is there") as u32
    };
    let bnz = at(|i| matches!(i, Instr::Bnz { .. }));
    let cbnz = at(|i| matches!(i, Instr::Cbnz { .. }));
    let mut fwd = c.load(&[0], EmuDir::Forward);
    (fwd.pc, fwd.br) = (bnz, 5);
    assert!(matches!(c.run(fwd, 10), Outcome::Trap(Trap::TCome, _)));
    let mut bwd = c.load(&[0], EmuDir::Backward);
    (bwd.pc, bwd.br) = (cbnz + 1, 1);
    assert!(matches!(c.run(bwd, 10), Outcome::Trap(Trap::TCome, _)));
    // a false assertion traps: forward on the CBNZ, backward on the BNZ
    assert!(matches!(
        c.run(c.load(&[1], EmuDir::Forward), 100),
        Outcome::Assert(_)
    ));
    assert!(matches!(
        c.run(c.load(&[0], EmuDir::Backward), 100),
        Outcome::Assert(_)
    ));
}
