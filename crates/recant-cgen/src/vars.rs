use recant_mir::ir::{Instr, Link, Proc, Value};

/// The store variable each value holds, by value number (#2074): a
/// procedure numbers its values from 0, so a list is a fraction of a map's
/// size; [`NONE`] marks a number no value has.
pub(crate) struct Vars(Vec<u32>);

const NONE: u32 = u32::MAX;

impl Vars {
    pub(crate) fn of(p: &Proc, n: usize) -> Result<Vars, String> {
        let mut vars = Vars(Vec::new());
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
        match self.0.get(v.0 as usize) {
            Some(&k) if k != NONE => Ok(k as usize),
            _ => Err(format!("%{} is not defined", v.0)),
        }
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
        let at = v.0 as usize;
        if at >= self.0.len() {
            self.0.resize(at + 1, NONE);
        }
        match self.0[at] {
            NONE => {
                self.0[at] = u32::try_from(var)
                    .ok()
                    .filter(|k| *k != NONE)
                    .ok_or_else(|| format!("variable {var} is out of range"))?;
                Ok(())
            }
            _ => Err(format!("%{} is defined twice", v.0)),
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
