//! Whole-entry profile of `recant_workloads::iir::CascadeQ14::push` across
//! Baseline A's 64-sample signal (#2225), chaining the 2-section cascade state
//! from rest across all 64 calls.

use crate::profile::Level;
use crate::scorecard_entry::{Call, Totals, outcome_words};
use crate::scorecard_types::EntryShape;
use recant_baseline::suite::dsp::{IIR_SECTIONS, LEN, SIGNAL, iir};
use std::collections::HashMap;

const SECTIONS: usize = IIR_SECTIONS.len();
const SEC_WORDS: usize = SECTIONS * 5;
const STATE_WORDS: usize = SECTIONS * 4;

/// Structurally discovered `CascadeQ14` field-slice declarations and header
/// length offsets from RV32IM LLVM IR (no hardcoded `repr(Rust)` offsets).
pub(crate) struct IirLayout {
    pub(crate) ro_spec: String,
    pub(crate) rw_spec: String,
    sec_len_off: u32,
    st_len_off: u32,
}

impl IirLayout {
    pub(crate) fn slices(&self) -> [(&str, u32); 2] {
        [
            (self.ro_spec.as_str(), SECTIONS as u32),
            (self.rw_spec.as_str(), SECTIONS as u32),
        ]
    }
}

fn strip_tail(raw: &str) -> &str {
    let no_cmt = raw.split(';').next().unwrap_or(raw);
    let mut depth = 0i32;
    for (i, c) in no_cmt.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 && no_cmt[i + 1..].trim_start().starts_with('!') => {
                return no_cmt[..i].trim();
            }
            _ => {}
        }
    }
    no_cmt.trim()
}

fn def_name(line: &str) -> Option<&str> {
    let (lhs, _) = line.split_once(" = ")?;
    lhs.trim().strip_prefix('%').map(|s| s.trim_matches('"'))
}

fn ptr_src(rhs: &str) -> Option<&str> {
    let after = rhs.split_once(", ptr %")?.1;
    let end = after.find([',', ' ', ')']).unwrap_or(after.len());
    Some(after[..end].trim_matches('"'))
}

fn meta_id<'a>(raw: &'a str, kind: &str) -> Option<&'a str> {
    let no_cmt = raw.split(';').next().unwrap_or(raw);
    let pat = format!("!{kind} !");
    let rest = no_cmt.split_once(&pat)?.1;
    let end = rest.bytes().take_while(u8::is_ascii_digit).count();
    (end > 0).then(|| &rest[..end])
}

fn func_body<'a>(ir: &'a str, sym: &str) -> Result<&'a str, String> {
    let needle = format!("@{sym}(");
    let mut at = 0;
    for line in ir.split_inclusive('\n') {
        if line.starts_with("define ") && line.contains(&needle) {
            let tail = &ir[at..];
            let end = tail
                .find("\n}\n")
                .map(|i| at + i + 2)
                .or_else(|| tail.ends_with("\n}").then_some(ir.len()))
                .ok_or_else(|| format!("unterminated body for `{sym}`"))?;
            return Ok(&ir[at..end]);
        }
        at += line.len();
    }
    Err(format!("symbol `{sym}` not found in IR"))
}

fn first_param_name(head: &str, sym: &str) -> Result<String, String> {
    let inside = head
        .split_once(&format!("@{sym}("))
        .and_then(|(_, r)| r.rsplit_once(')'))
        .map(|(p, _)| p)
        .ok_or_else(|| format!("malformed signature for `{sym}`"))?;
    let mut depth = 0usize;
    let mut end = inside.len();
    for (i, ch) in inside.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    inside[..end]
        .split_whitespace()
        .last()
        .and_then(|t| t.strip_prefix('%'))
        .map(|s| s.trim_matches('"').to_string())
        .ok_or_else(|| format!("missing self parameter on `{sym}`"))
}

/// Structurally discover `sections` and `state` field-slice offsets on
/// `CascadeQ14::push` from `ir_text`.
pub(crate) fn discover_layout(ir_text: &str, sym: &str) -> Result<IirLayout, String> {
    let body = func_body(ir_text, sym)?;
    let mut lines = body.lines();
    let head = lines
        .next()
        .ok_or_else(|| format!("empty body for `{sym}`"))?;
    let self_param = first_param_name(head, sym)?;
    let mut offsets: HashMap<String, u32> = HashMap::from([(self_param.clone(), 0)]);
    let mut ptr_loads: HashMap<String, (u32, String)> = HashMap::new();
    let mut i32_loads: Vec<(u32, String)> = Vec::new();
    let (mut sec_ptr_ssa, mut st_ptr_ssa) = (None, None);

    for raw in lines {
        let s = strip_tail(raw);
        if s.is_empty() || s.starts_with("#dbg_") || s == "}" {
            continue;
        }
        let Some((_, rhs)) = s.split_once(" = ") else {
            continue;
        };
        let Some(def) = def_name(s) else {
            continue;
        };
        if rhs.starts_with("getelementptr ") {
            if rhs.contains(" i8, ptr %")
                && let Some(src) = ptr_src(rhs)
                && let Some(&base_off) = offsets.get(src)
                && let Some(idx_s) = rhs.rsplit_once(", i32 ").map(|(_, t)| t.trim())
                && let Ok(delta) = idx_s.parse::<u32>()
                && let Some(next_off) = base_off.checked_add(delta)
            {
                offsets.insert(def.to_string(), next_off);
                continue;
            }
            if rhs.contains("[10 x i8], ptr %")
                && let Some(src) = ptr_src(rhs)
            {
                sec_ptr_ssa = Some(src.to_string());
            } else if rhs.contains("[8 x i8], ptr %")
                && let Some(src) = ptr_src(rhs)
            {
                st_ptr_ssa = Some(src.to_string());
            }
        } else if rhs.starts_with("load ptr,")
            && let Some(src) = ptr_src(rhs)
            && let Some(&off) = offsets.get(src)
            && let Some(sc) = meta_id(raw, "alias.scope")
        {
            ptr_loads.insert(def.to_string(), (off, sc.to_string()));
        } else if rhs.starts_with("load i32,")
            && let Some(src) = ptr_src(rhs)
            && let Some(&off) = offsets.get(src)
            && let Some(sc) = meta_id(raw, "alias.scope")
        {
            i32_loads.push((off, sc.to_string()));
        }
    }

    let sec_ptr_ssa = sec_ptr_ssa.ok_or("CascadeQ14::push: missing [10 x i8] sections GEP")?;
    let st_ptr_ssa = st_ptr_ssa.ok_or("CascadeQ14::push: missing [8 x i8] state GEP")?;
    let (sec_ptr_off, sec_scope) = ptr_loads
        .get(&sec_ptr_ssa)
        .ok_or("CascadeQ14::push: missing sections pointer load")?;
    let (st_ptr_off, st_scope) = ptr_loads
        .get(&st_ptr_ssa)
        .ok_or("CascadeQ14::push: missing state pointer load")?;
    if sec_scope == st_scope {
        return Err("CascadeQ14::push: sections and state share one alias scope".into());
    }
    let find_len = |scope: &str, what: &str| -> Result<u32, String> {
        let mut hits = i32_loads.iter().filter(|(_, sc)| sc == scope);
        match (hits.next(), hits.next()) {
            (Some((off, _)), None) => Ok(*off),
            _ => Err(format!("CascadeQ14::push: non-unique {what} length load")),
        }
    };
    let sec_len_off = find_len(sec_scope, "sections")?;
    let st_len_off = find_len(st_scope, "state")?;
    Ok(IirLayout {
        ro_spec: format!("{self_param}@{sec_ptr_off}:{sec_len_off}"),
        rw_spec: format!("{self_param}@{st_ptr_off}:{st_len_off}:mut"),
        sec_len_off,
        st_len_off,
    })
}

fn half(v: i16) -> u32 {
    u32::from(v as u16)
}

/// Profile `CascadeQ14::push` across all 64 samples of Baseline A's `SIGNAL`,
/// chaining the 2-section state from rest and checking every output word and
/// header/section invariance on both R-MIR and PISA-T.
pub(crate) fn profile_iir(layout: &IirLayout, call: &mut Call<'_>) -> Result<Totals, String> {
    let w = call
        .lifted
        .memory
        .as_ref()
        .ok_or("whole IIR entry has no wrapped data memory")?;
    let [hdr, sec, st] = w.memory.arrays.as_slice() else {
        return Err("whole IIR entry must have three data arrays".into());
    };
    let unit = hdr.width / 8;
    if hdr.slice
        || hdr.base != 0
        || hdr.init.is_some()
        || unit == 0
        || !layout.sec_len_off.is_multiple_of(unit)
        || !layout.st_len_off.is_multiple_of(unit)
        || layout.sec_len_off / unit >= hdr.len()
        || layout.st_len_off / unit >= hdr.len()
        || !sec.slice
        || sec.len() as usize != SEC_WORDS
        || sec.width != 16
        || sec.shadow.is_some()
        || sec.init.is_some()
        || !st.slice
        || st.len() as usize != STATE_WORDS
        || st.width != 16
        || st.shadow.is_none()
        || st.init.is_some()
        || call.lifted.inputs.len() - w.inputs.len() != 1
        || call.lifted.outputs.is_empty()
    {
        return Err("whole IIR entry layout changed".into());
    }
    let ret_at = w
        .var(call.lifted, call.lifted.outputs[0])
        .ok_or("whole IIR entry result word dropped")?;
    let mut expected = Vec::with_capacity(LEN);
    iir(&mut |word| expected.extend([word & 0xffff, word >> 16]));
    if expected.len() != LEN {
        return Err("Baseline A must emit 64 IIR outputs".into());
    }

    let mut hdr_words = vec![0u32; hdr.len() as usize];
    hdr_words[(layout.sec_len_off / unit) as usize] = SECTIONS as u32;
    hdr_words[(layout.st_len_off / unit) as usize] = SECTIONS as u32;
    let mut sec_words = Vec::with_capacity(SEC_WORDS);
    for bq in IIR_SECTIONS {
        sec_words.extend([bq.b[0], bq.b[1], bq.b[2], bq.a1, bq.a2].map(half));
    }
    let mut state_words = [0u32; STATE_WORDS];

    let vars = w.module.vars.len();
    let (hdr_lo, hdr_hi) = (
        vars + hdr.base as usize,
        vars + hdr.base as usize + hdr.len() as usize,
    );
    let (sec_lo, sec_hi) = (
        vars + sec.base as usize,
        vars + sec.base as usize + SEC_WORDS,
    );
    let (st_lo, st_hi) = (
        vars + st.base as usize,
        vars + st.base as usize + STATE_WORDS,
    );

    let mut totals = Totals::new(
        EntryShape::Slice {
            capacity: SECTIONS as u32,
        },
        Vec::new(),
        Some(LEN),
    );
    for (n, (&sample, &want)) in SIGNAL.iter().zip(&expected).enumerate() {
        let what = format!("at sample {n}");
        let mut store = Vec::with_capacity(1 + hdr_words.len() + SEC_WORDS + STATE_WORDS);
        store.push(half(sample));
        store.extend_from_slice(&hdr_words);
        store.extend_from_slice(&sec_words);
        store.extend_from_slice(&state_words);
        let an = call.run(store, &what)?;
        let extract = |label: &str, level: &Level| -> Result<[u32; STATE_WORDS], String> {
            let words = outcome_words(&level.outcome)
                .ok_or_else(|| format!("{label} IIR entry stopped {what}"))?;
            if words.get(ret_at) != Some(&want) {
                return Err(format!("{label} IIR output differs from Baseline A {what}"));
            }
            if words.get(hdr_lo..hdr_hi) != Some(hdr_words.as_slice()) {
                return Err(format!("{label} IIR header mutated {what}"));
            }
            if words.get(sec_lo..sec_hi) != Some(sec_words.as_slice()) {
                return Err(format!("{label} IIR sections mutated {what}"));
            }
            let st_slice = words
                .get(st_lo..st_hi)
                .ok_or_else(|| format!("{label} IIR state truncated {what}"))?;
            if st_slice.iter().any(|&v| v >= 65_536) {
                return Err(format!("{label} IIR state word out of i16 range {what}"));
            }
            let mut next = [0u32; STATE_WORDS];
            next.copy_from_slice(st_slice);
            Ok(next)
        };
        let rmir_next = extract("R-MIR", &an.profile.rmir)?;
        let pisa_next = extract("PISA-T", &an.profile.pisa)?;
        if rmir_next != pisa_next {
            return Err(format!("R-MIR and PISA-T IIR state diverge {what}"));
        }
        state_words = rmir_next;
        totals.add(an);
    }
    Ok(totals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_workloads::iir::{CascadeQ14, filter_q14};

    #[test]
    fn iir_cascade_push_stream_matches_filter_q14_and_baseline_a() {
        let mut cascade = CascadeQ14::new(&IIR_SECTIONS);
        let streamed: Vec<i16> = SIGNAL.iter().map(|&s| cascade.push(s)).collect();
        assert_eq!(streamed, filter_q14(&IIR_SECTIONS, &SIGNAL));
        let mut emitted = Vec::with_capacity(LEN);
        iir(&mut |word| emitted.extend([word & 0xffff, word >> 16]));
        let want: Vec<u32> = streamed.into_iter().map(half).collect();
        assert_eq!(emitted, want);
    }

    #[test]
    fn discover_layout_rejects_missing_symbol() {
        let err = discover_layout("define void @other() {\n  ret void\n}\n", "missing")
            .err()
            .expect("must fail");
        assert!(err.contains("not found in IR"), "{err}");
    }
}
