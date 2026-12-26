//! Assembly line parsing, control-flow barrier analysis, and block remapping
//! for [`crate::peephole`].

use std::collections::HashSet;

use crate::{BlockCode, Compiled};
use recant_emu::asm::Program;
use recant_emu::asm_operand::{Labels, eval, is_ident};
use recant_emu::isa::{Instr, sext16};
use recant_emu::machine::LIVE;

pub(crate) struct ParsedLine<'a> {
    pub(crate) raw: &'a str,
    pub(crate) labels: Vec<String>,
    pub(crate) pc: Option<usize>,
    pub(crate) head_upper: String,
    pub(crate) args: &'a str,
    pub(crate) is_word_directive: bool,
    pub(crate) operand_labels: Vec<String>,
    pub(crate) branch_symbolic: bool,
}

pub(crate) struct GuardMap {
    pub(crate) barriers: Vec<bool>,
    pub(crate) r29_zero_at: Vec<bool>,
    pub(crate) protected: Vec<bool>,
    pub(crate) parkable_mask: u32,
}

pub(crate) fn split_leading_labels(text: &str) -> (Vec<String>, &str) {
    let mut labels = Vec::new();
    let mut s = text;
    while let Some(k) = s.find(':') {
        let name = s[..k].trim();
        if !is_ident(name) {
            break;
        }
        labels.push(name.to_string());
        s = s[k + 1..].trim_start();
    }
    (labels, s)
}

fn collect_ident_tokens(args: &str, known: &Labels) -> Vec<String> {
    let mut out = Vec::new();
    for tok in args.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.') {
        if !tok.is_empty() && known.contains_key(tok) {
            out.push(tok.to_string());
        }
    }
    out
}

fn is_bare_label_branch(head_upper: &str, args: &str, known: &Labels) -> bool {
    match head_upper {
        "BRA" | "CBRA" => known.contains_key(args.trim()),
        "BNZ" | "CBNZ" | "BGTZ" | "CBGTZ" => args
            .split_once(',')
            .is_some_and(|(_, off)| known.contains_key(off.trim())),
        _ => false,
    }
}

pub(crate) fn parse_asm_lines<'a>(src: &'a str, program: &Program) -> Vec<ParsedLine<'a>> {
    let mut lines = Vec::new();
    let mut next_pc = 0usize;
    for (idx, raw) in src.lines().enumerate() {
        let line_no = idx + 1;
        let body = raw.split(';').next().unwrap_or("").trim();
        let (labels, rest) = split_leading_labels(body);
        let (head, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let head_upper = head.to_ascii_uppercase();
        let operand_labels = collect_ident_tokens(args, &program.labels);
        let is_instr_line = program.lines.get(next_pc).copied() == Some(line_no);
        if is_instr_line {
            let is_word_directive = head_upper == ".WORD";
            let branch_symbolic = is_bare_label_branch(&head_upper, args, &program.labels);
            lines.push(ParsedLine {
                raw,
                labels,
                pc: Some(next_pc),
                head_upper,
                args,
                is_word_directive,
                operand_labels,
                branch_symbolic,
            });
            next_pc += 1;
        } else {
            lines.push(ParsedLine {
                raw,
                labels,
                pc: None,
                head_upper,
                args,
                is_word_directive: false,
                operand_labels,
                branch_symbolic: false,
            });
        }
    }
    lines
}

fn has_numeric_suffix(name: &str, tag: &str) -> bool {
    name.rsplit_once(tag)
        .is_some_and(|(_, tail)| !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()))
}

fn is_control_flow_label(name: &str, referenced: &HashSet<String>, is_compiled: bool) -> bool {
    if !is_compiled {
        return true;
    }
    referenced.contains(name)
        || name == "main_halt"
        || name.ends_with("_entry")
        || name.ends_with("_exit")
        || has_numeric_suffix(name, "_c")
        || has_numeric_suffix(name, "_b")
}

fn is_verified_stretch_boundary_label(name: &str, referenced: &HashSet<String>) -> bool {
    referenced.contains(name)
        || name == "main_halt"
        || name.ends_with("_entry")
        || name.ends_with("_exit")
        || name.ends_with("_h")
        || name.ends_with("_t")
        || has_numeric_suffix(name, "_c")
        || has_numeric_suffix(name, "_b")
}

fn mark_numeric_span(protected: &mut [bool], a: usize, b: usize) {
    let n = protected.len();
    if n == 0 {
        return;
    }
    let lo = a.min(b).min(n - 1);
    let hi = a.max(b).min(n - 1);
    for slot in &mut protected[lo..=hi] {
        *slot = true;
    }
}

fn protect_before_labels(protected: &mut [bool], names: &[String], labels: &Labels) {
    let n = protected.len();
    if n == 0 {
        return;
    }
    let max_pc = names
        .iter()
        .filter_map(|lbl| labels.get(lbl).copied())
        .map(|pc| pc as usize)
        .max()
        .unwrap_or(0);
    let limit = max_pc.min(n);
    for slot in &mut protected[..limit] {
        *slot = true;
    }
}

pub(crate) fn build_guards(
    parsed: &[ParsedLine<'_>],
    decoded: &[Instr],
    program: &Program,
    is_compiled: bool,
    fold_across_step_labels: bool,
    extra_parkable_mask: u32,
    extra_protected_pcs: &HashSet<usize>,
) -> GuardMap {
    let n = decoded.len();
    let mut referenced: HashSet<String> = HashSet::new();
    for line in parsed {
        for lbl in &line.operand_labels {
            referenced.insert(lbl.clone());
        }
    }

    let mut pc_line_idx = vec![usize::MAX; n];
    let mut labels_at_pc: Vec<Vec<String>> = vec![Vec::new(); n + 1];
    let mut upcoming_pc = 0usize;
    for (idx, line) in parsed.iter().enumerate() {
        for lbl in &line.labels {
            labels_at_pc[upcoming_pc].push(lbl.clone());
        }
        if let Some(pc) = line.pc {
            pc_line_idx[pc] = idx;
            upcoming_pc = pc + 1;
        }
    }

    let mut parkable_mask = extra_parkable_mask;
    for (r, &flag) in program.machine.park.iter().enumerate().take(32) {
        if flag != LIVE {
            parkable_mask |= 1u32 << r;
        }
    }
    let mut swapbr_regs_mask = 0u32;
    for &ins in decoded {
        match ins {
            Instr::Park { d } | Instr::Wake { d } | Instr::Parkz { d } | Instr::Wakez { d } => {
                parkable_mask |= 1u32 << d.index();
            }
            Instr::Swapbr { d } => {
                swapbr_regs_mask |= 1u32 << d.index();
            }
            _ => {}
        }
    }

    let mut barriers = vec![false; n + 1];
    let mut r29_zero_at = vec![false; n + 1];
    barriers[0] = true;
    barriers[n] = true;
    r29_zero_at[0] = is_compiled;
    r29_zero_at[n] = is_compiled;
    let mut protected = vec![false; n];
    for &pc in extra_protected_pcs {
        if pc < n {
            protected[pc] = true;
        }
    }

    let mut protect_all = false;
    let mut saw_bare_pc_directive = false;
    if !is_compiled && swapbr_regs_mask != 0 {
        protect_all = true;
    }
    for line in parsed {
        if line.pc.is_some() || !line.head_upper.starts_with('.') {
            continue;
        }
        if line.head_upper == ".PC" {
            let bare = program.labels.contains_key(line.args.trim());
            saw_bare_pc_directive = bare;
            if !bare && (program.machine.pc != 0 || !line.operand_labels.is_empty()) {
                protect_all = true;
            }
        } else if !line.operand_labels.is_empty() {
            protect_before_labels(&mut protected, &line.operand_labels, &program.labels);
        }
    }
    let entry_pc = program.machine.pc as usize;
    if entry_pc <= n {
        barriers[entry_pc] = true;
    }
    if program.machine.pc != 0 && !saw_bare_pc_directive {
        protect_all = true;
    }
    if program.machine.br != 0 {
        protect_all = true;
    }

    for (pc, &ins) in decoded.iter().enumerate() {
        let lidx = pc_line_idx[pc];
        let has_line = lidx < parsed.len();
        let is_word = has_line && parsed[lidx].is_word_directive;
        let sym_branch = has_line && parsed[lidx].branch_symbolic;
        let has_lbl_ops = has_line && !parsed[lidx].operand_labels.is_empty();
        if is_word {
            protected[pc] = true;
            barriers[pc] = true;
            barriers[pc + 1] = true;
            if has_lbl_ops {
                protect_before_labels(
                    &mut protected,
                    &parsed[lidx].operand_labels,
                    &program.labels,
                );
            }
            continue;
        }
        let is_sym_swapbr_addi = is_compiled
            && has_lbl_ops
            && matches!(ins, Instr::Addi { d, .. } if (swapbr_regs_mask & (1u32 << d.index())) != 0);
        if has_lbl_ops {
            protected[pc] = true;
            if !sym_branch && !is_sym_swapbr_addi {
                protect_before_labels(
                    &mut protected,
                    &parsed[lidx].operand_labels,
                    &program.labels,
                );
            }
        }

        let p = pc as u32;
        let mark_branch =
            |bar: &mut [bool], z29: &mut [bool], prot: &mut [bool], target: usize, sym: bool| {
                bar[pc] = true;
                bar[pc + 1] = true;
                if is_compiled && sym {
                    z29[pc] = true;
                    z29[pc + 1] = true;
                }
                if target < n {
                    bar[target] = true;
                    bar[target + 1] = true;
                    if is_compiled && sym {
                        z29[target] = true;
                        z29[target + 1] = true;
                    }
                }
                if !sym {
                    mark_numeric_span(prot, pc, target);
                }
            };
        match ins {
            Instr::Bnz { off, .. } | Instr::Bgtz { off, .. } => {
                let t = p.wrapping_add(sext16(off)) as usize;
                mark_branch(
                    &mut barriers,
                    &mut r29_zero_at,
                    &mut protected,
                    t,
                    sym_branch,
                );
            }
            Instr::Cbnz { off, .. } | Instr::Cbgtz { off, .. } => {
                let t = p.wrapping_sub(sext16(off)) as usize;
                mark_branch(
                    &mut barriers,
                    &mut r29_zero_at,
                    &mut protected,
                    t,
                    sym_branch,
                );
            }
            Instr::Bra { off } => {
                let t = p.wrapping_add(off.sext()) as usize;
                mark_branch(
                    &mut barriers,
                    &mut r29_zero_at,
                    &mut protected,
                    t,
                    sym_branch,
                );
            }
            Instr::Cbra { off } => {
                let t = p.wrapping_sub(off.sext()) as usize;
                mark_branch(
                    &mut barriers,
                    &mut r29_zero_at,
                    &mut protected,
                    t,
                    sym_branch,
                );
            }
            Instr::Swapbr { .. }
            | Instr::Halt
            | Instr::Park { .. }
            | Instr::Wake { .. }
            | Instr::Parkz { .. }
            | Instr::Wakez { .. } => {
                barriers[pc] = true;
                barriers[pc + 1] = true;
                if is_compiled {
                    r29_zero_at[pc] = true;
                    r29_zero_at[pc + 1] = true;
                }
            }
            Instr::Illegal | Instr::Burn { .. } | Instr::In { .. } | Instr::Out { .. } => {
                barriers[pc] = true;
                barriers[pc + 1] = true;
            }
            _ => {}
        }
    }

    for (pc, lbls) in labels_at_pc.iter().enumerate() {
        if lbls.iter().any(|name| {
            !fold_across_step_labels || is_control_flow_label(name, &referenced, is_compiled)
        }) {
            barriers[pc] = true;
        }
        if is_compiled
            && lbls
                .iter()
                .any(|name| is_verified_stretch_boundary_label(name, &referenced))
        {
            r29_zero_at[pc] = true;
        }
    }

    if protect_all {
        protected.fill(true);
    }

    GuardMap {
        barriers,
        r29_zero_at,
        protected,
        parkable_mask,
    }
}

pub(crate) fn addi_label_offsets_fit_i16(asm_text: &str, labels: &Labels) -> bool {
    for raw in asm_text.lines() {
        let body = raw.split(';').next().unwrap_or("").trim();
        let (_, rest) = split_leading_labels(body);
        let (head, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        if !head.eq_ignore_ascii_case("ADDI") {
            continue;
        }
        let Some((_, expr)) = args.split_once(',') else {
            continue;
        };
        if collect_ident_tokens(expr, labels).is_empty() {
            continue;
        }
        let Ok(v) = eval(expr, labels) else {
            return false;
        };
        if i16::try_from(v).is_err() {
            return false;
        }
    }
    true
}

pub(crate) fn protected_step_pcs(compiled: &Compiled) -> HashSet<usize> {
    let mut out = HashSet::new();
    for step in &compiled.steps {
        let needs_guard = step
            .insts
            .iter()
            .any(|i| i.rule == "assert-zero" || i.rule.contains("guarded"));
        if !needs_guard {
            continue;
        }
        let label = step.target.step(step.block, step.at);
        let Some(&start) = compiled.program.labels.get(&label) else {
            continue;
        };
        let mut at = start as usize;
        for inst in &step.insts {
            let Some(r) = crate::rules::rule(&inst.rule) else {
                break;
            };
            let len = r.code.iter().flat_map(|c| c.lines()).count();
            for pc in at..at + len {
                out.insert(pc);
            }
            at += len;
        }
    }
    out
}

pub(crate) fn remap_blocks(blocks: &[BlockCode], kept: &[bool]) -> Vec<BlockCode> {
    let mut out = Vec::with_capacity(blocks.len());
    let mut cursor = 0u32;
    for blk in blocks {
        let lo = blk.start as usize;
        let hi = lo.saturating_add(blk.len as usize).min(kept.len());
        let new_len = kept[lo..hi].iter().filter(|&&k| k).count() as u32;
        out.push(BlockCode {
            target: blk.target,
            block: blk.block,
            start: cursor,
            len: new_len,
        });
        cursor = cursor.saturating_add(new_len);
    }
    out
}
