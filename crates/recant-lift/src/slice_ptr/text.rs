//! Pointer iterator operands and GEP steps.

use super::{Error, FLAGS, Reader, Target, parts};

pub(super) fn uses_ptr_ssa(body_lines: &[&str]) -> bool {
    body_lines.iter().skip(1).any(|raw| {
        let s = crate::line::text(raw).unwrap_or_default().trim();
        let Some((lhs, rhs)) = s.split_once(" = ") else {
            return false;
        };
        if !lhs.starts_with('%') {
            return false;
        }
        let rhs = rhs.trim();
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        (op == "phi" && is_phi_ptr(rest)) || (op == "icmp" && is_icmp_ptr(rest))
    })
}

pub(super) fn is_phi_ptr(rest: &str) -> bool {
    let open = rest.find('[').unwrap_or(rest.len());
    rest[..open].trim() == "ptr"
}

pub(super) fn is_icmp_ptr(rest: &str) -> bool {
    parts(rest)
        .first()
        .and_then(|lhs| lhs.split_whitespace().filter(|t| !FLAGS.contains(t)).nth(1))
        == Some("ptr")
}

pub(super) fn strip_gep_flags(mut rest: &str) -> &str {
    loop {
        rest = rest.trim_start();
        if let Some(r) = rest
            .strip_prefix("inbounds ")
            .or_else(|| rest.strip_prefix("nuw "))
        {
            rest = r;
        } else {
            return rest;
        }
    }
}

pub(super) fn gep_stride(ty: &str) -> Option<u32> {
    match ty.trim() {
        "i8" => Some(1),
        t => t
            .strip_prefix('[')
            .and_then(|t| t.strip_suffix(" x i8]"))
            .and_then(|n| n.trim().parse::<u32>().ok()),
    }
}

pub(super) fn ptr_local(s: &str) -> Option<&str> {
    s.trim()
        .strip_prefix("ptr")?
        .trim()
        .strip_prefix('%')
        .map(|q| q.trim_matches('"'))
}

pub(super) fn gep_base_and_idx(rest: &str, target: Target) -> Option<(&str, Option<&str>)> {
    let ps = parts(strip_gep_flags(rest));
    let base = ptr_local(ps.get(1)?)?;
    let idx = if ps.len() == 3 {
        target
            .after_index(ps[2].trim())
            .and_then(|s| s.trim().strip_prefix('%'))
            .map(|s| s.trim_matches('"'))
    } else {
        None
    };
    Some((base, idx))
}

pub(super) fn parse_phi_pairs(
    r: &Reader,
    line: usize,
    rest: &str,
) -> Result<Vec<(String, String)>, Error> {
    let open = rest
        .find('[')
        .ok_or_else(|| r.syntax(line, "expected `[`"))?;
    let mut out = Vec::new();
    for p in parts(&rest[open..]) {
        let inner = p.trim().trim_start_matches('[').trim_end_matches(']');
        let [v, l] = parts(inner)[..] else {
            return Err(r.syntax(line, "malformed phi entry"));
        };
        let l = l
            .trim()
            .strip_prefix('%')
            .ok_or_else(|| r.syntax(line, "expected `%label`"))?;
        out.push((v.trim().to_string(), l.trim_matches('"').to_string()));
    }
    Ok(out)
}
