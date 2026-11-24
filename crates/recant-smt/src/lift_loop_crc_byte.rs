//! The reflected-CRC byte step of an in-place loop (#765) in the
//! structural lift check ([`crate::lift_loop`]). Trusted code, pinned by
//! the `lift_loop_crc_byte` tests.
//!
//! **The chain** ([`chain`]), read from the checker's own block: eight
//! form-A reflected-CRC steps ([`crate::lift_loop_crc::shape`]), step `m`
//! shifting the value step `m - 1` ended with, all with the same `K`;
//! step `m`'s `d` is bit `m`, LSB first, of the same `i8` value `%b`
//! (`trunc i8 %b to i1` for bit 0, `icmp slt i8 %b, 0` for bit 7, or
//! `icmp ne (and i8 %b, 1 << m), 0`, either operand order), `%b` a width-8
//! load of the block; and every instruction from step 0's last to step
//! 7's is one of the steps' or of the data bits'.
//!
//! **The walk.** At step 0's last instruction, where the state variable
//! `x` holds step 0's `u` and the next statement is `x ^= v` of a
//! variable `v`, the chain is taken. Steps 1 to 7's instructions and steps
//! 0 to 6's last ones are then walked without a value: each is checked
//! against the rule the lifter cites, and none enters the path's
//! environment, so no instruction reads one (a read of one is refused).
//! The data bits and step 0's other instructions are walked as usual. At
//! step 7's last instruction (no exit from here but a refusal): `x` still
//! holds `u`, `v` is the open load bracket's temporary and holds `%b`, bit
//! 31 of `K` is set, the control-bit temporary `t` is a clean one (as for
//! one step), and the next 33 statements are exactly
//! `recant_lift::rules::crc_byte(x, t, v, k)`, `k` the literal
//! `K & 0x7fff_ffff` or `kp` when it holds that `k`. Then `x` holds step
//! 7's value.
//!
//! **The direct load** (#777). The load of `%b` itself
//! ([`crate::lift_load_loop`]) whose statement is `x ^= m[base +
//! bounded(i)]` into an open state variable `x` (its index's read not
//! reading `x`) takes the chain at the load (`St::direct`): a chain on
//! `%b` starts after the load, none of its instructions comes before it,
//! every instruction from the load's next one to step 7's last is one of
//! the chain's, and `x` holds step 0's `u`. The load's statement stays
//! unconsumed; each instruction of the chain but step 7's last is then
//! walked without a value (`St::skip_direct`): checked against its rule,
//! never in the path's environment, nor is `%b`, so a read of `%b`, of a
//! data bit or of a step's value is refused. At step 7's last instruction
//! no statement has been consumed since the load, `x` still holds `u`, and
//! the next 33 statements are exactly `recant_lift::rules::crc_byte_mem`:
//! the load's statement and the 8 zero-data steps. The load's value lemma
//! gives the word read `zext %b` below 2^8: the byte lemma's `v`.
//!
//! **The lemma** ([`lemma`]): on free `u` (32 bits) and `%b` (8 bits),
//! each with its poison bit, and `v`, `zext %b` unless `%b` is poison and
//! below 2^8 always (rule `load`'s lemma gives both), from `t = 0` (and
//! `kp = k`)
//! the 33 statements leave `x` the LLVM reading of the chain's own
//! instructions unless it is poison, and `t` 0.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_loop_crc::{self, TOP, Temps};
use crate::lift_rules::{self, word};
use crate::lift_struct_path::{Loc, Path, St};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg as LArg, Blk, Func, Ins, Kind};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, zext};
use recant_lift::{ops, rules};
use recant_mir::ir::Value;
use recant_syntax::ast::{Expr, ExprKind, Stmt, StmtKind, UpdateOp};
use std::collections::{HashMap, HashSet};

/// A byte chain of a block (module doc).
pub struct Chain {
    /// The steps' last instructions, in order.
    pub fins: [usize; 8],
    /// The byte `%b`.
    pub b: String,
    /// The polynomial `K`.
    pub big: u64,
    /// Step 0's `u`.
    pub u: String,
    /// Every instruction of the steps and the data bits, in block order.
    pub insts: Vec<usize>,
    /// The instructions walked without a value (module doc).
    pub skip: Vec<usize>,
}

/// Where a chain taken reads its byte.
enum Src {
    /// The open load bracket's temporary.
    Temp(String),
    /// The memory, directly (#777): rule `load`'s `(base, len)`, the
    /// index's read, and the statement index of the load in the body.
    Mem((u32, u32), Expr, usize),
}

/// A chain taken: its state variable and its byte.
pub(crate) struct Active {
    chain: Chain,
    x: String,
    src: Src,
}

/// `d` (an operand of instruction `i` of `blk`) as bit `m` of an `i8`
/// value: the value and the extract's instructions.
fn bit(blk: &Blk, i: usize, d: &LArg, m: u32) -> Option<(String, Vec<usize>)> {
    let j = lift_loop_crc::at(blk, i, d)?;
    if blk.insts[j].width != 1 {
        return None;
    }
    match &blk.insts[j].kind {
        Kind::Cast {
            op,
            from: 8,
            a: LArg::Local(b),
            ..
        } if op == "trunc" && m == 0 => return Some((b.clone(), vec![j])),
        Kind::Icmp {
            pred,
            w: 8,
            a: LArg::Local(b),
            b: LArg::Int(0),
            ..
        } if pred == "slt" && m == 7 => return Some((b.clone(), vec![j])),
        _ => {}
    }
    let a = match &blk.insts[j].kind {
        Kind::Icmp {
            pred,
            w: 8,
            a,
            b: LArg::Int(0),
            ..
        }
        | Kind::Icmp {
            pred,
            w: 8,
            a: LArg::Int(0),
            b: a,
            ..
        } if pred == "ne" => a,
        _ => return None,
    };
    let ja = lift_loop_crc::at(blk, j, a)?;
    match &blk.insts[ja] {
        Ins {
            width: 8,
            kind:
                Kind::Bin {
                    op,
                    a: LArg::Local(b),
                    b: LArg::Int(c),
                    ..
                }
                | Kind::Bin {
                    op,
                    a: LArg::Int(c),
                    b: LArg::Local(b),
                    ..
                },
            ..
        } if op == "and" && *c == 1 << m => Some((b.clone(), vec![ja, j])),
        _ => None,
    }
}

/// The byte chain whose step 0 ends at instruction `i0` of `blk` (module
/// doc), with any `K`.
pub fn chain(blk: &Blk, i0: usize) -> Option<Chain> {
    let mut fins = [i0; 8];
    let (mut b, mut big, mut u) = (None::<String>, None::<u64>, None::<String>);
    let (mut insts, mut skip) = (Vec::new(), Vec::new());
    for m in 0..8 {
        let i = match m {
            0 => i0,
            _ => {
                let prev = blk.insts[fins[m - 1]].name.as_deref()?;
                (fins[m - 1] + 1..blk.insts.len())
                    .find(|&j| lift_loop_crc::shape(blk, j).is_some_and(|s| s.u == prev))?
            }
        };
        let sh = lift_loop_crc::shape(blk, i)?;
        let (bn, ds) = bit(blk, i, sh.d.as_ref()?, m as u32)?;
        if *b.get_or_insert(bn.clone()) != bn || *big.get_or_insert(sh.big) != sh.big {
            return None;
        }
        u.get_or_insert(sh.u.clone());
        fins[m] = i;
        insts.extend(ds);
        insts.extend(&sh.insts);
        if m >= 1 {
            skip.extend(sh.insts.iter().filter(|&&j| j != i));
        }
        if m < 7 {
            skip.push(i);
        }
    }
    insts.sort_unstable();
    insts.dedup();
    skip.sort_unstable();
    skip.dedup();
    if !(i0..=fins[7]).all(|j| insts.contains(&j)) {
        return None;
    }
    let b = b?;
    let ld = blk.insts[..i0]
        .iter()
        .find(|d| d.name.as_deref() == Some(b.as_str()))?;
    if !matches!(ld.kind, Kind::Load { .. }) || ld.width != 8 {
        return None;
    }
    Some(Chain {
        fins,
        b,
        big: big?,
        u: u?,
        insts,
        skip,
    })
}

/// The 33 statements on placeholders: `x0` the state, `x1` the control
/// bit, `x2` the byte's temporary, `x3` the variable that holds `k`.
fn template(k: u32, hoisted: bool) -> Vec<Stmt> {
    let k = match hoisted {
        true => ops::var("x3"),
        false => ops::lit(k),
    };
    rules::crc_byte("x0", "x1", ops::var("x2"), k)
}

/// The lemma of the byte chain whose step 0 ends at instruction `i0` of
/// block `b` of `f` (module doc), on `stmts` (on [`template`]'s
/// placeholders: `None` takes the template; a test gives a mutant).
pub fn lemma(
    f: &Func,
    b: usize,
    i0: usize,
    hoisted: bool,
    stmts: Option<Vec<Stmt>>,
) -> Result<Certificate, String> {
    let blk = &f.blocks[b];
    let c = chain(blk, i0).ok_or("not a reflected-CRC byte step")?;
    let k = (c.big as u32) & rules::CRC_LOW;
    let stmts = stmts.unwrap_or_else(|| template(k, hoisted));
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: reflected-CRC byte step, K {:#x}, k {}\nclaim: from t = 0 (and kp = k), x ^= v and 8 zero-data steps leave x the LLVM chain's word unless it is poison, and t 0",
        c.big,
        if hoisted { "held" } else { "literal" }
    ));
    let mut ren: HashMap<String, String> =
        HashMap::from([(c.u.clone(), "u".into()), (c.b.clone(), "b".into())]);
    let mut env: HashMap<String, V> = HashMap::new();
    let mut words: HashMap<Value, String> = HashMap::new();
    let bu = s.declare("bu", Sort::Bv(32));
    let pu = s.declare("pu", Sort::Bool);
    let xu = s.declare("x0", Sort::Bv(32));
    s.assert_named("operand_u", &app("=>", &[&not(&pu), &eq(&xu, &bu)]));
    env.insert("u".into(), llvm_bv::value(&bu, &pu, 32));
    let bb = s.declare("bb", Sort::Bv(8));
    let pb = s.declare("pb", Sort::Bool);
    let xb = s.declare("x2", Sort::Bv(32));
    let same = app("=>", &[&not(&pb), &eq(&xb, &zext(24, &bb))]);
    s.assert_named("operand_b", &and(&[same, lift_rules::below(&xb, 8)]));
    env.insert("b".into(), llvm_bv::value(&bb, &pb, 8));
    words.insert(Value(0), xu.clone());
    words.insert(Value(1), lit(32, 0));
    words.insert(Value(2), xb.clone());
    words.insert(Value(3), lit(32, u64::from(k)));
    // the LLVM reading of the chain, its own instructions in block order
    for (n, j) in c.insts.iter().enumerate() {
        let mut ins = blk.insts[*j].clone();
        let new = format!("s{n}");
        lift_loop_crc::rename(&mut ins.kind, &ren);
        if let Some(old) = &ins.name {
            ren.insert(old.clone(), new.clone());
        }
        ins.name = Some(new.clone());
        let v = llvm_bv::inst(&mut s, &env, &ins)?;
        env.insert(new, v);
    }
    let fin = blk.insts[c.fins[7]].name.as_deref().unwrap_or_default();
    let v = ren
        .get(fin)
        .and_then(|n| env.get(n))
        .ok_or("no step 7")?
        .clone();
    // the R-MIR run of the statements
    for st in &stmts {
        let StmtKind::Update { op, x, e } = &st.kind else {
            return Err("a byte step statement is not an update".into());
        };
        let h = lift_rules::placeholder(&x.text)?;
        let got = lift_loop_crc::rmir(&mut s, *op, &words[&h], &word(e, &words)?);
        words.insert(h, got);
    }
    let premises = s.clone();
    let x = &words[&Value(0)];
    let t = &words[&Value(1)];
    let exact = app("=>", &[&not(&v.poison), &eq(x, &v.bits)]);
    s.assert_named("rule_differs", &not(&and(&[exact, eq(t, &lit(32, 0))])));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule reflected-CRC byte step".into(),
        query: two_checks(&premises, &s),
        inputs: vec![xu, xb],
        lemmas: Vec::new(),
        refine: None,
    })
}

impl St<'_> {
    /// Instruction `(b, i)` of a loop body in a byte chain (module doc)
    /// against the statements from `j`, the chain `active` once taken:
    /// `None` when it is not the chain's, `Some(None)` when it is walked
    /// without a value, `Some(Some(x))` at step 7, `x` its state variable.
    pub(crate) fn crc_byte(
        &mut self,
        p: &mut Path,
        (b, i): (usize, usize),
        (k, state, open): (&str, &HashSet<String>, &HashSet<String>),
        (body, j): (&[Stmt], &mut usize),
        (temps, active): (&mut Temps, &mut Option<Active>),
    ) -> Result<Option<Option<String>>, String> {
        if active.is_none() {
            *active = self.take(p, (b, i), open, body.get(*j));
        }
        let Some(a) = active.as_ref() else {
            return Ok(None);
        };
        if a.chain.skip.contains(&i) {
            self.cite(b, i)?;
            return Ok(Some(None));
        }
        if i != a.chain.fins[7] {
            return Ok(None);
        }
        let Some(Active { chain: c, x, src }) = active.take() else {
            return Ok(None);
        };
        self.cite(b, i)?;
        let name = self.f.blocks[b].insts[i].name.clone().unwrap_or_default();
        let err = |m: &str| format!("`%{name}`: {m}");
        let state_held = open.contains(&x) && p.cur.get(&x) == Some(&c.u);
        let held = state_held
            && match &src {
                Src::Temp(v) => {
                    temps.open.is_some()
                        && temps.b.as_ref() == Some(v)
                        && p.env.get(&c.b) == Some(&Loc::Var(v.clone()))
                        && p.cur.get(v) == Some(&c.b)
                        && x != *v
                }
                // no statement since the load, which stays at `j`
                Src::Mem(_, _, at) => *j == *at && temps.open.is_none(),
            };
        if !held {
            return Err(err(
                "a reflected-CRC byte step whose state or byte is not held",
            ));
        }
        if c.big & TOP == 0 {
            return Err(err("a reflected-CRC byte step whose K has bit 31 clear"));
        }
        // `t`: the third statement's
        let t = match body.get(*j + 2).map(|s| &s.kind) {
            Some(StmtKind::Update { x: t, .. }) => t.text.clone(),
            _ => return Err(err("no reflected-CRC byte step's statements")),
        };
        if temps.t.as_ref() != Some(&t) {
            if temps.t.is_some() {
                return Err(err("a second control-bit temporary in one body"));
            }
            self.adopt(p, &t, (k, state, temps))?;
        }
        let kl = (c.big as u32) & rules::CRC_LOW;
        let kexpr = match &temps.kp {
            Some((kp, held)) if *held == kl => ops::var(kp),
            _ => ops::lit(kl),
        };
        let want = match src {
            Src::Temp(v) => rules::crc_byte(&x, &t, ops::var(&v), kexpr),
            Src::Mem(mem, idx, _) => rules::crc_byte_mem(&x, &t, mem, idx, kexpr),
        };
        if body.get(*j..*j + want.len()) != Some(&want[..]) {
            if let Some((kp, held)) = temps.kp.as_ref().filter(|(_, h)| *h != kl) {
                return Err(err(&format!(
                    "`{kp}` holds {held:#x}, not the byte step's k {kl:#x}"
                )));
            }
            return Err(err("the statements are not the reflected-CRC byte step's"));
        }
        *j += want.len();
        let hoisted = matches!(&temps.kp, Some((_, held)) if *held == kl);
        temps.t = Some(t);
        p.cur.insert(x.clone(), name.clone());
        p.env.insert(name.clone(), Loc::Var(x.clone()));
        let cert = lemma(self.f, b, c.fins[0], hoisted, None).map_err(|e| err(&e))?;
        self.lemmas.entry(cert.query.clone()).or_insert(cert);
        self.instances += 1;
        Ok(Some(Some(x)))
    }

    /// The chain whose step 0 ends at `(b, i)`, taken when its state
    /// variable holds step 0's `u` and `s` is `x ^= v` of a variable.
    fn take(
        &self,
        p: &Path,
        (b, i): (usize, usize),
        open: &HashSet<String>,
        s: Option<&Stmt>,
    ) -> Option<Active> {
        let chain = chain(&self.f.blocks[b], i)?;
        let x = match p.env.get(&chain.u) {
            Some(Loc::Var(x)) if open.contains(x) && p.cur.get(x) == Some(&chain.u) => x.clone(),
            _ => return None,
        };
        let v = match s.map(|s| &s.kind) {
            Some(StmtKind::Update {
                op: UpdateOp::Xor,
                x: y,
                e,
            }) if y.text == x => match &e.kind {
                ExprKind::Var(v) => v.text.clone(),
                _ => return None,
            },
            _ => return None,
        };
        Some(Active {
            chain,
            x,
            src: Src::Temp(v),
        })
    }

    /// The direct chain of the load `(b, i)` (`%b`) into state variable
    /// `x` at body statement `at`, read at `mem` and the index's read
    /// `idx` (module doc), if it is one: a chain on `%b` starts after the
    /// load, has no instruction before it, holds every instruction from
    /// the load's next one to step 7's last, and `x` holds its step 0's
    /// `u` now.
    pub(crate) fn direct(
        &self,
        p: &Path,
        (b, i): (usize, usize),
        x: &str,
        (mem, idx, at): ((u32, u32), Expr, usize),
    ) -> Option<Active> {
        let blk = &self.f.blocks[b];
        let name = blk.insts[i].name.as_deref()?;
        let c = (i + 1..blk.insts.len()).find_map(|i0| chain(blk, i0).filter(|c| c.b == name))?;
        let last = c.fins[7];
        let joined = c.insts.iter().all(|&m| m > i) && (i + 1..=last).all(|m| c.insts.contains(&m));
        let held = p.env.get(&c.u) == Some(&Loc::Var(x.to_string())) && p.cur.get(x) == Some(&c.u);
        (joined && held).then(|| Active {
            chain: c,
            x: x.to_string(),
            src: Src::Mem(mem, idx, at),
        })
    }

    /// Instruction `(b, i)` walked without a value: one of the direct
    /// chain `active`'s before step 7's last, checked against the rule the
    /// lifter cites; none enters the path's environment, so no read sees
    /// it, `%b` or a data bit (module doc).
    pub(crate) fn skip_direct(
        &self,
        active: &Option<Active>,
        (b, i): (usize, usize),
    ) -> Result<bool, String> {
        let skip = active.as_ref().is_some_and(|a| {
            matches!(a.src, Src::Mem(..)) && i != a.chain.fins[7] && a.chain.insts.contains(&i)
        });
        if skip {
            self.cite(b, i)?;
        }
        Ok(skip)
    }

    /// Instruction `(b, i)` is cited with its rule.
    fn cite(&self, b: usize, i: usize) -> Result<(), String> {
        let ins = &self.f.blocks[b].insts[i];
        let name = ins.name.clone().unwrap_or_default();
        let m = lift_rules::matched(ins).map_err(|e| format!("`%{name}`: {e}"))?;
        if self.l.rules.get(&name).copied() != Some(m.rule.name) {
            return Err(format!("`%{name}`: the lifter cites another rule"));
        }
        Ok(())
    }
}
