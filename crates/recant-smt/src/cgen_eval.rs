use crate::cgen_cert::CgenError;
use crate::cgen_eval_ops::{SVal, ValTy};
use crate::cgen_expr::CExpr;
use crate::cgen_parse::{CAssignOp, CStmt, CUnit, VarTarget};
use crate::machine::{self, Event, Mem};
use crate::rmir_bounded::MAX_LOOP_TRIPS;
use crate::smtlib::{Script, Sort, and, app, extract, ite, lit, not};
use std::collections::HashMap;

const MAX_STMT_STEPS: usize = 32_768;

#[derive(Clone)]
pub(crate) enum LocalVal {
    Uninit,
    Scalar(SVal, bool),
    Array(Vec<SVal>),
    MemAlias,
}

pub(crate) struct CRun {
    pub(crate) ok: String,
    pub(crate) stop: String,
    pub(crate) store: Vec<String>,
    pub(crate) mem: Option<String>,
    pub(crate) loop_checks: Vec<String>,
    pub(crate) ub_checks: Vec<String>,
}

pub(crate) struct CEval<'a> {
    pub(crate) unit: &'a CUnit,
    pub(crate) s: &'a mut Script,
    pub(crate) v: Vec<String>,
    pub(crate) v_const: Vec<Option<u32>>,
    pub(crate) mem: Option<Mem>,
    /// C99 §6.7.3.1 covers the entire executing block, including callees.
    /// The alias name itself enters lexical scope only at its declaration.
    pub(crate) restrict_mem: bool,
    pub(crate) scopes: Vec<HashMap<String, LocalVal>>,
    pub(crate) stops: Vec<Event>,
    pub(crate) prior_stop: String,
    pub(crate) loop_checks: Vec<String>,
    pub(crate) ub_checks: Vec<String>,
    call_stack: Vec<String>,
    steps: usize,
    max_trips: usize,
}

enum Flow {
    Continue,
    Break,
}

pub(crate) fn run_func(
    s: &mut Script,
    unit: &CUnit,
    entry: &str,
    start_v: &[String],
    start_const: &[Option<u32>],
    mem: Option<Mem>,
) -> Result<CRun, CgenError> {
    let mut ev = CEval {
        unit,
        s,
        v: start_v.to_vec(),
        v_const: start_const.to_vec(),
        mem,
        restrict_mem: false,
        scopes: Vec::new(),
        stops: Vec::new(),
        prior_stop: "false".to_string(),
        loop_checks: Vec::new(),
        ub_checks: Vec::new(),
        call_stack: Vec::new(),
        steps: 0,
        max_trips: MAX_LOOP_TRIPS,
    };
    ev.call("true", entry)?;
    let (stops, code) = machine::first(&ev.stops);
    let ok = ev.guard(not(&stops));
    let stop = if code.starts_with("(_ bv") {
        code
    } else {
        ev.s.define("ck", machine::CODE, &code)
    };
    let loop_checks = ev
        .loop_checks
        .into_iter()
        .map(|chk| app("=>", &[&ok, &chk]))
        .collect();
    Ok(CRun {
        ok,
        stop,
        store: ev.v,
        mem: ev.mem.map(|m| m.array),
        loop_checks,
        ub_checks: ev.ub_checks,
    })
}

impl CEval<'_> {
    fn call(&mut self, guard: &str, name: &str) -> Result<(), CgenError> {
        if self.call_stack.iter().any(|f| f == name) {
            return Err(CgenError::Unsupported(format!(
                "recursive C function `{name}` is outside the bounded fragment"
            )));
        }
        let body = self
            .unit
            .funcs
            .get(name)
            .ok_or_else(|| CgenError::Malformed(format!("missing C function `{name}`")))?;
        self.call_stack.push(name.to_string());
        let saved_scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
        let flow = self.exec_stmts(guard, body, false);
        self.scopes = saved_scopes;
        self.call_stack.pop();
        match flow? {
            Flow::Continue => Ok(()),
            Flow::Break => Err(CgenError::Malformed(format!(
                "`break` outside loop in `{name}`"
            ))),
        }
    }

    fn exec_stmts(
        &mut self,
        guard: &str,
        stmts: &[CStmt],
        in_loop: bool,
    ) -> Result<Flow, CgenError> {
        let enclosing = self.restrict_mem;
        for stmt in stmts {
            if matches!(stmt, CStmt::AliasMem(_)) {
                if self.restrict_mem {
                    return Err(CgenError::Unsupported(
                        "overlapping restrict memory aliases are outside the modeled fragment"
                            .into(),
                    ));
                }
                self.restrict_mem = true;
            }
        }
        let mut flow = Flow::Continue;
        for st in stmts {
            flow = self.exec_stmt(guard, st, in_loop)?;
            if matches!(flow, Flow::Break) {
                break;
            }
        }
        self.restrict_mem = enclosing;
        Ok(flow)
    }

    fn exec_stmt(&mut self, guard: &str, stmt: &CStmt, in_loop: bool) -> Result<Flow, CgenError> {
        self.steps += 1;
        if self.steps > MAX_STMT_STEPS {
            return Err(CgenError::Unsupported(
                "C99 symbolic execution exceeded bounded step limit".into(),
            ));
        }
        match stmt {
            CStmt::Nop => Ok(Flow::Continue),
            CStmt::Block(body) => {
                self.scopes.push(HashMap::new());
                let res = self.exec_stmts(guard, body, in_loop);
                self.scopes.pop();
                res
            }
            CStmt::AliasMem(alias) => {
                self.reserve_local(alias)?;
                if let Some(top) = self.scopes.last_mut() {
                    top.insert(alias.clone(), LocalVal::MemAlias);
                }
                Ok(Flow::Continue)
            }
            CStmt::DeclScalars { mutable, ty, decls } => {
                let target_ty = ValTy::from_ctype(*ty);
                for (name, init) in decls {
                    self.reserve_local(name)?;
                    let raw = self.eval_expr(guard, init)?;
                    let mut val = self.cast(raw, target_ty);
                    val.term = self.def(val.ty.sort(), &val.term);
                    if let Some(top) = self.scopes.last_mut() {
                        top.insert(name.clone(), LocalVal::Scalar(val, *mutable));
                    }
                }
                Ok(Flow::Continue)
            }
            CStmt::DeclArray { name, init } => {
                self.reserve_local(name)?;
                let mut elems = Vec::with_capacity(init.len());
                for e in init {
                    let raw = self.eval_expr(guard, e)?;
                    let mut val = self.cast(raw, ValTy::U32);
                    val.term = self.def(Sort::Bv(32), &val.term);
                    elems.push(val);
                }
                if let Some(top) = self.scopes.last_mut() {
                    top.insert(name.clone(), LocalVal::Array(elems));
                }
                Ok(Flow::Continue)
            }
            CStmt::AssignVar { idx, op, rhs } => {
                let rv = self.eval_expr(guard, rhs)?;
                let cur = self.read_var(*idx)?;
                let cur_k = self.v_const.get(*idx).copied().flatten();
                let cur_sv = SVal {
                    term: cur.clone(),
                    ty: ValTy::U32,
                    known: cur_k.map(u64::from),
                };
                self.check_u32_compound_i64(guard, &cur_sv, *op, &rv);
                let r32 = self.cast(rv, ValTy::U32);
                let (next_term, next_k) = match op {
                    CAssignOp::Set => (r32.term, r32.known.map(|x| x as u32)),
                    CAssignOp::Add => (
                        app("bvadd", &[&cur, &r32.term]),
                        cur_k.zip(r32.known).map(|(a, b)| a.wrapping_add(b as u32)),
                    ),
                    CAssignOp::Sub => (
                        app("bvsub", &[&cur, &r32.term]),
                        cur_k.zip(r32.known).map(|(a, b)| a.wrapping_sub(b as u32)),
                    ),
                    CAssignOp::Xor => (
                        app("bvxor", &[&cur, &r32.term]),
                        cur_k.zip(r32.known).map(|(a, b)| a ^ (b as u32)),
                    ),
                    CAssignOp::And => (
                        app("bvand", &[&cur, &r32.term]),
                        cur_k.zip(r32.known).map(|(a, b)| a & (b as u32)),
                    ),
                    CAssignOp::Or => (
                        app("bvor", &[&cur, &r32.term]),
                        cur_k.zip(r32.known).map(|(a, b)| a | (b as u32)),
                    ),
                };
                self.v[*idx] = self.def(Sort::Bv(32), &next_term);
                self.v_const[*idx] = next_k;
                Ok(Flow::Continue)
            }
            CStmt::AssignLocal { name, op, rhs } => {
                let rv = self.eval_expr(guard, rhs)?;
                self.assign_local_scalar(guard, name, *op, rv)?;
                Ok(Flow::Continue)
            }
            CStmt::AssignMem { base, addr, rhs } => {
                self.check_mem_write_base(base.as_deref())?;
                let av = self.eval_expr(guard, addr)?;
                let rv = self.eval_expr(guard, rhs)?;
                let r32 = self.cast(rv, ValTy::U32);
                let Some(m) = self.mem.clone() else {
                    return Err(CgenError::Malformed(
                        "C memory write without data memory".into(),
                    ));
                };
                let a32_term = self.check_mem_addr(guard, av, &m.size);
                let updated = app("store", &[&m.array, &a32_term, &r32.term]);
                let next_arr = self.s.define("cm", Sort::Mem, &updated);
                if let Some(mem) = self.mem.as_mut() {
                    mem.array = next_arr;
                }
                Ok(Flow::Continue)
            }
            CStmt::Put64 { idx, rhs } => {
                if *idx + 1 >= self.v.len() {
                    return Err(CgenError::Malformed(format!(
                        "rc_put64 index {idx} out of bounds"
                    )));
                }
                let rv = self.eval_expr(guard, rhs)?;
                let r64 = self.cast(rv, ValTy::U64);
                let lo = self.def(Sort::Bv(32), &extract(31, 0, &r64.term));
                let hi = self.def(Sort::Bv(32), &extract(63, 32, &r64.term));
                self.v[*idx] = lo;
                self.v[*idx + 1] = hi;
                self.v_const[*idx] = r64.known.map(|x| x as u32);
                self.v_const[*idx + 1] = r64.known.map(|x| (x >> 32) as u32);
                Ok(Flow::Continue)
            }
            CStmt::Assert(cond) => {
                let cv = self.eval_expr(guard, cond)?;
                let (cb, _) = self.to_bool(&cv);
                self.stop(guard, (not(&cb), crate::machine::Code::Assert.lit()));
                self.learn_eq_consts(cond);
                Ok(Flow::Continue)
            }
            CStmt::Require { cond, code } => {
                let cv = self.eval_expr(guard, cond)?;
                let (cb, _) = self.to_bool(&cv);
                self.stop(guard, (not(&cb), code.lit()));
                self.learn_eq_consts(cond);
                Ok(Flow::Continue)
            }
            CStmt::Range { target, lo, hi } => {
                let w = match target {
                    VarTarget::Store(idx) => self.read_var(*idx)?,
                    VarTarget::Local(name) => {
                        let lv = self.read_local_scalar(name)?;
                        if lv.ty != ValTy::U32 {
                            return Err(CgenError::Unsupported(format!(
                                "RC_RANGE on non-uint32_t local `{name}`"
                            )));
                        }
                        lv.term
                    }
                };
                let span = hi.wrapping_sub(*lo);
                let diff = app("bvsub", &[&w, &lit(32, u64::from(*lo))]);
                let ok = app("bvule", &[&diff, &lit(32, u64::from(span))]);
                self.require_no_ub(guard, ok);
                Ok(Flow::Continue)
            }
            CStmt::Stop(code) => {
                self.stop(guard, ("true".to_string(), code.lit()));
                Ok(Flow::Continue)
            }
            CStmt::Call(callee) => {
                self.call(guard, callee)?;
                Ok(Flow::Continue)
            }
            CStmt::If {
                cond,
                then_body,
                else_body,
            } => self.exec_if(guard, cond, then_body, else_body, in_loop),
            CStmt::BreakIf(cond) => {
                if !in_loop {
                    return Err(CgenError::Malformed("`break` outside loop".into()));
                }
                let cv = self.eval_expr(guard, cond)?;
                let (cb, ck) = self.to_bool(&cv);
                match ck {
                    Some(true) => {
                        self.loop_checks.push(app("=>", &[guard, &cb]));
                        Ok(Flow::Break)
                    }
                    Some(false) => {
                        self.loop_checks.push(app("=>", &[guard, &not(&cb)]));
                        Ok(Flow::Continue)
                    }
                    None => Err(CgenError::Unsupported(
                        "data-dependent loop break condition is outside the bounded fragment"
                            .into(),
                    )),
                }
            }
            CStmt::Loop(body) => {
                for _ in 0..self.max_trips {
                    self.scopes.push(HashMap::new());
                    let flow = self.exec_stmts(guard, body, true);
                    self.scopes.pop();
                    match flow? {
                        Flow::Break => return Ok(Flow::Continue),
                        Flow::Continue => {}
                    }
                }
                Err(CgenError::Unsupported(format!(
                    "C99 loop exceeded {} bounded iterations",
                    self.max_trips
                )))
            }
        }
    }

    fn exec_if(
        &mut self,
        guard: &str,
        cond: &CExpr,
        then_body: &[CStmt],
        else_body: &[CStmt],
        in_loop: bool,
    ) -> Result<Flow, CgenError> {
        let cv = self.eval_expr(guard, cond)?;
        let (cb, ck) = self.to_bool(&cv);
        let g_t = self.guard(and(&[guard.to_string(), cb.clone()]));
        let g_f = self.guard(and(&[guard.to_string(), not(&cb)]));
        let saved_v = self.v.clone();
        let saved_c = self.v_const.clone();
        let saved_m = self.mem.clone();
        let saved_scopes = self.scopes.clone();

        self.scopes.push(HashMap::new());
        let ft = self.exec_stmts(&g_t, then_body, in_loop)?;
        self.scopes.pop();
        if matches!(ft, Flow::Break) {
            return Err(CgenError::Unsupported(
                "nested break inside `if` block".into(),
            ));
        }
        let then_v = std::mem::replace(&mut self.v, saved_v);
        let then_c = std::mem::replace(&mut self.v_const, saved_c);
        let then_m = std::mem::replace(&mut self.mem, saved_m);
        let then_scopes = std::mem::replace(&mut self.scopes, saved_scopes);

        self.scopes.push(HashMap::new());
        let ff = self.exec_stmts(&g_f, else_body, in_loop)?;
        self.scopes.pop();
        if matches!(ff, Flow::Break) {
            return Err(CgenError::Unsupported(
                "nested break inside `else` block".into(),
            ));
        }
        for i in 0..self.v.len() {
            if then_v[i] != self.v[i] {
                self.v[i] = self.def(Sort::Bv(32), &ite(&cb, &then_v[i], &self.v[i]));
            }
            self.v_const[i] = match ck {
                Some(true) => then_c[i],
                Some(false) => self.v_const[i],
                None if then_c[i] == self.v_const[i] => then_c[i],
                None => None,
            };
        }
        if let (Some(tm), Some(em)) = (then_m, self.mem.as_mut())
            && tm.array != em.array
        {
            em.array = self
                .s
                .define("cm", Sort::Mem, &ite(&cb, &tm.array, &em.array));
        }
        for (d, then_sc) in then_scopes.into_iter().enumerate() {
            for (name, tv) in then_sc {
                if let LocalVal::Scalar(t_sv, true) = tv
                    && let Some(LocalVal::Scalar(e_sv, true)) = self.scopes[d].get(&name).cloned()
                    && t_sv.term != e_sv.term
                {
                    let merged = self.def(e_sv.ty.sort(), &ite(&cb, &t_sv.term, &e_sv.term));
                    let known = match ck {
                        Some(true) => t_sv.known,
                        Some(false) => e_sv.known,
                        None if t_sv.known == e_sv.known => t_sv.known,
                        None => None,
                    };
                    self.scopes[d].insert(
                        name,
                        LocalVal::Scalar(
                            SVal {
                                term: merged,
                                ty: e_sv.ty,
                                known,
                            },
                            true,
                        ),
                    );
                }
            }
        }
        Ok(Flow::Continue)
    }
}
