//! The copies of [`Pass`] (`crate::local`): a constant-length
//! `llvm.memcpy` moved word by word, through a local array's words or as
//! the lines of a load and a store the reader reads under its own rules.

use crate::local::{Fail, MAX_COPY, Pass};

impl Pass {
    /// The byte of word `k` of a copy's side at byte `off` of local `l`.
    fn byte(&self, l: usize, off: u32, k: u32) -> Result<u32, Fail> {
        let at = k.checked_mul(4).and_then(|d| off.checked_add(d));
        at.ok_or((Some(l), format!("a copy's word {k} past 2^32 bytes")))
    }

    /// A copy's word at `(l, off)`: in its block, aligned, inside.
    fn word(&mut self, (l, off): (usize, u32)) -> Result<(), Fail> {
        self.here(l)?;
        let bytes = self.locals[l].bytes;
        if !off.is_multiple_of(4) || off.checked_add(4).is_none_or(|end| end > bytes) {
            return Err((Some(l), format!("a copy's word at byte {off} of {bytes}")));
        }
        Ok(())
    }

    /// A copy `args` (`ptr %d, ptr %s, i64 L, i1 false`) on line `n`.
    pub(crate) fn copy(&mut self, n: usize, raw: &str, args: &[&str]) -> Result<(), Fail> {
        // a side's name, written back quoted (`%"x"`, `@"x"`): the readers
        // take a quoted name as the name
        let ptr = |t: &str| {
            let (sigil, n) = crate::line::operand(t).filter(|_| t.starts_with("ptr "))?;
            Some(format!("{sigil}\"{n}\""))
        };
        let len = args
            .get(2)
            .and_then(|t| self.target.after_index(t))
            .and_then(|t| t.trim().parse::<u32>().ok());
        // the length bound first: each side states `dereferenceable(N)`,
        // `N >= L`, and `L <= MAX_COPY`, before any line is written
        let stated = |t: &str| {
            let (_, r) = t.split_once("dereferenceable(")?;
            r.split_once(')')?.0.parse::<u32>().ok()
        };
        let past =
            |l: u32| l > MAX_COPY || args.iter().take(2).any(|t| stated(t).is_none_or(|b| b < l));
        if let Some(l) = len.filter(|l| past(*l)) {
            let why = format!(
                "a copy of {l} bytes past its sides' `dereferenceable` bytes or {MAX_COPY}"
            );
            let side = args.iter().take(2).find_map(|t| self.at(t));
            if let Some((a, _)) = side {
                return Err((Some(a), why));
            }
            self.escape(raw)?;
            self.why.insert(n, why);
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        // and all the function's copies together, before any line is written
        if let Some(l) = len {
            match self.copied.checked_add(l).filter(|t| *t <= MAX_COPY) {
                Some(t) => self.copied = t,
                None => {
                    let why = format!("copies of more than {MAX_COPY} bytes in all");
                    if let Some((a, _)) = args.iter().take(2).find_map(|t| self.at(t)) {
                        return Err((Some(a), why));
                    }
                    self.escape(raw)?;
                    self.why.insert(n, why);
                    self.out.push((n, raw.to_string()));
                    return Ok(());
                }
            }
        }
        let names = (0..len.unwrap_or(0) / 4).flat_map(|k| {
            [
                format!("memcpy.{n}.{k}"),
                format!("memcpy.{n}.{k}.src"),
                format!("memcpy.{n}.{k}.dst"),
            ]
        });
        let clash = names.clone().find(|x| self.defined.contains(x));
        let (Some(d), Some(s), Some(len), true, None) = (
            args.first().and_then(|t| ptr(t)),
            args.get(1).and_then(|t| ptr(t)),
            len,
            args.len() == 4 && args[3] == "i1 false",
            clash,
        ) else {
            self.escape(raw)?;
            self.why.insert(
                n,
                "a copy of no constant length, volatile, or with a name the function defines"
                    .into(),
            );
            self.out.push((n, raw.to_string()));
            return Ok(());
        };
        let (dl, sl) = (self.at(&d), self.at(&s));
        if let (Some(a), Some(b)) = (dl, sl)
            && a.0 == b.0
        {
            return Err((Some(a.0), "a copy within it".into()));
        }
        if !len.is_multiple_of(4) {
            if let Some((l, _)) = dl.or(sl) {
                return Err((
                    Some(l),
                    format!("a copy of {len} bytes, not whole 32-bit words"),
                ));
            }
            self.why
                .insert(n, format!("a copy of {len} bytes, not whole 32-bit words"));
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        for k in 0..len / 4 {
            let word = match sl {
                Some((l, off)) => {
                    let at = self.byte(l, off, k)?;
                    self.word((l, at))?;
                    let got = self.locals[l].words.get(&at).cloned();
                    got.ok_or((
                        Some(l),
                        format!("a copy of byte {at} before a copy sets it"),
                    ))?
                }
                None => {
                    self.out.push((n, format!("  %\"memcpy.{n}.{k}.src\" = getelementptr inbounds nuw i8, ptr {s}, {} {}", self.target.index(), 4 * k)));
                    self.out.push((
                        n,
                        format!(
                            "  %\"memcpy.{n}.{k}\" = load i32, ptr %\"memcpy.{n}.{k}.src\", align 1"
                        ),
                    ));
                    format!("%\"memcpy.{n}.{k}\"")
                }
            };
            match dl {
                Some((l, off)) => {
                    let at = self.byte(l, off, k)?;
                    self.word((l, at))?;
                    self.locals[l].words.insert(at, word);
                }
                None => {
                    self.out.push((n, format!("  %\"memcpy.{n}.{k}.dst\" = getelementptr inbounds nuw i8, ptr {d}, {} {}", self.target.index(), 4 * k)));
                    self.out.push((
                        n,
                        format!("  store i32 {word}, ptr %\"memcpy.{n}.{k}.dst\", align 1"),
                    ));
                }
            }
        }
        Ok(())
    }
}
