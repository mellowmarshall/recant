//! Hand-written IR of run-time loads (#361), in rustc's form, shared by
//! the lifter's `tests/tables.rs` and recant-smt's `tests/certs/tables.rs`
//! (included there with `#[path]`), so both readers meet the same text.

/// The lookup `t[i & mask]` into 8 words.
pub fn lookup_ir(mask: u32) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine noundef i32 @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, i32 noundef %i) {{\nstart:\n  %m = and i32 %i, {mask}\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %x = load i32, ptr %p, align 4\n  ret i32 %x\n}}\n"
    )
}

/// `t[i & 7]` of a constant global `@G` of 8 words, defined by `def` (the
/// whole definition line, from `@G = `).
pub fn global_ir(def: &str) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\n{def}define noundef i32 @f(i32 noundef %i) {{\nstart:\n  %m = and i32 %i, 7\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k\n  %x = load i32, ptr %p, align 4\n  ret i32 %x\n}}\n"
    )
}

/// The definition of `@G` as 32 bytes of `0x01` with the linkage and
/// attributes `attrs` before `constant` (none: rustc's `private
/// unnamed_addr`, the one form of a table the gate takes, #509).
pub fn global_def(attrs: &str) -> String {
    let attrs = if attrs.is_empty() {
        "private unnamed_addr"
    } else {
        attrs
    };
    format!(
        "@G = {attrs} constant [32 x i8] c\"{}\", align 4\n",
        "\\01".repeat(32)
    )
}

/// The linkages and attributes neither reader takes: the initializer of
/// such a global is not the one every run reads (another definition may
/// replace it, or the program's loader may write it). Since #509 each
/// reader's gate refuses such a definition line first (no production takes
/// it); the readers' own rule stays as a second line.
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
/// be the one the run-time index reads, which the wrapper's load moves zero
/// before the body runs, so both readers must refuse it.
pub fn stored_ir() -> String {
    lookup_ir(7).replace("readonly ", "").replace(
        "  ret i32 %x",
        "  %q = getelementptr inbounds nuw i8, ptr %t, i64 28\n  store i32 %i, ptr %q, align 4\n  ret i32 %x",
    )
}

/// A load of `ty` at a run-time index (#368): a pointer `step` (a
/// `getelementptr` type: `i8`, `[2 x i8]`, `[4 x i8]`) at `i & mask` from
/// byte `off` of the 32-byte array `t`, xored with the first `ty` of the
/// 32-byte array `u` after it (so an index past `t` stays inside msize).
pub fn narrow_ir(ty: &str, step: &str, off: u32, mask: u32) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine noundef {ty} @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, ptr noalias noundef readonly align 4 dereferenceable(32) %u, i32 noundef %i) {{\nstart:\n  %y = load {ty}, ptr %u, align 1\n  %m = and i32 %i, {mask}\n  %k = zext nneg i32 %m to i64\n  %b = getelementptr inbounds nuw i8, ptr %t, i64 {off}\n  %p = getelementptr inbounds nuw {step}, ptr %b, i64 %k\n  %x = load {ty}, ptr %p, align 1\n  %r = xor {ty} %x, %y\n  ret {ty} %r\n}}\n"
    )
}

/// The narrow and offset loads both readers take: a byte from byte 1
/// (index below 16 of the 31 bytes left), a 16-bit word from byte 2
/// (below 8 of 15), a 32-bit word from byte 4 (below 4 of 7).
pub const NARROW_TAKEN: [(&str, &str, u32, u32); 3] = [
    ("i8", "i8", 1, 15),
    ("i16", "[2 x i8]", 2, 7),
    ("i32", "[4 x i8]", 4, 3),
];
