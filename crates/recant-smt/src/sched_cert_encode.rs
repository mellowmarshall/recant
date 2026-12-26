use crate::cert::{Certificate, Claim, two_checks};
use crate::machine::{self, Code, Event, Mem, PARK};
use crate::rmir::{self, EncodeError, Run, Start, Target};
use crate::rmir_block::{Blocks, Via};
use crate::rmir_state::Side;
use crate::rmir_word::{Words, truth};
use crate::sched_cert_units::{Piece, link_shape};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_mir::ir::{Block, Dir, Instr, Link, Module, Proc, Value};
use recant_mir::wf::{self, Checked};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(crate) fn inlined_block_certs(
    before: &Module,
    after: &Module,
    proc_name: &str,
    x: &Block,
    y: &Block,
    module_parks: bool,
    name: &str,
) -> Result<Vec<Certificate>, EncodeError> {
    let strip = |b: &Block| Block {
        head: Link::Ends(b.head.values().clone()),
        body: b.body.clone(),
        tail: Link::Ends(b.tail.values().clone()),
    };
    let px = Piece {
        blocks: vec![strip(x)],
        head: x.head.clone(),
        tail: x.tail.clone(),
    };
    let py = Piece {
        blocks: vec![strip(y)],
        head: y.head.clone(),
        tail: y.tail.clone(),
    };
    piece_certs((before, after), proc_name, (&px, &py), module_parks, name)
}

pub(crate) fn piece_certs(
    (before, after): (&Module, &Module),
    proc_name: &str,
    (x, y): (&Piece, &Piece),
    module_parks: bool,
    name: &str,
) -> Result<Vec<Certificate>, EncodeError> {
    if x.head != y.head || link_shape(&x.tail) != link_shape(&y.tail) {
        return Err(EncodeError::Malformed {
            proc: proc_name.to_string(),
            msg: format!("{name}: unit head or tail shape changed across schedule"),
        });
    }
    let to_mod = |m: &Module, blocks: &[Block]| Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: Proc {
            borrowed: Vec::new(),
            name: "sched_unit".to_string(),
            blocks: blocks.iter().cloned().map(Arc::new).collect(),
        },
    };
    let (ma, mb) = (to_mod(before, &x.blocks), to_mod(after, &y.blocks));
    let ca = wf::check(&ma).map_err(|e| EncodeError::Malformed {
        proc: proc_name.to_string(),
        msg: format!("{e:?}"),
    })?;
    let cb = wf::check(&mb).map_err(|e| EncodeError::Malformed {
        proc: proc_name.to_string(),
        msg: format!("{e:?}"),
    })?;
    let machine_run = module_parks || piece_uses_machine(before, x) || piece_uses_machine(after, y);
    let needs_bwd = machine_run || piece_has_stops_or_forks(x) || piece_has_stops_or_forks(y);
    let mut out = vec![piece_dir_cert(
        (&ca, &cb),
        proc_name,
        (x, y),
        Dir::Forward,
        machine_run,
        name,
    )?];
    if needs_bwd {
        let bname = format!("{name} backward");
        out.push(piece_dir_cert(
            (&ca, &cb),
            proc_name,
            (x, y),
            Dir::Backward,
            machine_run,
            &bname,
        )?);
    }
    Ok(out)
}

fn piece_dir_cert(
    (ca, cb): (&Checked, &Checked),
    proc_name: &str,
    (x, y): (&Piece, &Piece),
    dir: Dir,
    machine_run: bool,
    name: &str,
) -> Result<Certificate, EncodeError> {
    let (entry_a, entry_b, exit_a, exit_b) = match dir {
        Dir::Forward => (&x.head, &y.head, &x.tail, &y.tail),
        Dir::Backward => (&x.tail, &y.tail, &x.head, &y.head),
    };
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt sched unit certificate ({dir:?}): {name}\n\
         claim: scheduled unit matches original on entry stops, body stops, end store/flags/memory, and exit branch condition"
    ));
    let n = ca.module().vars.len();
    let words: Vec<String> = (0..n)
        .map(|i| s.declare(&format!("h{i}"), Sort::Bv(32)))
        .collect();
    let mut inputs = words.clone();
    let (flags, mem) = if machine_run {
        let fs: Vec<String> = (0..n).map(|i| s.declare(&format!("f{i}"), PARK)).collect();
        let size = s.declare("msize", Sort::Bv(32));
        let array = s.declare("m", Sort::Mem);
        inputs.extend(fs.iter().cloned());
        inputs.push(size.clone());
        (fs, Some(Mem { array, size }))
    } else {
        (Vec::new(), None)
    };
    let via = match entry_a {
        Link::Ends(_) => Via::Begin,
        Link::Jump(l, _) => Via::Label(*l),
        Link::Fork(_) => {
            let first = s.declare("first", Sort::Bool);
            inputs.push(first.clone());
            Via::First(first)
        }
    };
    let blocks_enc = Blocks::default();
    let (e_a, e_b) = encode_entry_pair(
        &mut s,
        &blocks_enc,
        proc_name,
        (entry_a, entry_b, &via),
        (&words, &flags, machine_run),
    )?;
    let (ra, rb) = if let Some(mem) = mem {
        let start = Start {
            words: words.clone(),
            parks: flags,
            mem,
        };
        (
            rmir::encode_machine(&mut s, ca, Target::Main, dir, &start)?,
            rmir::encode_machine(&mut s, cb, Target::Main, dir, &start)?,
        )
    } else {
        (
            rmir::encode(&mut s, ca, Target::Main, dir, &words)?,
            rmir::encode(&mut s, cb, Target::Main, dir, &words)?,
        )
    };
    let (exit_cond_a, exit_ev_a) = encode_exit(&mut s, proc_name, exit_a, &ra, machine_run)?;
    let (exit_cond_b, exit_ev_b) = encode_exit(&mut s, proc_name, exit_b, &rb, machine_run)?;

    let mut all_a = e_a.clone();
    all_a.push((not(&ra.ok), ra.stop.clone()));
    if let Some(ev) = exit_ev_a {
        all_a.push(ev);
    }
    let mut all_b = e_b;
    all_b.push((not(&rb.ok), rb.stop.clone()));
    if let Some(ev) = exit_ev_b {
        all_b.push(ev);
    }
    let ((stop_a, code_a), (stop_b, code_b)) = (machine::first(&all_a), machine::first(&all_b));
    let ok_a = not(&stop_a);
    let ok_b = not(&stop_b);
    if machine_run {
        let parked = Code::Parked.lit();
        let sparked = |st: &str, cd: &str| and(&[st.to_string(), eq(cd, &parked)]);
        s.assert_named(
            "park_checked",
            &and(&[
                not(&sparked(&stop_a, &code_a)),
                not(&sparked(&stop_b, &code_b)),
            ]),
        );
    }
    let mut end_eqs: Vec<String> = ra
        .store
        .iter()
        .zip(&rb.store)
        .map(|(a, b)| eq(a, b))
        .collect();
    if machine_run {
        end_eqs.extend(ra.parks.iter().zip(&rb.parks).map(|(a, b)| eq(a, b)));
        if let (Some(a), Some(b)) = (&ra.mem, &rb.mem) {
            end_eqs.push(eq(a, b));
        }
    }
    if let (Some(ca_cond), Some(cb_cond)) = (exit_cond_a, exit_cond_b) {
        end_eqs.push(eq(&ca_cond, &cb_cond));
    }
    let claims = vec![
        eq(&ok_a, &ok_b),
        app("=>", &[&stop_a, &eq(&code_a, &code_b)]),
        app("=>", &[&ok_a, &and(&end_eqs)]),
    ];
    if inputs.is_empty() {
        inputs.push(s.declare("k0", Sort::Bv(1)));
    }
    let mut premises = s.clone();
    if ra.must_stop {
        let entry_stops: Vec<String> = e_a.into_iter().map(|(c, _)| c).collect();
        premises.assert_named("sched_reachable", &not(&machine::any(&entry_stops)));
    } else {
        premises.assert_named("sched_reachable", &ok_a);
    }
    s.assert_named("sched_unit_differs", &not(&and(&claims)));
    Ok(Certificate {
        claim: Claim::Sched,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

fn encode_entry_pair(
    s: &mut Script,
    blocks: &Blocks,
    proc_name: &str,
    (entry_a, entry_b, via): (&Link, &Link, &Via),
    (words, flags, machine_run): (&[String], &[String], bool),
) -> Result<(Vec<Event>, Vec<Event>), EncodeError> {
    if machine_run {
        let ea = blocks.entry(s, proc_name, (entry_a, via), words, flags)?;
        let eb = if entry_a == entry_b {
            ea.clone()
        } else {
            blocks.entry(s, proc_name, (entry_b, via), words, flags)?
        };
        return Ok((ea, eb));
    }
    let ha = blocks.assertion(s, proc_name, entry_a, via, words)?;
    let hb = if entry_a == entry_b {
        ha.clone()
    } else {
        blocks.assertion(s, proc_name, entry_b, via, words)?
    };
    let to_ev = |h: String| {
        if h == "true" {
            Vec::new()
        } else {
            vec![(not(&h), Code::Assert.lit())]
        }
    };
    Ok((to_ev(ha), to_ev(hb)))
}

fn encode_exit(
    s: &mut Script,
    proc_name: &str,
    exit: &Link,
    run: &Run,
    machine_run: bool,
) -> Result<(Option<String>, Option<Event>), EncodeError> {
    let Link::Fork(f) = exit else {
        return Ok((None, None));
    };
    let env: HashMap<Value, String> = f.values.iter().zip(run.store.iter().cloned()).collect();
    let empty = HashMap::new();
    let cond = truth(
        &Words {
            proc: proc_name,
            env: &env,
            flags: &empty,
        }
        .expr(&f.cond)?,
    );
    let def = s.define("xc", Sort::Bool, &cond);
    let ev = if machine_run {
        let mut side = Side::machine(f.values.iter(), &run.parks, None);
        Some(side.check(&f.cond))
    } else {
        None
    };
    Ok((Some(def), ev))
}

fn piece_has_stops_or_forks(p: &Piece) -> bool {
    p.blocks.len() > 1
        || matches!(p.head, Link::Fork(_))
        || matches!(p.tail, Link::Fork(_))
        || p.blocks.iter().any(|b| {
            b.body
                .iter()
                .any(|i| matches!(i, Instr::Update { e, .. } if e.can_assert()))
        })
}

fn piece_uses_machine(m: &Module, p: &Piece) -> bool {
    p.blocks.iter().any(|b| block_uses_machine(m, b))
}

fn block_uses_machine(m: &Module, b: &Block) -> bool {
    let mut seen = HashSet::new();
    let mut work = Vec::new();
    for i in &b.body {
        match i {
            Instr::Mem { .. } | Instr::Flag { .. } => return true,
            Instr::Update { e, .. } if e.can_assert() => return true,
            Instr::Call { proc, .. } if seen.insert(*proc) => work.push(*proc),
            _ => {}
        }
    }
    while let Some(pid) = work.pop() {
        for blk in &m.procs[pid].blocks {
            for i in &blk.body {
                match i {
                    Instr::Mem { .. } | Instr::Flag { .. } => return true,
                    Instr::Update { e, .. } if e.can_assert() => return true,
                    Instr::Call { proc, .. } if seen.insert(*proc) => work.push(*proc),
                    _ => {}
                }
            }
        }
    }
    false
}
