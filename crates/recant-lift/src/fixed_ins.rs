//! The instructions of `crate::fixed`'s walk (#1031): each line run on
//! the walk's state, evaluated on its constants or written, a store or an
//! intrinsic on the bytes. The rules are `crate::fixed`'s module
//! documentation.

use crate::fixed_mem::{self as mem, Array, Byte};
use crate::fixed_val::{self as val, BINARY, CASTS, Env, Val, operand, width};
use crate::fixed_walk::{Fail, State, Walk};
use crate::trip_fold::copy_name;

impl Walk<'_> {
    /// Run instruction `ins` (rustc's line `n`) on `st`.
    pub(crate) fn inst(&mut self, st: &mut State, n: usize, ins: &str) -> Result<(), Fail> {
        let fail = |e: String| (n, e);
        let Some((d, rhs)) = ins.split_once(" = ") else {
            return self.effect(st, n, ins);
        };
        let v = d.trim_start_matches('%').to_string();
        let ws = val::words(rhs);
        let value = match ws[0] {
            "alloca" => {
                let bytes = rhs
                    .strip_prefix("alloca [")
                    .and_then(|r| r.split_once(" x i8]"))
                    .and_then(|(b, _)| b.parse::<u32>().ok())
                    .ok_or_else(|| fail(format!("`{rhs}`")))?;
                if self.arrays.iter().any(|a| a.name == v) {
                    return Err(fail(format!("`%{v}` allocated twice")));
                }
                if self.arms > 0 {
                    return Err(fail(format!("`%{v}` allocated on an arm of a branch")));
                }
                self.arrays.push(Array {
                    name: v.clone(),
                    bytes,
                    local: true,
                    readonly: false,
                    writeonly: false,
                    widths: Default::default(),
                });
                st.cells.push(vec![Some(Byte::Unset); bytes as usize]);
                Val::Ptr(self.arrays.len() - 1, 0)
            }
            "getelementptr" => self.gep(st, rhs).map_err(fail)?,
            "load" => {
                let w =
                    width(ws[1].trim_end_matches(',')).ok_or_else(|| fail(format!("`{rhs}`")))?;
                let Val::Ptr(k, off) = operand(ws[3], None, &st.env).map_err(fail)? else {
                    return Err(fail("a load through a pointer into no array".into()));
                };
                let name = copy_name(&v, self.runs.get(&v).copied().unwrap_or(0));
                let at = (&mut self.out, n);
                let x = mem::load(at, (&mut st.cells, &mut self.arrays), (k, off, w), &name)
                    .map_err(fail)?;
                if x == Val::Data(format!("%{name}"), w) {
                    self.run_name(&v);
                }
                x
            }
            _ => match self.evaluate(st, &ws).map_err(fail)? {
                Some(x) => x,
                None => self.write(st, n, (&v, rhs), &ws)?,
            },
        };
        st.env.insert(v, value);
        Ok(())
    }

    /// The value of a constant instruction of words `ws`, or `None` when
    /// it is written.
    fn evaluate(&self, st: &State, ws: &[&str]) -> Result<Option<Val>, String> {
        let env = &st.env;
        let int = |x: &Val| match x {
            Val::Int(k, _) => Some(*k),
            _ => None,
        };
        if let Some((op, allowed)) = BINARY.iter().find(|(o, _)| *o == ws[0]) {
            let (fl, i) = val::flags(ws, 1, allowed);
            let w = width(ws.get(i).ok_or("operands")?).ok_or("a type")?;
            let (a, b) = (
                operand(ws[i + 1], Some(w), env)?,
                operand(ws[i + 2], Some(w), env)?,
            );
            return Ok(match (int(&a), int(&b)) {
                (Some(a), Some(b)) => Some(Val::Int(val::binary(op, &fl, w, a, b)?, w)),
                _ => None,
            });
        }
        if let Some((op, allowed)) = CASTS.iter().find(|(o, _)| *o == ws[0]) {
            let (fl, i) = val::flags(ws, 1, allowed);
            let (j, k) = (
                width(ws[i]).ok_or("a type")?,
                width(ws[i + 3]).ok_or("a type")?,
            );
            return int(&operand(ws[i + 1], Some(j), env)?)
                .map(|a| val::cast(op, &fl, (j, k), a).map(|r| Val::Int(r, k)))
                .transpose();
        }
        match ws[0] {
            "icmp" => {
                let (fl, i) = val::flags(ws, 1, &["samesign"]);
                let (pred, ty) = (ws[i], ws[i + 1]);
                if ty == "ptr" {
                    return self.ptr_test(env, pred, (ws[i + 2], ws[i + 3])).map(Some);
                }
                let w = width(ty).ok_or("a type")?;
                let (a, b) = (
                    operand(ws[i + 2], Some(w), env)?,
                    operand(ws[i + 3], Some(w), env)?,
                );
                Ok(match (int(&a), int(&b)) {
                    (Some(a), Some(b)) => Some(Val::Int(
                        u64::from(val::icmp(pred, !fl.is_empty(), w, a, b)?),
                        1,
                    )),
                    _ => None,
                })
            }
            "select" => {
                let ty = ws[3];
                let w = if ty == "ptr" {
                    None
                } else {
                    Some(width(ty).ok_or("a type")?)
                };
                match operand(ws[2], Some(1), env)? {
                    Val::Int(c, _) => Ok(Some(operand(ws[if c == 1 { 4 } else { 6 }], w, env)?)),
                    _ if w.is_none() => Err("a `select` of pointers on a value of the text".into()),
                    _ if [ws[4], ws[6]]
                        .iter()
                        .any(|o| operand(o, w, env) == Ok(Val::Undef)) =>
                    {
                        Err("a `select` of `undef` on a value of the text".into())
                    }
                    _ => Ok(None),
                }
            }
            "call" | "tail" => Ok(None),
            op => Err(format!("an instruction the walk does not take: `{op}`")),
        }
    }

    /// `icmp eq|ne ptr a, b` (module doc): `null` or a pointer into an
    /// array inside `[0, N]` each; two pointers into two arrays refused.
    fn ptr_test(&self, env: &Env, pred: &str, (a, b): (&str, &str)) -> Result<Val, String> {
        if !matches!(pred, "eq" | "ne") {
            return Err(format!(
                "a pointer compare `icmp {pred} ptr {a} {b}`, not `eq`/`ne`"
            ));
        }
        let at = |o: &str| match operand(o, None, env)? {
            Val::Null => Ok(None),
            Val::Ptr(k, off) if (0..=i64::from(self.arrays[k].bytes)).contains(&off) => {
                Ok(Some((k, off)))
            }
            Val::Ptr(k, off) => Err(format!(
                "a pointer at offset {off} of `%{}` in a compare",
                self.arrays[k].name
            )),
            _ => Err("a pointer compare of no pointer".to_string()),
        };
        let same = match (at(a)?, at(b)?) {
            (Some((j, _)), Some((k, _))) if j != k => {
                let (x, y) = (&self.arrays[j].name, &self.arrays[k].name);
                return Err(format!(
                    "a compare of pointers into two arrays `%{x}` and `%{y}`"
                ));
            }
            (x, y) => x == y,
        };
        Ok(Val::Int(u64::from(same == (pred == "eq")), 1))
    }

    /// `getelementptr` (module doc).
    fn gep(&self, st: &State, rhs: &str) -> Result<Val, String> {
        let mut r = rhs
            .strip_prefix("getelementptr ")
            .ok_or("a getelementptr")?;
        let inbounds = r.starts_with("inbounds ");
        r = r.strip_prefix("inbounds ").unwrap_or(r);
        let nuw = r.starts_with("nuw ");
        r = r.strip_prefix("nuw ").unwrap_or(r);
        let (size, rest) = match r.strip_prefix("i8, ") {
            Some(rest) => (1, rest),
            None => {
                let (n, rest) = r
                    .strip_prefix('[')
                    .and_then(|s| s.split_once(" x i8], "))
                    .ok_or("a type")?;
                (n.parse::<i64>().map_err(|_| "a type")?, rest)
            }
        };
        let ws: Vec<&str> = rest.split_whitespace().collect();
        let ([_, p, ix, i], true) = (ws.as_slice(), ws.len() == 4) else {
            return Err(format!("`{rhs}`"));
        };
        if *ix != self.out.index {
            return Err(format!("an index of type `{ix}`"));
        }
        let Val::Ptr(k, off) = operand(p, None, &st.env)? else {
            return Err("a getelementptr of a pointer into no array".into());
        };
        let Val::Int(i, w) = operand(i, width(ix), &st.env)? else {
            return Err(format!(
                "a run-time index `{i}` into `%{}`",
                self.arrays[k].name
            ));
        };
        let i = match w {
            64 => i as i64,
            _ if i >> (w - 1) == 1 => i as i64 - (1i64 << w),
            _ => i as i64,
        };
        let to = off + i * size;
        if nuw && i < 0 {
            return Err("`nuw` that the constants violate (a poison value)".into());
        }
        if inbounds && !(0..=i64::from(self.arrays[k].bytes)).contains(&to) {
            return Err(format!(
                "`inbounds` offset {to} past `%{}`",
                self.arrays[k].name
            ));
        }
        Ok(Val::Ptr(k, to))
    }

    /// Write instruction `%v = rhs` (words `ws`), its operands replaced.
    fn write(
        &mut self,
        st: &State,
        n: usize,
        (v, rhs): (&str, &str),
        ws: &[&str],
    ) -> Result<Val, Fail> {
        let w = match ws[0] {
            "icmp" => Some(1),
            "select" => width(ws[3]),
            "call" | "tail" => ws
                .iter()
                .position(|x| *x == "noundef")
                .and_then(|i| width(ws[i + 1])),
            _ if CASTS.iter().any(|(o, _)| *o == ws[0]) => ws.last().and_then(|t| width(t)),
            _ => ws.iter().find_map(|t| width(t)),
        };
        let w = w.ok_or_else(|| (n, format!("`{rhs}`")))?;
        let mut text = String::new();
        let mut last = 0;
        for (s, e, x) in crate::trip_fold::locals(rhs) {
            text.push_str(&rhs[last..s]);
            let o = operand(&format!("%{x}"), Some(w), &st.env).map_err(|e| (n, e))?;
            text.push_str(&val::text(&o).map_err(|e| (n, e))?);
            last = e;
        }
        text.push_str(&rhs[last..]);
        let name = self.run_name(v);
        self.out
            .emit(n, format!("%{name} = {text}"))
            .map_err(|e| (n, e))?;
        Ok(Val::Data(format!("%{name}"), w))
    }

    /// A line with no value: a store or an intrinsic call.
    fn effect(&mut self, st: &mut State, n: usize, ins: &str) -> Result<(), Fail> {
        let fail = |e: String| (n, e);
        let ws = val::words(ins);
        let ptr = |o: &str, st: &State| match operand(o, None, &st.env) {
            Ok(Val::Ptr(k, off)) => Ok((k, off)),
            Ok(_) => Err(fail(format!("`{o}`, no pointer into an array"))),
            Err(e) => Err(fail(e)),
        };
        if ws[0] == "store" {
            let w = width(ws[1]).ok_or_else(|| fail(format!("`{ins}`")))?;
            let v = operand(ws[2], Some(w), &st.env).map_err(fail)?;
            let (k, off) = ptr(ws[4], st)?;
            return mem::store((&mut st.cells, &mut self.arrays), (k, off, w), &v).map_err(fail);
        }
        let call = ins.strip_prefix("tail ").unwrap_or(ins);
        let callee = call
            .strip_prefix("call void @")
            .and_then(|r| r.split_once('('))
            .map(|(c, _)| c)
            .ok_or_else(|| fail(format!("the walk reaches `{ins}`")))?;
        let open = ins.find('(').ok_or_else(|| fail("no arguments".into()))?;
        let (args, _) =
            crate::parse::group(ins, open).ok_or_else(|| fail("no arguments".into()))?;
        let args = crate::parse::parts(args);
        let last = |i: usize| {
            args.get(i)
                .and_then(|a| a.split_whitespace().last())
                .unwrap_or("")
        };
        let int = |i: usize, st: &State| match args
            .get(i)
            .map(|a| a.split_whitespace().collect::<Vec<_>>())
        {
            Some(t) if t.len() == 2 => match operand(t[1], width(t[0]), &st.env) {
                Ok(Val::Int(k, _)) => Ok(k),
                _ => Err(fail(format!("a length or byte `{}` not constant", t[1]))),
            },
            _ => Err(fail("an argument".into())),
        };
        match callee {
            "llvm.experimental.noalias.scope.decl" => Ok(()),
            "llvm.lifetime.start.p0" | "llvm.lifetime.end.p0" => {
                let (k, _) = ptr(last(0), st)?;
                if !self.arrays[k].local {
                    return Err(fail(format!(
                        "a lifetime of `%{}`, no local array",
                        self.arrays[k].name
                    )));
                }
                st.cells[k].fill(Some(Byte::Unset));
                Ok(())
            }
            c if c.starts_with("llvm.memset.p0.") => {
                let (k, off) = ptr(last(0), st)?;
                let (b, len) = (int(1, st)?, int(2, st)?);
                let len = u32::try_from(len).map_err(|_| fail("a fill's length".into()))?;
                mem::fill((&mut st.cells, &self.arrays), (k, off), (len, b as u8)).map_err(fail)
            }
            c if c.starts_with("llvm.memcpy.p0.p0.") => {
                let (dst, src) = (ptr(last(0), st)?, ptr(last(1), st)?);
                let len = u32::try_from(int(2, st)?).map_err(|_| fail("a copy's length".into()))?;
                let at = (&mut self.out, n);
                mem::copy(at, (&mut st.cells, &mut self.arrays), (dst, src), len).map_err(fail)
            }
            c => Err(fail(format!("a call of `@{c}` that the walk reaches"))),
        }
    }
}
