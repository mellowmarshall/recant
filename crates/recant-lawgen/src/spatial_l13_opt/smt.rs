use super::{
    BrokenRewrite, Comparison, LawId, Op, Op::*, OptLawError::*, Policy, Program, REGISTERS,
    Result, State, schedule,
};
use crate::spatial_l13_laws::{Model, parse_model, solve};
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write;

#[doc = "Three independent queries over the same symbolic register files."]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Obligation {
    #[doc = "Successful execution on the source domain. Expect sat."]
    pub premises: String,
    #[doc = "A forward state, log or readiness discrepancy. Expect unsat."]
    pub forward: String,
    #[doc = "An inverse discrepancy or failure to restore either input. Expect unsat."]
    pub backward: String,
}

fn word(n: impl std::fmt::Display) -> String {
    format!("(_ bv{n} 32)")
}

fn name(r: usize, a: usize) -> String {
    format!("r{r}_{a}")
}

fn inputs(p: &Program) -> BTreeMap<String, usize> {
    p.regions
        .keys()
        .flat_map(|&r| (0..REGISTERS).map(move |a| (name(r, a), 32)))
        .collect()
}

#[derive(Default)]
struct Terms(Vec<String>);

impl Terms {
    fn bind(&mut self, value: String) -> String {
        let id = format!("v{}", self.0.len());
        self.0.push(format!("(let (({id} {value}))\n"));
        id
    }

    fn assertion(&self, guards: &[String], negate: bool) -> String {
        let body = format!("(and true {})", guards.join("\n "));
        let expr = if negate {
            format!("(not {body})")
        } else {
            body
        };
        format!(
            "(assert {}{expr}{})\n",
            self.0.concat(),
            ")".repeat(self.0.len())
        )
    }
}

#[derive(Clone)]
struct Symbolic {
    regs: BTreeMap<usize, Vec<String>>,
    queues: BTreeMap<usize, VecDeque<String>>,
    logs: BTreeMap<usize, Vec<String>>,
    receipts: Vec<(usize, String)>,
}

fn ready(p: &Program, c: usize, len: usize, op: Op) -> String {
    let width = word(op.lanes().len());
    let size = word(len);
    if op.pushes() {
        format!(
            "(bvule (bvadd {size} {width}) {})",
            word(p.channels[&c].capacity)
        )
    } else {
        format!("(bvuge {size} {width})")
    }
}

impl Symbolic {
    fn initial(p: &Program) -> Self {
        Self {
            regs: p
                .regions
                .keys()
                .map(|&r| (r, (0..REGISTERS).map(|a| name(r, a)).collect()))
                .collect(),
            queues: p.channels.keys().map(|&c| (c, VecDeque::new())).collect(),
            logs: BTreeMap::new(),
            receipts: Vec::new(),
        }
    }

    fn step(
        &mut self,
        terms: &mut Terms,
        guards: &mut Vec<String>,
        r: usize,
        op: Op,
    ) -> Result<()> {
        let regs = self.regs.get_mut(&r).unwrap();
        match op {
            AddImm(a, k) => regs[a] = terms.bind(format!("(bvadd {} {})", regs[a], word(k))),
            XorReg(a, b) => regs[a] = terms.bind(format!("(bvxor {} {})", regs[a], regs[b])),
            SwapReg(a, b) => regs.swap(a, b),
            _ => {
                let c = op.channel().unwrap();
                let q = self.queues.get_mut(&c).unwrap();
                let lanes = op.registers();
                let reverse = matches!(
                    op,
                    Unsend(..) | Unrecv(..) | UnsendPair(..) | UnrecvPair(..)
                );
                let mut values = Vec::new();
                if op.pushes() {
                    for &a in &lanes {
                        values.push(std::mem::replace(&mut regs[a], word(0)));
                    }
                } else {
                    for _ in 0..op.lanes().len() {
                        let v = if reverse { q.pop_back() } else { q.pop_front() }
                            .ok_or(Invalid("symbolic underflow"))?;
                        self.logs.entry(c).or_default().push(v.clone());
                        values.push(v);
                    }
                    if reverse {
                        values.reverse();
                    }
                }
                if let [lo, hi] = &values[..] {
                    let frame = terms.bind(format!("(concat {hi} {lo})"));
                    values = vec![
                        terms.bind(format!("((_ extract 31 0) {frame})")),
                        terms.bind(format!("((_ extract 63 32) {frame})")),
                    ];
                }
                if op.pushes() {
                    if reverse {
                        for v in values.into_iter().rev() {
                            q.push_front(v);
                        }
                    } else {
                        q.extend(values);
                    }
                } else if matches!(op, Commit(_)) {
                    self.receipts.push((c, values.remove(0)));
                } else {
                    for (a, v) in lanes.into_iter().zip(values) {
                        guards.push(format!("(= {} {})", regs[a], word(0)));
                        regs[a] = v;
                    }
                }
            }
        }
        Ok(())
    }

    fn run(
        &mut self,
        p: &Program,
        policy: Policy,
        t: &mut Terms,
        guards: &mut Vec<String>,
    ) -> Result<bool> {
        self.logs.clear();
        let sizes = self.queues.iter().map(|(&c, q)| (c, q.len())).collect();
        let plan = schedule::plan(p, policy, sizes);
        for (r, op) in plan.steps {
            if let Some(c) = op.channel() {
                guards.push(ready(p, c, self.queues[&c].len(), op));
            }
            self.step(t, guards, r, op)?;
        }
        if plan.blocked.is_empty() {
            return Ok(true);
        }
        let mut choices = Vec::new();
        for (_, op) in plan.blocked {
            let c = op.channel().ok_or(Invalid("blocked local step"))?;
            choices.push(ready(p, c, self.queues[&c].len(), op));
        }
        guards.push(format!("(or {})", choices.join(" ")));
        Ok(false)
    }

    fn observe(&self, with_logs: bool) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (&r, regs) in &self.regs {
            for (a, v) in regs.iter().enumerate() {
                out.insert(name(r, a), v.clone());
            }
        }
        for (c, q) in &self.queues {
            for (i, v) in q.iter().enumerate() {
                out.insert(format!("q{c}_{i}"), v.clone());
            }
        }
        if with_logs {
            for (c, log) in &self.logs {
                for (i, v) in log.iter().enumerate() {
                    out.insert(format!("t{c}_{i}"), v.clone());
                }
            }
        }
        for (i, (c, v)) in self.receipts.iter().enumerate() {
            out.insert(format!("receipt{i}_{c}"), v.clone());
        }
        out
    }

    fn equal(&self, other: &Self, logs: bool, guards: &mut Vec<String>) {
        let a = self.observe(logs);
        let b = other.observe(logs);
        if a.keys().ne(b.keys()) {
            guards.push("false".into());
            return;
        }
        for (k, x) in a {
            guards.push(format!("(= {x} {})", b[&k]));
        }
    }
}

impl Comparison {
    fn project_symbols(
        &self,
        mut a: Symbolic,
        guards: &mut Vec<String>,
        logs: bool,
    ) -> Result<Symbolic> {
        if let Some(relay) = self.relay {
            for v in a.regs.remove(&relay.region).unwrap() {
                guards.push(format!("(= {v} {})", word(0)));
            }
            if !a.queues.remove(&relay.input).unwrap().is_empty() {
                return Err(Invalid("undrained relay"));
            }
            let removed = a.logs.remove(&relay.input).unwrap_or_default();
            if logs {
                let kept = a.logs.get(&relay.output).map_or(&[][..], Vec::as_slice);
                if removed.len() != kept.len() {
                    return Err(Invalid("relay log shape"));
                }
                for (x, y) in removed.iter().zip(kept) {
                    guards.push(format!("(= {x} {y})"));
                }
            }
        }
        Ok(a)
    }

    fn encode(&self, policy: Policy, mutant: bool) -> Result<Obligation> {
        let mut prefix = String::from("(set-logic QF_BV)\n");
        if mutant {
            prefix.push_str("(set-option :produce-models true)\n");
        }
        for var in inputs(&self.original).keys() {
            writeln!(prefix, "(declare-fun {var} () (_ BitVec 32))").unwrap();
        }
        let mut t = Terms::default();
        let mut domain = Vec::new();
        let start = Symbolic::initial(&self.original);
        let projected = self.project_symbols(start.clone(), &mut domain, false)?;
        let mut a = start.clone();
        let mut b = projected.clone();
        if !a.run(&self.original, policy, &mut t, &mut domain)? {
            return Err(Deadlock);
        }
        prefix.push_str(&t.assertion(&domain, false));
        let mut claim = Vec::new();
        if b.run(&self.rewritten, policy, &mut t, &mut claim)? {
            self.project_symbols(a.clone(), &mut claim, !mutant)?
                .equal(&b, !mutant, &mut claim);
        }
        let query = |t: &Terms, claim: &[String]| {
            format!("{prefix}{}(check-sat)\n", t.assertion(claim, true))
        };
        let forward = query(&t, &claim);
        let backward = if mutant {
            String::new()
        } else {
            if !a.run(&self.original.inverse()?, policy, &mut t, &mut claim)?
                || !b.run(&self.rewritten.inverse()?, policy, &mut t, &mut claim)?
            {
                return Err(Deadlock);
            }
            self.project_symbols(a.clone(), &mut claim, true)?
                .equal(&b, true, &mut claim);
            a.equal(&start, false, &mut claim);
            b.equal(&projected, false, &mut claim);
            query(&t, &claim)
        };
        Ok(Obligation {
            premises: format!("{prefix}(check-sat)\n"),
            forward,
            backward,
        })
    }

    #[doc = "Specialize exact finite control flow, retaining symbolic 32-bit data and clean-target guards."]
    pub fn obligation(&self, policy: Policy) -> Result<Obligation> {
        self.encode(policy, false)
    }
}

#[doc = "Generate the canonical standalone proof queries for one policy."]
pub fn generate_spatial_l13_opt(law: LawId, policy: Policy) -> Result<Obligation> {
    law.comparison()?.obligation(policy)
}

#[doc = "Require one exact live answer for every part of a proof."]
pub fn prove(o: &Obligation) -> Result<()> {
    for (label, script, expected) in [
        ("premises", &o.premises, "sat"),
        ("forward", &o.forward, "unsat"),
        ("backward", &o.backward, "unsat"),
    ] {
        let result = solve(script).map_err(Solver)?;
        if result.trim() != expected {
            return Err(Solver(format!("{label} expected {expected}, got {result}")));
        }
    }
    Ok(())
}

impl BrokenRewrite {
    #[doc = "A negated forward equivalence requesting a complete model."]
    pub fn refutation(self, policy: Policy) -> Result<String> {
        let mut text = self.comparison()?.encode(policy, true)?.forward;
        text.push_str("(get-model)\n");
        Ok(text)
    }

    #[doc = "Require a typed Z3 witness and reproduce its state or execution error in Rust."]
    pub fn refute(self, policy: Policy) -> Result<Model> {
        self.checked_refutation(policy).map(|(_, model)| model)
    }

    pub(super) fn checked_refutation(self, policy: Policy) -> Result<(String, Model)> {
        let pair = self.comparison()?;
        let script = self.refutation(policy)?;
        let output = solve(&script).map_err(Solver)?;
        let model = parse_model(&output, &inputs(&pair.original)).map_err(Solver)?;
        let mut state = State::zeroed(&pair.original)?;
        for (&r, regs) in &mut state.registers {
            for (a, v) in regs.iter_mut().enumerate() {
                *v = model[&name(r, a)];
            }
        }
        if !pair.distinguishes(&state, policy)? {
            return Err(Mismatch("unreproduced Z3 model"));
        }
        Ok((script, model))
    }
}
