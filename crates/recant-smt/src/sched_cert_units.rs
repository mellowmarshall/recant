use crate::cert::Certificate;
use crate::rmir::EncodeError;
use crate::sched_cert_encode::piece_certs;
use recant_mir::ir::{Block, Dir, FlagOp, Instr, Label, Link, Module, Proc, Region, Value, Values};
use recant_opt::sched::guards::Chain;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub(crate) blocks: Vec<Block>,
    pub(crate) head: Link,
    pub(crate) tail: Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CutTag {
    Call(usize, Dir),
    Io(FlagOp, usize),
}

pub(crate) fn link_shape(l: &Link) -> (u8, Vec<Label>, Option<Region>) {
    match l {
        Link::Ends(_) => (0, Vec::new(), None),
        Link::Jump(t, _) => (1, vec![*t], None),
        Link::Fork(f) => (2, f.labels.to_vec(), Some(f.region)),
    }
}

fn is_io_op(op: FlagOp) -> bool {
    matches!(
        op,
        FlagOp::InExch
            | FlagOp::InEnd
            | FlagOp::OutCommit
            | FlagOp::UnInExch
            | FlagOp::UnInEnd
            | FlagOp::UnOutCommit
    )
}

pub(crate) fn has_io(b: &Block) -> bool {
    b.body
        .iter()
        .any(|i| matches!(i, Instr::Flag { op, .. } if is_io_op(*op)))
}

fn to_values(vs: &[Value]) -> Values {
    let mut out = Values::new();
    out.extend(vs.iter().copied());
    out
}

fn advance_live(live: &mut [Value], ins: &Instr) -> Result<(), EncodeError> {
    match ins {
        Instr::Update { dst, src, .. }
        | Instr::Mem { dst, src, .. }
        | Instr::Flag { dst, src, .. } => {
            let s = live
                .iter()
                .position(|v| v == src)
                .ok_or_else(|| EncodeError::Malformed {
                    proc: "sched_chain".into(),
                    msg: format!("%{} not live at cut", src.0),
                })?;
            live[s] = *dst;
        }
        Instr::Swap { dst, src } => {
            let a =
                live.iter()
                    .position(|v| *v == src.0)
                    .ok_or_else(|| EncodeError::Malformed {
                        proc: "sched_chain".into(),
                        msg: format!("%{} not live at cut", src.0.0),
                    })?;
            let b =
                live.iter()
                    .position(|v| *v == src.1)
                    .ok_or_else(|| EncodeError::Malformed {
                        proc: "sched_chain".into(),
                        msg: format!("%{} not live at cut", src.1.0),
                    })?;
            live[a] = dst.0;
            live[b] = dst.1;
        }
        Instr::Call { results, .. } => {
            for (slot, v) in live.iter_mut().zip(results.iter()) {
                *slot = v;
            }
        }
    }
    Ok(())
}

fn chain_pieces(
    p: &Proc,
    chain: &Chain,
    cut: bool,
) -> Result<(Vec<Piece>, Vec<CutTag>), EncodeError> {
    let (mut out, mut cur, mut arms, mut tags) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let first = &p.blocks[chain.members[0]];
    let last_idx = *chain.members.last().ok_or_else(|| EncodeError::Malformed {
        proc: p.name.clone(),
        msg: "empty assertion chain".into(),
    })?;
    let orig_last_tail = p.blocks[last_idx].tail.clone();
    let mut piece_head = first.head.clone();
    let mut head = Link::Ends(first.head.values().clone());
    for (k, &bi) in chain.members.iter().enumerate() {
        let b = &p.blocks[bi];
        if k > 0 {
            arms.extend(chain.arms[k - 1].iter().map(|&a| (*p.blocks[a]).clone()));
            head = b.head.clone();
        }
        let mut live: Vec<Value> = b.head.values().iter().collect();
        let mut body = Vec::new();
        for ins in &b.body {
            match ins {
                Instr::Call {
                    dir,
                    proc,
                    args,
                    results,
                } if cut => {
                    tags.push(CutTag::Call(*proc, *dir));
                    let h = std::mem::replace(&mut head, Link::Ends(results.clone()));
                    let ph = std::mem::replace(&mut piece_head, Link::Ends(results.clone()));
                    let piece_tail = Link::Ends(args.clone());
                    cur.push(Block {
                        head: h,
                        body: std::mem::take(&mut body),
                        tail: piece_tail.clone(),
                    });
                    cur.append(&mut arms);
                    out.push(Piece {
                        blocks: std::mem::take(&mut cur),
                        head: ph,
                        tail: piece_tail,
                    });
                    live = results.iter().collect();
                }
                Instr::Flag { op, dst, src } if cut && is_io_op(*op) => {
                    let s = live.iter().position(|v| v == src).ok_or_else(|| {
                        EncodeError::Malformed {
                            proc: p.name.clone(),
                            msg: format!("%{} not live at I/O barrier", src.0),
                        }
                    })?;
                    tags.push(CutTag::Io(*op, s));
                    let before_vals = to_values(&live);
                    live[s] = *dst;
                    let after_vals = to_values(&live);
                    let h = std::mem::replace(&mut head, Link::Ends(after_vals.clone()));
                    let ph = std::mem::replace(&mut piece_head, Link::Ends(after_vals));
                    let piece_tail = Link::Ends(before_vals);
                    cur.push(Block {
                        head: h,
                        body: std::mem::take(&mut body),
                        tail: piece_tail.clone(),
                    });
                    cur.append(&mut arms);
                    out.push(Piece {
                        blocks: std::mem::take(&mut cur),
                        head: ph,
                        tail: piece_tail,
                    });
                }
                _ => {
                    if cut {
                        advance_live(&mut live, ins)?;
                    }
                    body.push(ins.clone());
                }
            }
        }
        let tail = if k + 1 == chain.members.len() {
            Link::Ends(b.tail.values().clone())
        } else {
            b.tail.clone()
        };
        let h = std::mem::replace(&mut head, Link::Ends(Values::new()));
        cur.push(Block {
            head: h,
            body,
            tail,
        });
    }
    cur.append(&mut arms);
    out.push(Piece {
        blocks: cur,
        head: piece_head,
        tail: orig_last_tail,
    });
    Ok((out, tags))
}

pub(crate) fn chain_certs(
    before: &Module,
    after: &Module,
    (p, q): (&Proc, &Proc),
    chain: &Chain,
    name: &str,
    module_parks: bool,
) -> Result<Vec<Certificate>, EncodeError> {
    let try_cut = |cut: bool| -> Result<Vec<Certificate>, EncodeError> {
        let (xs, ta) = chain_pieces(p, chain, cut)?;
        let (ys, tb) = chain_pieces(q, chain, cut)?;
        if xs.len() != ys.len() || ta != tb {
            return Err(EncodeError::Malformed {
                proc: p.name.clone(),
                msg: format!("{name}: barrier or call sequence changed across schedule"),
            });
        }
        let many = xs.len() > 1;
        let mut out = Vec::new();
        for (k, (x, y)) in xs.iter().zip(&ys).enumerate() {
            if x.head != y.head || link_shape(&x.tail) != link_shape(&y.tail) {
                return Err(EncodeError::Malformed {
                    proc: p.name.clone(),
                    msg: format!("{name}: head or tail shape changed across schedule"),
                });
            }
            if x == y {
                continue;
            }
            let pname = if many {
                format!("{name} piece {k}")
            } else {
                name.to_string()
            };
            out.extend(piece_certs(
                (before, after),
                &p.name,
                (x, y),
                module_parks,
                &pname,
            )?);
        }
        Ok(out)
    };
    match try_cut(false) {
        Ok(cs) => Ok(cs),
        Err(
            EncodeError::Loop { .. }
            | EncodeError::Recursion { .. }
            | EncodeError::Unencoded { .. },
        ) => try_cut(true),
        Err(e) => Err(e),
    }
}
