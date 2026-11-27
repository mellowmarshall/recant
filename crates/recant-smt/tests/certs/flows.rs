//! The structural check of the control flow (#176) on the real programs:
//! every compiled program's branch pairs, calls, entry and exit code and
//! `main`'s stack match the flow templates (`recant_backend::rules::flows::FLOWS`)
//! and compose to the R-MIR control flow, near programs and far ones; near
//! misses of the instances and of the code are refused; and each placed
//! pair's paths are proved by Z3 (needs Z3, scripts/smt/setup.sh).

use crate::proofs::prove_all;
use crate::support::{Built, compiled_examples, compiled_lifted};
use recant_backend::rules::flows::{FLOWS, Flow, Path, To, When};
use recant_backend::{Compiled, compile};
use recant_emu::encoding::{decode, encode};
use recant_emu::isa::{Instr, Off26};
use recant_mir::ir::{Label, Link, Module};
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_smt::backend_flow::{Facts, Placed, check as flow_check};
use recant_smt::backend_place::words;
use recant_smt::backend_rules::flow_lemma;
use recant_smt::backend_struct::check;
use recant_smt::cert::{self, Certificate, Outcome};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Every compiled program.
fn all() -> Vec<Built> {
    let mut all = compiled_examples();
    all.extend(compiled_lifted());
    all
}

/// The program `if x == 0 then .. else .. fi ..` of `arms`, its blocks
/// laid out entry, join, else, then when `reorder` (as recant-backend's
/// tests/far.rs does: block order is layout only, and then no label falls
/// through).
fn build(arms: &str, reorder: bool) -> (Module, Compiled) {
    let p = recant_syntax::parse(&format!("x y\nprocedure main\n  {arms}\n")).expect("parses");
    let mut m = lower(&p).expect("lowers");
    if reorder {
        let b = std::mem::take(&mut m.main.blocks);
        let [entry, then, other, join] = <[_; 4]>::try_from(b).expect("four blocks");
        m.main.blocks = vec![entry, join, other, then];
    }
    let compiled = compile(&wf::check(&m).expect("checked")).expect("compiles");
    (m, compiled)
}

/// Programs whose `if` arm is past a `BNZ`/`CBNZ` offset: each far form,
/// with the other label falling through or not ([`build`]), built once per
/// test binary (charging every reader through `recant_meter::Once`).
fn far_programs() -> Vec<(Module, Compiled)> {
    static FAR: recant_meter::Once<Vec<(Module, Compiled)>> = recant_meter::Once::new();
    FAR.get_or_init(|| {
        let fill = vec!["y += 1"; 32_770].join("; ");
        let specs = [
            (format!("if x == 0 then {fill} else skip fi x == 0"), false),
            (format!("if x == 0 then skip else {fill} fi x == 0"), false),
            (format!("if x == 0 then skip else {fill} fi y == 0"), true),
        ];
        recant_smt::cert_par::each(&specs, |(arms, reorder)| build(arms, *reorder))
    })
    .clone()
}

/// The near program in which no label falls through: a `jump` beside each
/// conditional pair.
fn no_fall_through() -> (Module, Compiled) {
    build("if x == 0 then skip else y += 1; y += 2 fi y == 0", true)
}

/// The flow instances of the programs by template, and the placed pairs.
fn flows(progs: &[(Module, Compiled)]) -> (BTreeMap<String, usize>, BTreeSet<Placed>) {
    let (mut by, mut lemmas) = (BTreeMap::new(), BTreeSet::new());
    for (m, p) in progs {
        let c = wf::check(m).expect("checked");
        let r = check(&c, p).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(r.flows, p.flows.len());
        for f in &p.flows {
            *by.entry(f.inst.flow.clone()).or_insert(0) += 1;
        }
        lemmas.extend(r.flow_lemmas);
    }
    (by, lemmas)
}

/// Every compiled program, as module and code.
fn programs() -> Vec<(Module, Compiled)> {
    all().into_iter().map(|b| (b.module, b.compiled)).collect()
}

fn near() -> (BTreeMap<String, usize>, BTreeSet<Placed>) {
    flows(&programs())
}

#[test]
fn every_flow_instance_matches_and_composes() {
    let t = Instant::now();
    let (by, lemmas) = near();
    println!(
        "flows: {by:?}, {} placed pairs, {:.2} s",
        lemmas.len(),
        t.elapsed().as_secs_f64()
    );
    for name in [
        "cond-jump",
        "cond-entry",
        "call",
        "entry",
        "entry-save",
        "exit",
        "exit-save",
        "main-start",
        "main-end",
        "main-halt",
    ] {
        assert!(by.contains_key(name), "no {name} in {by:?}");
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_far_forms_match_and_compose() {
    let _budget = recant_meter_budgets::budget!();
    let mut far = far_programs();
    far.push(no_fall_through());
    let (by, _) = flows(&far);
    println!("far flows: {by:?}");
    for name in ["far-jump", "far-jump-or", "far-entry", "far-entry-or"] {
        assert!(by.contains_key(name), "no {name} in {by:?}");
    }
}

/// `p` with the branch offset of its word at `at` moved by `by`.
fn moved(p: &Compiled, at: u32, by: i32) -> Compiled {
    let mut p = p.clone();
    let w = &mut p.program.machine.prog[at as usize];
    let off26 = |o: Off26| Off26::from_bits(o.bits().wrapping_add_signed(by));
    let off16 = |o: u16| o.wrapping_add_signed(by as i16);
    *w = encode(match decode(*w) {
        Instr::Bra { off } => Instr::Bra { off: off26(off) },
        Instr::Cbra { off } => Instr::Cbra { off: off26(off) },
        Instr::Bnz { s, off } => Instr::Bnz { s, off: off16(off) },
        Instr::Cbnz { s, off } => Instr::Cbnz { s, off: off16(off) },
        Instr::Addi { d, imm } => Instr::Addi {
            d,
            imm: imm.wrapping_add_signed(by as i16),
        },
        i => panic!("{at}: {i:?} is no branch"),
    });
    p
}

/// The first program and instance of template `name`.
fn with_flow<'a>(all: &'a [(Module, Compiled)], name: &str) -> (&'a Module, &'a Compiled, usize) {
    for (c, p) in all {
        if let Some(i) = p.flows.iter().position(|f| f.inst.flow == name) {
            return (c, p, i);
        }
    }
    panic!("no instance of {name}");
}

/// Near misses: instances that cite the wrong template or operands, and
/// code that is not the instances' (a branch off by one, a far offset off
/// by one, a call's return offset off by one, `main`'s stack start moved).
/// Each is refused by the structural check: the near programs here, the
/// far forms too in [`tier2_near_misses_of_the_far_flows_are_refused`].
#[test]
fn near_misses_of_the_flows_are_refused() {
    let mut progs = programs();
    progs.push(no_fall_through());
    refuse(&progs, false);
}

#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_the_far_flows_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    let mut progs = programs();
    progs.extend(far_programs());
    progs.push(no_fall_through());
    refuse(&progs, true);
}

/// The near misses on `progs` (the far ones when `far`), each refused.
fn refuse(progs: &[(Module, Compiled)], far: bool) {
    let mut misses: Vec<(String, &Module, Compiled)> = Vec::new();
    let mut edit = |what: &str, name: &str, f: &dyn Fn(&mut Compiled, usize)| {
        let (c, p, i) = with_flow(progs, name);
        let mut p = p.clone();
        f(&mut p, i);
        misses.push((format!("{what} ({name})"), c, p));
    };
    edit("cited as a jump", "cond-jump", &|p, i| {
        p.flows[i].inst.flow = "jump".into()
    });
    edit("cited as a cond-jump", "cond-entry", &|p, i| {
        p.flows[i].inst.flow = "cond-jump".into()
    });
    edit("a template not in the table", "jump", &|p, i| {
        p.flows[i].inst.flow = "jump2".into()
    });
    edit("its labels swapped", "jump", &|p, i| {
        p.flows[i].inst.labels.swap(0, 1)
    });
    edit("another condition register", "cond-jump", &|p, i| {
        let r = p.flows[i].inst.regs[0];
        p.flows[i].inst.regs[0] = recant_emu::isa::Reg::from_bits(r.bits() - 1);
    });
    edit("dropped", "jump", &|p, i| _ = p.flows.remove(i));
    edit("twice", "cond-jump", &|p, i| {
        let f = p.flows[i].clone();
        p.flows.push(f);
    });
    edit("cited as an entry", "entry-save", &|p, i| {
        p.flows[i].inst.flow = "entry".into();
        p.flows[i].inst.regs.pop();
    });
    edit("its exit as its entry", "call", &|p, i| {
        p.flows[i].inst.labels[1] = p.flows[i].inst.labels[0].clone()
    });
    edit("its stack start + 1", "main-start", &|p, i| {
        p.flows[i].inst.k += 1
    });
    if far {
        edit("far: cited as a near cond-jump", "far-jump", &|p, i| {
            let f = &mut p.flows[i].inst;
            f.flow = "cond-jump".into();
            f.labels.truncate(2);
        });
    }
    let word = |name: &str, piece: usize, line: u32, by: i32| {
        let (c, p, i) = with_flow(progs, name);
        let f = &p.flows[i].inst;
        let lines = f
            .piece_with(piece, &|_, _, n| n.to_string())
            .expect("piece");
        // an unlabelled piece (`main-start`) is at 0
        let start = match lines.iter().position(|(d, _)| d.is_some()) {
            Some(j) => p.program.labels[lines[j].0.as_ref().expect("label")] - j as u32,
            None => 0,
        };
        let at = start + line;
        (
            format!("{name} piece {piece} line {line} offset {by:+}"),
            c,
            moved(p, at, by),
        )
    };
    misses.push(word("jump", 0, 0, 1));
    misses.push(word("jump", 1, 0, -1));
    misses.push(word("cond-jump", 0, 0, 1));
    misses.push(word("cond-entry", 1, 0, 1));
    if far {
        misses.push(word("far-jump", 0, 3, 1));
        misses.push(word("far-entry", 1, 1, 1));
        misses.push(word("far-jump-or", 0, 0, 1));
        misses.push(word("far-entry-or", 1, 3, -1));
    }
    misses.push(word("call", 0, 2, 1));
    misses.push(word("exit", 0, 0, 1));
    misses.push(word("main-start", 0, 0, -1));
    for (what, m, p) in &misses {
        match check(&wf::check(m).expect("checked"), p) {
            Ok(_) => panic!("{what}: passed"),
            Err(e) => println!("refused: {what}: {e}"),
        }
    }
}

/// Each placed pair's paths, near and far, proved once.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn backend_flow_lemmas_are_proved() {
    let (_, mut lemmas) = near();
    let mut far = far_programs();
    far.push(no_fall_through());
    lemmas.extend(flows(&far).1);
    let certs: Vec<Certificate> = lemmas
        .iter()
        .map(|pl| flow_lemma(pl).unwrap_or_else(|e| panic!("{pl:?}: {e}")))
        .collect();
    let n = prove_all("backend-flow", &certs, &|_, _| String::new());
    assert_eq!(n, lemmas.len());
}

/// A wrong template is refuted: a `cond-jump` whose taken path is said to
/// fall through, a `cond-entry` said to pass on a zero register from its
/// jump, and a `jump` whose landing is one word late. And the stops
/// (#233): a `cond-jump`'s fall-through said to stop (the run goes on), a
/// `cond-entry`'s stops with the wrong BR (0 from its jump, its jump's
/// offset from the fall-through), and a `far-entry`'s stop at the wrong
/// come-from (with its BR wrong too, or right) or with another branch's
/// offset.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_flow_templates_are_refuted() {
    let (_, mut lemmas) = near();
    let mut far = far_programs();
    far.push(no_fall_through());
    lemmas.extend(flows(&far).1);
    let z3 = crate::support::z3();
    let come = |at, via| To::Come { at, via };
    let wrongs: [(&str, usize, To); 9] = [
        ("cond-jump", 0, To::Land(0, 1)),
        ("cond-entry", 1, To::Land(1, 1)),
        ("jump", 0, To::Land(1, 2)),
        ("cond-jump", 1, come((1, 0), Some((0, 0)))),
        ("cond-entry", 1, come((1, 0), None)),
        ("cond-entry", 3, come((1, 0), Some((0, 0)))),
        ("far-entry", 1, come((1, 1), Some((0, 0)))),
        ("far-entry", 1, come((1, 4), Some((1, 0)))),
        ("far-entry", 3, come((1, 3), None)),
    ];
    for (name, path, to) in wrongs {
        let pl = lemmas
            .iter()
            .find(|p| p.inst.flow == name)
            .expect("an instance");
        let f = FLOWS.iter().find(|f| f.name == name).expect("in the table");
        let mut paths = f.paths.to_vec();
        paths[path].to = to;
        let wrong: &'static Flow = Box::leak(Box::new(Flow {
            paths: Box::leak(paths.into_boxed_slice()),
            ..*f
        }));
        let c = recant_smt::backend_rules::flow_lemma_with(wrong, pl).expect("built");
        let v = cert::prove(&z3, &c).expect("decided");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{name} path {path} to {to:?}: {:?}",
            v.outcome
        );
        println!("refuted: {name} path {path} to {to:?}");
    }
}

/// A stop stated at a word that is not a come-from is refused when its
/// lemma is built (#233 review): `cond-jump`'s first word is a `BNZ`, a
/// branch, not a come-from.
#[test]
fn a_stop_at_a_word_that_is_not_a_come_from_is_refused() {
    let (_, lemmas) = near();
    let pl = lemmas
        .iter()
        .find(|p| p.inst.flow == "cond-jump")
        .expect("an instance");
    let f = FLOWS
        .iter()
        .find(|f| f.name == "cond-jump")
        .expect("in the table");
    let mut paths = f.paths.to_vec();
    paths[1].to = To::Come {
        at: (0, 0),
        via: None,
    };
    let wrong: &'static Flow = Box::leak(Box::new(Flow {
        paths: Box::leak(paths.into_boxed_slice()),
        ..*f
    }));
    let e = recant_smt::backend_rules::flow_lemma_with(wrong, pl).expect_err("refused");
    assert!(e.contains("not a come-from"), "{e}");
}

/// A stated stop leaves every register and data word as it was (#235): a
/// `cond-entry` whose come-from piece negates the condition register
/// first still stops at its come-from (a nonzero word negated is nonzero,
/// and BR is 0), but the register changed, so its lemma is refuted. The
/// lemma takes its words from the template it is given
/// (`backend_place::words_in`), so the near miss is the template's code.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_stop_that_changes_a_register_is_refuted() {
    let (_, lemmas) = near();
    let z3 = crate::support::z3();
    let pl = lemmas
        .iter()
        .find(|p| p.inst.flow == "cond-entry")
        .expect("an instance");
    let f = FLOWS
        .iter()
        .find(|f| f.name == "cond-entry")
        .expect("in the table");
    let negated: &'static Flow = Box::leak(Box::new(Flow {
        pieces: &[&["{s}: BRA {t}"], &["NEG {c}", "{t}: CBNZ {c}, {s}"]],
        paths: &[Path {
            from: (1, 0),
            when: When::NonZero,
            also: When::Any,
            to: To::Come {
                at: (1, 1),
                via: None,
            },
        }],
        ..*f
    }));
    let c = recant_smt::backend_rules::flow_lemma_with(negated, pl).expect("built");
    let v = cert::prove(&z3, &c).expect("decided");
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
    // the same template without the NEG: the stop leaves the machine as it
    // was, so the lemma proves (the near miss is the register, nothing else)
    let kept: &'static Flow = Box::leak(Box::new(Flow {
        pieces: &[&["{s}: BRA {t}"], &["XORI {c}, 0", "{t}: CBNZ {c}, {s}"]],
        ..*negated
    }));
    let c = recant_smt::backend_rules::flow_lemma_with(kept, pl).expect("built");
    let v = cert::prove(&z3, &c).expect("decided");
    assert!(matches!(v.outcome, Outcome::Proved), "{:?}", v.outcome);
}

/// Near misses of the composition alone: the straight-line check's facts
/// changed so that every instance and word still fits. A conditional
/// jump's condition negated with both its landings' (the code would
/// branch to the wrong block, the polarities agree: the landing check
/// refuses it); one landing's negated (the polarity check); a conditional
/// entry's negated with every jump to it (the assertion check). Each is
/// refused, and the program's own facts pass.
#[test]
fn wrong_facts_are_refused() {
    let progs = programs();
    let (m, p) = progs
        .iter()
        .find(|(m, _)| {
            let blocks = &m.main.blocks;
            blocks.iter().any(|b| matches!(b.tail, Link::Fork(_)))
                && blocks.iter().any(|b| matches!(b.head, Link::Fork(_)))
        })
        .expect("a main with a conditional jump and entry");
    let c = wf::check(m).expect("checked");
    let r = check(&c, p).expect("passes");
    let ok = flow_check(m, p, &r.targets, &r.facts);
    assert!(ok.is_ok(), "{ok:?}");
    let blocks = &m.main.blocks;
    let lands = |ls: &[Label], head: bool| -> Vec<usize> {
        (0..blocks.len())
            .filter(|k| {
                let link = if head {
                    &blocks[*k].head
                } else {
                    &blocks[*k].tail
                };
                link.labels().iter().any(|l| ls.contains(l))
            })
            .collect()
    };
    let flip = |facts: &mut Facts, k: usize, tail: bool| {
        let f = facts.get_mut(&("main".to_string(), k)).expect("facts");
        let side = if tail { &mut f.tail } else { &mut f.head };
        *side = side.map(|(r, b, f)| (r, !b, f));
    };
    let jump = (0..blocks.len())
        .find(|k| matches!(blocks[*k].tail, Link::Fork(_)))
        .expect("a fork tail");
    let entry = (0..blocks.len())
        .find(|k| matches!(blocks[*k].head, Link::Fork(_)))
        .expect("a fork head");
    let mut misses: Vec<(&str, Facts)> = Vec::new();
    let mut f = r.facts.clone();
    flip(&mut f, jump, true);
    for d in lands(blocks[jump].tail.labels(), true) {
        flip(&mut f, d, false);
    }
    misses.push(("a conditional jump and its landings negated", f));
    let mut f = r.facts.clone();
    let d = lands(blocks[jump].tail.labels(), true)[0];
    flip(&mut f, d, false);
    misses.push(("one landing negated", f));
    let mut f = r.facts.clone();
    flip(&mut f, entry, false);
    for s in lands(blocks[entry].head.labels(), false) {
        flip(&mut f, s, true);
    }
    misses.push(("a conditional entry and its jumps negated", f));
    for (what, facts) in &misses {
        match flow_check(m, p, &r.targets, facts) {
            Ok(_) => panic!("{what}: passed"),
            Err(e) => println!("refused: {what}: {e}"),
        }
    }
}

/// The placement check (#216, `recant_smt::backend_place`) on the real
/// programs: every placed pair is its canonical instance moved, so the
/// lemmas are fewer than the placements. Near misses are refused: a
/// canonical piece one word off, and a program word one off (wrong
/// offsets), and a piece moved in the program but not its start; another
/// template of the same shape, as the lemma or as the cited one (a wrong
/// template); another register, either way; and a call, whose words read
/// absolute label indices, moved by one word (a wrong base), with its
/// callee one word off, or moved with its callee.
#[test]
fn the_placement_check_passes_real_instances_and_refuses_near_misses() {
    use recant_smt::backend_place as place;
    let mut progs = programs();
    progs.push(no_fall_through());
    let (mut placed, mut canon) = (0, BTreeSet::new());
    let refused = |what: &str, c: &Placed, pl: &Placed, pi: &BTreeMap<u32, u32>, prog: &[u32]| {
        match place::moved(c, pl, pi, prog) {
            Ok(()) => panic!("{what}: passed"),
            Err(e) => println!("refused: {what}: {e}"),
        }
    };
    let mut seen = BTreeSet::new();
    for (m, p) in &progs {
        let r = check(&wf::check(m).expect("checked"), p).unwrap_or_else(|e| panic!("{e}"));
        let prog = &p.program.machine.prog;
        placed += r.flow_placed.len();
        canon.extend(place::lemmas(&r.flow_placed, prog).unwrap_or_else(|e| panic!("{e}")));
        for pl in &r.flow_placed {
            let name = pl.inst.flow.as_str();
            // call code (#396: its stretches) stays at its real indices:
            // below
            let stretches =
                recant_backend::rules::flows::flow(name).is_some_and(|f| !f.links.is_empty());
            if stretches || !seen.insert(name.to_string()) {
                continue;
            }
            let (c, pi) = place::canonical(pl).expect("canonical");
            for k in 0..c.at.len() {
                let mut off = c.clone();
                off.at[k] += 1;
                refused(
                    &format!("{name} piece {k} one word off"),
                    &off,
                    pl,
                    &pi,
                    prog,
                );
            }
            for k in 0..pl.at.len() {
                let word = moved(p, pl.at[k], 1);
                let what = format!("{name} piece {k}'s first word one off");
                refused(&what, &c, pl, &pi, &word.program.machine.prog);
            }
            // the program's words moved with the piece, its start not
            let mut off = c.clone();
            off.at[1] += 1;
            let d = pl.at[0].wrapping_sub(off.at[0]);
            let mut prog2 = prog.clone();
            for (a, w) in words(&off, &|_| None).expect("words") {
                prog2[a.wrapping_add(d) as usize] = w;
            }
            let what = format!("{name} piece 1 moved in the program, not its start");
            refused(&what, &off, pl, &pi, &prog2);
            let other = match name {
                "cond-jump" => "cond-entry",
                "cond-entry" => "cond-jump",
                _ => continue,
            };
            let mut wrong = c.clone();
            wrong.inst.flow = other.into();
            refused(&format!("{name}'s lemma of {other}"), &wrong, pl, &pi, prog);
            let mut cites = pl.clone();
            cites.inst.flow = other.into();
            refused(&format!("{name} cited as {other}"), &c, &cites, &pi, prog);
            let mut regs = pi.clone();
            regs.insert(1, pi[&1] - 1);
            refused(
                &format!("{name} renamed to another register"),
                &c,
                pl,
                &regs,
                prog,
            );
            let mut cites = pl.clone();
            cites.inst.regs[0] = recant_emu::isa::Reg::from_bits(pi[&1] - 1);
            refused(
                &format!("{name} citing another register"),
                &c,
                &cites,
                &pi,
                prog,
            );
        }
    }
    println!("{placed} placed pairs, {} lemmas", canon.len());
    assert!(canon.len() < placed);
    assert!(seen.contains("cond-jump") && seen.contains("cond-entry"));
    // a near call: its words name its callee's entry and exit
    let (_, p, i) = with_flow(&progs, "call");
    let prog = &p.program.machine.prog;
    let inst = &p.flows[i].inst;
    let f = FLOWS
        .iter()
        .find(|f| f.name == "call")
        .expect("in the table");
    let labels = &p.program.labels;
    let outside = recant_smt::backend_link::outside(f, inst, labels).expect("outside");
    let pl = Placed {
        inst: inst.clone(),
        at: vec![labels[&inst.labels[2]] - 1],
        outside,
    };
    let (c, pi) = place::canonical(&pl).expect("canonical");
    assert_eq!(c, pl, "a call is its own canonical instance");
    place::moved(&c, &pl, &pi, prog).unwrap_or_else(|e| panic!("{e}"));
    let mut base = c.clone();
    base.at[0] += 1;
    refused("a call one word off", &base, &pl, &pi, prog);
    let mut callee = c.clone();
    callee.outside[0].1 += 1;
    refused(
        "a call with its callee one word off",
        &callee,
        &pl,
        &pi,
        prog,
    );
    let mut both = base.clone();
    for o in &mut both.outside {
        o.1 += 1;
    }
    refused("a call moved with its callee", &both, &pl, &pi, prog);
}

/// Structural check enforces the #689 rule on `main`'s stack prologue/epilogue:
/// leaf `main` with `stack_start > 0` must omit `main-start`/`main-end` and
/// finish with `main-halt`, while calling `main` with `stack_start > 0` must
/// keep `main-start` and `main-end`.
#[test]
fn leaf_and_calling_main_stack_prologues_are_enforced() {
    use recant_backend::rules::flows::FlowInst;
    use recant_backend::{FlowStep, Target, compile_mem};

    let compile_src = |src: &str, msize: u32| -> (Module, Compiled) {
        let p = recant_syntax::parse(src).expect("parses");
        let m = lower(&p).expect("lowers");
        let c = compile_mem(&wf::check(&m).expect("checked"), msize).expect("compiles");
        (m, c)
    };
    let check_ok = |m: &Module, p: &Compiled| check(&wf::check(m).expect("checked"), p);

    // 1. Leaf `main` with memory (`stack_start > 0`), plus an uncalled helper.
    let (leaf_m, leaf_p) = compile_src(
        "x\nprocedure unused\n  x += 1\nprocedure main\n  x <=> m[0]\n",
        1,
    );
    assert!(leaf_p.layout.stack_start() > 0);
    check_ok(&leaf_m, &leaf_p).expect("leaf main passes");
    assert!(
        !leaf_p
            .flows
            .iter()
            .any(|f| f.inst.flow == "main-start" || f.inst.flow == "main-end")
    );
    assert!(leaf_p.flows.iter().any(|f| f.inst.flow == "main-halt"));

    // Negative: splicing a matching `main-start` at PC 0 and replacing
    // `main-halt` with `main-end` on a leaf `main` must be refused by the
    // `main` begin-block rule (not by a word or label mismatch).
    let mut forged_leaf = leaf_p.clone();
    let ss = forged_leaf.layout.stack_start();
    let sp = recant_backend::regs::stack();
    let start_word = encode(Instr::Addi {
        d: sp,
        imm: ss as u16,
    });
    let end_word = encode(Instr::Addi {
        d: sp,
        imm: (-(ss as i32)) as u16,
    });
    forged_leaf.program.machine.prog.insert(0, start_word);
    for l in forged_leaf.program.labels.values_mut() {
        *l += 1;
    }
    let exit_pc = forged_leaf.program.labels[&Target::Main.exit()];
    forged_leaf
        .program
        .machine
        .prog
        .insert(exit_pc as usize, end_word);
    for l in forged_leaf.program.labels.values_mut() {
        if *l >= exit_pc {
            *l += 1;
        }
    }
    forged_leaf.flows.push(FlowStep {
        target: Target::Main,
        inst: FlowInst::of("main-start", vec![sp], vec![], ss),
    });
    let halt = forged_leaf
        .flows
        .iter_mut()
        .find(|f| f.inst.flow == "main-halt")
        .expect("main-halt");
    halt.inst = FlowInst::of("main-end", vec![sp], vec![Target::Main.exit()], ss);
    let err = check_ok(&leaf_m, &forged_leaf)
        .expect_err("leaf main with forged main-start/main-end must be refused");
    assert!(
        err.contains("begin block starts at 1, not 0"),
        "unexpected refusal: {err}"
    );

    // Negative: keeping leaf `main` at PC 0 but replacing `main-halt` with a
    // matching `main-end` must be refused at `main`'s exit.
    let mut forged_end = leaf_p.clone();
    let exit_pc = forged_end.program.labels[&Target::Main.exit()];
    forged_end
        .program
        .machine
        .prog
        .insert(exit_pc as usize, end_word);
    for l in forged_end.program.labels.values_mut() {
        if *l >= exit_pc {
            *l += 1;
        }
    }
    let halt = forged_end
        .flows
        .iter_mut()
        .find(|f| f.inst.flow == "main-halt")
        .expect("main-halt");
    halt.inst = FlowInst::of("main-end", vec![sp], vec![Target::Main.exit()], ss);
    let err =
        check_ok(&leaf_m, &forged_end).expect_err("leaf main with forged main-end must be refused");
    assert!(
        err.contains("want [\"main-halt\"]"),
        "unexpected refusal: {err}"
    );

    // 2. Calling `main` with memory (`stack_start > 0`).
    let (call_m, call_p) = compile_src(
        "x\nprocedure helper\n  x <=> m[0]\nprocedure main\n  call helper\n",
        1,
    );
    assert!(call_p.layout.stack_start() > 0);
    check_ok(&call_m, &call_p).expect("calling main passes");
    assert!(call_p.flows.iter().any(|f| f.inst.flow == "main-start"));
    assert!(call_p.flows.iter().any(|f| f.inst.flow == "main-end"));

    // Negative: dropping `main-start` from a calling `main` must be refused.
    let mut no_start = call_p.clone();
    no_start.flows.retain(|f| f.inst.flow != "main-start");
    no_start.program.machine.prog.remove(0);
    for l in no_start.program.labels.values_mut() {
        *l -= 1;
    }
    let err =
        check_ok(&call_m, &no_start).expect_err("calling main without main-start must be refused");
    assert!(
        err.contains("want [\"main-start\"]"),
        "unexpected refusal: {err}"
    );

    // Negative: replacing `main-end` with a matching `main-halt` on a calling
    // `main` must be refused at `main`'s exit (re-encode `call` offsets after
    // removing `main-end`'s `ADDI`, so every other piece still matches).
    let mut halt_call = call_p.clone();
    let halt_pc = halt_call.program.labels[&Target::Main.exit()];
    halt_call
        .program
        .machine
        .prog
        .remove((halt_pc - 1) as usize);
    for l in halt_call.program.labels.values_mut() {
        if *l >= halt_pc {
            *l -= 1;
        }
    }
    let end = halt_call
        .flows
        .iter_mut()
        .find(|f| f.inst.flow == "main-end")
        .expect("main-end");
    end.inst = FlowInst::of("main-halt", vec![], vec![Target::Main.exit()], 0);
    let call_inst = halt_call
        .flows
        .iter()
        .find(|f| f.inst.flow == "call")
        .expect("call")
        .inst
        .clone();
    let call_f = FLOWS
        .iter()
        .find(|f| f.name == "call")
        .expect("call template");
    let call_labels = &halt_call.program.labels;
    let call_pl = Placed {
        at: vec![call_labels[&call_inst.labels[2]] - 1],
        outside: recant_smt::backend_link::outside(call_f, &call_inst, call_labels)
            .expect("outside"),
        inst: call_inst,
    };
    for (pc, w) in words(&call_pl, &|n| call_labels.get(n).copied()).expect("words") {
        halt_call.program.machine.prog[pc as usize] = w;
    }
    let err = check_ok(&call_m, &halt_call)
        .expect_err("calling main with main-halt instead of main-end must be refused");
    assert!(
        err.contains("want [\"main-end\"]"),
        "unexpected refusal: {err}"
    );

    // 3. `uncall` in `main` counts as a call (keeps `main-start` and `main-end`),
    // while a spilled leaf `main` with a loop omits both.
    let (uncall_mem_m, uncall_mem_p) = compile_src(
        "x\nprocedure helper\n  x <=> m[0]\nprocedure main\n  uncall helper\n",
        1,
    );
    check_ok(&uncall_mem_m, &uncall_mem_p).expect("uncall memory main passes");
    assert!(
        uncall_mem_p
            .flows
            .iter()
            .any(|f| f.inst.flow == "main-start")
    );
    assert!(uncall_mem_p.flows.iter().any(|f| f.inst.flow == "main-end"));

    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let spilled_loop_src = format!(
        "{}\n\nprocedure main\n  from v0 == 0 do\n    v0 += 1;\n    v29 += 1\n  loop skip until v0 == 3\n",
        vars.join(" ")
    );
    let (sl_m, sl_p) = compile_src(&spilled_loop_src, 0);
    assert!(sl_p.layout.is_spilled() && sl_p.layout.stack_start() > 0);
    check_ok(&sl_m, &sl_p).expect("spilled leaf loop main passes");
    assert!(
        !sl_p
            .flows
            .iter()
            .any(|f| f.inst.flow == "main-start" || f.inst.flow == "main-end")
    );
    assert!(sl_p.flows.iter().any(|f| f.inst.flow == "main-halt"));
}

/// Z3 regression for #689: spilled leaf `main` (with a loop) and `uncall` in
/// `main` (memory-backed and spilled) prove forward, backward, and inverse
/// simulation certificates.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn spilled_leaf_and_uncall_main_simulation_certificates_prove() {
    use recant_backend::compile_mem;
    use recant_smt::sim_backend::{backend, backend_back, backend_backward};

    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let vars_line = vars.join(" ");
    let cases = [
        (
            "spilled leaf loop",
            format!(
                "{vars_line}\n\nprocedure main\n  from v0 == 0 do\n    v0 += 1;\n    v29 += 1\n  loop skip until v0 == 3\n"
            ),
            0u32,
        ),
        (
            "uncall memory main",
            "x\nprocedure helper\n  x <=> m[0]\nprocedure main\n  uncall helper\n".to_string(),
            1u32,
        ),
        (
            "uncall spilled main",
            format!(
                "{vars_line}\n\nprocedure helper\n  v29 += 1\nprocedure main\n  uncall helper\n"
            ),
            0u32,
        ),
    ];
    let mut certs = Vec::new();
    for (name, src, msize) in &cases {
        let p = recant_syntax::parse(src).expect("parses");
        let m = lower(&p).expect("lowers");
        let c = wf::check(&m).expect("checked");
        let comp = compile_mem(&c, *msize).expect("compiles");
        check(&c, &comp).unwrap_or_else(|e| panic!("{name}: {e}"));
        certs.push(backend(&c, &comp, &format!("{name} fwd")).expect("fwd cert"));
        certs.push(backend_back(&c, &comp, &format!("{name} inv")).expect("inv cert"));
        certs.push(backend_backward(&c, &comp, &format!("{name} bwd")).expect("bwd cert"));
    }
    let n = prove_all("leaf-and-uncall-main", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// Structural check positives and near-miss refusals for #692 (out-of-line
/// `if` arms and direct resident-variable branches; in memory modules too,
/// #784).
#[test]
fn direct_resident_branches_and_out_of_line_if_checks_and_refusals() {
    use recant_backend::{At, compile_mem};
    use recant_emu::isa::Reg;

    let compile_src = |src: &str, msize: u32| {
        let p = recant_syntax::parse(src).expect("parses");
        let m = lower(&p).expect("lowers");
        let c = wf::check(&m).expect("checked");
        let comp = compile_mem(&c, msize).expect("compiles");
        (m, comp)
    };
    let check_ok = |m: &Module, p: &Compiled| check(&wf::check(m).expect("checked"), p);

    // 1. Positive: all five syntactic forms, inverted `if` (`uncall`), and
    // direct-branch loop in words-only mode pass `backend_struct::check`.
    for src in [
        "x y\nprocedure main\n  if x then y += 1 else y += 2 fi x\n",
        "x y\nprocedure main\n  if !!x then y += 1 else y += 2 fi !!x\n",
        "x y\nprocedure main\n  if !(x == 0) then y += 1 else y += 2 fi !(x == 0)\n",
        "x y\nprocedure main\n  if !x then y += 1 else y += 2 fi !x\n",
        "x y\nprocedure main\n  if x == 0 then y += 1 else y += 2 fi x == 0\n",
        "x y\nprocedure f\n  if x then y += 1 else y += 2 fi x\nprocedure main\n  uncall f\n",
        "x y\nprocedure main\n  from x == 0 do x += 1 loop skip until y\n",
    ] {
        let (m, p) = compile_src(src, 0);
        check_ok(&m, &p).unwrap_or_else(|e| panic!("failed on {src}: {e}"));
    }

    // 2. Negative: patch BOTH `flows` and the assembled `BNZ` word of `if x`
    // to test another resident variable (`r2` instead of `r1`) -> refused by
    // `backend_flow::follow`.
    let (m, p) = compile_src(
        "x y\nprocedure main\n  if x then y += 1 else y += 2 fi x\n",
        0,
    );
    let mut wrong_reg = p.clone();
    let idx = wrong_reg
        .flows
        .iter()
        .position(|f| f.inst.flow == "cond-jump")
        .expect("cond-jump");
    assert_eq!(wrong_reg.flows[idx].inst.regs[0], Reg::from_bits(1));
    wrong_reg.flows[idx].inst.regs[0] = Reg::from_bits(2);
    let s_pc = wrong_reg.program.labels[&wrong_reg.flows[idx].inst.labels[0]];
    let w = &mut wrong_reg.program.machine.prog[s_pc as usize];
    *w = encode(match decode(*w) {
        Instr::Bnz { off, .. } => Instr::Bnz {
            s: Reg::from_bits(2),
            off,
        },
        other => panic!("expected BNZ at {s_pc}, got {other:?}"),
    });
    let err = check_ok(&m, &wrong_reg).expect_err("wrong resident reg must be refused");
    assert!(
        err.contains("c is r2, not r1"),
        "unexpected wrong-reg refusal: {err}"
    );

    // 3. Memory-backed program: branches directly on resident `r1` (#784)
    // and passes; patched to test another resident variable (`r2`) ->
    // refused by `backend_flow::follow`.
    let (mem_m, mem_p) = compile_src(
        "x y\nprocedure main\n  if x then y <=> m[0] else y += 1 fi x\n",
        1,
    );
    check_ok(&mem_m, &mem_p).expect("memory if passes");
    let mut mem_direct = mem_p.clone();
    let midx = mem_direct
        .flows
        .iter()
        .position(|f| f.inst.flow == "cond-jump")
        .expect("memory cond-jump");
    assert_eq!(mem_direct.flows[midx].inst.regs[0], Reg::from_bits(1));
    mem_direct.flows[midx].inst.regs[0] = Reg::from_bits(2);
    let ms_pc = mem_direct.program.labels[&mem_direct.flows[midx].inst.labels[0]];
    let mw = &mut mem_direct.program.machine.prog[ms_pc as usize];
    *mw = encode(match decode(*mw) {
        Instr::Bnz { off, .. } => Instr::Bnz {
            s: Reg::from_bits(2),
            off,
        },
        other => panic!("expected BNZ at {ms_pc}, got {other:?}"),
    });
    let err = check_ok(&mem_m, &mem_direct)
        .expect_err("wrong resident reg in memory program must be refused");
    assert!(
        err.contains("c is r2, not r1"),
        "unexpected memory wrong-reg refusal: {err}"
    );

    // 4. Negative: spilled variable (`Home::Word`) with empty tail step ->
    // refused by `backend_struct_cond::Check::cond`.
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (0..22)
        .flat_map(|i| std::iter::repeat_n(format!("v{i} += 1"), 10))
        .collect();
    let sp_src = format!(
        "{}\nprocedure main\n  {};\n  if v29 then v1 += 1 else v1 += 2 fi v29\n",
        vars.join(" "),
        hot.join("; ")
    );
    let (sp_m, sp_p) = compile_src(&sp_src, 0);
    assert!(matches!(
        sp_p.layout.home(29),
        recant_backend::regs::Home::Word(_)
    ));
    check_ok(&sp_m, &sp_p).expect("spilled var if passes");
    let mut empty_sp = sp_p.clone();
    let tail_step = empty_sp
        .steps
        .iter_mut()
        .find(|s| s.block == 0 && s.at == At::Tail)
        .expect("block 0 tail step");
    tail_step.insts.clear();
    let err = check_ok(&sp_m, &empty_sp).expect_err("empty step for spilled var must be refused");
    assert!(
        err.contains("do not compute the condition"),
        "unexpected spilled-empty refusal: {err}"
    );

    // 5. Negative: wrong polarity in `BlockFacts` (head vs tail mismatch on a
    // direct branch) -> refused by `backend_flow`.
    let r = check_ok(&m, &p).expect("if x passes");
    let mut bad_facts = r.facts.clone();
    let f0 = bad_facts
        .get_mut(&("main".to_string(), 0))
        .expect("block 0 facts");
    f0.tail = f0.tail.map(|(reg, neg, form)| (reg, !neg, form));
    let err = flow_check(&m, &p, &r.targets, &bad_facts)
        .expect_err("flipped polarity on direct branch must be refused");
    assert!(
        err.contains("clears another condition"),
        "unexpected polarity refusal: {err}"
    );
}

/// Z3 regression for #692: whole-run (`backend`, `backend_back`) and
/// simulation (`sim_backend::backend`, `backend_back`, `backend_backward`)
/// certificates prove on direct resident-variable branches and out-of-line
/// `if` arms (forward, inverted via `uncall`, false `SAssert`, loops, and
/// spilled words-only layouts).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn direct_resident_branches_simulation_certificates_prove() {
    use recant_backend::compile_mem;
    use recant_smt::backend_cert::{backend as whole_fwd, backend_back as whole_back};
    use recant_smt::sim_backend::{backend, backend_back, backend_backward};

    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let vars_line = vars.join(" ");
    let cases = [
        (
            "direct if",
            "x y\nprocedure main\n  if x then y += 1 else y += 2 fi x\n".to_string(),
            true,
        ),
        (
            "direct negated if (out-of-line else)",
            "x y\nprocedure main\n  if !x then y += 1 else y += 2 fi !x\n".to_string(),
            true,
        ),
        (
            "direct if with sassert",
            "x y\nprocedure main\n  if x then y += 1 else y += 2 fi y\n".to_string(),
            true,
        ),
        (
            "direct inverted if",
            "x y\nprocedure f\n  if x then y += 1 else y += 2 fi x\nprocedure main\n  uncall f\n"
                .to_string(),
            true,
        ),
        (
            "direct inverted negated if",
            "x y\nprocedure f\n  if x == 0 then y += 1 else y += 2 fi x == 0\nprocedure main\n  uncall f\n"
                .to_string(),
            true,
        ),
        (
            "direct loop",
            "x y\nprocedure main\n  from x == 0 do x += 1 loop skip until y\n".to_string(),
            false,
        ),
        (
            "direct spilled words-only",
            format!("{vars_line}\nprocedure main\n  if v0 then v29 += 1 else v29 += 2 fi v0\n"),
            true,
        ),
    ];
    let mut certs = Vec::new();
    for (name, src, whole) in &cases {
        let p = recant_syntax::parse(src).expect("parses");
        let m = lower(&p).expect("lowers");
        let c = wf::check(&m).expect("checked");
        let comp = compile_mem(&c, 0).expect("compiles");
        check(&c, &comp).unwrap_or_else(|e| panic!("{name}: {e}"));
        if *whole {
            certs.push(whole_fwd(&c, &comp, &format!("{name} whole")).expect("whole fwd"));
            certs.push(whole_back(&comp, &format!("{name} whole back")).expect("whole back"));
        }
        certs.push(backend(&c, &comp, &format!("{name} sim")).expect("sim fwd"));
        certs.push(backend_back(&c, &comp, &format!("{name} sim inv")).expect("sim inv"));
        certs.push(backend_backward(&c, &comp, &format!("{name} sim bwd")).expect("sim bwd"));
    }
    let n = prove_all("direct-resident-branches", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}
