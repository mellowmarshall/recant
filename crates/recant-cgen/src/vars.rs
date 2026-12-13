use recant_mir::ir::{Instr, Link, Proc, Value};
use std::collections::HashMap;

pub(crate) struct Vars(HashMap<Value, usize>);

impl Vars {
    pub(crate) fn of(p: &Proc, n: usize) -> Result<Vars, String> {
        let mut vars = Vars(HashMap::new());
        for b in &p.blocks {
            for (i, v) in vars.link(&b.head, n)?.iter().enumerate() {
                vars.define(*v, i)?;
            }
            for i in &b.body {
                vars.instr(i, n)?;
            }
            for (i, v) in vars.link(&b.tail, n)?.iter().enumerate() {
                vars.expect(*v, i)?;
            }
        }
        Ok(vars)
    }

    pub(crate) fn get(&self, v: Value) -> Result<usize, String> {
        self.0
            .get(&v)
            .copied()
            .ok_or_else(|| format!("%{} is not defined", v.0))
    }

    fn link<'l>(&self, l: &'l Link, n: usize) -> Result<&'l [Value], String> {
        let vs = l.values();
        if vs.len() == n {
            Ok(vs)
        } else {
            Err(format!(
                "a link passes {} values for {n} variables",
                vs.len()
            ))
        }
    }

    fn define(&mut self, v: Value, var: usize) -> Result<(), String> {
        match self.0.insert(v, var) {
            None => Ok(()),
            Some(_) => Err(format!("%{} is defined twice", v.0)),
        }
    }

    fn expect(&self, v: Value, var: usize) -> Result<(), String> {
        match self.get(v)? {
            got if got == var => Ok(()),
            got => Err(format!("%{} holds variable {got}, not {var}", v.0)),
        }
    }

    fn instr(&mut self, i: &Instr, n: usize) -> Result<(), String> {
        match i {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => {
                let var = self.get(*src)?;
                self.define(*dst, var)
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (self.get(src.0)?, self.get(src.1)?);
                self.define(dst.0, a)?;
                self.define(dst.1, b)
            }
            Instr::Call { args, results, .. } => {
                if args.len() != n || results.len() != n {
                    return Err(format!(
                        "a call passes {} values for {n} variables",
                        args.len()
                    ));
                }
                for (k, (a, r)) in args.iter().zip(results).enumerate() {
                    self.expect(*a, k)?;
                    self.define(*r, k)?;
                }
                Ok(())
            }
        }
    }
}
