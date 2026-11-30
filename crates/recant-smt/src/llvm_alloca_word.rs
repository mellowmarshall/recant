//! The checker's reading of a local array's words set and read one by one
//! (#722, after [`crate::llvm_trip_fold`]), written apart from the
//! lifter's (`recant_lift::local_word`): `sha256::compress`'s message
//! schedule `%w`. Trusted code, with [`crate::llvm_alloca`].
//!
//! - `call void @llvm.memset.p0.i32(ptr ... %a, i8 0, i32 N, i1 false)`
//!   (`.i64` on x86-64): LLVM sets `N` bytes from `%a` to the byte, so
//!   with byte 0 each of the `N / 4` words it covers is the constant 0. A
//!   byte other than 0, a length or start that is not whole 32-bit words,
//!   or bytes past the array are refused by name.
//! - `getelementptr [inbounds nuw] i8|[S x i8], ptr %q, iP K`, `K` a
//!   constant: the pointer `S K` bytes from `%q` (LLVM's address
//!   arithmetic; with no flags `K` may be negative, with `nuw` that is
//!   poison and refused), when that byte is inside the array or its end;
//!   with no flags at all, any byte from 0 (#998: LLVM's arithmetic
//!   without `inbounds` is no poison), each access through it checked.
//! - `store i32 V, ptr %p`, `%p` at a byte that is a multiple of 4 with
//!   four bytes of the array from it: the word there is `V` from now on.
//! - `%v = load i32, ptr %p` of such a word: the value is the word's
//!   (the last `V` stored, or the fill's 0), so the line goes and each
//!   later line reads that operand for `%v`. A word not set (memory from
//!   `alloca` is `undef` until stored, and after a lifetime marker again)
//!   is refused by name: no `undef` word enters a claim.
//!
//! - `store i64 V` and `%v = load i64` (#998, `poly1305::mul_mod`'s
//!   `%t`), at a byte that is a multiple of 4 with eight bytes of the
//!   array from it: the store sets the 64-bit word there to `V` (and
//!   forgets each word it overlaps); the load reads `V`, or 0 where a fill
//!   set both of its 32-bit words. A copy out of the array moves a 64-bit
//!   word whole, as one `store i64`, when it moves both of its halves.
//!   Mixed widths (half of a 64-bit word read as 32 bits, two 32-bit words
//!   read as 64) are refused by name.
//!
//! A block runs in order, so a load reads the word last set before it in
//! its block, or, when its block set none, the word on the block's entry
//! (`crate::llvm_alloca_region`, #1017). An access of another width stays
//! a use of the array, refused as before.

use crate::llvm_alloca::{Arr, No, State};

/// A copy's side: an array and byte, or none (not a local array).
type Side = Option<(usize, u32)>;

impl Arr {
    /// No word set: a new block, a lifetime marker.
    pub(crate) fn forget(&mut self) {
        self.set.clear();
        self.wide.clear();
        self.cells.clear();
        self.open = false;
    }
}

impl State {
    /// The byte of a word access (`what`) at byte `off` of array `a`.
    fn word(&mut self, (a, off): (usize, u32), what: &str) -> Result<u32, No> {
        let bytes = self.arrs[a].bytes;
        let inside = off.is_multiple_of(4) && u64::from(off) + 4 <= u64::from(bytes);
        match inside {
            true => Ok(off),
            false => Err(No(Some(a), format!("{what} at byte {off} of {bytes}"))),
        }
    }

    /// `%d = getelementptr` with operands `args`, from array byte `(a, off)`.
    pub(crate) fn gep(&mut self, d: &str, (a, off): (usize, u32), args: &[&str]) -> Result<(), No> {
        if self.arrs[a].cell {
            return self.cell_gep(d, (a, off), args);
        }
        let (flagged, elem) = match args[0].strip_prefix("inbounds nuw ") {
            Some(e) => (true, e),
            None => (false, args[0]),
        };
        let step: Option<i128> = if elem == "i8" {
            Some(1)
        } else {
            let n = elem
                .strip_prefix("[")
                .and_then(|e| e.strip_suffix(" x i8]"));
            n.and_then(|n| n.trim().parse().ok())
        };
        let usize_ty = self.target.map(|t| t.usize_type()).unwrap_or_default();
        let k: Option<i128> = args
            .get(2)
            .and_then(|k| k.trim().strip_prefix(usize_ty)?.strip_prefix(' '))
            .and_then(|k| k.trim().parse().ok());
        let end = i128::from(self.arrs[a].bytes);
        let byte = match (step, k, args.len()) {
            (Some(s), Some(k), 3) if !(flagged && k < 0) => s
                .checked_mul(k)
                .and_then(|d| i128::from(off).checked_add(d)),
            _ => None,
        };
        // with no `inbounds`, LLVM's arithmetic may leave the array (#998:
        // `[8 x i8] 6`, then `i8 -40`): every access checks its own bytes
        let end = match args[0].starts_with("inbounds ") {
            true => end,
            false => i128::from(u32::MAX),
        };
        match byte.filter(|b| (0..=end).contains(b)) {
            Some(b) => {
                self.into.insert(d.to_string(), (a, b as u32));
                Ok(())
            }
            None => Err(No(
                Some(a),
                format!("a pointer `%{d}` at a run-time or outside offset"),
            )),
        }
    }

    /// `llvm.memset` with operands `args` (`ptr %a, i8 B, iP N, i1 false`)
    /// at array byte `(a, off)`.
    pub(crate) fn memset(&mut self, (a, off): (usize, u32), args: &[&str]) -> Result<(), No> {
        // a fill, taken or refused: none of #503's shapes holds one
        self.words_touched = true;
        if self.arrs[a].cell {
            return self.cell_fill((a, off), args);
        }
        let bytes = self.arrs[a].bytes;
        let usize_ty = self.target.map(|t| t.usize_type()).unwrap_or_default();
        let fill = args
            .get(1)
            .and_then(|t| t.strip_prefix("i8 "))
            .map(str::trim);
        let n: Option<u32> = args
            .get(2)
            .and_then(|t| t.trim().strip_prefix(usize_ty)?.strip_prefix(' '))
            .and_then(|t| t.trim().parse().ok());
        let (Some(fill), Some(n), true) = (fill, n, args.len() == 4) else {
            return Err(No(Some(a), "a fill of no constant byte and length".into()));
        };
        if fill != "0" {
            return Err(No(Some(a), format!("a fill of byte {fill}, not 0")));
        }
        if !n.is_multiple_of(4) || !off.is_multiple_of(4) {
            let why = format!("a fill of {n} bytes at byte {off}, not whole 32-bit words");
            return Err(No(Some(a), why));
        }
        if u64::from(off) + u64::from(n) > u64::from(bytes) {
            let why = format!("a fill of {n} bytes at byte {off} past its {bytes} bytes");
            return Err(No(Some(a), why));
        }
        for b in (off..off + n).step_by(4) {
            self.put(a, b, 4, "0".to_string());
        }
        Ok(())
    }

    /// Array `a`'s word of `size` bytes (4 or 8) at byte `b` set to `v`,
    /// every word it overlaps forgotten.
    pub(crate) fn put(&mut self, a: usize, b: u32, size: u32, v: String) {
        let arr = &mut self.arrs[a];
        arr.hit.push((b, size));
        let apart = |at: u32, n: u32| at + n <= b || b + size <= at;
        arr.set.retain(|at, _| apart(*at, 4));
        arr.wide.retain(|at, _| apart(*at, 8));
        match size {
            8 => arr.wide.insert(b, v),
            _ => arr.set.insert(b, v),
        };
    }

    /// The 64-bit word at byte `b` of array `a` (`what` a load or a copy).
    fn wide_word(&mut self, a: usize, b: u32, what: &str) -> Result<String, No> {
        let arr = &self.arrs[a];
        if !b.is_multiple_of(4) || u64::from(b) + 8 > u64::from(arr.bytes) {
            return Err(No(
                Some(a),
                format!("{what} of 64 bits at byte {b} of {}", arr.bytes),
            ));
        }
        if let Some(v) = arr.wide.get(&b) {
            return Ok(v.clone());
        }
        let zero = |at: u32| arr.set.get(&at).map(String::as_str) == Some("0");
        if zero(b) && zero(b + 4) {
            return Ok("0".to_string());
        }
        let why = format!("{what} of 64 bits at byte {b} before a 64-bit store or a fill sets it");
        let unset = !arr.set.contains_key(&b) && !arr.set.contains_key(&(b + 4));
        if what == "a load" && unset {
            return self.on_entry(a, b, crate::llvm_alloca_region::Width::W64, why);
        }
        Err(No(Some(a), why))
    }

    /// Words `k`, `k + 1` of `of` a copy on line `n` from side `s` to side
    /// `d` (the written destination `dst`, index type `ix`): `true` when
    /// word `k` of the source starts a 64-bit word, moved whole.
    pub(crate) fn memcpy_wide(
        &mut self,
        n: usize,
        (s, d): (Side, Side),
        (k, of): (u32, u32),
        (dst, ix): (&str, &str),
    ) -> Result<bool, No> {
        let Some((a, off)) = s else {
            return Ok(false);
        };
        let b = u64::from(off) + 4 * u64::from(k);
        let Some(b) = u32::try_from(b)
            .ok()
            .filter(|b| self.arrs[a].wide.contains_key(b))
        else {
            return Ok(false);
        };
        if k + 1 >= of {
            return Err(No(
                Some(a),
                format!("a copy of half of the 64-bit word at byte {b}"),
            ));
        }
        let v = self.wide_word(a, b, "a copy")?;
        match d {
            Some((t, at)) => {
                let to = u64::from(at) + 4 * u64::from(k);
                let to = u32::try_from(to).ok().filter(|to| {
                    to.is_multiple_of(4) && u64::from(*to) + 8 <= u64::from(self.arrs[t].bytes)
                });
                let to = to.ok_or(No(Some(t), "a copy's 64-bit word outside it".into()))?;
                self.put(t, to, 8, v);
            }
            None => {
                let g = format!("%\"memcpy.{n}.{k}.dst\"");
                let gep = format!(
                    "  {g} = getelementptr inbounds nuw i8, ptr {dst}, {ix} {}",
                    4 * k
                );
                self.out.push((n, gep));
                self.out
                    .push((n, format!("  store i64 {v}, ptr {g}, align 1")));
            }
        }
        Ok(true)
    }

    /// `store` with operands `args` into array byte `at`: `true` when it
    /// sets a word (`i32` of a value that is no array's pointer).
    pub(crate) fn store(&mut self, at: (usize, u32), args: &[&str]) -> Result<bool, No> {
        if self.arrs[at.0].cell {
            return self.cell_store(at, args);
        }
        let (size, v) = match (args[0].strip_prefix("i32 "), args[0].strip_prefix("i64 ")) {
            (Some(v), _) => (4, v.trim()),
            (_, Some(v)) => (8, v.trim()),
            _ => return Ok(false),
        };
        let pointer = crate::llvm_tail::last_local(v).is_some_and(|x| self.into.contains_key(&x));
        if pointer || args.len() != 3 {
            return Ok(false);
        }
        let b = match size {
            8 => {
                let (a, b) = at;
                let bytes = self.arrs[a].bytes;
                if !b.is_multiple_of(4) || u64::from(b) + 8 > u64::from(bytes) {
                    return Err(No(
                        Some(a),
                        format!("a store of 64 bits at byte {b} of {bytes}"),
                    ));
                }
                b
            }
            _ => self.word(at, "a store")?,
        };
        let value = match crate::llvm_tail::last_local(v) {
            Some(x) => self
                .forward
                .get(&x)
                .cloned()
                .unwrap_or_else(|| v.to_string()),
            None => v.to_string(),
        };
        self.put(at.0, b, size, value);
        self.words_touched = true;
        Ok(true)
    }

    /// `%d = load` with operands `args` from array byte `at`: `true` when it
    /// reads a word (`i32`), which later lines read for `%d`.
    pub(crate) fn load(
        &mut self,
        n: usize,
        d: &str,
        at: (usize, u32),
        args: &[&str],
    ) -> Result<bool, No> {
        if self.arrs[at.0].cell {
            return self.cell_load(n, d, at, args);
        }
        if args[0] == "i64" && args.len() == 3 {
            let v = self.wide_word(at.0, at.1, "a load")?;
            self.forward.insert(d.to_string(), v);
            self.words_touched = true;
            return Ok(true);
        }
        if args[0] != "i32" || args.len() != 3 {
            return Ok(false);
        }
        let b = self.word(at, "a load")?;
        let v = match self.arrs[at.0].set.get(&b).cloned() {
            Some(v) => v,
            None => {
                let why = format!("a load of byte {b} before a store or a fill sets it");
                self.on_entry(at.0, b, crate::llvm_alloca_region::Width::W32, why)?
            }
        };
        self.forward.insert(d.to_string(), v);
        self.words_touched = true;
        Ok(true)
    }

    /// The rewritten lines, each loaded word's name read as its operand.
    pub(crate) fn forwarded(&self) -> Vec<(usize, String)> {
        let out = self.out.iter();
        out.map(|(n, l)| (*n, crate::llvm_mem_reload::renamed(l, &self.forward)))
            .collect()
    }
}
