//! Hand-written IR of run-time loads (#361), in rustc's form, shared by
//! the lifter's `tests/tables.rs` and recant-smt's `tests/certs/tables.rs`
//! (included there with `#[path]`), so both readers meet the same text.

/// The lookup `t[i & mask]` into 8 words.
pub fn lookup_ir(mask: u32) -> String {
    format!(
        "define noundef i32 @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, i32 noundef %i) {{\nstart:\n  %m = and i32 %i, {mask}\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %x = load i32, ptr %p, align 4\n  ret i32 %x\n}}\n"
    )
}

/// `t[i & 7]` of a constant global `@G` of 8 words, defined by `def` (the
/// whole definition line, from `@G = `).
pub fn global_ir(def: &str) -> String {
    format!(
        "{def}define noundef i32 @f(i32 noundef %i) {{\nstart:\n  %m = and i32 %i, 7\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k\n  %x = load i32, ptr %p, align 4\n  ret i32 %x\n}}\n"
    )
}

/// The definition of `@G` as 32 bytes of `0x01` with the linkage and
/// attributes `attrs` before `constant` (none: a plain definition).
pub fn global_def(attrs: &str) -> String {
    let sep = if attrs.is_empty() { "" } else { " " };
    format!(
        "@G = {attrs}{sep}constant [32 x i8] c\"{}\", align 4\n",
        "\\01".repeat(32)
    )
}

/// The linkages and attributes neither reader takes: the initializer of
/// such a global is not the one every run reads (another definition may
/// replace it, or the program's loader may write it).
pub const NOT_DEFINITIVE: [&str; 9] = [
    "weak",
    "weak_odr",
    "linkonce",
    "linkonce_odr",
    "common",
    "extern_weak",
    "available_externally",
    "appending",
    "externally_initialized",
];

/// [`lookup_ir`]`(7)` that also stores `i` into `t[7]`: the stored word may
/// be the one the run-time index reads, which `load_words` zeroes before
/// the body runs, so both readers must refuse it.
pub fn stored_ir() -> String {
    lookup_ir(7).replace("readonly ", "").replace(
        "  ret i32 %x",
        "  %q = getelementptr inbounds nuw i8, ptr %t, i64 28\n  store i32 %i, ptr %q, align 4\n  ret i32 %x",
    )
}
