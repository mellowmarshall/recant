//! The text form of a cert cache entry ([`crate::cert_cache`]): its
//! header, the whole output of the solver run, the query, then the
//! SHA-256 of all of that.
//!
//! ```text
//! ; recant-smt cert cache: checker 3, z3 <pin>, rlimit <n>
//! ; output: <bytes> bytes
//! <the output, exactly as the solver printed it>
//! <the query>
//! ; sha256 <hex>
//! ```
//!
//! An entry whose checksum does not match, or whose output holds a
//! `(check-sat)` answer that is not one of the four ([`ANSWERS`]) or a
//! response the crate cannot read ([`crate::model::responses`]), is
//! corrupt. An entry of an older form (checker 2 and before: an
//! `; answers:` line in place of the output) is corrupt to this reader;
//! its header names its checker version, so the audit counts it as of
//! another checker ([`older`]).

use crate::model::{Response, responses};
use crate::sha256;
use std::io::Write;

/// The answers an output may hold: the decided ones, then the undecided.
pub const ANSWERS: [&str; 4] = ["sat", "unsat", "unknown", "timeout"];

/// The start of every entry's header, before the checker version.
pub const HEADER_START: &str = "; recant-smt cert cache: checker ";

/// Is `a` an answer that decides nothing?
pub fn undecided(a: &str) -> bool {
    ANSWERS[2..].contains(&a)
}

/// An entry, read back and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Its first line: the checker version, the pin and the limit.
    pub header: String,
    /// The whole output of the run: its `(check-sat)` answers and the
    /// values it printed.
    pub output: String,
    /// The query.
    pub query: String,
}

impl Entry {
    /// The resource limit the entry was run with, from its header.
    pub fn rlimit(&self) -> Option<u64> {
        self.header.rsplit(' ').next()?.parse().ok()
    }
}

/// The `(check-sat)` answers in a run's `output`; an error when it holds
/// any other response (a `(get-value)` list).
pub fn statuses(output: &str) -> Result<Vec<String>, String> {
    responses(output)?
        .into_iter()
        .map(|r| match r {
            Response::Status(s) => Ok(s),
            other => Err(format!("not a check-sat answer: {other:?}")),
        })
        .collect()
}

/// Is `output` one the cache may hold: every response readable, every
/// answer one of the four?
fn well_formed(output: &str) -> bool {
    responses(output).is_ok_and(|rs| {
        rs.iter().all(|r| match r {
            Response::Status(s) => ANSWERS.contains(&s.as_str()),
            Response::Values(_) => true,
        })
    })
}

/// The text of an entry.
pub fn text(header: &str, output: &str, query: &str) -> String {
    let body = format!(
        "{header}\n; output: {} bytes\n{output}{query}\n",
        output.len()
    );
    let sum = sha256::hex(body.as_bytes());
    format!("{body}; sha256 {sum}\n")
}

pub(crate) fn write_to<W: Write>(
    writer: &mut W,
    header: &str,
    output: &str,
    query: &str,
) -> std::io::Result<()> {
    let mut hasher = sha256::Hasher::new();
    let len_line = format!("\n; output: {} bytes\n", output.len());
    let parts: [&[u8]; 5] = [
        header.as_bytes(),
        len_line.as_bytes(),
        output.as_bytes(),
        query.as_bytes(),
        b"\n",
    ];
    for part in parts {
        hasher.update(part);
        writer.write_all(part)?;
    }
    let sum = hasher.finish_hex();
    writer.write_all(b"; sha256 ")?;
    writer.write_all(sum.as_bytes())?;
    writer.write_all(b"\n")
}

/// Borrowed parts of a validated cache entry (`header`, `output`, `query`).
fn parse_slices(text: &str) -> Option<(&str, &str, &str)> {
    let without_nl = text.strip_suffix('\n')?;
    let split = without_nl.rfind('\n')?;
    let body = &text[..=split];
    let last = &without_nl[split + 1..];
    if last.strip_prefix("; sha256 ")? != sha256::hex(body.as_bytes()) {
        return None;
    }
    let (header, rest) = body.split_once('\n')?;
    let (line, rest) = rest.split_once('\n')?;
    let n: usize = line
        .strip_prefix("; output: ")?
        .strip_suffix(" bytes")?
        .parse()
        .ok()?;
    let (output, query) = (rest.get(..n)?, rest.get(n..)?.strip_suffix('\n')?);
    if !well_formed(output) {
        return None;
    }
    Some((header, output, query))
}

/// Read an entry's `text`; `None` when it is corrupt (or of an older
/// form).
pub fn read(text: &str) -> Option<Entry> {
    let (header, output, query) = parse_slices(text)?;
    Some(Entry {
        header: header.to_string(),
        output: output.to_string(),
        query: query.to_string(),
    })
}

/// Validate raw entry `bytes` and return its output only when its header and
/// query match `want_header` and `want_query` exactly. Avoids UTF-8 validation
/// over multi-megabyte queries and rejects header/query mismatches before
/// computing SHA-256.
pub(crate) fn read_matching_bytes(
    bytes: &[u8],
    want_header: &str,
    want_query: &str,
) -> Option<String> {
    let without_nl = bytes.strip_suffix(b"\n")?;
    let split = without_nl.iter().rposition(|&b| b == b'\n')?;
    let body = &bytes[..=split];
    let last = &without_nl[split + 1..];
    let want_sum = last.strip_prefix(b"; sha256 ")?;
    if want_sum.len() != 64 {
        return None;
    }

    let nl1 = body.iter().position(|&b| b == b'\n')?;
    let header = &body[..nl1];
    if header != want_header.as_bytes() {
        return None;
    }
    let rest = &body[nl1 + 1..];
    let nl2 = rest.iter().position(|&b| b == b'\n')?;
    let line = std::str::from_utf8(&rest[..nl2]).ok()?;
    let n: usize = line
        .strip_prefix("; output: ")?
        .strip_suffix(" bytes")?
        .parse()
        .ok()?;
    let rest = &rest[nl2 + 1..];
    let (out_bytes, query_nl) = (rest.get(..n)?, rest.get(n..)?);
    let query = query_nl.strip_suffix(b"\n")?;
    if query != want_query.as_bytes() {
        return None;
    }
    let output = std::str::from_utf8(out_bytes).ok()?;
    if !well_formed(output) {
        return None;
    }
    if want_sum != sha256::hex(body).as_bytes() {
        return None;
    }
    Some(output.to_string())
}

/// Is `text` an entry of another checker version, by its first line, the
/// header (whatever its form after that)?
pub fn older(text: &str, checker: u32) -> bool {
    let first = text.lines().next().unwrap_or_default();
    first
        .strip_prefix(HEADER_START)
        .and_then(|r| r.split(',').next())
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|v| v != checker)
}

#[cfg(test)]
mod tests {
    use super::{read, read_matching_bytes, text, well_formed, write_to};
    use std::io::{BufWriter, Write};

    #[test]
    fn write_to_matches_text_and_rejects_single_byte_flip() {
        let header = "; recant-smt cert cache: checker 3, z3 5.3.3 fcd0, rlimit 100";
        let big_query = format!(
            "(set-logic QF_BV)\n{}(check-sat)\n",
            "(assert (= (_ bv1 32) (_ bv1 32)))\n".repeat(2500)
        );
        let model_q = "(declare-const x (_ BitVec 8))\n(check-sat)\n";
        let cases: [(&str, &str); 4] = [
            ("sat\nunsat\n", "(check-sat)\n(reset)\n(check-sat)\n"),
            ("sat\n((x #x04))\n", model_q),
            ("unknown\n", ""),
            ("sat\nunsat\n", &big_query),
        ];
        for (output, query) in cases {
            let expected = text(header, output, query);
            let mut raw = Vec::new();
            {
                let mut bw = BufWriter::new(&mut raw);
                write_to(&mut bw, header, output, query).expect("write_to");
                bw.flush().expect("flush");
            }
            assert_eq!(raw, expected.as_bytes());
            let decoded = std::str::from_utf8(&raw).expect("utf8");
            let parsed = read(decoded).expect("read");
            assert_eq!(parsed.header, header);
            assert_eq!(parsed.output, output);
            assert_eq!(parsed.query, query);
            assert_eq!(
                read_matching_bytes(&raw, header, query).as_deref(),
                Some(output)
            );

            let mut bad_sum = raw.clone();
            let last = bad_sum.len() - 2;
            bad_sum[last] = match bad_sum[last] {
                b'0' => b'1',
                _ => b'0',
            };
            assert_eq!(read_matching_bytes(&bad_sum, header, query), None);
            let bad_text = std::str::from_utf8(&bad_sum).expect("utf8");
            assert_eq!(read(bad_text), None);

            let prefix = format!("{header}\n; output: {} bytes\n", output.len());
            let mut bad_body = raw.clone();
            bad_body[prefix.len()] ^= 0x01;
            assert_eq!(read_matching_bytes(&bad_body, header, query), None);
            let bad_body_text = std::str::from_utf8(&bad_body).expect("utf8");
            assert_eq!(read(bad_body_text), None);
        }

        let mut model_raw = Vec::new();
        let model_out = "sat\n((x #x04))\n";
        write_to(&mut model_raw, header, model_out, model_q).expect("write_to");
        let pos = model_raw
            .windows(4)
            .position(|w| w == b"#x04")
            .expect("#x04");
        model_raw[pos + 3] = b'5';
        assert!(well_formed("sat\n((x #x05))\n"));
        assert_eq!(read_matching_bytes(&model_raw, header, model_q), None);
        let model_text = std::str::from_utf8(&model_raw).expect("utf8");
        assert_eq!(read(model_text), None);
    }
}
