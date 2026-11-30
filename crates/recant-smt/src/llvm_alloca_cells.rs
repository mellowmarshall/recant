//! The checker's local arrays of byte cells (#1017), written apart from
//! the lifter's (`recant_lift::local_cells`). Trusted code. The real array
//! is `poly1305::mac`'s block buffer `%b = alloca [17 x i8]`: a fill of
//! 0, the stores `b[j] = msg[off + j]` at its byte loop's run-time `j`
//! and `b[len] = 1`, then `load i128` at byte 0 (four `load i32`,
//! `crate::llvm_wide128`) and `load i8` at byte 16.
//!
//! **Which arrays** ([`cell_arrays`]): `%a = alloca [N x i8]`, `N` at most
//! [`MOST_CELLS`], with a pointer `getelementptr inbounds nuw i8, ptr %a,
//! iP %x` at a run-time index, every other line that names it or a
//! pointer from it a `getelementptr`, a `store i8` (of a value that is no
//! such pointer), a `load i8` or `load i32`, a fill or a lifetime marker.
//!
//! **The reading.** Byte `c` is the `i8` value cell `c`, carried across
//! blocks as words are (`crate::llvm_alloca_region`). A fill of byte 0
//! sets the cells it covers to 0. A `store i8 V` at constant byte `c` sets
//! cell `c` to `V`. A `store i8 V` at the run-time index `%x` (the
//! function's `k`-th such store) is, for each cell `c` in order,
//! `%cell.k.c.eq = icmp eq iP %x, c` and `%cell.k.c = select i1
//! %cell.k.c.eq, i8 V, i8 <cell c>`: the pointer is `inbounds`, so `%x`
//! names a cell or the end, and a store at the end is undefined behaviour;
//! in a run with none it sets exactly cell `%x`. `load i8` at byte `c`
//! reads cell `c`. `load i32` at byte `c` (four cells inside) is the
//! cells `c` to `c + 3` little-endian: each non-constant one as
//! `%v.zi = zext i8 <cell> to i32` and (`i > 0`) `%v.si = shl i32 %v.zi,
//! 8i`, joined in order by `%v.oi = or i32 ...`, then `%v = or i32 <join>,
//! K` (`K` the constant cells' bits), or `K` itself when every cell is a
//! constant. Any other access is refused by name.

use crate::llvm_alloca::{No, State};
use crate::llvm_alloca_region::Width;
use crate::llvm_tail::{assigned, last_local, names};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The largest array read as cells.
pub(crate) const MOST_CELLS: u32 = 64;

/// The arrays of `body` read as byte cells (the module docs).
pub(crate) fn cell_arrays(body: &[(usize, String)]) -> HashSet<String> {
    let text = |raw: &str| {
        crate::llvm_tail::text(raw)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let mut from: HashMap<String, String> = HashMap::new();
    let mut at_run_time: HashSet<String> = HashSet::new();
    for (_, raw) in body {
        let t = text(raw);
        let Some((d, rhs)) = assigned(&t) else {
            continue;
        };
        let (op, tail) = rhs.split_once(' ').unwrap_or((rhs, ""));
        let args = crate::llvm_ir::split_top(tail);
        match op {
            "alloca" => {
                let n = args
                    .first()
                    .and_then(|a| a.strip_prefix('['))
                    .and_then(|a| a.strip_suffix(" x i8]"))
                    .and_then(|a| a.trim().parse::<u32>().ok());
                if n.is_some_and(|n| n <= MOST_CELLS) {
                    from.insert(d.clone(), d);
                }
            }
            "getelementptr" => {
                let base = args.get(1).and_then(|b| last_local(b));
                let Some(root) = base.and_then(|b| from.get(&b).cloned()) else {
                    continue;
                };
                let run_time = args.get(2).is_some_and(|i| i.contains('%'));
                if run_time && args.len() == 3 && args[0] == "inbounds nuw i8" {
                    at_run_time.insert(root.clone());
                }
                from.insert(d, root);
            }
            _ => {}
        }
    }
    let mut refused: HashSet<String> = HashSet::new();
    for (_, raw) in body {
        let t = text(raw);
        let named = names(&t).unwrap_or_default();
        let Some(root) = named.iter().find_map(|(_, x)| from.get(x)) else {
            continue;
        };
        let ok = match assigned(&t) {
            Some((_, rhs)) => [
                "alloca ",
                "getelementptr ",
                "load i8, ptr ",
                "load i32, ptr ",
            ]
            .into_iter()
            .any(|p| rhs.starts_with(p)),
            None => {
                let value = t
                    .strip_prefix("store i8 ")
                    .map(|r| r.split(',').next().unwrap_or_default());
                let plain = value.is_some_and(|v| {
                    !v.contains('%') || !from.contains_key(v.trim_start_matches('%'))
                });
                plain || t.contains("@llvm.memset.") || t.contains("@llvm.lifetime.")
            }
        };
        if !ok {
            refused.insert(root.clone());
        }
    }
    at_run_time.retain(|r| !refused.contains(r));
    at_run_time
}

impl State {
    /// The value operand `t` (`iN v`) reads: its last word, or the
    /// operand a forwarded load reads.
    fn read_of(&self, t: &str) -> String {
        let last = t.split_whitespace().last().unwrap_or_default();
        match last_local(last) {
            Some(x) => self
                .forward
                .get(&x)
                .cloned()
                .unwrap_or_else(|| last.to_string()),
            None => last.to_string(),
        }
    }

    /// The run-time pointer operand `p` names.
    pub(crate) fn cell_ptr(&self, p: &str) -> Option<(usize, String, String)> {
        self.into_cells.get(&last_local(p)?).cloned()
    }

    /// A name `n` for a written line, or why there is none.
    fn new_name(&self, a: usize, n: String) -> Result<String, No> {
        let plain = n
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b'-');
        if plain && !self.defs.contains(&n) {
            return Ok(n);
        }
        Err(No(Some(a), format!("a value `%{n}` it cannot name")))
    }

    /// `%d = getelementptr` operands `args` from cell array byte `(a, off)`.
    pub(crate) fn cell_gep(
        &mut self,
        d: &str,
        (a, off): (usize, u32),
        args: &[&str],
    ) -> Result<(), No> {
        let bytes = self.arrs[a].bytes;
        let ix = self.target.map(|t| t.usize_type()).unwrap_or_default();
        let idx = args.get(2).copied().unwrap_or_default();
        let ty = idx
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string();
        let k: Option<u32> = idx
            .trim()
            .strip_prefix(ix)
            .and_then(|k| k.strip_prefix(' '))
            .and_then(|k| k.trim().parse().ok());
        let shaped = args.len() == 3 && args[0] == "inbounds nuw i8";
        match k {
            Some(k) if shaped && u64::from(off) + u64::from(k) <= u64::from(bytes) => {
                self.into.insert(d.to_string(), (a, off + k));
                Ok(())
            }
            None if shaped && off == 0 && idx.contains('%') => {
                let x = self.read_of(idx);
                self.into_cells.insert(d.to_string(), (a, ty, x));
                Ok(())
            }
            _ => Err(No(
                Some(a),
                format!("a pointer `%{d}` at a run-time or outside offset"),
            )),
        }
    }

    /// A fill with operands `args` of cell array byte `(a, off)`.
    pub(crate) fn cell_fill(&mut self, (a, off): (usize, u32), args: &[&str]) -> Result<(), No> {
        let ix = self.target.map(|t| t.usize_type()).unwrap_or_default();
        let fill = args
            .get(1)
            .and_then(|t| t.strip_prefix("i8 "))
            .map(str::trim);
        let n: Option<u32> = args
            .get(2)
            .and_then(|t| t.trim().strip_prefix(ix)?.strip_prefix(' '))
            .and_then(|t| t.trim().parse().ok());
        let arr = &mut self.arrs[a];
        match (fill, n) {
            (Some("0"), Some(n))
                if args.len() == 4 && u64::from(off) + u64::from(n) <= u64::from(arr.bytes) =>
            {
                arr.hit.push((off, n));
                for c in off..off + n {
                    arr.cells.insert(c, "0".to_string());
                }
                Ok(())
            }
            _ => Err(No(
                Some(a),
                "a fill of byte cells of no byte 0 inside".into(),
            )),
        }
    }

    /// `store` operands `args` into cell `(a, off)`.
    pub(crate) fn cell_store(&mut self, (a, off): (usize, u32), args: &[&str]) -> Result<bool, No> {
        if args.len() != 3 || !args[0].starts_with("i8 ") || off >= self.arrs[a].bytes {
            return Err(No(
                Some(a),
                format!("a store `{}` into byte cells", args[0]),
            ));
        }
        let v = self.read_of(args[0]);
        let arr = &mut self.arrs[a];
        arr.hit.push((off, 1));
        arr.cells.insert(off, v);
        self.words_touched = true;
        Ok(true)
    }

    /// `store` operands `args` (line `n`) at a run-time cell index.
    pub(crate) fn cell_store_at(&mut self, n: usize, args: &[&str]) -> Result<(), No> {
        let (a, ty, x) = self.cell_ptr(args[1]).unwrap_or_default();
        if args.len() != 3 || !args[0].starts_with("i8 ") {
            return Err(No(
                Some(a),
                format!("a store `{}` into byte cells", args[0]),
            ));
        }
        let v = self.read_of(args[0]);
        let k = self.region.cell_stores;
        self.region.cell_stores += 1;
        let bytes = self.arrs[a].bytes;
        let mut before = Vec::with_capacity(bytes as usize);
        for c in 0..bytes {
            let old = match self.arrs[a].cells.get(&c) {
                Some(o) => o.clone(),
                None => {
                    let why = format!("a store at a run-time byte before a fill sets byte {c}");
                    self.on_entry(a, c, Width::W8, why)?
                }
            };
            before.push(old);
        }
        let mut cells = BTreeMap::new();
        for (c, old) in before.into_iter().enumerate() {
            let eq = self.new_name(a, format!("cell.{k}.{c}.eq"))?;
            let to = self.new_name(a, format!("cell.{k}.{c}"))?;
            self.out
                .push((n, format!("  %{eq} = icmp eq {ty} {x}, {c}")));
            self.out
                .push((n, format!("  %{to} = select i1 %{eq}, i8 {v}, i8 {old}")));
            cells.insert(c as u32, format!("%{to}"));
        }
        let arr = &mut self.arrs[a];
        arr.hit.push((0, bytes));
        arr.cells = cells;
        self.words_touched = true;
        Ok(())
    }

    /// The value of cell `c` of array `a` a load reads.
    fn cell_value(&mut self, a: usize, c: u32) -> Result<String, No> {
        if let Some(v) = self.arrs[a].cells.get(&c) {
            return Ok(v.clone());
        }
        let why = format!("a load of byte {c} before a store or a fill sets it");
        self.on_entry(a, c, Width::W8, why)
    }

    /// `%d = load` operands `args` (line `n`) of cell array byte `(a, off)`.
    pub(crate) fn cell_load(
        &mut self,
        n: usize,
        d: &str,
        (a, off): (usize, u32),
        args: &[&str],
    ) -> Result<bool, No> {
        let size: u32 = match (args.len(), args[0]) {
            (3, "i8") => 1,
            (3, "i32") => 4,
            _ => 0,
        };
        if size == 0 || u64::from(off) + u64::from(size) > u64::from(self.arrs[a].bytes) {
            let why = format!("a load `{}` of byte cells at byte {off}", args[0]);
            return Err(No(Some(a), why));
        }
        self.words_touched = true;
        if size == 1 {
            let v = self.cell_value(a, off)?;
            self.forward.insert(d.to_string(), v);
            return Ok(true);
        }
        let mut constant: u32 = 0;
        let mut joined: Option<String> = None;
        for i in 0..4u32 {
            let cell = self.cell_value(a, off + i)?;
            if let Ok(x) = cell.parse::<i64>() {
                constant |= (x as u32 & 0xff) << (8 * i);
                continue;
            }
            let z = self.new_name(a, format!("{d}.z{i}"))?;
            self.out
                .push((n, format!("  %{z} = zext i8 {cell} to i32")));
            let term = if i == 0 {
                z
            } else {
                let s = self.new_name(a, format!("{d}.s{i}"))?;
                self.out
                    .push((n, format!("  %{s} = shl i32 %{z}, {}", 8 * i)));
                s
            };
            joined = Some(match joined {
                None => format!("%{term}"),
                Some(j) => {
                    let o = self.new_name(a, format!("{d}.o{i}"))?;
                    self.out.push((n, format!("  %{o} = or i32 {j}, %{term}")));
                    format!("%{o}")
                }
            });
        }
        let k = constant as i32;
        match joined {
            Some(j) => self.out.push((n, format!("  %{d} = or i32 {j}, {k}"))),
            None => {
                self.forward.insert(d.to_string(), k.to_string());
            }
        }
        Ok(true)
    }
}
