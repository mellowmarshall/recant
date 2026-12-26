//! A local array of byte cells (#1017): `poly1305::mac`'s block buffer
//! `%b = alloca [17 x i8]`, filled with 0, its bytes `b[j]` stored at the
//! run-time index `j` of its inner loop and `b[len] = 1` at the run-time
//! `len`, then read as one `load i128` at byte 0 (its four `load i32`,
//! `crate::wide128`) and one `load i8` at byte 16.
//!
//! **Which arrays** ([`scan`]): an `alloca [N x i8]` (`N` at most
//! [`MAX_CELLS`]) with a pointer `getelementptr inbounds nuw i8, ptr %a,
//! IX %x` at a run-time index into it, whose every other use (through it
//! or a pointer at a constant offset from it) is a `store i8`, a `load i8`
//! or `load i32`, a fill or a lifetime marker. Every other local array is
//! read as before (`crate::local_word`).
//!
//! **The reading.** Byte `c` of the array is a cell, an `i8` value; the
//! cells are read across blocks as words are (`crate::local_region`).
//!
//! - A fill of byte 0 sets the cells it covers to 0 (any length inside).
//! - `store i8 V, ptr %p`, `%p` at constant byte `c`: cell `c` is `V`.
//! - `store i8 V, ptr %p`, `%p` the array at run-time index `%x` (store
//!   `k` of the function's such stores, in order), for each cell `c`:
//!
//!   ```text
//!   %cell.k.c.eq = icmp eq IX %x, c
//!   %cell.k.c = select i1 %cell.k.c.eq, i8 V, i8 <cell c>
//!   ```
//!
//!   The proven upper bound on `%x` must be strictly below the array size.
//!   The selected cell takes `V` and the others keep their values.
//! - `%v = load i8, ptr %p` at constant byte `c` reads cell `c` (the line
//!   goes; later lines read the cell in place of `%v`).
//! - `%v = load i32, ptr %p` at constant byte `c` (`c + 4` inside):
//!   little-endian, the cells `c` to `c + 3` that are no constant as
//!   `%v.zi = zext i8 <cell> to i32`, `%v.si = shl i32 %v.zi, 8i` (`i >
//!   0`), joined by `%v.oi = or i32 ...` in order, and `%v = or i32 <the
//!   join>, K`, `K` the constant cells' bits; with no such cell, `%v` is
//!   `K`.
//!
//! Any other access of such an array (a load at a run-time index, a store
//! of another width, a copy) is refused by name. recant-smt reads the
//! same arrays apart (`llvm_alloca_cells`).

use crate::local::{Fail, Pass};
use crate::local_region::Kind;
use std::collections::{HashMap, HashSet};

/// The most bytes of an array read as cells.
pub(crate) const MAX_CELLS: u32 = 64;

/// The text of line `raw` and its assignment, if any.
fn split(raw: &str) -> (&str, Option<(String, &str)>) {
    let text = crate::line::text(raw).unwrap_or_default().trim();
    (text, crate::line::assignment(text))
}

/// The arrays of `body` read as byte cells (the module docs).
pub(crate) fn scan(body: &[(usize, String)]) -> HashSet<String> {
    let mut root: HashMap<String, String> = HashMap::new();
    let mut dynamic = HashSet::new();
    let mut dyn_ptrs = HashSet::new();
    for (_, raw) in body {
        let (_, Some((v, rhs))) = split(raw) else {
            continue;
        };
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        let ps = crate::parse::parts(rest);
        if op == "alloca" {
            let n = ps.first().and_then(|t| t.strip_prefix('['));
            let n = n.and_then(|t| t.strip_suffix(" x i8]"));
            if n.and_then(|n| n.trim().parse::<u32>().ok())
                .is_some_and(|n| n <= MAX_CELLS)
            {
                root.insert(v.clone(), v);
            }
        } else if op == "getelementptr" {
            let base = ps.get(1).and_then(|b| crate::line::operand(b));
            let Some(r) = base
                .as_ref()
                .filter(|(s, _)| *s == '%')
                .and_then(|(_, b)| root.get(b).cloned())
            else {
                continue;
            };
            let at_run_time = ps.get(2).is_some_and(|i| i.contains('%'));
            if at_run_time && ps.len() == 3 && ps[0] == "inbounds nuw i8" {
                dynamic.insert(r.clone());
                dyn_ptrs.insert(v.clone());
            } else if base.is_some_and(|(_, b)| dyn_ptrs.contains(&b)) {
                dyn_ptrs.insert(v.clone());
            }
            root.insert(v, r);
        }
    }
    let mut bad = HashSet::new();
    for (_, raw) in body {
        let (text, def) = split(raw);
        let names = crate::line::names(text).unwrap_or_default();
        let Some(r) = names.iter().find_map(|(_, n)| root.get(n)) else {
            continue;
        };
        let rhs = def.as_ref().map(|d| d.1);
        let fine = match rhs {
            Some(r_rhs) if r_rhs.starts_with("load ") => {
                let ps = crate::parse::parts(r_rhs.trim_start_matches("load "));
                let ptr_dyn = ps
                    .get(1)
                    .and_then(|p| crate::line::operand(p))
                    .is_some_and(|(s, n)| s == '%' && dyn_ptrs.contains(&n));
                !ptr_dyn
                    && (r_rhs.starts_with("load i8, ptr ") || r_rhs.starts_with("load i32, ptr "))
            }
            Some(r_rhs) => ["alloca ", "getelementptr "]
                .iter()
                .any(|p| r_rhs.starts_with(p)),
            None => {
                let stored = text
                    .strip_prefix("store i8 ")
                    .and_then(|t| t.split(',').next());
                stored.is_some_and(|v| {
                    !v.contains('%') || !root.contains_key(v.trim_start_matches('%'))
                }) || text.contains("@llvm.memset.")
                    || text.contains("@llvm.lifetime.")
            }
        };
        if !fine {
            bad.insert(r.clone());
        }
    }
    dynamic.retain(|r| !bad.contains(r));
    dynamic
}

impl Pass {
    /// The run-time pointer operand `t` names, if it is one.
    pub(crate) fn dyn_at(&self, t: &str) -> Option<(usize, String, String)> {
        match crate::line::operand(t)? {
            ('%', q) => self.dyn_ptrs.get(&q).cloned(),
            _ => None,
        }
    }

    /// Name `n` for a line the pass writes, or why it cannot.
    fn fresh(&self, l: usize, n: String) -> Result<String, Fail> {
        let plain = n
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c));
        match plain && !self.defined.contains(&n) {
            true => Ok(n),
            false => Err((Some(l), format!("a value `%{n}` it cannot name"))),
        }
    }

    /// `%v = getelementptr ...` `ps` into a byte-cell array.
    pub(crate) fn cell_gep(&mut self, v: String, ps: &[&str]) -> Result<(), Fail> {
        let (l, off) = self.at(ps[1]).unwrap_or_default();
        let bytes = self.locals[l].bytes;
        let idx = ps.get(2).copied().unwrap_or_default();
        let ty = idx
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string();
        let k = self
            .target
            .after_index(idx)
            .and_then(|k| k.trim().parse::<u32>().ok());
        let shaped = ps.len() == 3 && ps[0] == "inbounds nuw i8";
        match k {
            Some(k) if shaped && off.checked_add(k).is_some_and(|e| e <= bytes) => {
                self.ptrs.insert(v, (l, off + k));
                Ok(())
            }
            None if shaped && off == 0 && idx.contains('%') => {
                let x = self.operand_of(idx);
                let bound = self.idx_bounds.upper(&self.cur_block, &x).ok_or_else(|| {
                    (
                        Some(l),
                        format!("a byte index `{x}` with no static upper bound"),
                    )
                })?;
                if bound >= bytes {
                    return Err((
                        Some(l),
                        format!("byte index upper bound {bound} out of bounds for {bytes} bytes"),
                    ));
                }
                self.dyn_ptrs.insert(v, (l, ty, x));
                Ok(())
            }
            _ => Err((
                Some(l),
                format!("a pointer `%{v}` at a run-time or outside offset"),
            )),
        }
    }

    /// A fill `args` of a byte-cell array at `(l, off)`.
    pub(crate) fn cell_fill(&mut self, (l, off): (usize, u32), args: &[&str]) -> Result<(), Fail> {
        let bytes = self.locals[l].bytes;
        let byte = args.get(1).and_then(|t| t.strip_prefix("i8 "));
        let len = args
            .get(2)
            .and_then(|t| self.target.after_index(t))
            .and_then(|t| t.trim().parse::<u32>().ok());
        match (byte.map(str::trim), len, args.len()) {
            (Some("0"), Some(len), 4) if off.checked_add(len).is_some_and(|e| e <= bytes) => {
                let local = &mut self.locals[l];
                local.touched.push((off, len));
                for c in off..off + len {
                    local.cells.insert(c, "0".into());
                }
                Ok(())
            }
            _ => Err((Some(l), "a fill of byte cells of no byte 0 inside".into())),
        }
    }

    /// `store ...` `ps` into byte cell `(l, off)`.
    pub(crate) fn cell_store(&mut self, (l, off): (usize, u32), ps: &[&str]) -> Result<bool, Fail> {
        if ps.len() != 3 || !ps[0].starts_with("i8 ") || off >= self.locals[l].bytes {
            return Err((Some(l), format!("a store `{}` into byte cells", ps[0])));
        }
        let v = self.operand_of(ps[0]);
        let local = &mut self.locals[l];
        local.touched.push((off, 1));
        local.cells.insert(off, v);
        self.touched_word = true;
        Ok(true)
    }

    /// `store ...` `ps` (line `n`) at a run-time index of byte cells.
    pub(crate) fn cell_store_at(&mut self, n: usize, ps: &[&str]) -> Result<(), Fail> {
        let (l, ty, x) = self.dyn_at(ps[1]).unwrap_or_default();
        if ps.len() != 3 || !ps[0].starts_with("i8 ") {
            return Err((Some(l), format!("a store `{}` into byte cells", ps[0])));
        }
        let v = self.operand_of(ps[0]);
        let k = self.region.stores;
        self.region.stores += 1;
        let bytes = self.locals[l].bytes;
        let mut olds = Vec::new();
        for c in 0..bytes {
            let old = match self.locals[l].cells.get(&c).cloned() {
                Some(o) => o,
                None => {
                    let why = format!("a store at a run-time byte before a fill sets byte {c}");
                    self.inherited(l, c, Kind::Cell, why)?
                }
            };
            olds.push(old);
        }
        let (ty, x) = self.emit_idx(n, l, k, ty, x)?;
        let mut cells = HashMap::new();
        for (c, old) in (0..bytes).zip(olds) {
            let eq = self.fresh(l, format!("cell.{k}.{c}.eq"))?;
            let to = self.fresh(l, format!("cell.{k}.{c}"))?;
            self.out
                .push((n, format!("  %{eq} = icmp eq {ty} {x}, {c}")));
            self.out
                .push((n, format!("  %{to} = select i1 %{eq}, i8 {v}, i8 {old}")));
            cells.insert(c, format!("%{to}"));
        }
        let local = &mut self.locals[l];
        local.touched.push((0, bytes));
        local.cells = cells;
        self.touched_word = true;
        Ok(())
    }

    /// The value of byte cell `(l, c)` a load reads.
    fn cell(&mut self, l: usize, c: u32) -> Result<String, Fail> {
        match self.locals[l].cells.get(&c).cloned() {
            Some(v) => Ok(v),
            None => {
                let why = format!("a load of byte {c} before a store or a fill sets it");
                self.inherited(l, c, Kind::Cell, why)
            }
        }
    }

    /// `%v = load ...` `ps` (line `n`) of byte cells at `(l, off)`.
    pub(crate) fn cell_load(
        &mut self,
        n: usize,
        v: &str,
        (l, off): (usize, u32),
        ps: &[&str],
    ) -> Result<bool, Fail> {
        let bytes = self.locals[l].bytes;
        let width = match (ps.len(), ps[0]) {
            (3, "i8") => 1,
            (3, "i32") => 4,
            _ => 0,
        };
        if width == 0 || off.checked_add(width).is_none_or(|e| e > bytes) {
            return Err((
                Some(l),
                format!("a load `{}` of byte cells at byte {off}", ps[0]),
            ));
        }
        self.touched_word = true;
        if width == 1 {
            let c = self.cell(l, off)?;
            self.forward.insert(v.to_string(), c);
            return Ok(true);
        }
        let (mut k, mut acc) = (0u32, None::<String>);
        for i in 0..4 {
            let c = self.cell(l, off + i)?;
            if let Ok(x) = c.parse::<i64>() {
                k |= (x as u32 & 0xff) << (8 * i);
                continue;
            }
            let z = self.fresh(l, format!("{v}.z{i}"))?;
            self.out.push((n, format!("  %{z} = zext i8 {c} to i32")));
            let t = match i {
                0 => z,
                _ => {
                    let s = self.fresh(l, format!("{v}.s{i}"))?;
                    self.out
                        .push((n, format!("  %{s} = shl i32 %{z}, {}", 8 * i)));
                    s
                }
            };
            acc = Some(match acc {
                None => format!("%{t}"),
                Some(a) => {
                    let o = self.fresh(l, format!("{v}.o{i}"))?;
                    self.out.push((n, format!("  %{o} = or i32 {a}, %{t}")));
                    format!("%{o}")
                }
            });
        }
        match acc {
            Some(a) => self
                .out
                .push((n, format!("  %{v} = or i32 {a}, {}", k as i32))),
            None => {
                self.forward.insert(v.to_string(), (k as i32).to_string());
            }
        }
        Ok(true)
    }
}
