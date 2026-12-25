//! The words of LLVM 23.1.1's parser that the module's text rules
//! (`crate::gate_text`) look for after a line's own start (#509's re-check,
//! #516). Each list is read from the parser at tag `llvmorg-23.1.1`:
//! `STARTS` from `LLParser::parseTopLevelEntities`, [`INSTRUCTIONS`]
//! from `LLParser::parseInstruction` (with the call markers `tail`,
//! `musttail` and `notail`), `EXPRESSIONS` from the constant-expression
//! cases of `LLParser::parseValID`. recant-smt keeps its own lists
//! (`llvm_gate_words`). This module uses `std` alone.

#[cfg(test)]
const STARTS: [&str; 8] = [
    "define",
    "declare",
    "target",
    "source_filename",
    "attributes",
    "module",
    "uselistorder",
    "uselistorder_bb",
];

/// The words that begin an instruction (`parseInstruction`'s cases).
pub(crate) const INSTRUCTIONS: [&str; 69] = [
    "unreachable",
    "ret",
    "br",
    "switch",
    "indirectbr",
    "invoke",
    "resume",
    "cleanupret",
    "catchret",
    "catchswitch",
    "catchpad",
    "cleanuppad",
    "callbr",
    "fneg",
    "add",
    "sub",
    "mul",
    "shl",
    "fadd",
    "fsub",
    "fmul",
    "fdiv",
    "frem",
    "sdiv",
    "udiv",
    "lshr",
    "ashr",
    "urem",
    "srem",
    "or",
    "and",
    "xor",
    "icmp",
    "fcmp",
    "uitofp",
    "zext",
    "trunc",
    "sext",
    "bitcast",
    "addrspacecast",
    "fptoui",
    "fptosi",
    "inttoptr",
    "ptrtoaddr",
    "ptrtoint",
    "fptrunc",
    "fpext",
    "sitofp",
    "select",
    "va_arg",
    "extractelement",
    "insertelement",
    "shufflevector",
    "phi",
    "landingpad",
    "freeze",
    "call",
    "tail",
    "musttail",
    "notail",
    "alloca",
    "load",
    "store",
    "cmpxchg",
    "atomicrmw",
    "fence",
    "getelementptr",
    "extractvalue",
    "insertvalue",
];

#[cfg(test)]
const EXPRESSIONS: [&str; 42] = [
    "add",
    "addrspacecast",
    "and",
    "ashr",
    "bitcast",
    "extractelement",
    "extractvalue",
    "fadd",
    "fcmp",
    "fdiv",
    "fmul",
    "fneg",
    "fpext",
    "fptosi",
    "fptoui",
    "fptrunc",
    "frem",
    "fsub",
    "getelementptr",
    "icmp",
    "insertelement",
    "insertvalue",
    "inttoptr",
    "lshr",
    "mul",
    "or",
    "ptrtoaddr",
    "ptrtoint",
    "sdiv",
    "select",
    "sext",
    "shl",
    "shufflevector",
    "sitofp",
    "srem",
    "sub",
    "trunc",
    "udiv",
    "uitofp",
    "urem",
    "xor",
    "zext",
];

#[cfg(test)]
const EXPRESSION_FLAGS: [&str; 8] = [
    "inbounds", "nuw", "nsw", "nusw", "exact", "disjoint", "samesign", "inrange",
];

pub(crate) fn is_start(w: &str) -> bool {
    matches!(
        w,
        "define"
            | "declare"
            | "target"
            | "source_filename"
            | "attributes"
            | "module"
            | "uselistorder"
            | "uselistorder_bb"
    )
}

pub(crate) fn is_instruction(w: &str) -> bool {
    matches!(
        w,
        "unreachable"
            | "ret"
            | "br"
            | "switch"
            | "indirectbr"
            | "invoke"
            | "resume"
            | "cleanupret"
            | "catchret"
            | "catchswitch"
            | "catchpad"
            | "cleanuppad"
            | "callbr"
            | "fneg"
            | "add"
            | "sub"
            | "mul"
            | "shl"
            | "fadd"
            | "fsub"
            | "fmul"
            | "fdiv"
            | "frem"
            | "sdiv"
            | "udiv"
            | "lshr"
            | "ashr"
            | "urem"
            | "srem"
            | "or"
            | "and"
            | "xor"
            | "icmp"
            | "fcmp"
            | "uitofp"
            | "zext"
            | "trunc"
            | "sext"
            | "bitcast"
            | "addrspacecast"
            | "fptoui"
            | "fptosi"
            | "inttoptr"
            | "ptrtoaddr"
            | "ptrtoint"
            | "fptrunc"
            | "fpext"
            | "sitofp"
            | "select"
            | "va_arg"
            | "extractelement"
            | "insertelement"
            | "shufflevector"
            | "phi"
            | "landingpad"
            | "freeze"
            | "call"
            | "tail"
            | "musttail"
            | "notail"
            | "alloca"
            | "load"
            | "store"
            | "cmpxchg"
            | "atomicrmw"
            | "fence"
            | "getelementptr"
            | "extractvalue"
            | "insertvalue"
    )
}

pub(crate) fn is_expression(w: &str) -> bool {
    matches!(
        w,
        "add"
            | "addrspacecast"
            | "and"
            | "ashr"
            | "bitcast"
            | "extractelement"
            | "extractvalue"
            | "fadd"
            | "fcmp"
            | "fdiv"
            | "fmul"
            | "fneg"
            | "fpext"
            | "fptosi"
            | "fptoui"
            | "fptrunc"
            | "frem"
            | "fsub"
            | "getelementptr"
            | "icmp"
            | "insertelement"
            | "insertvalue"
            | "inttoptr"
            | "lshr"
            | "mul"
            | "or"
            | "ptrtoaddr"
            | "ptrtoint"
            | "sdiv"
            | "select"
            | "sext"
            | "shl"
            | "shufflevector"
            | "sitofp"
            | "srem"
            | "sub"
            | "trunc"
            | "udiv"
            | "uitofp"
            | "urem"
            | "xor"
            | "zext"
    )
}

pub(crate) fn is_expression_flag(w: &str) -> bool {
    matches!(
        w,
        "inbounds" | "nuw" | "nsw" | "nusw" | "exact" | "disjoint" | "samesign" | "inrange"
    )
}

#[cfg(test)]
mod tests {
    use super::{
        EXPRESSION_FLAGS, EXPRESSIONS, INSTRUCTIONS, STARTS, is_expression, is_expression_flag,
        is_instruction, is_start,
    };

    #[test]
    fn predicates_match_tables_exactly() {
        let extras = [
            "",
            "i32",
            "i64",
            "ptr",
            "void",
            "noundef",
            "align",
            "global",
            "constant",
            "readonly",
            "nonnull",
            "label",
            "undef",
            "poison",
            "null",
            "#dbg_value",
        ];
        for w in STARTS
            .iter()
            .chain(&INSTRUCTIONS)
            .chain(&EXPRESSIONS)
            .chain(&EXPRESSION_FLAGS)
            .chain(&extras)
        {
            assert_eq!(is_start(w), STARTS.contains(w), "start: {w}");
            assert_eq!(
                is_instruction(w),
                INSTRUCTIONS.contains(w),
                "instruction: {w}"
            );
            assert_eq!(is_expression(w), EXPRESSIONS.contains(w), "expression: {w}");
            assert_eq!(
                is_expression_flag(w),
                EXPRESSION_FLAGS.contains(w),
                "expression_flag: {w}"
            );
        }
    }
}
