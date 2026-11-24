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
//!   poison and refused), when that byte is inside the array or its end.
//! - `store i32 V, ptr %p`, `%p` at a byte that is a multiple of 4 with
//!   four bytes of the array from it: the word there is `V` from now on.
//! - `%v = load i32, ptr %p` of such a word: the value is the word's
//!   (the last `V` stored, or the fill's 0), so the line goes and each
//!   later line reads that operand for `%v`. A word not set (memory from
//!   `alloca` is `undef` until stored, and after a lifetime marker again)
//!   is refused by name: no `undef` word enters a claim.
//!
//! A block runs in order and each block label forgets the words
//! (`crate::llvm_alloca`, #766), so a load reads the word last set before
//! it in its block. An access of another width stays a use of the array,
//! refused as before.

use crate::llvm_alloca::{No, State};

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
        let set = &mut self.arrs[a].set;
        set.extend((off..off + n).step_by(4).map(|b| (b, "0".to_string())));
        Ok(())
    }

    /// `store` with operands `args` into array byte `at`: `true` when it
    /// sets a word (`i32` of a value that is no array's pointer).
    pub(crate) fn store(&mut self, at: (usize, u32), args: &[&str]) -> Result<bool, No> {
        let Some(v) = args[0].strip_prefix("i32 ").map(str::trim) else {
            return Ok(false);
        };
        let pointer = crate::llvm_tail::last_local(v).is_some_and(|x| self.into.contains_key(&x));
        if pointer || args.len() != 3 {
            return Ok(false);
        }
        let b = self.word(at, "a store")?;
        let value = match crate::llvm_tail::last_local(v) {
            Some(x) => self
                .forward
                .get(&x)
                .cloned()
                .unwrap_or_else(|| v.to_string()),
            None => v.to_string(),
        };
        self.arrs[at.0].set.insert(b, value);
        self.words_touched = true;
        Ok(true)
    }

    /// `%d = load` with operands `args` from array byte `at`: `true` when it
    /// reads a word (`i32`), which later lines read for `%d`.
    pub(crate) fn load(&mut self, d: &str, at: (usize, u32), args: &[&str]) -> Result<bool, No> {
        if args[0] != "i32" || args.len() != 3 {
            return Ok(false);
        }
        let b = self.word(at, "a load")?;
        let Some(v) = self.arrs[at.0].set.get(&b).cloned() else {
            let why = format!("a load of byte {b} before a store or a fill sets it");
            return Err(No(Some(at.0), why));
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
