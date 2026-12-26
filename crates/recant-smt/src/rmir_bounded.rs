use crate::machine::{self, Code, Event, Mem};
use crate::rmir::{self, EncodeError, Run, Target};
use crate::rmir_bounded_flow::BoundedEnc;
use crate::rmir_state::Side;
use crate::rmir_word::Known;
use crate::smtlib::{Script, Sort, and, app, ite, not};
use recant_mir::eval::eval;
use recant_mir::ir::{
    BinOp, Dir, Expr, FlagOp, Instr, Label, Link, Module, Proc, Region, Value, Values,
};
use recant_mir::wf::Checked;
use std::collections::HashMap;
use std::fmt;

pub(crate) const MAX_LOOP_TRIPS: usize = 64;
pub(crate) const MAX_BLOCK_STEPS: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BoundedError {
    Encode(EncodeError),
    Unsupported(String),
}

impl fmt::Display for BoundedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BoundedError::Encode(e) => write!(f, "{e}"),
            BoundedError::Unsupported(why) => f.write_str(why),
        }
    }
}

impl From<EncodeError> for BoundedError {
    fn from(e: EncodeError) -> Self {
        BoundedError::Encode(e)
    }
}

pub(crate) fn has_loop(m: &Module) -> bool {
    let looped = |l: &Link| matches!(l, Link::Fork(f) if f.region == Region::Loop);
    m.procs
        .iter()
        .chain([&m.main])
        .flat_map(|p| &p.blocks)
        .any(|b| looped(&b.head) || looped(&b.tail))
}

pub(crate) fn uses_machine(m: &Module) -> bool {
    m.procs
        .iter()
        .chain([&m.main])
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .any(|i| matches!(i, Instr::Mem { .. } | Instr::Flag { .. }))
}

#[derive(Clone)]
pub(crate) struct BoundedRun {
    pub(crate) ok: String,
    pub(crate) stop: String,
    pub(crate) store: Vec<String>,
    pub(crate) mem: Option<String>,
    pub(crate) must_stop: bool,
    pub(crate) loop_checks: Vec<String>,
}

impl From<Run> for BoundedRun {
    fn from(r: Run) -> Self {
        BoundedRun {
            ok: r.ok,
            stop: r.stop,
            store: r.store,
            mem: r.mem,
            must_stop: r.must_stop,
            loop_checks: Vec::new(),
        }
    }
}

pub(crate) struct BoundedOpts<'a> {
    pub(crate) target: Target,
    pub(crate) dir: Dir,
    pub(crate) start_words: &'a [String],
    pub(crate) start_consts: &'a [Option<u32>],
    pub(crate) mem: Option<Mem>,
    pub(crate) machine: bool,
    pub(crate) max_trips: usize,
}

#[derive(Clone)]
pub(crate) struct State {
    pub(crate) guard: String,
    pub(crate) words: Vec<String>,
    pub(crate) consts: Vec<Option<u32>>,
    pub(crate) parks: Vec<String>,
    pub(crate) side: Side,
}

pub(crate) fn encode_bounded(
    s: &mut Script,
    c: &Checked,
    opts: BoundedOpts<'_>,
) -> Result<BoundedRun, BoundedError> {
    encode_observed(s, c, opts, None)
}

/// Observations in symbolic execution order. Path guards mask untaken
/// arms. The first stop masks all subsequent events, even in callers.
pub(crate) struct Trace {
    live: String,
    pub(crate) events: Vec<(String, String)>,
}

impl Trace {
    pub(crate) fn new() -> Self {
        Self {
            live: "true".into(),
            events: Vec::new(),
        }
    }

    pub(crate) fn observe(&mut self, guard: &str, value: String) {
        self.events
            .push((and(&[self.live.clone(), guard.to_owned()]), value));
    }

    pub(crate) fn stop(&mut self, s: &mut Script, guard: &str, code: &str) {
        self.observe(guard, code.to_owned());
        self.live = s.define("live", Sort::Bool, &and(&[self.live.clone(), not(guard)]));
    }
}

pub(crate) fn encode_observed(
    s: &mut Script,
    c: &Checked,
    opts: BoundedOpts<'_>,
    trace: Option<&mut Trace>,
) -> Result<BoundedRun, BoundedError> {
    let BoundedOpts {
        target,
        dir,
        start_words,
        start_consts,
        mem,
        machine,
        max_trips,
    } = opts;
    if trace.is_none() && !has_loop(c.module()) {
        let run = if machine {
            let parks = vec![machine::live(); start_words.len()];
            let side = Side::machine([], &[], mem);
            rmir::run(
                s,
                c,
                (target, dir),
                start_words,
                (side, parks),
                (None, None),
            )
        } else {
            rmir::encode(s, c, target, dir, start_words)
        };
        return match run {
            Ok(r) => Ok(r.into()),
            Err(EncodeError::Recursion { proc }) => Err(BoundedError::Unsupported(format!(
                "recursive procedure `{proc}` is outside the bounded fragment"
            ))),
            Err(EncodeError::Unencoded { proc, what }) => Err(BoundedError::Unsupported(format!(
                "procedure `{proc}` uses `{what}`, outside the modeled fragment"
            ))),
            Err(e) => Err(BoundedError::Encode(e)),
        };
    }
    let m = c.module();
    let (p, stack) = match target {
        Target::Main => (&m.main, Vec::new()),
        Target::Proc(i) => (&m.procs[i], vec![i]),
    };
    if start_words.len() != m.vars.len() {
        return Err(malformed(
            &p.name,
            format!(
                "{} start words for {} variables",
                start_words.len(),
                m.vars.len()
            ),
        ));
    }
    let parks = vec![machine::live(); start_words.len()];
    let side = if machine {
        Side::machine([], &[], mem)
    } else {
        Side::words()
    };
    let mut enc = BoundedEnc {
        m,
        s,
        trace,
        known: Known::default(),
        stack,
        stops: Vec::new(),
        loop_checks: Vec::new(),
        steps: 0,
        max_trips,
    };
    let st = State {
        guard: "true".to_string(),
        words: start_words.to_vec(),
        consts: start_consts.to_vec(),
        parks,
        side,
    };
    let end = enc.proc(p, dir, st)?;
    let (stops, code) = machine::first(&enc.stops);
    let ok = enc.guard(not(&stops));
    let stop = if code.starts_with("(_ bv") {
        code
    } else {
        enc.s.define("k", machine::CODE, &code)
    };
    let loop_checks = enc
        .loop_checks
        .into_iter()
        .map(|chk| app("=>", &[&ok, &chk]))
        .collect();
    Ok(BoundedRun {
        ok,
        stop,
        store: end.words,
        mem: end.side.mem.map(|m| m.array),
        must_stop: machine::must_stop(&enc.stops),
        loop_checks,
    })
}

pub(crate) fn malformed(proc: &str, msg: impl Into<String>) -> BoundedError {
    BoundedError::Encode(EncodeError::Malformed {
        proc: proc.to_string(),
        msg: msg.into(),
    })
}

pub(crate) fn join_terms(
    s: &mut Script,
    g: &str,
    sort: Sort,
    pre: &str,
    a: &[String],
    b: &[String],
) -> Vec<String> {
    a.iter()
        .zip(b)
        .map(|(x, y)| {
            if x == y {
                x.clone()
            } else {
                s.define(pre, sort, &ite(g, x, y))
            }
        })
        .collect()
}

pub(crate) fn eval_instr_const(
    i: &Instr,
    cenv: &HashMap<Value, u32>,
) -> Option<(Option<u32>, Option<u32>)> {
    match i {
        Instr::Update { op, src, e, .. } => {
            let a = cenv.get(src).copied()?;
            let b = eval(e, &|v| cenv.get(&v).copied())?;
            Some((Some(recant_mir::eval::apply(*op, a, b)), None))
        }
        Instr::Swap { src, .. } => Some((cenv.get(&src.1).copied(), cenv.get(&src.0).copied())),
        Instr::Flag { op, src, .. } => match op {
            FlagOp::Burn | FlagOp::Park { z: true } | FlagOp::Wake { z: true } => {
                Some((Some(0), None))
            }
            FlagOp::Park { z: false } | FlagOp::Wake { z: false } => {
                Some((cenv.get(src).copied(), None))
            }
            _ => None,
        },
        Instr::Mem { .. } | Instr::Call { .. } => None,
    }
}

pub(crate) fn apply_const(
    i: &Instr,
    cenv: &mut HashMap<Value, u32>,
    vals: Option<(Option<u32>, Option<u32>)>,
) {
    match i {
        Instr::Update { dst, src, .. }
        | Instr::Mem { dst, src, .. }
        | Instr::Flag { dst, src, .. } => {
            cenv.remove(src);
            if let Some((Some(w), _)) = vals {
                cenv.insert(*dst, w);
            }
        }
        Instr::Swap { dst, src } => {
            cenv.remove(&src.0);
            cenv.remove(&src.1);
            if let Some((a, b)) = vals {
                if let Some(w) = a {
                    cenv.insert(dst.0, w);
                }
                if let Some(w) = b {
                    cenv.insert(dst.1, w);
                }
            }
        }
        Instr::Call { .. } => {}
    }
}

pub(crate) fn extract_eq_consts(e: &Expr, vals: &Values, consts: &mut [Option<u32>]) {
    match e {
        Expr::Bin(BinOp::Eq, a, b) => match (&**a, &**b) {
            (Expr::Val(v), Expr::Lit(k)) | (Expr::Lit(k), Expr::Val(v)) => {
                if let Some(pos) = vals.position(*v) {
                    consts[pos] = Some(*k);
                }
            }
            _ => {}
        },
        Expr::Not(inner) => {
            if let Expr::Val(v) = &**inner
                && let Some(pos) = vals.position(*v)
            {
                consts[pos] = Some(0);
            }
        }
        Expr::Bin(BinOp::And, a, b) => {
            extract_eq_consts(a, vals, consts);
            extract_eq_consts(b, vals, consts);
        }
        _ => {}
    }
}

pub(crate) fn assert_event(cond: String) -> Event {
    (cond, Code::Assert.lit())
}

pub(crate) struct Cfg<'a> {
    pub(crate) proc: &'a Proc,
    pub(crate) heads: HashMap<Label, usize>,
    pub(crate) begin: usize,
}

impl<'a> Cfg<'a> {
    pub(crate) fn build(proc: &'a Proc) -> Result<Self, BoundedError> {
        let mut heads = HashMap::new();
        let mut begin = None;
        for (i, b) in proc.blocks.iter().enumerate() {
            match &b.head {
                Link::Ends(_) => begin = Some(i),
                Link::Jump(l, _) => {
                    heads.insert(*l, i);
                }
                Link::Fork(f) => {
                    for l in f.labels {
                        heads.insert(l, i);
                    }
                }
            }
        }
        let begin = begin.ok_or_else(|| malformed(&proc.name, "no begin block"))?;
        Ok(Cfg { proc, heads, begin })
    }

    pub(crate) fn target(&self, l: Label) -> Result<usize, BoundedError> {
        self.heads
            .get(&l)
            .copied()
            .ok_or_else(|| malformed(&self.proc.name, format!("label L{} lands nowhere", l.0)))
    }
}

impl BoundedEnc<'_> {
    pub(crate) fn guard(&mut self, term: String) -> String {
        match term.as_str() {
            "true" | "false" => term,
            _ => self.s.define("bg", Sort::Bool, &term),
        }
    }
}
