//! The real program of local arrays and copies (#503): the workload
//! suite's `chacha20::initial_state` (rustc keeps its state in a 48-byte
//! `alloca`, filled by two `llvm.memcpy`s and copied into the return slot
//! by a third), in its three copies, and its IR with one line changed
//! (two or three lines where one line cannot make the case), each refused
//! by name. recant-lift's `tests/locals.rs` and recant-smt's
//! `tests/certs/locals.rs` read them.

use super::edit::edited;

/// The function's paths in the three crates that compile the source.
pub const PATHS: [&str; 3] = [
    "workloads::chacha20::initial_state",
    "kernels::chacha20::initial_state",
    "arrays::chacha20::initial_state",
];

/// The `define` line of the function holds this.
pub const AT: &str = "8chacha2013initial_state";

/// The root of the crate `workloads` with the workloads' own `chacha20.rs`
/// (`manifest` a crate directory beside `recant-workloads`).
pub fn root(manifest: &str) -> String {
    let src = std::path::Path::new(manifest)
        .join("../recant-workloads/src/chacha20.rs")
        .canonicalize()
        .expect("the workloads source");
    format!("#![no_std]\nextern crate alloc;\n#[path = {src:?}]\npub mod chacha20;\n")
}

/// A near miss: what it is, its IR, and a part of each reader's refusal.
pub struct NearMiss {
    /// What changed.
    pub what: &'static str,
    /// The IR.
    pub ir: String,
    /// In the lifter's refusal (`recant_lift::lift`).
    pub lifter: String,
    /// In the checker's refusal (`recant_smt::llvm_ir::read`).
    pub checker: String,
}

/// The line (1-based) of `ir` that holds `s`, in the function.
fn line_of(ir: &str, s: &str) -> usize {
    let mut inside = false;
    for (k, l) in ir.lines().enumerate() {
        inside = (inside || (l.starts_with("define ") && l.contains(AT))) && l != "}";
        if inside && l.contains(s) {
            return k + 1;
        }
    }
    panic!("`{s}` is not in the function")
}

/// Every near miss of `initial_state` in `ir` (any of the three crates).
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let local = "a local array `%s.sroa.0`: ";
    let one = |what, old: &str, new: &str, why: &str| NearMiss {
        what,
        ir: edited(ir, AT, old, new),
        lifter: why.to_string(),
        checker: why.to_string(),
    };
    let both =
        |what, old: &str, new: &str, why: &str| one(what, old, new, &format!("{local}{why}"));
    let out =
        "call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(48) %_0";
    let start = "call void @llvm.lifetime.start.p0(ptr nonnull %s.sroa.0)";
    let end = "call void @llvm.lifetime.end.p0(ptr nonnull %s.sroa.0)";
    let gep =
        "%s.sroa.0.16.scevgep.sroa_idx = getelementptr inbounds nuw i8, ptr %s.sroa.0, i64 16";
    let counter = "store i32 %counter, ptr %s.sroa.6.0._0.sroa_idx";
    let nonce = "%nonce, i64 12, i1 false";
    // the counter's pointer named as the nonce copy's first destination
    // (spelled plainly, as LLVM prints it, so the gate passes the line and
    // the clash set refuses the copy)
    let clash = format!("memcpy.{}.0.dst", line_of(ir, nonce));
    let renamed = edited(
        &edited(
            ir,
            AT,
            "%s.sroa.6.0._0.sroa_idx = ",
            &format!("%{clash} = "),
        ),
        AT,
        counter,
        &format!("store i32 %counter, ptr %{clash}"),
    );
    let why = "a copy of no constant length, volatile, or with a name the function defines";
    // the counter parameter named as the nonce copy's first word, and its
    // store done again after that copy (the review's case: both readers
    // took it, and the wrong lift proved); every line as rustc prints it,
    // so the gate passes it and the clash set refuses the copy
    let word = format!("memcpy.{}.0", line_of(ir, nonce));
    let param = edited(
        &edited(
            &edited(
                ir,
                AT,
                "i32 noundef %counter",
                &format!("i32 noundef %{word}"),
            ),
            AT,
            counter,
            &format!("store i32 %{word}, ptr %s.sroa.6.0._0.sroa_idx"),
        ),
        AT,
        "%nonce, i64 12, i1 false)",
        &format!(
            "%nonce, i64 12, i1 false)\n  store i32 %{word}, ptr %s.sroa.6.0._0.sroa_idx, align 4"
        ),
    );
    let past = format!(
        "{gep}\n  %q = getelementptr i8, ptr %s.sroa.0.16.scevgep.sroa_idx, i64 4294967280"
    );
    // #503's re-check: v01 and v02 (a name spelled with escapes, used
    // plainly), v05 and v08 (text after a copy's call), v16 (a label named
    // as a copy's word), and copies past 65,536 bytes in all
    let n0 = line_of(ir, nonce);
    let escaped = |def_old: &str, def_new: &str| {
        let renamed = edited(ir, AT, def_old, def_new);
        edited(
            &renamed,
            AT,
            "%nonce, i64 12, i1 false)",
            &format!(
                "%nonce, i64 12, i1 false)\n  store i32 %\"memcpy.{n0}.0\", ptr %s.sroa.6.0._0.sroa_idx"
            ),
        )
    };
    let v01 = escaped(
        "i32 noundef %counter",
        &format!("i32 noundef %\"memcpy\\2E{n0}\\2E0\""),
    );
    let v01 = edited(&v01, AT, &format!("{counter}, align 4"), "");
    let v02 = escaped(
        &format!("{counter}, align 4"),
        &format!("%\"memcpy\\2E{n0}\\2E0\" = add i32 %counter, 0"),
    );
    let escape = "a name with an escape";
    let tail = "text after a call to `@llvm.memcpy.p0.p0.i64`";
    let wide = "dereferenceable(12) %s.sroa.7.0._0.sroa_idx, ptr noundef nonnull align 1 dereferenceable(12) %nonce, i64 12";
    let mut all = vec![
        NearMiss {
            what: "v01: a parameter spelled with escapes, used plainly",
            ir: v01,
            lifter: escape.into(),
            checker: escape.into(),
        },
        NearMiss {
            what: "v02: a value spelled with escapes, used plainly",
            ir: v02,
            lifter: escape.into(),
            checker: escape.into(),
        },
        one(
            "v05: a store after the nonce copy's call, on its line",
            "%nonce, i64 12, i1 false)",
            "%nonce, i64 12, i1 false) store i32 %counter, ptr %_0, align 4",
            tail,
        ),
        one(
            "v08: two copies on one line",
            "%nonce, i64 12, i1 false)",
            "%nonce, i64 12, i1 false) call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(12) %_0, ptr noundef nonnull align 1 dereferenceable(12) %nonce, i64 12, i1 false)",
            tail,
        ),
        one(
            "v16b: the entry label named as a copy's word, plainly",
            "start:",
            &format!("memcpy.{n0}.0:"),
            why,
        ),
        one(
            "v16: the entry label named as a copy's word (a quoted label)",
            "start:",
            &format!("\"memcpy.{n0}.0\":"),
            "a quoted string that is not a name",
        ),
        one(
            "copies of 65,540 bytes in all",
            wide,
            "dereferenceable(65444) %s.sroa.7.0._0.sroa_idx, ptr noundef nonnull align 1 dereferenceable(65444) %nonce, i64 65444",
            "copies of more than 65536 bytes in all",
        ),
    ];
    // #503's third re-check: a quoted string that is no name (a01, a05,
    // a07, and more), and a generated name spelled quoted and plain
    let quote = "a quoted string that is not a name";
    let counter_line = format!("{counter}, align 4");
    let moved = |ir: &str, use_: &str| {
        edited(
            &edited(ir, AT, &counter_line, ""),
            AT,
            "%nonce, i64 12, i1 false)",
            &format!(
                "%nonce, i64 12, i1 false)\n  store i32 {use_}, ptr %s.sroa.6.0._0.sroa_idx, align 4"
            ),
        )
    };
    let esc = format!("%\"memcpy\\2E{n0}\\2E0\"");
    let a01 = moved(
        &edited(
            ir,
            AT,
            "i32 noundef %counter",
            &format!("i32 noundef \"x\"=\"%\" {esc}"),
        ),
        &format!("%memcpy.{n0}.0"),
    );
    let a05 = moved(
        &edited(
            &edited(
                ir,
                AT,
                "i32 noundef %counter",
                &format!("i32 noundef {esc}"),
            ),
            AT,
            "dereferenceable(32) %key, i32 noundef",
            "dereferenceable(32) \"x\"=\"%\" %key, i32 noundef",
        ),
        &format!("%\"memcpy.{n0}.0\""),
    );
    let def_plain = edited(
        ir,
        AT,
        &counter_line,
        &format!("%memcpy.{n0}.0 = add i32 %counter, 0"),
    );
    let def_quoted = edited(
        ir,
        AT,
        &counter_line,
        &format!("%\"memcpy.{n0}.0\" = add i32 %counter, 0"),
    );
    let after = |ir: &str, use_: &str| {
        edited(
            ir,
            AT,
            "%nonce, i64 12, i1 false)",
            &format!(
                "%nonce, i64 12, i1 false)\n  store i32 {use_}, ptr %s.sroa.6.0._0.sroa_idx, align 4"
            ),
        )
    };
    let attr = |what, new: String| one(what, "i32 noundef %counter", &new, quote);
    all.extend(vec![
        NearMiss {
            what: "a01: a string attribute `\"x\"=\"%\"` before an escaped parameter, used plainly",
            ir: a01,
            lifter: quote.into(),
            checker: quote.into(),
        },
        NearMiss {
            what: "a05: a string attribute on `%key`, an escaped parameter, a quoted use",
            ir: a05,
            lifter: quote.into(),
            checker: quote.into(),
        },
        attr(
            "a07: a comma inside a string attribute (a phantom parameter)",
            "i32 noundef \"x\"=\"q %w, i32 noundef \" %counter".into(),
        ),
        attr(
            "a string attribute with no `%`",
            "i32 noundef \"x\"=\"y\" %counter".into(),
        ),
        attr(
            "a string that holds a copy's word's name",
            format!("i32 noundef \"x\"=\"%memcpy.{n0}.0\" %counter"),
        ),
        one(
            "a `c\"...\"` constant on a body line",
            &counter_line,
            "store [1 x i8] c\"a\", ptr %s.sroa.6.0._0.sroa_idx, align 1",
            quote,
        ),
        NearMiss {
            what: "a copy's word defined plainly, used quoted",
            ir: after(&def_plain, &format!("%\"memcpy.{n0}.0\"")),
            lifter: why.into(),
            checker: why.into(),
        },
        NearMiss {
            what: "a copy's word defined quoted, used plainly",
            ir: after(&def_quoted, &format!("%memcpy.{n0}.0")),
            lifter: why.into(),
            checker: why.into(),
        },
    ]);
    // #503's second re-check: a metadata attachment, then a second
    // instruction LLVM reads on the line (p01-p05, p12); p06, the control,
    // has no attachment (the copy's own check refuses it)
    let copy_out = "%s.sroa.0, i64 48, i1 false)";
    let store = "store i32 %counter, ptr %_0, align 4";
    let md = "text after a metadata attachment";
    let lifetime_end = "call void @llvm.lifetime.end.p0(ptr nonnull %s.sroa.0)";
    let then =
        |what, old: &str, tail: &str, why: &str| one(what, old, &format!("{old}{tail}"), why);
    all.extend(vec![
        then(
            "p01: an attachment, then a store, after the copy out",
            copy_out,
            &format!(", !noalias !333 {store}"),
            md,
        ),
        then(
            "p02: a group and an attachment, then a store, after the copy out",
            copy_out,
            &format!(" #7, !noalias !333 {store}"),
            md,
        ),
        then(
            "p03: an attachment, then a store, after the nonce copy",
            "%nonce, i64 12, i1 false)",
            &format!(", !noalias !333 {store}"),
            md,
        ),
        then(
            "p04: an attachment, then a store, after the lifetime end",
            lifetime_end,
            &format!(", !noalias !333 {store}"),
            md,
        ),
        then(
            "p05: a `;` in an attachment's string, then a store",
            copy_out,
            &format!(", !x !{{!\"a;b\"}} {store}"),
            md,
        ),
        then(
            "p12: an inline node, a store, a comment",
            copy_out,
            &format!(", !x !{{!\"q\"}} {store} ; c"),
            md,
        ),
        then(
            "p06 (control): a store after the copy out, no attachment",
            copy_out,
            &format!(" {store}"),
            "text after a call to `@llvm.memcpy.p0.p0.i64`",
        ),
    ]);
    all.extend(vec![
        one(
            "a pointer past 2^32 bytes",
            gep,
            &past,
            "a local array `%s.sroa.0`: a pointer `%q` at a run-time or outside offset",
        ),
        one(
            "the nonce's copy of 4294967292 bytes",
            nonce,
            "%nonce, i64 4294967292, i1 false",
            "a copy of 4294967292 bytes past its sides' `dereferenceable` bytes or 65536",
        ),
        one(
            "the nonce's copy of 16 bytes",
            nonce,
            "%nonce, i64 16, i1 false",
            "a copy of 16 bytes past its sides' `dereferenceable` bytes or 65536",
        ),
        one(
            "a copy of 65540 bytes that both sides state",
            "dereferenceable(12) %s.sroa.7.0._0.sroa_idx, ptr noundef nonnull align 1 dereferenceable(12) %nonce, i64 12",
            "dereferenceable(65540) %s.sroa.7.0._0.sroa_idx, ptr noundef nonnull align 1 dereferenceable(65540) %nonce, i64 65540",
            "a copy of 65540 bytes past its sides' `dereferenceable` bytes or 65536",
        ),
        NearMiss {
            what: "a parameter named as a copy's word",
            ir: param,
            lifter: why.to_string(),
            checker: why.to_string(),
        },
        // #503's fourth re-check: a fifth parameter named as the nonce
        // copy's first word, which the body never names (only the `define`
        // line puts it in the clash set)
        one(
            "an unused parameter named as a copy's word",
            "i32 noundef %counter",
            &format!("i32 noundef %counter, i32 noundef %{word}"),
            why,
        ),
        both(
            "the copy out of 46 bytes",
            "%s.sroa.0, i64 48, i1 false",
            "%s.sroa.0, i64 46, i1 false",
            "a copy of 46 bytes, not whole 32-bit words",
        ),
        both(
            "the key's copy of 28 bytes",
            "%key, i64 32, i1 false",
            "%key, i64 28, i1 false",
            "a copy of byte 44 before a copy sets it",
        ),
        both(
            "a lifetime start before the copy out",
            out,
            &format!("{start}\n  {out}"),
            "a copy of byte 0 before a copy sets it",
        ),
        both(
            "the copy out in another block",
            out,
            &format!("br label %split\nsplit:\n  {out}"),
            "accessed in two blocks (`%start` and `%split`)",
        ),
        both(
            "an array of 44 bytes",
            "alloca [48 x i8]",
            "alloca [44 x i8]",
            "a copy's word at byte 44 of 44",
        ),
        both(
            "a pointer past the array",
            gep,
            &gep.replace("i64 16", "i64 52"),
            "a pointer `%s.sroa.0.16.scevgep.sroa_idx` at a run-time or outside offset",
        ),
        both(
            "a misaligned copy into the array",
            gep,
            &gep.replace("i64 16", "i64 18"),
            "a copy's word at byte 18 of 48",
        ),
        both(
            "a pointer at no constant offset",
            gep,
            &gep.replace("i64 16", "i64 poison"),
            "a pointer `%s.sroa.0.16.scevgep.sroa_idx` at a run-time or outside offset",
        ),
        both(
            "a volatile copy",
            "%key, i64 32, i1 false",
            "%key, i64 32, i1 true",
            "`%s.sroa.0.16.scevgep.sroa_idx` used by `call void @llvm.memcpy.p0.p0.i64(ptr`",
        ),
        both(
            "a copy within the array",
            "dereferenceable(32) %key, i64 32",
            "dereferenceable(32) %s.sroa.0, i64 32",
            "a copy within it",
        ),
        both(
            "a lifetime end at byte 16",
            end,
            "call void @llvm.lifetime.end.p0(ptr nonnull %s.sroa.0.16.scevgep.sroa_idx)",
            "`@llvm.lifetime.end.p0` at byte 16",
        ),
        both(
            "the array's address stored",
            counter,
            "store ptr %s.sroa.0, ptr %s.sroa.6.0._0.sroa_idx",
            "`%s.sroa.0` used by `store ptr %s.sroa.0,`",
        ),
        both(
            "a byte stored into the array",
            counter,
            "store i8 0, ptr %s.sroa.0",
            "`%s.sroa.0` used by `store i8 0,`",
        ),
        both(
            "a load from the array",
            start,
            "%v = load i32, ptr %s.sroa.0, align 4",
            "`%s.sroa.0` used by `%v = load`",
        ),
        both(
            "a store of a pointer into the array",
            counter,
            "store ptr %_0, ptr %s.sroa.0",
            "`%s.sroa.0` used by `store ptr %_0,`",
        ),
        one(
            "an alloca of words",
            "alloca [48 x i8], align 4",
            "alloca [12 x i32], align 4",
            "`%s.sroa.0 = alloca [12 x i32], align 4` is no local array of bytes",
        ),
        one(
            "an alloca of two arrays",
            "alloca [48 x i8], align 4",
            "alloca [48 x i8], i64 2, align 4",
            "`%s.sroa.0 = alloca [48 x i8], i64 2, align 4` is no local array of bytes",
        ),
        one(
            "an alloca in another address space",
            "alloca [48 x i8], align 4",
            "alloca [48 x i8], align 4, addrspace(5)",
            "`%s.sroa.0 = alloca [48 x i8], align 4, addrspace(5)` is no local array of bytes",
        ),
        both(
            "a pointer in steps of 4 bytes",
            gep,
            "%s.sroa.0.16.scevgep.sroa_idx = getelementptr inbounds nuw [4 x i8], ptr %s.sroa.0, i64 4",
            "a pointer `%s.sroa.0.16.scevgep.sroa_idx` at a run-time or outside offset",
        ),
        one(
            "the nonce's copy of 10 bytes",
            nonce,
            "%nonce, i64 10, i1 false",
            "a copy of 10 bytes, not whole 32-bit words",
        ),
        one(
            "the nonce's copy of no constant length",
            nonce,
            "%nonce, i64 %len, i1 false",
            why,
        ),
        NearMiss {
            what: "a copy's name the function defines",
            ir: renamed,
            lifter: why.to_string(),
            checker: why.to_string(),
        },
    ]);
    // #503's fourth re-check: the gate (an allow list) and its evidence:
    // b01, b02 (a constant expression as a copy's side; b02 at offset 0, so
    // refused too: no constant expression is an operand), c01, c02 (a
    // quoted name holding " = "), a line whose first character is not ASCII
    let shape = "a line of no allowed shape";
    let expr = "a constant expression operand";
    let table = |off: u32| {
        let body = ir
            .lines()
            .skip_while(|l| !(l.starts_with("define ") && l.contains(AT)));
        let line = body
            .take_while(|l| *l != "}")
            .find(|l| l.contains("dereferenceable(16) @"));
        let line = line.expect("the table copy");
        let side = "dereferenceable(16) ";
        let at = line.find(&format!("{side}@")).expect("the table side") + side.len();
        let g: String = line[at..].chars().take_while(|c| *c != ',').collect();
        edited(
            ir,
            AT,
            &format!("{g}, i64 16"),
            &format!("getelementptr inbounds (i8, ptr {g}, i64 {off}), i64 16"),
        )
    };
    let fshl = |l: usize| {
        format!(
            "%\"memcpy.{l}.0 = tail call noundef i32 @llvm.fshl.i32(i32 %counter, i32 %counter, i32 0)\" = tail call noundef i32 @llvm.fshl.i32(i32 %counter, i32 %counter, i32 0)"
        )
    };
    // c01 before the nonce copy, which then is one line later
    let copy =
        "tail call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(12)";
    let c01 = edited(ir, AT, copy, &format!("{}\n  {copy}", fshl(n0 + 1)));
    let c02 = edited(
        ir,
        AT,
        "%nonce, i64 12, i1 false)",
        &format!("%nonce, i64 12, i1 false)\n  {}", fshl(n0)),
    );
    let name = "a name outside [-$._A-Za-z0-9]";
    let printed = "a line not as LLVM prints its tokens";
    all.extend(vec![
        NearMiss {
            what: "b01: the table copy's side a constant `getelementptr` at byte 4",
            ir: table(4),
            lifter: expr.into(),
            checker: expr.into(),
        },
        NearMiss {
            what: "b02: the same at byte 0",
            ir: table(0),
            lifter: expr.into(),
            checker: expr.into(),
        },
        NearMiss {
            what: "c01: a name holding ` = ` before the nonce copy",
            ir: c01,
            lifter: name.into(),
            checker: name.into(),
        },
        NearMiss {
            what: "c02: a name holding ` = ` after the nonce copy",
            ir: c02,
            lifter: name.into(),
            checker: name.into(),
        },
        one(
            "a line whose first character is not ASCII",
            "ret void",
            "\u{e9}ret void",
            "a character outside LLVM's tokens",
        ),
        // #503's fourth re-check: the tokens of a real line, printed
        // otherwise than LLVM prints them (each reader's text splits after
        // the gate assume LLVM's printing)
        one(
            "the counter's pointer with no spaces round `=`",
            "%s.sroa.6.0._0.sroa_idx = getelementptr",
            "%s.sroa.6.0._0.sroa_idx=getelementptr",
            printed,
        ),
        one(
            "the local array's name quoted",
            "%s.sroa.0 = alloca",
            "%\"s.sroa.0\" = alloca",
            printed,
        ),
        one(
            "a space between the copy out's callee and its `(`",
            "call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(48) %_0",
            "call void @llvm.memcpy.p0.p0.i64 (ptr noundef nonnull align 4 dereferenceable(48) %_0",
            printed,
        ),
    ]);
    // the cases the gate refuses first since #503's fourth re-check (each a
    // line of no shape rustc writes in the real program); before it, the
    // rule their case names refused them, and it stays as a second line
    // (case, refused by a name outside the alphabet rather than by shape)
    const GATED: [(&str, bool); 27] = [
        (
            "v05: a store after the nonce copy's call, on its line",
            false,
        ),
        ("v08: two copies on one line", false),
        ("a copy's word defined plainly, used quoted", false),
        ("a copy's word defined quoted, used plainly", false),
        (
            "p06 (control): a store after the copy out, no attachment",
            false,
        ),
        ("a pointer past 2^32 bytes", false),
        ("the copy out in another block", false),
        ("a pointer at no constant offset", false),
        ("a volatile copy", false),
        ("the array's address stored", false),
        ("a byte stored into the array", false),
        ("a load from the array", false),
        ("a store of a pointer into the array", false),
        ("an alloca of words", false),
        ("an alloca of two arrays", false),
        ("an alloca in another address space", false),
        ("a pointer in steps of 4 bytes", false),
        ("the nonce's copy of no constant length", false),
        ("v01: a parameter spelled with escapes, used plainly", true),
        ("v02: a value spelled with escapes, used plainly", true),
        (
            "a01: a string attribute `\"x\"=\"%\"` before an escaped parameter, used plainly",
            true,
        ),
        (
            "a05: a string attribute on `%key`, an escaped parameter, a quoted use",
            true,
        ),
        (
            "v16: the entry label named as a copy's word (a quoted label)",
            false,
        ),
        (
            "a07: a comma inside a string attribute (a phantom parameter)",
            false,
        ),
        ("a string attribute with no `%`", false),
        ("a string that holds a copy's word's name", false),
        ("a `c\"...\"` constant on a body line", false),
    ];
    for nm in all.iter_mut() {
        if let Some((_, by_name)) = GATED.iter().find(|(w, _)| *w == nm.what) {
            let why = if *by_name { name } else { shape };
            (nm.lifter, nm.checker) = (why.to_string(), why.to_string());
        }
    }
    let hits = all
        .iter()
        .filter(|nm| GATED.iter().any(|(w, _)| *w == nm.what))
        .count();
    assert_eq!(hits, GATED.len());
    all
}

/// The `define` line of `chacha20::quarter_round` (in each crate) holds
/// this: a function the local arrays' pass does not touch, so the rule of
/// one name reads it first.
pub const QR: &str = "8chacha2013quarter_round";

/// #503's re-checks, for the checker's own rule that no name is defined
/// twice (parameters, labels and values, escapes decoded): v17, the entry
/// label of `initial_state` named `counter:` beside the parameter
/// `%counter` (the gate takes both lines, and the lifter lifts it right;
/// only that rule refuses it); in `quarter_round` (untouched by the pass,
/// so no gate reads it first), a value spelled `%"_0\2Ei15"`, which is
/// `%_0.i15` again; and two parameters `ptr noalias byval(%T)
/// dereferenceable(4)` (which the reading takes as arrays, so the rule is
/// reached), whose `%T` is a type name, not a local one (never refused as
/// defined twice).
pub fn names_twice(ir: &str) -> [String; 3] {
    let v17 = edited(ir, AT, "start:", "counter:");
    let xor = "%_7 = xor i32 %d, %_0.i15";
    let again = edited(
        ir,
        QR,
        xor,
        &format!("{xor}\n  %\"_0\\2Ei15\" = add i32 %b, %a"),
    );
    let byval = edited(
        ir,
        QR,
        "i32 noundef %a,",
        "i32 noundef %a, ptr noalias byval(%T) dereferenceable(4) %x, ptr noalias byval(%T) dereferenceable(4) %y,",
    );
    [v17, again, byval]
}

/// `initial_state` with lines added (#503's review): a second local array
/// `%t`, filled from the state (48 bytes), then its first 16 bytes again
/// from the state's bytes 16 to 31 (the key's first 4 words), then copied
/// into the return slot in place of the state. The last copy into a word
/// is the one a copy out moves, so result words 0 to 3 are the key's words
/// 0 to 3 (and 4 to 15 as before).
pub fn last_copy_wins(ir: &str) -> String {
    let out =
        "call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(48) %_0";
    let fill = "call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(48) %t, ptr noundef nonnull align 4 dereferenceable(48) %s.sroa.0, i64 48, i1 false)";
    let again = "call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(16) %t, ptr noundef nonnull align 4 dereferenceable(16) %s.sroa.0.16.scevgep.sroa_idx, i64 16, i1 false)";
    let alloca = "%s.sroa.0 = alloca [48 x i8], align 4";
    let with_t = edited(
        ir,
        AT,
        alloca,
        &format!("{alloca}\n  %t = alloca [48 x i8], align 4"),
    );
    let from_t = edited(
        &with_t,
        AT,
        "dereferenceable(48) %s.sroa.0, i64 48",
        "dereferenceable(48) %t, i64 48",
    );
    edited(&from_t, AT, out, &format!("{fill}\n  {again}\n  {out}"))
}

/// #503's second re-check on ordinary lines: an attachment, then a second
/// instruction, after a `load`, an `add` and a `store` (`arrays::accumulate`,
/// in `arrays`) and a `br` (`kernels::ops_branches`, in `kernels`): each is
/// the function's path, its `define` line's mark, and its IR with that line
/// changed; both readers refuse each one (`text after a metadata
/// attachment`).
pub fn ordinary_misses(arrays: &str, kernels: &str) -> Vec<(&'static str, &'static str, String)> {
    let acc = ("arrays::accumulate", "6arrays10accumulate");
    let br = ("kernels::ops_branches", "7kernels12ops_branches");
    let line = |ir: &str, (path, at): (&'static str, &'static str), old: &str, tail: &str| {
        (path, at, edited(ir, at, old, &format!("{old}{tail}")))
    };
    vec![
        line(
            arrays,
            acc,
            "%_4 = load i32, ptr %x, align 4",
            ", !noalias !1 store i32 0, ptr %x, align 4",
        ),
        line(
            arrays,
            acc,
            "%_0.i = add i32 %_4, %y",
            ", !x !1 store i32 0, ptr %x, align 4",
        ),
        line(
            arrays,
            acc,
            "store i32 %_0.i, ptr %x, align 4",
            ", !x !1 ret void",
        ),
        line(
            kernels,
            br,
            "br i1 %_5, label %bb1, label %bb7",
            ", !prof !1 store i32 0, ptr null, align 4",
        ),
    ]
}

/// #503's fourth re-check: for every line of `initial_state` in `ir` (its
/// `define` line, its label, its body, its `}`), the IR with that line
/// changed three ways: a token more (` i32`, before any attachment), its
/// last token dropped, and its last operand (a name after the first, on a
/// body line) swapped for a constant expression (`getelementptr inbounds
/// (i8, ptr X, i64 0)`). Each is a line of no shape the gate allows, so
/// both readers refuse each one: (what, IR, the refusal's text).
pub fn line_mutants(ir: &str) -> Vec<(String, String, &'static str)> {
    let lines: Vec<&str> = ir.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.starts_with("define ") && l.contains(AT))
        .expect("define");
    let end = start + lines[start..].iter().position(|l| *l == "}").expect("}");
    let swap = |k: usize, new: String| {
        let mut out = lines.clone();
        out[k] = &new;
        out.join("\n")
    };
    let shape = "a line of no allowed shape";
    let mut all = Vec::new();
    for (k, &line) in lines.iter().enumerate().take(end + 1).skip(start) {
        let (inst, tail) = line.find(", !").map_or((line, ""), |at| line.split_at(at));
        all.push((
            format!("line {} with a token more", k - start),
            swap(k, format!("{inst} i32{tail}")),
            shape,
        ));
        let keep = match inst.chars().last() {
            Some(c) if "()[]{},:".contains(c) => inst.len() - 1,
            _ => inst
                .trim_end_matches(|c: char| !c.is_whitespace() && !"()[]{},:".contains(c))
                .len(),
        };
        all.push((
            format!("line {} with its last token dropped", k - start),
            swap(k, format!("{}{tail}", &inst[..keep])),
            shape,
        ));
        let names: Vec<usize> = inst.match_indices(['%', '@']).map(|(i, _)| i).collect();
        if k > start + 1 && names.len() > 1 {
            let at = *names.last().expect("a name");
            let len = inst[at + 1..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || "-$._".contains(c)))
                .unwrap_or(inst.len() - at - 1)
                + 1;
            let x = &inst[at..at + len];
            let new = format!(
                "{}getelementptr inbounds (i8, ptr {x}, i64 0){}{tail}",
                &inst[..at],
                &inst[at + len..]
            );
            all.push((
                format!("line {} with a constant expression operand", k - start),
                swap(k, new),
                "a constant expression operand",
            ));
        }
    }
    all
}
