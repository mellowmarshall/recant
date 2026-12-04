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
                    tagged: false,
                    widths: Default::default(),
                });
                st.cells.push(vec![Some(Byte::Unset); bytes as usize]);
                Val::Ptr(self.arrays.len() - 1, 0)
            }
            "getelementptr" => self.gep(st, rhs).map_err(fail)?,
            "load" => {
                let w = match ws[1].trim_end_matches(',') {
                    "i128" => 128,
                    t => width(t).ok_or_else(|| fail(format!("`{rhs}`")))?,
                };
                match self.ptr_operand(ws[3], &st.env).map_err(fail)? {
                    Val::Ptr(k, off) => {
                        let name = copy_name(&v, self.runs.get(&v).copied().unwrap_or(0));
                        let at = (&mut self.out, n);
                        let x =
                            mem::load(at, (&mut st.cells, &mut self.arrays), (k, off, w), &name)
                                .map_err(fail)?;
                        if x == Val::Data(format!("%{name}"), w) {
                            self.run_name(&v);
                        }
                        x
                    }
                    Val::Table(t, off) => {
                        let (name, bs) = &self.tables[t];
                        mem::table_load((name, bs), off, w).map_err(fail)?
                    }
                    _ => return Err(fail("a load through a pointer into no array".into())),
                }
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
    fn evaluate(&mut self, st: &State, ws: &[&str]) -> Result<Option<Val>, String> {
        let env = &st.env;
        let int = |x: &Val| match x {
            Val::Int(k, _) => Some(*k),
            _ => None,
        };
        if let Some((op, allowed)) = BINARY.iter().find(|(o, _)| *o == ws[0]) {
            let (fl, i) = val::flags(ws, 1, allowed);
            if ws.get(i) == Some(&"i128") {
                if *op == "add" {
                    let a = operand(ws[i + 1], Some(128), env)?;
                    let b = operand(ws[i + 2], Some(128), env)?;
                    match (a, b) {
                        (Val::Int128(0), v @ Val::Data(_, 128))
                        | (v @ Val::Data(_, 128), Val::Int128(0)) => return Ok(Some(v)),
                        (Val::Int128(x), Val::Int128(y)) => {
                            if fl.contains(&"nuw") && x.checked_add(y).is_none() {
                                return Err(
                                    "`nuw` that the constants violate (a poison value)".into()
                                );
                            }
                            if fl.contains(&"nsw") && (x as i128).checked_add(y as i128).is_none() {
                                return Err(
                                    "`nsw` that the constants violate (a poison value)".into()
                                );
                            }
                            return Ok(Some(Val::Int128(x.wrapping_add(y))));
                        }
                        _ => return Ok(None),
                    }
                }
                if matches!(
                    *op,
                    "mul" | "lshr" | "ashr" | "shl" | "and" | "or" | "sub" | "sdiv"
                ) {
                    return Ok(None);
                }
                return Err(format!(
                    "an instruction the walk does not take: `{op} i128`"
                ));
            }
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
            if ws.get(i) == Some(&"i128") || ws.get(i + 3) == Some(&"i128") {
                let ok = matches!(
                    (*op, ws.get(i).copied(), ws.get(i + 3).copied()),
                    ("zext", Some("i64" | "i32" | "i1"), Some("i128"))
                        | ("sext", Some("i64" | "i32"), Some("i128"))
                        | ("trunc", Some("i128"), Some("i64" | "i32"))
                );
                if ok {
                    return Ok(None);
                }
                return Err(format!(
                    "an instruction the walk does not take: `{op} i128`"
                ));
            }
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
                if ty == "i128" && ["ult", "slt", "sge"].contains(&pred) && fl.is_empty() {
                    return Ok(None);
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
                let w = match ty {
                    "ptr" => None,
                    "i128" => Some(128),
                    _ => Some(width(ty).ok_or("a type")?),
                };
                match operand(ws[2], Some(1), env)? {
                    Val::Int(c, _) => {
                        let pick = ws[if c == 1 { 4 } else { 6 }];
                        Ok(Some(match w {
                            None => self.ptr_operand(pick, env)?,
                            Some(_) => operand(pick, w, env)?,
                        }))
                    }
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
            "freeze" => {
                let w = width(ws.get(1).ok_or("operands")?).ok_or("a type")?;
                match operand(ws.get(2).ok_or("operands")?, Some(w), env)? {
                    Val::Int(k, _) => Ok(Some(Val::Int(k, w))),
                    Val::Undef => Err(crate::fixed_val::UNDEF.into()),
                    Val::Data(..) => Ok(None),
                    _ => Err("a pointer as an operand of an integer instruction".into()),
                }
            }
            "call" | "tail" | "extractvalue" => Ok(None),
            op => Err(format!("an instruction the walk does not take: `{op}`")),
        }
    }

    /// `icmp eq|ne ptr a, b` (module doc): `null` or a pointer into an
    /// array inside `[0, N]` each; two pointers into two arrays refused.
    fn ptr_test(&mut self, env: &Env, pred: &str, (a, b): (&str, &str)) -> Result<Val, String> {
        if !matches!(pred, "eq" | "ne") {
            return Err(format!(
                "a pointer compare `icmp {pred} ptr {a} {b}`, not `eq`/`ne`"
            ));
        }
        let va = self.ptr_operand(a, env)?;
        let vb = self.ptr_operand(b, env)?;
        let at = |v: Val| match v {
            Val::Null => Ok(None),
            Val::Ptr(k, off) if (0..=i64::from(self.arrays[k].bytes)).contains(&off) => {
                Ok(Some((false, k, off)))
            }
            Val::Ptr(k, off) => Err(format!(
                "a pointer at offset {off} of `%{}` in a compare",
                self.arrays[k].name
            )),
            Val::Table(t, off) if (0..=self.tables[t].1.len() as i64).contains(&off) => {
                Ok(Some((true, t, off)))
            }
            Val::Table(t, off) => Err(format!(
                "a pointer at offset {off} of `@{}` in a compare",
                self.tables[t].0
            )),
            _ => Err("a pointer compare of no pointer".to_string()),
        };
        let label = |is_table: bool, idx: usize| {
            if is_table {
                format!("@{}", self.tables[idx].0)
            } else {
                format!("%{}", self.arrays[idx].name)
            }
        };
        let same = match (at(va)?, at(vb)?) {
            (Some((tj, j, _)), Some((tk, k, _))) if (tj, j) != (tk, k) => {
                return Err(format!(
                    "a compare of pointers into two arrays `{}` and `{}`",
                    label(tj, j),
                    label(tk, k)
                ));
            }
            (x, y) => x == y,
        };
        Ok(Val::Int(u64::from(same == (pred == "eq")), 1))
    }

    /// `getelementptr` (module doc).
    fn gep(&mut self, st: &State, rhs: &str) -> Result<Val, String> {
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
        let (is_table, k, off, limit, shown) = match self.ptr_operand(p, &st.env)? {
            Val::Ptr(k, off) => (
                false,
                k,
                off,
                i64::from(self.arrays[k].bytes),
                format!("%{}", self.arrays[k].name),
            ),
            Val::Table(t, off) => (
                true,
                t,
                off,
                self.tables[t].1.len() as i64,
                format!("@{}", self.tables[t].0),
            ),
            _ => return Err("a getelementptr of a pointer into no array".into()),
        };
        let Val::Int(i, w) = operand(i, width(ix), &st.env)? else {
            return Err(format!("a run-time index `{i}` into `{shown}`"));
        };
        let i = match w {
            64 => i as i64,
            _ if i >> (w - 1) == 1 => i as i64 - (1i64 << w),
            _ => i as i64,
        };
        let to = i
            .checked_mul(size)
            .and_then(|d| off.checked_add(d))
            .ok_or_else(|| "a pointer offset overflow".to_string())?;
        if nuw && i < 0 {
            return Err("`nuw` that the constants violate (a poison value)".into());
        }
        if inbounds && !(0..=limit).contains(&to) {
            return Err(format!("`inbounds` offset {to} past `{shown}`"));
        }
        Ok(if is_table {
            Val::Table(k, to)
        } else {
            Val::Ptr(k, to)
        })
    }

    /// Write instruction `%v = rhs` (words `ws`), its operands replaced.
    fn write(
        &mut self,
        st: &State,
        n: usize,
        (v, rhs): (&str, &str),
        ws: &[&str],
    ) -> Result<Val, Fail> {
        let inst_width = |t: &str| {
            if t == "i128" { Some(128) } else { width(t) }
        };
        let w = match ws[0] {
            "icmp" => Some(1),
            "select" => inst_width(ws[3]),
            "extractvalue" => ws.last().and_then(|k| match *k {
                "0" => Some(32),
                "1" => Some(1),
                _ => None,
            }),
            "call" | "tail" => ws.iter().position(|x| x.starts_with('@')).and_then(|i| {
                i.checked_sub(1)
                    .and_then(|j| if ws[j] == "}" { Some(33) } else { width(ws[j]) })
            }),
            _ if CASTS.iter().any(|(o, _)| *o == ws[0]) => ws.last().and_then(|t| inst_width(t)),
            _ => ws.iter().find_map(|t| inst_width(t)),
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
        let pure = self.arms == 0 && ws[0] != "call" && ws[0] != "tail";
        if pure {
            if self.cse_block != self.out.blocks.len() {
                self.cse.clear();
                self.cse_block = self.out.blocks.len();
            }
            if let Some((val, seen)) = self.cse.get(&text)
                && *seen < self.visits
            {
                return Ok(val.clone());
            }
        }
        let name = self.run_name(v);
        self.out
            .emit(n, format!("%{name} = {text}"))
            .map_err(|e| (n, e))?;
        let val = Val::Data(format!("%{name}"), w);
        if pure {
            self.cse.entry(text).or_insert((val.clone(), self.visits));
        }
        Ok(val)
    }

    /// A line with no value: a store or an intrinsic call.
    fn effect(&mut self, st: &mut State, n: usize, ins: &str) -> Result<(), Fail> {
        let fail = |e: String| (n, e);
        let ws = val::words(ins);
        if ws[0] == "store" {
            let w = match ws[1] {
                "i128" => 128,
                t => width(t).ok_or_else(|| fail(format!("`{ins}`")))?,
            };
            let v = operand(ws[2], Some(w), &st.env).map_err(fail)?;
            return match self.ptr_operand(ws[4], &st.env).map_err(fail)? {
                Val::Ptr(k, off) => mem::store(
                    &mut self.out,
                    (&mut st.cells, &mut self.arrays),
                    (k, off, w),
                    &v,
                )
                .map_err(fail),
                Val::Table(t, _) => Err(fail(format!(
                    "a store into `@{}`, which is `readonly`",
                    self.tables[t].0
                ))),
                _ => Err(fail(format!("`{}`, no pointer into an array", ws[4]))),
            };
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
                match self.ptr_operand(last(0), &st.env).map_err(fail)? {
                    Val::Ptr(k, _) => {
                        if !self.arrays[k].local {
                            return Err(fail(format!(
                                "a lifetime of `%{}`, no local array",
                                self.arrays[k].name
                            )));
                        }
                        st.cells[k].fill(Some(Byte::Unset));
                        Ok(())
                    }
                    Val::Table(t, _) => Err(fail(format!(
                        "a lifetime of `@{}`, no local array",
                        self.tables[t].0
                    ))),
                    _ => Err(fail(format!("`{}`, no pointer into an array", last(0)))),
                }
            }
            c if c.starts_with("llvm.memset.p0.") => {
                let target = self.ptr_operand(last(0), &st.env).map_err(fail)?;
                let (b, len) = (int(1, st)?, int(2, st)?);
                let len = u32::try_from(len).map_err(|_| fail("a fill's length".into()))?;
                match target {
                    Val::Ptr(k, off) => {
                        mem::fill((&mut st.cells, &self.arrays), (k, off), (len, b as u8))
                            .map_err(fail)
                    }
                    Val::Table(t, _) => Err(fail(format!(
                        "a fill of `@{}`, which is `readonly`",
                        self.tables[t].0
                    ))),
                    _ => Err(fail(format!("`{}`, no pointer into an array", last(0)))),
                }
            }
            c if c.starts_with("llvm.memcpy.p0.p0.") => {
                let dst = self.ptr_operand(last(0), &st.env).map_err(fail)?;
                let src = self.ptr_operand(last(1), &st.env).map_err(fail)?;
                let len = u32::try_from(int(2, st)?).map_err(|_| fail("a copy's length".into()))?;
                match (dst, src) {
                    (Val::Table(t, _), _) => Err(fail(format!(
                        "a copy into `@{}`, which is `readonly`",
                        self.tables[t].0
                    ))),
                    (Val::Ptr(d, doff), Val::Ptr(s, soff)) => {
                        let at = (&mut self.out, n);
                        mem::copy(
                            at,
                            (&mut st.cells, &mut self.arrays),
                            ((d, doff), (s, soff)),
                            len,
                        )
                        .map_err(fail)
                    }
                    (Val::Ptr(d, doff), Val::Table(t, soff)) => {
                        let (name, bs) = &self.tables[t];
                        mem::copy_table(
                            (&mut st.cells, &self.arrays),
                            (d, doff),
                            (name, bs),
                            (soff, len),
                        )
                        .map_err(fail)
                    }
                    _ => Err(fail("no pointer into an array".into())),
                }
            }
            c => Err(fail(format!("a call of `@{c}` that the walk reaches"))),
        }
    }
}
