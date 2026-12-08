//! Initial-state overrides: `--reg rN=VALUE`, `--mem ADDR=VALUE` and
//! `--input W,W,...`. A value is decimal, `-N` (stored as two's
//! complement) or `0x` hexadecimal, with optional `_` separators.

use std::collections::{BTreeMap, VecDeque};

use recant_emu::machine::Machine;

/// The overrides of one command line. A later `--reg` or `--mem` for the
/// same register or address wins.
#[derive(Default)]
pub struct Overrides {
    regs: BTreeMap<usize, u32>,
    mem: BTreeMap<usize, u32>,
    input: Option<Vec<u32>>,
}

/// An unsigned number: decimal or `0x` hexadecimal, `_` ignored.
fn unsigned(s: &str) -> Option<u64> {
    let t = s.replace('_', "");
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => Some(h)
            .filter(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| u64::from_str_radix(h, 16).ok()),
        None => Some(t.as_str())
            .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|d| d.parse().ok()),
    }
}

/// A 32-bit word: `0..=0xffff_ffff`, or `-N` down to `-2^31`.
fn word(s: &str) -> Result<u32, String> {
    let bad = || format!("bad value `{s}`: expected a 32-bit word (decimal, -N or 0x hex)");
    match s.strip_prefix('-') {
        Some(rest) => unsigned(rest)
            .filter(|&v| v <= 1 << 31)
            .map(|v| (v as u32).wrapping_neg())
            .ok_or_else(bad),
        None => unsigned(s)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(bad),
    }
}

/// `spec` split at its `=`.
fn split<'a>(spec: &'a str, flag: &str, form: &str) -> Result<(&'a str, &'a str), String> {
    spec.split_once('=')
        .ok_or_else(|| format!("{flag} `{spec}`: expected {form}"))
}

impl Overrides {
    /// Add `--reg rN=VALUE`. `r0` reads 0 always, so it takes only 0.
    pub fn reg(&mut self, spec: &str) -> Result<(), String> {
        let (name, value) = split(spec, "--reg", "rN=VALUE")?;
        let n = name
            .strip_prefix('r')
            .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|d| d.parse::<usize>().ok())
            .ok_or_else(|| format!("--reg `{spec}`: `{name}` is not a register rN"))?;
        let v = word(value).map_err(|e| format!("--reg `{spec}`: {e}"))?;
        if n == 0 && v != 0 {
            return Err(format!("--reg `{spec}`: r0 is hardwired to 0"));
        }
        self.regs.insert(n, v);
        Ok(())
    }

    /// Add `--mem ADDR=VALUE`.
    pub fn mem(&mut self, spec: &str) -> Result<(), String> {
        let (addr, value) = split(spec, "--mem", "ADDR=VALUE")?;
        let a = unsigned(addr)
            .and_then(|a| usize::try_from(a).ok())
            .ok_or_else(|| format!("--mem `{spec}`: bad address `{addr}`"))?;
        let v = word(value).map_err(|e| format!("--mem `{spec}`: {e}"))?;
        self.mem.insert(a, v);
        Ok(())
    }

    /// Set `--input W,W,...`; an empty argument is an empty stream.
    pub fn input(&mut self, spec: &str) -> Result<(), String> {
        if self.input.is_some() {
            return Err("--input can only be given once".into());
        }
        let words = match spec {
            "" => Vec::new(),
            _ => spec
                .split(',')
                .map(|t| word(t.trim()).map_err(|e| format!("--input `{spec}`: {e}")))
                .collect::<Result<_, _>>()?,
        };
        self.input = Some(words);
        Ok(())
    }

    /// Write the overrides into the assembled machine `m`.
    pub fn apply(&self, m: &mut Machine) -> Result<(), String> {
        let nregs = m.regs.len();
        for (&n, &v) in &self.regs {
            *m.regs.get_mut(n).ok_or_else(|| {
                format!(
                    "--reg r{n}: the machine has {nregs} registers (r0..r{})",
                    nregs.saturating_sub(1)
                )
            })? = v;
        }
        let words = m.mem.len();
        for (&a, &v) in &self.mem {
            *m.mem
                .get_mut(a)
                .ok_or_else(|| format!("--mem {a}: data memory has {words} words"))? = v;
        }
        if let Some(input) = &self.input {
            m.input = VecDeque::from(input.clone());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_read_decimal_negative_and_hex() {
        assert_eq!(word("7"), Ok(7));
        assert_eq!(word("-1"), Ok(u32::MAX));
        assert_eq!(word("-2147483648"), Ok(0x8000_0000));
        assert_eq!(word("0xFFFF_FFFF"), Ok(u32::MAX));
        assert_eq!(word("0X10"), Ok(16));
        for bad in [
            "",
            "-",
            "0x",
            "4294967296",
            "-2147483649",
            "+1",
            "1e3",
            "r1",
        ] {
            assert!(word(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn registers_need_a_lowercase_r_and_r0_stays_zero() {
        let mut o = Overrides::default();
        assert!(o.reg("r0=0").is_ok());
        assert!(o.reg("r0=1").is_err());
        assert!(o.reg("R1=1").is_err());
        assert!(o.reg("r-1=1").is_err());
        assert!(o.reg("1=1").is_err());
        assert!(o.reg("r1").is_err());
    }

    #[test]
    fn input_rejects_empty_tokens_and_a_second_flag() {
        let mut o = Overrides::default();
        assert!(o.input("1,,2").is_err());
        assert!(o.input("").is_ok());
        assert!(o.input("1").is_err());
    }
}
