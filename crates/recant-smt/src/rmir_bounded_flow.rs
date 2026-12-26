use crate::machine::{self, Event};
use crate::rmir::EncodeError;
use crate::rmir_bounded::{
    BoundedError, Cfg, MAX_BLOCK_STEPS, State, apply_const, assert_event, eval_instr_const,
    extract_eq_consts, join_terms, malformed,
};
use crate::rmir_state::Side;
use crate::rmir_word::{Known, Words, truth};
use crate::smtlib::{Script, Sort, and, app, ite, not};
use recant_mir::eval::eval;
use recant_mir::invert;
use recant_mir::ir::{Dir, Expr, Fork, Instr, Label, Link, Module, Proc, Region, Value, Values};
use std::borrow::Cow;
use std::collections::HashMap;

enum Exit {
    End,
    IfJoin {
        block: usize,
        via: Label,
    },
    LoopCheck {
        out: Label,
        ret: Label,
        cond: String,
        cval: Option<bool>,
    },
    LoopBack {
        block: usize,
        via: Label,
    },
}

enum Step {
    Next {
        block: usize,
        via: Label,
        state: State,
    },
    Done(Exit, State),
}

pub(crate) struct BoundedEnc<'a> {
    pub(crate) m: &'a Module,
    pub(crate) s: &'a mut Script,
    pub(crate) known: Known,
    pub(crate) stack: Vec<usize>,
    pub(crate) stops: Vec<Event>,
    pub(crate) loop_checks: Vec<String>,
    pub(crate) steps: usize,
    pub(crate) max_trips: usize,
}

impl BoundedEnc<'_> {
    pub(crate) fn guard(&mut self, term: String) -> String {
        match term.as_str() {
            "true" | "false" => term,
            _ => self.s.define("bg", Sort::Bool, &term),
        }
    }

    fn stop(&mut self, guard: &str, (cond, code): Event) {
        let g = match cond.as_str() {
            "false" => return,
            "true" => guard.to_string(),
            _ => self.guard(and(&[guard.to_string(), cond])),
        };
        self.stops.push((g, code));
    }

    pub(crate) fn proc(&mut self, p: &Proc, dir: Dir, start: State) -> Result<State, BoundedError> {
        let run: Cow<'_, Proc> = match dir {
            Dir::Forward => Cow::Borrowed(p),
            Dir::Backward => Cow::Owned(invert::proc(p)),
        };
        let cfg = Cfg::build(&run)?;
        let (exit, end) = self.run_from(&cfg, cfg.begin, None, start)?;
        match exit {
            Exit::End => Ok(end),
            _ => Err(malformed(&run.name, "procedure did not reach end")),
        }
    }

    fn eval_cond(
        &mut self,
        proc: &str,
        env: &HashMap<Value, String>,
        cenv: &HashMap<Value, u32>,
        side: &mut Side,
        guard: &str,
        e: &Expr,
    ) -> Result<(String, Option<bool>), BoundedError> {
        let ev = side.check(e);
        self.stop(guard, ev);
        let word = Words {
            proc,
            env,
            flags: &self.known.flags,
        }
        .expr(e)?;
        let sym = self.guard(truth(&word));
        let cv = eval(e, &|v| cenv.get(&v).copied()).map(|w| w != 0);
        Ok((sym, cv))
    }

    fn eval_state_cond(
        &mut self,
        proc: &str,
        vals: &Values,
        st: &mut State,
        e: &Expr,
    ) -> Result<String, BoundedError> {
        let env: HashMap<Value, String> = vals.iter().zip(st.words.iter().cloned()).collect();
        let cenv: HashMap<Value, u32> = vals
            .iter()
            .zip(st.consts.iter())
            .filter_map(|(v, c)| c.map(|w| (v, w)))
            .collect();
        let mut cside = st.side.clone();
        cside.parks.clear();
        cside.put(vals.iter(), &st.parks);
        let (sym, _) = self.eval_cond(proc, &env, &cenv, &mut cside, &st.guard, e)?;
        st.parks = cside.take(vals.iter());
        st.side = cside;
        Ok(sym)
    }

    fn run_block<'a>(
        &mut self,
        cfg: &'a Cfg<'a>,
        mut blk: usize,
        mut head_vals: &'a Values,
        mut st: State,
    ) -> Result<Step, BoundedError> {
        loop {
            self.steps += 1;
            if self.steps > MAX_BLOCK_STEPS {
                return Err(BoundedError::Unsupported(format!(
                    "procedure `{}` exceeded bounded block step limit",
                    cfg.proc.name
                )));
            }
            let b = &cfg.proc.blocks[blk];
            let mut env: HashMap<Value, String> = head_vals.iter().zip(st.words).collect();
            let mut cenv: HashMap<Value, u32> = head_vals
                .iter()
                .zip(st.consts)
                .filter_map(|(v, c)| c.map(|w| (v, w)))
                .collect();
            let mut side = st.side;
            side.parks.clear();
            side.put(head_vals.iter(), &st.parks);
            for i in &b.body {
                self.step_instr(cfg, &st.guard, &mut env, &mut cenv, &mut side, i)?;
            }
            let vals = b.tail.values();
            let words = vals
                .iter()
                .map(|v| {
                    Words {
                        proc: &cfg.proc.name,
                        env: &env,
                        flags: &self.known.flags,
                    }
                    .read(v)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let consts: Vec<Option<u32>> = vals.iter().map(|v| cenv.get(&v).copied()).collect();
            let parks = side.take(vals.iter());
            let mut next = State {
                guard: st.guard,
                words,
                consts,
                parks,
                side,
            };
            match &b.tail {
                Link::Ends(_) => return Ok(Step::Done(Exit::End, next)),
                Link::Jump(l, _) => {
                    return Ok(Step::Next {
                        block: cfg.target(*l)?,
                        via: *l,
                        state: next,
                    });
                }
                Link::Fork(f) if f.region == Region::Loop => {
                    let mut cside = next.side.clone();
                    cside.put(vals.iter(), &next.parks);
                    let (cond, cval) = self.eval_cond(
                        &cfg.proc.name,
                        &env,
                        &cenv,
                        &mut cside,
                        &next.guard,
                        &f.cond,
                    )?;
                    next.parks = cside.take(vals.iter());
                    next.side = cside;
                    return Ok(Step::Done(
                        Exit::LoopCheck {
                            out: f.labels[0],
                            ret: f.labels[1],
                            cond,
                            cval,
                        },
                        next,
                    ));
                }
                Link::Fork(f) => {
                    let mut cside = next.side.clone();
                    cside.put(vals.iter(), &next.parks);
                    let (cond, cval) = self.eval_cond(
                        &cfg.proc.name,
                        &env,
                        &cenv,
                        &mut cside,
                        &next.guard,
                        &f.cond,
                    )?;
                    next.parks = cside.take(vals.iter());
                    next.side = cside;
                    let (join_blk, join_vals, merged) = self.run_if(cfg, f, cond, cval, next)?;
                    blk = join_blk;
                    head_vals = join_vals;
                    st = merged;
                }
            }
        }
    }

    fn step_instr(
        &mut self,
        cfg: &Cfg<'_>,
        guard: &str,
        env: &mut HashMap<Value, String>,
        cenv: &mut HashMap<Value, u32>,
        side: &mut Side,
        i: &Instr,
    ) -> Result<(), BoundedError> {
        let Instr::Call {
            dir,
            proc,
            args,
            results,
        } = i
        else {
            let cnext = eval_instr_const(i, cenv);
            let evs = match side.instr(self.s, &mut self.known, &cfg.proc.name, env, i) {
                Ok(evs) => evs,
                Err(EncodeError::Unencoded { proc, what }) => {
                    return Err(BoundedError::Unsupported(format!(
                        "procedure `{proc}` uses `{what}`, outside the modeled fragment"
                    )));
                }
                Err(e) => return Err(BoundedError::Encode(e)),
            };
            for ev in evs {
                self.stop(guard, ev);
            }
            apply_const(i, cenv, cnext);
            return Ok(());
        };
        if self.stack.contains(proc) {
            return Err(BoundedError::Unsupported(format!(
                "recursive call to `{}` is outside the bounded fragment",
                self.m.procs[*proc].name
            )));
        }
        let words = args
            .iter()
            .map(|v| {
                env.remove(&v)
                    .ok_or_else(|| malformed(&cfg.proc.name, format!("%{} is not live", v.0)))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let consts: Vec<Option<u32>> = args.iter().map(|v| cenv.remove(&v)).collect();
        let parks = side.take(args.iter());
        self.stack.push(*proc);
        let out = self.proc(
            &self.m.procs[*proc],
            *dir,
            State {
                guard: guard.to_string(),
                words,
                consts,
                parks,
                side: side.clone(),
            },
        )?;
        self.stack.pop();
        for ((r, w), c) in results.iter().zip(out.words).zip(out.consts) {
            env.insert(r, w);
            if let Some(val) = c {
                cenv.insert(r, val);
            }
        }
        side.mem = out.side.mem;
        side.put(results.iter(), &out.parks);
        Ok(())
    }

    fn run_if<'a>(
        &mut self,
        cfg: &'a Cfg<'a>,
        fork: &Fork,
        cond: String,
        cval: Option<bool>,
        st: State,
    ) -> Result<(usize, &'a Values, State), BoundedError> {
        let g_t = self.guard(and(&[st.guard.clone(), cond.clone()]));
        let g_f = self.guard(and(&[st.guard.clone(), not(&cond)]));
        let (mut st_t, mut st_f) = (st.clone(), st);
        st_t.guard = g_t.clone();
        st_f.guard = g_f.clone();
        let (jt, vt, out_t) = self.run_arm(cfg, fork.labels[0], st_t)?;
        let (jf, vf, out_f) = self.run_arm(cfg, fork.labels[1], st_f)?;
        let Link::Fork(join) = &cfg.proc.blocks[jt].head else {
            return Err(malformed(&cfg.proc.name, "if arm did not reach if join"));
        };
        if jt != jf || vt != join.labels[0] || vf != join.labels[1] {
            return Err(malformed(&cfg.proc.name, "if arms joined inconsistently"));
        }
        let words = join_terms(self.s, &g_t, Sort::Bv(32), "bw", &out_t.words, &out_f.words);
        let parks = join_terms(
            self.s,
            &g_t,
            machine::PARK,
            "bp",
            &out_t.parks,
            &out_f.parks,
        );
        let mut side = out_t.side;
        if let (Some(m0), Some(m1)) = (&mut side.mem, &out_f.side.mem)
            && m0.array != m1.array
        {
            m0.array = self
                .s
                .define("bm", Sort::Mem, &ite(&g_t, &m0.array, &m1.array));
        }
        let mut consts: Vec<Option<u32>> = match cval {
            Some(true) => out_t.consts,
            Some(false) => out_f.consts,
            None => out_t
                .consts
                .iter()
                .zip(&out_f.consts)
                .map(|(a, b)| if a == b { *a } else { None })
                .collect(),
        };
        let guard = self.guard(machine::any(&[g_t.clone(), g_f]));
        let mut merged = State {
            guard: guard.clone(),
            words,
            consts: Vec::new(),
            parks,
            side,
        };
        let jcond = self.eval_state_cond(&cfg.proc.name, &join.values, &mut merged, &join.cond)?;
        self.stop(&guard, assert_event(app("xor", &[&g_t, &jcond])));
        if cval == Some(true) {
            extract_eq_consts(&join.cond, &join.values, &mut consts);
        }
        merged.consts = consts;
        Ok((jt, &join.values, merged))
    }

    fn run_arm(
        &mut self,
        cfg: &Cfg<'_>,
        label: Label,
        st: State,
    ) -> Result<(usize, Label, State), BoundedError> {
        let blk = cfg.target(label)?;
        let (exit, out) = self.run_from(cfg, blk, Some(label), st)?;
        match exit {
            Exit::IfJoin { block, via } => Ok((block, via, out)),
            _ => Err(malformed(&cfg.proc.name, "if arm did not reach if join")),
        }
    }

    fn run_loop(
        &mut self,
        cfg: &Cfg<'_>,
        loop_top: usize,
        top: &Fork,
        mut st: State,
    ) -> Result<(Label, State), BoundedError> {
        let entry_sym = self.eval_state_cond(&cfg.proc.name, &top.values, &mut st, &top.cond)?;
        self.stop(&st.guard, assert_event(not(&entry_sym)));
        extract_eq_consts(&top.cond, &top.values, &mut st.consts);
        for _ in 0..self.max_trips {
            let (exit, out) = match self.run_block(cfg, loop_top, &top.values, st)? {
                Step::Done(e, s) => (e, s),
                Step::Next { block, via, state } => self.run_from(cfg, block, Some(via), state)?,
            };
            let Exit::LoopCheck {
                out: out_lbl,
                ret,
                cond,
                cval,
            } = exit
            else {
                return Err(malformed(&cfg.proc.name, "malformed loop body exit"));
            };
            match cval {
                Some(true) => {
                    self.loop_checks.push(app("=>", &[&out.guard, &cond]));
                    return Ok((out_lbl, out));
                }
                Some(false) => {
                    self.loop_checks.push(app("=>", &[&out.guard, &not(&cond)]));
                    let ret_blk = cfg.target(ret)?;
                    let (back_exit, mut back) = self.run_from(cfg, ret_blk, Some(ret), out)?;
                    match back_exit {
                        Exit::LoopBack { block, via }
                            if block == loop_top && via == top.labels[1] => {}
                        _ => return Err(malformed(&cfg.proc.name, "malformed loop back edge")),
                    }
                    let re_sym =
                        self.eval_state_cond(&cfg.proc.name, &top.values, &mut back, &top.cond)?;
                    self.stop(&back.guard, assert_event(re_sym));
                    st = back;
                }
                None => {
                    return Err(BoundedError::Unsupported(format!(
                        "procedure `{}` has a data-dependent loop exit",
                        cfg.proc.name
                    )));
                }
            }
        }
        Err(BoundedError::Unsupported(format!(
            "procedure `{}` loop exceeded {} iterations",
            cfg.proc.name, self.max_trips
        )))
    }

    fn run_from(
        &mut self,
        cfg: &Cfg<'_>,
        mut blk: usize,
        mut via: Option<Label>,
        mut st: State,
    ) -> Result<(Exit, State), BoundedError> {
        loop {
            let b = &cfg.proc.blocks[blk];
            let head_vals = match (&b.head, via) {
                (Link::Ends(vs), None) => vs,
                (Link::Jump(l, vs), Some(v)) if *l == v => vs,
                (Link::Fork(f), Some(v)) if f.region == Region::If => {
                    return Ok((Exit::IfJoin { block: blk, via: v }, st));
                }
                (Link::Fork(f), Some(v)) if f.region == Region::Loop && v == f.labels[1] => {
                    return Ok((Exit::LoopBack { block: blk, via: v }, st));
                }
                (Link::Fork(f), Some(v)) if f.region == Region::Loop && v == f.labels[0] => {
                    let (next_l, out) = self.run_loop(cfg, blk, f, st)?;
                    blk = cfg.target(next_l)?;
                    via = Some(next_l);
                    st = out;
                    continue;
                }
                _ => {
                    return Err(malformed(
                        &cfg.proc.name,
                        format!("block {blk} head mismatch"),
                    ));
                }
            };
            match self.run_block(cfg, blk, head_vals, st)? {
                Step::Next {
                    block,
                    via: v,
                    state,
                } => {
                    blk = block;
                    via = Some(v);
                    st = state;
                }
                Step::Done(exit, state) => return Ok((exit, state)),
            }
        }
    }
}
