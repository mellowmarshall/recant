use super::*;

/// Block `b` as `main` of a module with the store and procedure table of `m`:
/// entered at `begin` with its head values, left at `end` with its tail
/// values (a conditional tail's choice is a function of those words).
pub(super) fn block_module(m: &Module, b: &Block) -> Module {
    Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: Proc {
            borrowed: Vec::new(),
            name: "pass3_block".to_string(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(b.head.values().to_vec()),
                body: b.body.clone(),
                tail: Link::Ends(b.tail.values().to_vec()),
            })],
        },
    }
}

/// The `QF_BV` certificate that block `y` (of `after`) equals block `x` (of
/// `before`) with every call inlined: from the same free words, both runs end
/// or stop alike, with the same stop code and, when they end, the same words.
pub(super) fn inlined_cert(
    before: &Module,
    after: &Module,
    x: &Block,
    y: &Block,
    name: &str,
) -> Certificate {
    let (ma, mb) = (block_module(before, x), block_module(after, y));
    let ca = wf::check(&ma).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let cb = wf::check(&mb).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt pass3 inlined-call certificate: {name}\nclaim: from every store, the scheduled block (callees inlined) ends or stops as the original, with the same stop code and end words\nthe first check-sat must be sat, the second unsat"
    ));
    let words: Vec<String> = (0..before.vars.len())
        .map(|i| s.declare(&format!("h{i}"), Sort::Bv(32)))
        .collect();
    let ra = encode(&mut s, &ca, Target::Main, Dir::Forward, &words)
        .unwrap_or_else(|e| panic!("{name}: original: {e}"));
    let rb = encode(&mut s, &cb, Target::Main, Dir::Forward, &words)
        .unwrap_or_else(|e| panic!("{name}: scheduled: {e}"));
    let mut claims = vec![
        eq(&ra.ok, &rb.ok),
        app("=>", &[&not(&ra.ok), &eq(&ra.stop, &rb.stop)]),
    ];
    claims.extend(
        ra.store
            .iter()
            .zip(&rb.store)
            .map(|(a, b)| app("=>", &[&ra.ok, &eq(a, b)])),
    );
    let premises = s.clone();
    s.assert_named("pass3_differs", &not(&and(&claims)));
    Certificate {
        claim: Claim::Rewrite,
        name: name.to_string(),
        query: format!(
            "{}(check-sat)\n(reset)\n{}(check-sat)\n",
            premises.text(),
            s.text()
        ),
        inputs: words,
        lemmas: Vec::new(),
        refine: None,
    }
}

/// The store slot of every value of `blocks` (one procedure's blocks):
/// heads by position, results by their source's slot.
fn slots_of<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> HashMap<Value, usize> {
    let mut slot = HashMap::new();
    for b in blocks {
        slot.extend(b.head.values().iter().enumerate().map(|(s, &v)| (v, s)));
        for i in &b.body {
            match i {
                Instr::Update { dst, src, .. }
                | Instr::Mem { dst, src, .. }
                | Instr::Flag { dst, src, .. } => {
                    let s = slot[src];
                    slot.insert(*dst, s);
                }
                Instr::Swap { dst, src } => {
                    let (a, c) = (slot[&src.0], slot[&src.1]);
                    slot.insert(dst.0, a);
                    slot.insert(dst.1, c);
                }
                Instr::Call { results, .. } => {
                    slot.extend(results.iter().enumerate().map(|(s, &v)| (v, s)));
                }
            }
        }
    }
    slot
}

/// The pieces of `chain` of `p` as standalone `main` block lists (entry
/// head as `begin`, exit tail as `end`, the arms of their diamonds last),
/// cut at every call when `cut` (a piece ends with the call's arguments and
/// the next begins with its results).
fn chain_pieces(p: &Proc, chain: &Chain, cut: bool) -> Vec<Vec<Block>> {
    let (mut out, mut cur, mut arms) = (Vec::new(), Vec::new(), Vec::new());
    let first = &p.blocks[chain.members[0]];
    let mut head = Link::Ends(first.head.values().to_vec());
    for (k, &bi) in chain.members.iter().enumerate() {
        let b = &p.blocks[bi];
        if k > 0 {
            arms.extend(chain.arms[k - 1].iter().map(|&a| (*p.blocks[a]).clone()));
            head = b.head.clone();
        }
        let mut body = Vec::new();
        for ins in &b.body {
            match ins {
                Instr::Call { args, results, .. } if cut => {
                    let h = std::mem::replace(&mut head, Link::Ends(results.clone()));
                    cur.push(Block {
                        head: h,
                        body: std::mem::take(&mut body),
                        tail: Link::Ends(args.clone()),
                    });
                    cur.append(&mut arms);
                    out.push(std::mem::take(&mut cur));
                }
                _ => body.push(ins.clone()),
            }
        }
        let tail = if k + 1 == chain.members.len() {
            Link::Ends(b.tail.values().to_vec())
        } else {
            b.tail.clone()
        };
        let h = std::mem::replace(&mut head, Link::Ends(Vec::new()));
        cur.push(Block {
            head: h,
            body,
            tail,
        });
    }
    cur.append(&mut arms);
    out.push(cur);
    out
}

/// Entry park flags of a piece: a slot whose first flag instruction is a
/// wake starts parked in that mode (`park::check` makes flags
/// path-independent); every other slot is live.
fn entry_parks(blocks: &[Block], vars: usize) -> Vec<String> {
    let slot = slots_of(blocks);
    let mut parks = vec![None; vars];
    let mut seen = vec![false; vars];
    for ins in blocks.iter().flat_map(|b| &b.body) {
        if let Instr::Flag { op, src, .. } = ins {
            let s = slot[src];
            if let (FlagOp::Wake { z }, false) = (op, seen[s]) {
                parks[s] = Some(*z);
            }
            seen[s] = true;
        }
    }
    parks.into_iter().map(machine::flag).collect()
}

/// The certificate that piece `y` (of `after`) equals piece `x` (of
/// `before`), callees inlined (see the module documentation).
fn piece_cert(
    (before, after): (&Module, &Module),
    (x, y): (&[Block], &[Block]),
    name: &str,
) -> Result<Certificate, EncodeError> {
    let module = |m: &Module, blocks: &[Block]| Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: Proc {
            borrowed: Vec::new(),
            name: "pass3_chain".to_string(),
            blocks: blocks.iter().cloned().map(Arc::new).collect(),
        },
    };
    let (ma, mb) = (module(before, x), module(after, y));
    let ca = wf::check(&ma).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let cb = wf::check(&mb).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let machine_run = x
        .iter()
        .flat_map(|b| &b.body)
        .any(|i| matches!(i, Instr::Mem { .. } | Instr::Flag { .. }));
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt pass3 assertion-chain certificate: {name}\nclaim: from every store, the scheduled chain ends or stops as the original, with the same stop code and end state\nthe first check-sat must be sat, the second unsat"
    ));
    let n = before.vars.len();
    let words: Vec<String> = (0..n)
        .map(|i| s.declare(&format!("h{i}"), Sort::Bv(32)))
        .collect();
    let mut inputs = words.clone();
    let (ra, rb) = if machine_run {
        let size = s.declare("msize", Sort::Bv(32));
        let array = s.declare("m", Sort::Mem);
        inputs.push(size.clone());
        let start = Start {
            words: words.clone(),
            parks: entry_parks(x, n),
            mem: Mem { array, size },
        };
        (
            encode_machine(&mut s, &ca, Target::Main, Dir::Forward, &start)?,
            encode_machine(&mut s, &cb, Target::Main, Dir::Forward, &start)?,
        )
    } else {
        (
            encode(&mut s, &ca, Target::Main, Dir::Forward, &words)?,
            encode(&mut s, &cb, Target::Main, Dir::Forward, &words)?,
        )
    };
    let mut claims = vec![
        eq(&ra.ok, &rb.ok),
        app("=>", &[&not(&ra.ok), &eq(&ra.stop, &rb.stop)]),
    ];
    let ends = ra
        .store
        .iter()
        .zip(&rb.store)
        .chain(ra.parks.iter().zip(&rb.parks));
    claims.extend(ends.map(|(a, b)| app("=>", &[&ra.ok, &eq(a, b)])));
    if let (Some(a), Some(b)) = (&ra.mem, &rb.mem) {
        claims.push(app("=>", &[&ra.ok, &eq(a, b)]));
    }
    let premises = s.clone();
    s.assert_named("pass3_chain_differs", &not(&and(&claims)));
    Ok(Certificate {
        claim: Claim::Rewrite,
        name: name.to_string(),
        query: format!(
            "{}(check-sat)\n(reset)\n{}(check-sat)\n",
            premises.text(),
            s.text()
        ),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

/// The certificates of chain `chain` of `p` (in `before`) against its
/// schedule in `q` (in `after`): one for the whole chain with callees
/// inlined, or, when a callee holds a loop, one per piece cut at its calls.
pub(super) fn chain_certs(
    before: &Module,
    after: &Module,
    (p, q): (&Proc, &Proc),
    chain: &Chain,
    name: &str,
) -> Vec<Certificate> {
    let try_cut = |cut: bool| -> Result<Vec<Certificate>, EncodeError> {
        let (xs, ys) = (chain_pieces(p, chain, cut), chain_pieces(q, chain, cut));
        assert_eq!(xs.len(), ys.len(), "{name}: same calls");
        let many = xs.len() > 1;
        xs.iter()
            .zip(&ys)
            .enumerate()
            .map(|(k, (x, y))| {
                let pname = if many {
                    format!("{name} piece {k}")
                } else {
                    name.to_string()
                };
                piece_cert((before, after), (x, y), &pname)
            })
            .collect()
    };
    match try_cut(false) {
        Ok(cs) => cs,
        Err(EncodeError::Loop { .. }) => try_cut(true).unwrap_or_else(|e| panic!("{name}: {e}")),
        Err(e) => panic!("{name}: {e}"),
    }
}

/// Real soundness mutation (Pass 3 slice 3, #920): sink the last update of
/// chain member `a` of `main` below the exit assertion heading member `j`,
/// rewiring SSA so the module stays well formed: `a`'s `if 1` tail passes
/// the update's source, and the update now consumes `j`'s head value and
/// feeds every later use in `j`.
fn sink_across_guard(orig: &Module, a: usize, j: usize) -> Module {
    let mut bad = orig.clone();
    let blk = Arc::make_mut(&mut bad.main.blocks[a]);
    let Some(Instr::Update { op, dst, src, e }) = blk.body.pop() else {
        panic!("expected an update ending block {a}");
    };
    let Link::Fork(f) = &mut blk.tail else {
        panic!("expected the `if 1` tail of block {a}");
    };
    let s = f.values.iter().position(|&v| v == dst).expect("passed on");
    f.values[s] = src;
    let jb = Arc::make_mut(&mut bad.main.blocks[j]);
    let h = jb.head.values()[s];
    for ins in &mut jb.body {
        rename_use(ins, h, dst);
    }
    match &mut jb.tail {
        Link::Ends(vs) | Link::Jump(_, vs) => {
            vs.iter_mut().filter(|v| **v == h).for_each(|v| *v = dst)
        }
        Link::Fork(f) => {
            rewrite_val(&mut f.cond, h, dst);
            f.values
                .iter_mut()
                .filter(|v| **v == h)
                .for_each(|v| *v = dst);
        }
    }
    jb.body.insert(0, Instr::Update { op, dst, src: h, e });
    bad
}

/// Tier 3 (live Z3): sinking `i ^= LAST_BYTE` below the `delocal i = 0`
/// assertion `i == 0` in `crc32_byte.rc`'s `main` (a write of the guarded
/// variable moved across its assertion-only diamond) is a RAW violation the
/// guarded superblock DAG refuses, and Z3 refutes the chain certificate
/// with a counterexample the R-MIR interpreter confirms.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn moving_a_guarded_write_across_its_assertion_is_refused_and_refuted_by_z3() {
    let crc = lowered(STDLIB[0].1);
    let calls = Footprints::of(&crc);
    let tail = guards::chains(&crc.main)
        .into_iter()
        .find(|c| {
            matches!(
                crc.main.blocks[*c.members.last().expect("members")].tail,
                Link::Ends(_)
            )
        })
        .expect("end chain");
    let (a, j) = (tail.members[0], tail.members[1]);

    // The scheduler's DAG refuses this order (RAW on `i` into the guard).
    let dag = guards::dag(&crc.main, &tail, &calls);
    assert!(dag.nodes[1].is_guard);
    let err = dag
        .verify_order(&[1, 0, 2])
        .expect_err("RAW into the guard");
    assert_eq!(
        (err.earlier, err.later, err.kind),
        (0, 1, Some(HazardKind::Raw))
    );

    let bad = sink_across_guard(&crc, a, j);
    let cb = wf::check(&bad).expect("mutated module stays well formed");
    let ca = wf::check(&crc).expect("wf");
    let cs = chain_certs(
        &crc,
        &bad,
        (&crc.main, &bad.main),
        &tail,
        "crc32 guard-raw-break",
    );
    assert_eq!(cs.len(), 1);
    assert!(cs[0].query.starts_with("(set-logic QF_BV)\n"));
    let v = cert::prove(&z3(), &cs[0]).expect("decided");
    let Outcome::Refuted(cex) = v.outcome else {
        panic!(
            "expected Refuted for the guard RAW break, got {:?}",
            v.outcome
        );
    };
    let st = cex_head_words(&cex, crc.vars.len());
    let chain_main = |m: &Module, p: &Proc| Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: Proc {
            borrowed: Vec::new(),
            name: "pass3_chain".to_string(),
            blocks: chain_pieces(p, &tail, false)
                .remove(0)
                .into_iter()
                .map(Arc::new)
                .collect(),
        },
    };
    let (ma, mb) = (chain_main(&crc, &crc.main), chain_main(&bad, &bad.main));
    let (ra, rb) = (
        run(&wf::check(&ma).expect("wf"), Dir::Forward, 4, 0, &st),
        run(&wf::check(&mb).expect("wf"), Dir::Forward, 4, 0, &st),
    );
    assert_ne!(
        ra, rb,
        "interpreter confirms guard RAW counterexample {st:x?}"
    );
    // The whole program differs too: the real loop leaves `i` = 3, so the
    // mutated `delocal i = 0` assertion always fails.
    let start = vec![0, 0, 0, 0, 0, 0, 49, 50, 51, 52];
    let (wa, wb) = (
        run(&ca, Dir::Forward, 16, 16, &start),
        run(&cb, Dir::Forward, 16, 16, &start),
    );
    assert!(wa.is_ok(), "original runs: {wa:?}");
    assert_eq!(wb, Err(recant_mir::interp::Stop::Assert), "mutated stops");
    println!(
        "pass3-sched Z3 REFUTED in {:.3} s: crc32 guard RAW cex={st:x?} ({ra:?} vs {rb:?})",
        v.secs
    );
}
