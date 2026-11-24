//! The reflected-CRC bit step of an in-place loop (#749) in the
//! structural lift check ([`crate::lift_loop`]), and the clean
//! temporaries of a loop's body. Trusted code, pinned by the
//! `lift_loop_crc` tests.
//!
//! **The step.** LLVM's `x' = (x >> 1) ^ (c ? K : 0)`, `c = (x & 1) ^ d`,
//! in one of two forms ([`shape`]):
//! - **A**: `%s = lshr i32 %u, 1`, `%l = trunc i32 %u to i1`,
//!   `%c = xor i1 %l, %d` (either order), `%y = xor i32 %s, K` (either
//!   order), last `select i1 %c, i32 %y, i32 %s`;
//! - **B**: `%a = and i32 %u, 1` (either order), `%s = lshr i32 %u, 1`,
//!   `%z = icmp eq i32 %a, 0` (either order), `%m = select i1 %z, i32 0,
//!   i32 K`, last `xor i32 %m, %s` (either order); no `d`.
//!
//! The step's other instructions are pure (their own rules and lemmas, at
//! their own place in the walk). At the last instruction, the state
//! variable `x` must hold `u` now, bit 31 of `K` must be set, and the next
//! statements must be exactly `recant_lift::rules::crc_step` on `x`, a
//! clean temporary `t`, `d`'s read (which reads neither `x`, `t` nor `kp`)
//! and `k`: the literal `K & 0x7fff_ffff`, computed here from the
//! checker's own `K`, or the variable `kp` when the statement right
//! before the loop set `kp` to that same `k`. Its lemma ([`lemma`]) proves on
//! the LLVM reading of the step's own instructions: from `t = 0` (and
//! `kp = k`), the statements leave `x` the last instruction's word unless
//! it is poison, and `t` 0. `x` then holds the last instruction's value;
//! `u` and the pure values that read it go stale (the read discipline).
//!
//! **The temporaries** ([`Temps`]): `t`, `kp` and a load's `b`
//! (`crate::lift_load_loop`) are each a fresh ancilla (no LLVM value, no
//! scratch, unwritten on the path), distinct from each other, the counter
//! and the state. `kp` is hoisted (#777): `kp ^= k` (a literal) right
//! before the loop marks it written, the header must state it
//! `Holds::Const(k)` and no other variable as a constant, no statement of
//! the body takes it, and `kp ^= k` right after the loop gives it back
//! its 0. The header must state `t` and `b` as `Holds::Zero`
//! ([`St::zeros`]); each is 0 again by the end of the body: `t` by the
//! lemma, `b` by its closing bracket or by the byte step's direct load
//! (`crate::lift_loop_crc_byte`, which takes no `b`). So the top's
//! relation holds by both edges, and the body changes no other variable
//! than the state and the counter.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_rules::{self, word};
use crate::lift_struct_path::{Loc, Path, St};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg as LArg, Blk, Func, Ins, Kind};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, zext};
use recant_lift::relation::Holds;
use recant_lift::{ops, rules};
use recant_mir::ir::Value;
use recant_syntax::ast::{Expr, Stmt, StmtKind, UpdateOp};
use std::collections::{HashMap, HashSet};

/// The bit the polynomial must have.
pub(crate) const TOP: u64 = 0x8000_0000;

/// One body's clean temporaries (module doc).
#[derive(Default)]
pub(crate) struct Temps {
    /// The control bit of the steps.
    pub(crate) t: Option<String>,
    /// The variable that holds `k`, and `k`.
    pub(crate) kp: Option<(String, u32)>,
    /// A load's word.
    pub(crate) b: Option<String>,
    /// The open load bracket: its statement and its index's read.
    pub(crate) open: Option<(Stmt, Expr)>,
    /// The body loaded (bracketed or direct): one load per body.
    pub(crate) loaded: bool,
}

impl Temps {
    /// Every temporary taken.
    pub(crate) fn all(&self) -> Vec<String> {
        let kp = self.kp.as_ref().map(|(v, _)| v.clone());
        [self.t.clone(), kp, self.b.clone()]
            .into_iter()
            .flatten()
            .collect()
    }

    /// The temporaries 0 at the top and written in the body: `t`, `b`.
    pub(crate) fn zero_temps(&self) -> Vec<String> {
        [self.t.clone(), self.b.clone()]
            .into_iter()
            .flatten()
            .collect()
    }
}

/// A reflected-CRC step read at its last instruction.
pub struct Shape {
    /// The value shifted.
    pub(crate) u: String,
    /// The control bit's other operand (form A).
    pub(crate) d: Option<LArg>,
    /// The polynomial `K`.
    pub big: u64,
    /// The indices of the step's instructions, in block order (the last
    /// one last).
    pub(crate) insts: Vec<usize>,
}

pub(crate) fn at(blk: &Blk, i: usize, a: &LArg) -> Option<usize> {
    let LArg::Local(n) = a else { return None };
    blk.insts[..i]
        .iter()
        .position(|d| d.name.as_deref() == Some(n.as_str()))
}

fn bin<'b>(
    blk: &'b Blk,
    i: usize,
    a: &LArg,
    op: &str,
    w: u32,
) -> Option<(usize, &'b LArg, &'b LArg)> {
    let j = at(blk, i, a)?;
    match &blk.insts[j] {
        Ins {
            width,
            kind: Kind::Bin { op: o, a, b, .. },
            ..
        } if o == op && *width == w => Some((j, a, b)),
        _ => None,
    }
}

/// `a` as `lshr i32 u, 1`: its index and `u`.
fn halved<'b>(blk: &'b Blk, i: usize, a: &LArg) -> Option<(usize, &'b str)> {
    match bin(blk, i, a, "lshr", 32)? {
        (j, LArg::Local(u), LArg::Int(1)) => Some((j, u)),
        _ => None,
    }
}

/// Instruction `i` of `blk` as the last instruction of a reflected-CRC
/// step (module doc), with any `K`.
pub fn shape(blk: &Blk, i: usize) -> Option<Shape> {
    let fin = &blk.insts[i];
    if fin.width != 32 {
        return None;
    }
    match &fin.kind {
        Kind::Select(c, y, s) => form_a(blk, i, c, y, s),
        Kind::Bin { op, a, b, .. } if op == "xor" => {
            form_b(blk, i, a, b).or_else(|| form_b(blk, i, b, a))
        }
        _ => None,
    }
}

fn form_a(blk: &Blk, i: usize, c: &LArg, y: &LArg, s: &LArg) -> Option<Shape> {
    let (js, u) = halved(blk, i, s)?;
    let (jy, big) = match bin(blk, i, y, "xor", 32)? {
        (j, a, LArg::Int(k)) | (j, LArg::Int(k), a) if a == s => (j, *k),
        _ => return None,
    };
    let (jc, p, q) = bin(blk, i, c, "xor", 1)?;
    let lsb = |a: &LArg| {
        let j = at(blk, i, a)?;
        match &blk.insts[j].kind {
            Kind::Cast {
                op,
                from: 32,
                a: LArg::Local(v),
                ..
            } if op == "trunc" && v == u && blk.insts[j].width == 1 => Some(j),
            _ => None,
        }
    };
    let (jl, d) = match (lsb(p), lsb(q)) {
        (Some(j), None) => (j, q),
        (None, Some(j)) => (j, p),
        _ => return None,
    };
    let mut insts = vec![js, jy, jc, jl, i];
    insts.sort_unstable();
    Some(Shape {
        u: u.to_string(),
        d: Some(d.clone()),
        big,
        insts,
    })
}

fn form_b(blk: &Blk, i: usize, m: &LArg, s: &LArg) -> Option<Shape> {
    let (js, u) = halved(blk, i, s)?;
    let jm = at(blk, i, m)?;
    let (z, big) = match &blk.insts[jm] {
        Ins {
            width: 32,
            kind: Kind::Select(z, LArg::Int(0), LArg::Int(k)),
            ..
        } => (z, *k),
        _ => return None,
    };
    let jz = at(blk, i, z)?;
    let a = match &blk.insts[jz].kind {
        Kind::Icmp {
            pred,
            w: 32,
            a,
            b: LArg::Int(0),
            ..
        }
        | Kind::Icmp {
            pred,
            w: 32,
            a: LArg::Int(0),
            b: a,
            ..
        } if pred == "eq" => a,
        _ => return None,
    };
    let ja = match bin(blk, i, a, "and", 32)? {
        (j, LArg::Local(v), LArg::Int(1)) | (j, LArg::Int(1), LArg::Local(v)) if v == u => j,
        _ => return None,
    };
    let mut insts = vec![js, jm, jz, ja, i];
    insts.sort_unstable();
    Some(Shape {
        u: u.to_string(),
        d: None,
        big,
        insts,
    })
}

/// The statements of the step on placeholders: `x0` the state, `x1` the
/// control bit, `x2` the read of `d`, `x3` the variable that holds `k`.
fn template(d: bool, k: u32, hoisted: bool) -> Vec<Stmt> {
    let k = match hoisted {
        true => ops::var("x3"),
        false => ops::lit(k),
    };
    rules::crc_step("x0", "x1", d.then(|| ops::var("x2")), k)
}

/// The lemma of the step that ends at instruction `i` of block `b` of `f`
/// (module doc), on `stmts` (on placeholders, [`template`]'s: `None`
/// takes the template; a test gives a mutant). It reads the step's own
/// instructions on free operands `u` and `d`.
pub fn lemma(
    f: &Func,
    b: usize,
    i: usize,
    hoisted: bool,
    stmts: Option<Vec<Stmt>>,
) -> Result<Certificate, String> {
    let blk = &f.blocks[b];
    let sh = shape(blk, i).ok_or("not a reflected-CRC step")?;
    let k = (sh.big as u32) & rules::CRC_LOW;
    let stmts = stmts.unwrap_or_else(|| template(sh.d.is_some(), k, hoisted));
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: reflected-CRC step, K {:#x}, d {}, k {}\nclaim: from t = 0 (and kp = k), the step's statements leave x the LLVM step's word unless it is poison, and t 0",
        sh.big,
        sh.d.is_some(),
        if hoisted { "held" } else { "literal" }
    ));
    // the operands: `u` (32 bits) and `d` (1 bit), renamed
    let mut ren: HashMap<String, String> = HashMap::from([(sh.u.clone(), "u".to_string())]);
    let mut env: HashMap<String, V> = HashMap::new();
    let mut words: HashMap<Value, String> = HashMap::new();
    let bu = s.declare("bu", Sort::Bv(32));
    let pu = s.declare("pu", Sort::Bool);
    let xu = s.declare("x0", Sort::Bv(32));
    s.assert_named("operand_u", &app("=>", &[&not(&pu), &eq(&xu, &bu)]));
    env.insert("u".into(), llvm_bv::value(&bu, &pu, 32));
    words.insert(Value(0), xu.clone());
    words.insert(Value(1), lit(32, 0));
    words.insert(Value(3), lit(32, u64::from(k)));
    let mut inputs = vec![xu];
    if let Some(d) = &sh.d {
        let bd = s.declare("bd", Sort::Bv(1));
        let pd = s.declare("pd", Sort::Bool);
        let xd = s.declare("x2", Sort::Bv(32));
        let same = app("=>", &[&not(&pd), &eq(&xd, &zext(31, &bd))]);
        s.assert_named("operand_d", &and(&[same, lift_rules::below(&xd, 1)]));
        if let LArg::Local(n) = d {
            ren.insert(n.clone(), "d".into());
        }
        env.insert("d".into(), llvm_bv::value(&bd, &pd, 1));
        words.insert(Value(2), xd.clone());
        inputs.push(xd);
    }
    // the LLVM reading of the step, its own instructions in order
    let mut last = None;
    for (n, j) in sh.insts.iter().enumerate() {
        let mut ins = blk.insts[*j].clone();
        let new = format!("s{n}");
        rename(&mut ins.kind, &ren);
        if let Some(old) = &ins.name {
            ren.insert(old.clone(), new.clone());
        }
        ins.name = Some(new.clone());
        let v = llvm_bv::inst(&mut s, &env, &ins)?;
        env.insert(new, v.clone());
        last = Some(v);
    }
    let v = last.ok_or("no instruction")?;
    // the R-MIR run of the statements
    for st in &stmts {
        let StmtKind::Update { op, x, e } = &st.kind else {
            return Err("a step statement is not an update".into());
        };
        let h = lift_rules::placeholder(&x.text)?;
        let got = rmir(&mut s, *op, &words[&h], &word(e, &words)?);
        words.insert(h, got);
    }
    let premises = s.clone();
    let x = &words[&Value(0)];
    let t = &words[&Value(1)];
    let exact = app("=>", &[&not(&v.poison), &eq(x, &v.bits)]);
    s.assert_named("rule_differs", &not(&and(&[exact, eq(t, &lit(32, 0))])));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule reflected-CRC step".into(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

pub(crate) fn rmir(s: &mut Script, op: UpdateOp, h: &str, k: &str) -> String {
    s.define("w", Sort::Bv(32), &crate::rmir_word::update(op, h, k))
}

pub(crate) fn rename(k: &mut Kind, ren: &HashMap<String, String>) {
    let f = |a: &mut LArg| {
        if let LArg::Local(n) = a
            && let Some(r) = ren.get(n)
        {
            *n = r.clone();
        }
    };
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => {
            f(a);
            f(b);
        }
        Kind::Select(c, a, b) => {
            f(c);
            f(a);
            f(b);
        }
        Kind::Cast { a, .. } => f(a),
        _ => {}
    }
}

impl St<'_> {
    /// `v`, taken as a new temporary of the loop with counter `k`, state
    /// `state` and temporaries `temps`: a fresh ancilla none of them is.
    pub(crate) fn adopt(
        &self,
        p: &Path,
        v: &str,
        (k, state, temps): (&str, &HashSet<String>, &Temps),
    ) -> Result<(), String> {
        let taken = v == k || state.contains(v) || temps.all().iter().any(|t| t == v);
        if taken || !self.fresh_ancilla(p, v) {
            return Err(format!("`{v}` is not a fresh clean temporary of the loop"));
        }
        Ok(())
    }

    /// Header `h` states `t` and `b` of `temps` as `Zero`, and `kp` as
    /// `Const(k)`.
    pub(crate) fn zeros(&self, h: usize, temps: &Temps) -> Result<(), String> {
        let holds = &self.l.headers[h].holds;
        let stated = |v: &str| {
            let at = self.vars.iter().position(|x| *x == v);
            at.and_then(|i| holds.get(i))
        };
        for v in temps.zero_temps() {
            if stated(&v) != Some(&Holds::Zero) {
                return Err(format!(
                    "the relation does not state the temporary `{v}` as 0"
                ));
            }
        }
        if let Some((kp, kl)) = &temps.kp
            && stated(kp) != Some(&Holds::Const(*kl))
        {
            return Err(format!(
                "the relation does not state `{kp}` as the constant {kl:#x}"
            ));
        }
        Ok(())
    }

    /// Instruction `(b, i)` of a loop body as a reflected-CRC step against
    /// the statements from `j` (module doc): the state variable it
    /// updates, or `None` if it is not one.
    pub(crate) fn crc(
        &mut self,
        p: &mut Path,
        (b, i): (usize, usize),
        (k, state, open): (&str, &HashSet<String>, &HashSet<String>),
        (body, j): (&[Stmt], &mut usize),
        temps: &mut Temps,
    ) -> Result<Option<String>, String> {
        let blk = &self.f.blocks[b];
        let Some(sh) = shape(blk, i) else {
            return Ok(None);
        };
        let ins = &blk.insts[i];
        let name = ins.name.clone().unwrap_or_default();
        let x = match p.env.get(&sh.u) {
            Some(Loc::Var(x)) if open.contains(x) && p.cur.get(x) == Some(&sh.u) => x.clone(),
            _ => return Ok(None),
        };
        let err = |m: &str| format!("`%{name}`: {m}");
        let m = lift_rules::matched(ins).map_err(|e| err(&e))?;
        if self.l.rules.get(&name).copied() != Some(m.rule.name) {
            return Err(err("the lifter cites another rule"));
        }
        if sh.big & TOP == 0 {
            return Err(err("a reflected-CRC step whose K has bit 31 clear"));
        }
        let kl = (sh.big as u32) & rules::CRC_LOW;
        let d = match &sh.d {
            Some(d) => Some(self.read(p, d)?),
            None => None,
        };
        let mut barred = vec![x.clone()];
        barred.extend(temps.t.clone());
        barred.extend(temps.kp.as_ref().map(|(v, _)| v.clone()));
        if d.as_ref()
            .is_some_and(|e| barred.iter().any(|v| ops::reads(e, v)))
        {
            return Err(err(
                "the control bit's operand reads the state or a temporary",
            ));
        }
        // `t`: the third statement's (the fourth's with `d`)
        let off = usize::from(d.is_some());
        let t = match body.get(*j + off + 1).map(|s| &s.kind) {
            Some(StmtKind::Update { x: t, .. }) => t.text.clone(),
            _ => return Err(err("no reflected-CRC step's statements")),
        };
        if temps.t.as_ref() != Some(&t) {
            // one control bit per body: each one taken is checked 0 at the top
            if temps.t.is_some() {
                return Err(err("a second control-bit temporary in one body"));
            }
            self.adopt(p, &t, (k, state, temps))?;
            if d.as_ref().is_some_and(|e| ops::reads(e, &t)) {
                return Err(err("the control bit's operand reads the step's temporary"));
            }
        }
        let hoisted = matches!(&temps.kp, Some((_, held)) if *held == kl);
        let kexpr = match &temps.kp {
            Some((v, _)) if hoisted => ops::var(v),
            _ => ops::lit(kl),
        };
        let want = rules::crc_step(&x, &t, d, kexpr);
        if body.get(*j..*j + want.len()) != Some(&want[..]) {
            return Err(err("the statements are not the reflected-CRC step's"));
        }
        *j += want.len();
        temps.t = Some(t);
        p.cur.insert(x.clone(), name.clone());
        p.env.insert(name.clone(), Loc::Var(x.clone()));
        let c = lemma(self.f, b, i, hoisted, None).map_err(|e| err(&e))?;
        self.lemmas.entry(c.query.clone()).or_insert(c);
        self.instances += 1;
        Ok(Some(x))
    }
}
