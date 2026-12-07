//! Real RV32IM LLVM IR of untouched production
//! `recant_workloads::qconv::QTensor::new` (#1340: `assert_failed` panic
//! allocas, non-entry dead `lifetime.start`/`end`, `readonly` `memcpy` reload
//! forwarding, and 4-byte `sret` trailing alignment padding), its 16 real-IR
//! near misses, and its semantic IR mutants. Every lookup is structural (zero
//! hardcoded compiler-chosen SSA names) so every test behaves identically under
//! `CARGO_INCREMENTAL=0` and `1`. Shared between
//! `recant-lift/tests/lift/qtensor_new.rs` and
//! `recant-smt/tests/certs/qtensor_new.rs`.

use crate::key_gen_ir;

/// The whole `recant-workloads` library compiled with `-C debuginfo=2`,
/// sliced to `qconv::QTensor::new`.
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let text = key_gen_ir::ir_dbg2(manifest_dir, tmp_dir);
        let sym = qtensor_new(text);
        key_gen_ir::slice(text, &[sym.as_str()])
    })
}

/// `qconv::QTensor::new`'s unique symbol in `ir`.
pub fn qtensor_new(ir: &str) -> String {
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains("5qconv") && s.ends_with("7QTensor3new"))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected unique `qconv::QTensor::new`, found {matches:?}"
    );
    matches[0].to_string()
}

fn fn_body<'a>(ir: &'a str, sym: &str) -> &'a str {
    let head = format!("@{sym}(");
    let mut at = 0;
    for line in ir.split_inclusive('\n') {
        if line.starts_with("define ") && line.contains(&head) {
            let end = at + ir[at..].find("\n}\n").expect("function end") + 2;
            return &ir[at..end];
        }
        at += line.len();
    }
    panic!("no function `{sym}`")
}

fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let ls: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(ls.len(), 1, "one `{what}` line, found {}", ls.len());
    ls[0]
}

fn edit(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

fn edit_module_line(ir: &str, needle: &str, (from, to): (&str, &str)) -> String {
    let mut hit = 0usize;
    let out: Vec<String> = ir
        .lines()
        .map(|l| {
            if l.starts_with("declare ") && l.contains(needle) {
                hit += 1;
                assert!(l.contains(from), "`{from}` in `{l}`");
                l.replacen(from, to, 1)
            } else {
                l.to_string()
            }
        })
        .collect();
    assert_eq!(hit, 1, "expected 1 declare matching `{needle}`, got {hit}");
    out.join("\n") + "\n"
}

fn params(def: &str, sym: &str) -> Vec<String> {
    let after = def
        .split_once(&format!("@{sym}("))
        .expect("define head")
        .1
        .rsplit_once(')')
        .expect("define close")
        .0;
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    for (i, ch) in after.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(after[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(after[start..].trim());
    parts
        .into_iter()
        .map(|p| p.split_whitespace().last().expect("param name").to_string())
        .collect()
}

/// A real-IR near miss refused by both lifter and checker.
#[allow(dead_code)]
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub lifter: &'static str,
    pub checker: &'static str,
}

/// 16 real-IR near misses built from untouched production `QTensor::new`,
/// covering panic-alloca isolation, non-entry lifetime checks, `assert_failed`
/// call and declaration gating, 4-byte `sret` trailing alignment padding, and
/// `readonly` `memcpy` reload forwarding.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = qtensor_new(ir);
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let body = fn_body(&sliced, &sym);
    let def = unique(body, "define", |l| l.starts_with("define "));
    let ps = params(def, &sym);
    assert_eq!(ps.len(), 4, "QTensor::new params: {ps:?}");
    let (slot, shape_p, _data_p, zp_p) = (&ps[0], &ps[1], &ps[2], &ps[3]);

    let allocas: Vec<String> = body
        .lines()
        .filter(|l| l.contains(" = alloca [4 x i8], align 4"))
        .map(|l| {
            l.trim()
                .split(" = ")
                .next()
                .expect("alloca name")
                .to_string()
        })
        .collect();
    assert_eq!(allocas.len(), 2, "two [4 x i8] panic allocas: {allocas:?}");
    let (a0, a1) = (&allocas[0], &allocas[1]);

    let assert_call = unique(body, "assert_failed call", |l| {
        l.contains("call void @") && l.contains("13assert_failed")
    });
    let assert_sym = assert_call
        .split_once('@')
        .expect("@assert")
        .1
        .split_once('(')
        .expect("(assert")
        .0;
    let lt_start = unique(body, "lifetime.start a0", |l| {
        l.contains("@llvm.lifetime.start.p0(ptr nonnull ") && l.contains(&format!("{a0})"))
    });
    let lt_end = unique(body, "lifetime.end a0", |l| {
        l.contains("@llvm.lifetime.end.p0(ptr nonnull ") && l.contains(&format!("{a0})"))
    });
    let store_i8 = unique(body, "store i8 zero_point", |l| {
        l.trim_start().starts_with("store i8 ")
    });
    let load_shape0 = unique(body, "load shape[0]", |l| {
        l.contains(&format!("load i32, ptr {shape_p}, align 4"))
    });
    let ret_line = unique(body, "ret void", |l| l.trim() == "ret void");

    // Helper: pick whichever alloca appears in `dereferenceable(4) <alloca>` first.
    let deref_a0 = format!("dereferenceable(4) {a0}");
    let deref_a1 = format!("dereferenceable(4) {a1}");
    let deref_hit = if assert_call.contains(&deref_a0) {
        (a0.as_str(), deref_a0.as_str())
    } else {
        assert!(
            assert_call.contains(&deref_a1),
            "deref alloca in {assert_call}"
        );
        (a1.as_str(), deref_a1.as_str())
    };

    vec![
        // 1. Panic alloca loaded in the returning non-panic block -> disqualified.
        NearMiss {
            what: "panic alloca loaded in non-panic return block",
            ir: edit(
                &sliced,
                &sym,
                lt_end,
                (
                    lt_end,
                    &format!("  %leak.nm = load i32, ptr {a0}, align 4\n{lt_end}"),
                ),
            ),
            lifter: "constant expression",
            checker: "constant expression",
        },
        // 2. Dead store to panic alloca in non-entry non-panic block -> disqualified.
        NearMiss {
            what: "store to panic alloca in non-entry non-panic block",
            ir: edit(
                &sliced,
                &sym,
                lt_end,
                (
                    lt_end,
                    &format!("  store i32 0, ptr {a0}, align 4\n{lt_end}"),
                ),
            ),
            lifter: "constant expression",
            checker: "constant expression",
        },
        // 3. Malformed `lifetime.end` in non-panic block (missing `nonnull`).
        NearMiss {
            what: "malformed lifetime.end missing nonnull in return block",
            ir: edit(&sliced, &sym, lt_end, ("ptr nonnull ", "ptr ")),
            lifter: "constant expression",
            checker: "constant expression",
        },
        // 4. Malformed `lifetime.start` in entry block (missing `nonnull`).
        NearMiss {
            what: "malformed lifetime.start missing nonnull in entry block",
            ir: edit(&sliced, &sym, lt_start, ("ptr nonnull ", "ptr ")),
            lifter: "a line of no allowed shape",
            checker: "no allowed shape",
        },
        // 5. `dereferenceable(8)` past 4-byte panic alloca on `assert_failed`.
        NearMiss {
            what: "assert_failed dereferenceable(8) exceeds 4-byte panic alloca",
            ir: edit(
                &sliced,
                &sym,
                assert_call,
                (deref_hit.1, &format!("dereferenceable(8) {}", deref_hit.0)),
            ),
            lifter: "constant expression",
            checker: "constant expression",
        },
        // 6. Non-panic-alloca pointer `%shape` passed to `assert_failed`.
        NearMiss {
            what: "non-panic-alloca parameter passed to assert_failed",
            ir: edit(
                &sliced,
                &sym,
                assert_call,
                (deref_hit.1, &format!("dereferenceable(4) {shape_p}")),
            ),
            lifter: "constant expression",
            checker: "constant expression",
        },
        // 7. Out-of-range `i8` AssertKind (`256`) on `assert_failed`.
        NearMiss {
            what: "out-of-range i8 AssertKind 256 on assert_failed",
            ir: edit(
                &sliced,
                &sym,
                assert_call,
                ("i8 noundef zeroext 0", "i8 noundef zeroext 256"),
            ),
            lifter: "constant expression",
            checker: "constant expression",
        },
        // 8. Local `%zero_point` instead of constant `i8` AssertKind on `assert_failed`.
        NearMiss {
            what: "runtime local i8 AssertKind on assert_failed",
            ir: edit(
                &sliced,
                &sym,
                assert_call,
                (
                    "i8 noundef zeroext 0",
                    &format!("i8 noundef zeroext {zp_p}"),
                ),
            ),
            lifter: "constant expression",
            checker: "constant expression",
        },
        // 9. Missing `nonnull` on `inttoptr` argument in `assert_failed`.
        NearMiss {
            what: "missing nonnull on assert_failed inttoptr argument",
            ir: edit(
                &sliced,
                &sym,
                assert_call,
                ("ptr nonnull inttoptr (", "ptr inttoptr ("),
            ),
            lifter: "constant expression",
            checker: "constant expression",
        },
        // 10. Mismatched `declare` parameter base type (`i8` -> `i32`) on `assert_failed`.
        NearMiss {
            what: "assert_failed declare parameter type i8 changed to i32",
            ir: edit_module_line(
                &sliced,
                assert_sym,
                ("i8 noundef zeroext range(i8 0, 3)", "i32 noundef"),
            ),
            lifter: "parameter types do not match the call",
            checker: "parameter types do not match the call",
        },
        // 11. Wrong `range(i32 0, 3)` width on `i8` parameter in `assert_failed` `declare`.
        NearMiss {
            what: "assert_failed declare i8 parameter with range(i32 0, 3)",
            ir: edit_module_line(&sliced, assert_sym, ("range(i8 0, 3)", "range(i32 0, 3)")),
            lifter: "the declaration of `@",
            checker: "the declaration of `@",
        },
        // 12. Packed `sret([32 x i8]) align 1` cannot claim 4-byte trailing padding.
        NearMiss {
            what: "packed sret([32 x i8]) align 1 with 29 written bytes",
            ir: edit(
                &sliced,
                &sym,
                def,
                ("sret([32 x i8]) align 4", "sret([32 x i8]) align 1"),
            ),
            lifter: "a return slot of 32 bytes with 29 written",
            checker: "the return slot is not covered: 32 bytes, 29 written",
        },
        // 13. Oversized `sret([36 x i8]) align 4` with 29 written bytes (tail pad reaches 32 != 36).
        NearMiss {
            what: "oversized sret([36 x i8]) align 4 with 29 written bytes",
            ir: edit(
                &sliced,
                &sym,
                def,
                (
                    "sret([32 x i8]) align 4 captures(none) dereferenceable(32)",
                    "sret([36 x i8]) align 4 captures(none) dereferenceable(36)",
                ),
            ),
            lifter: "a return slot of 36 bytes with 29 written",
            checker: "the return slot is not covered: 36 bytes, 29 written",
        },
        // 14. Dropped `zero_point` `store i8` leaves 28 of 32 bytes (no trailing pad).
        NearMiss {
            what: "missing zero_point store leaves 28 of 32 sret bytes",
            ir: {
                let _ = (slot, ret_line);
                edit(&sliced, &sym, store_i8, (store_i8, ""))
            },
            lifter: "a return slot of 32 bytes with 28 written",
            checker: "the return slot is not covered: 32 bytes, 28 written",
        },
        // 15. Direct duplicate load of `%shape` byte 0 (not an expanded `memcpy` load).
        NearMiss {
            what: "direct duplicate load of shape[0] is still refused",
            ir: edit(
                &sliced,
                &sym,
                load_shape0,
                (
                    load_shape0,
                    &format!("{load_shape0}\n  %dup.nm = load i32, ptr {shape_p}, align 4"),
                ),
            ),
            lifter: "a word loaded twice",
            checker: "a word loaded twice",
        },
        // 16. Removing `readonly` from `%shape` disqualifies `memcpy` reload of `%shape`.
        NearMiss {
            what: "non-readonly shape parameter cannot be reloaded by memcpy",
            ir: edit(
                &sliced,
                &sym,
                def,
                (
                    &format!(
                        "readonly align 4 captures(none) dead_on_return dereferenceable(16) {shape_p}"
                    ),
                    &format!("align 4 captures(none) dead_on_return dereferenceable(16) {shape_p}"),
                ),
            ),
            lifter: "a word loaded twice",
            checker: "a word loaded twice",
        },
    ]
}

/// A real-IR semantic mutant that still lifts cleanly with the same interface
/// shape, used to prove `lift-struct` and Z3 catch real miscompilations.
pub struct Mutant {
    pub what: &'static str,
    pub ir: String,
    /// Whether this mutant changes an output word (so `lift`/`lift-sim`
    /// refute it directly) vs only the guarded panic precondition (caught by
    /// `lift-struct` and native precondition testing).
    pub changes_output: bool,
}

/// 4 real-IR semantic mutants of production `QTensor::new`:
/// 3 output-changing mutants (refused by `lift-struct` AND refuted live by Z3
/// on `lift` and `lift-sim`) plus 1 panic-guard mutant (refused by
/// `lift-struct` and caught against native `QTensor::new`).
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let sym = qtensor_new(ir);
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let body = fn_body(&sliced, &sym);
    let def = unique(body, "define", |l| l.starts_with("define "));
    let ps = params(def, &sym);
    let (slot, _shape_p, _data_p, zp_p) = (&ps[0], &ps[1], &ps[2], &ps[3]);

    let store_i8 = unique(body, "store i8 zero_point", |l| {
        l.trim_start().starts_with("store i8 ")
    });
    let gep_12 = unique(body, "gep slot 12", |l| {
        l.contains(&format!(
            "getelementptr inbounds nuw i8, ptr {slot}, i32 12"
        ))
    });
    let gep_12_name = gep_12.trim().split(" = ").next().expect("gep12 name");
    let memcpy_16 = unique(body, "memcpy 16", |l| {
        l.contains("@llvm.memcpy.") && l.contains("i32 16, i1 false")
    });
    let memcpy_12 = unique(body, "memcpy 12", |l| {
        l.contains("@llvm.memcpy.") && l.contains("i32 12, i1 false")
    });
    let br_assert = unique(body, "assert_eq branch", |l| {
        l.trim_start().starts_with("br i1 ")
    });
    let flipped_br = {
        let (head, rest) = br_assert.split_once(", label %").expect("br first label");
        let (lbl1, rest) = rest.split_once(", label %").expect("br second label");
        let (lbl2, tail) = match rest.split_once(',') {
            Some((l, t)) => (l, format!(",{t}")),
            None => (rest, String::new()),
        };
        format!("{head}, label %{lbl2}, label %{lbl1}{tail}")
    };

    // Mutant 3: swap data (12B) and shape (16B) regions in `sret([32 x i8])`
    // by placing shape at offset 0..16 and data at offset 16..28 (`gep slot, 16`).
    let swap_ir = {
        let s1 = edit(&sliced, &sym, gep_12, ("i32 12", "i32 16"));
        let s2 = edit(
            &s1,
            &sym,
            memcpy_16,
            (
                &format!("dereferenceable(16) {gep_12_name}"),
                &format!("dereferenceable(16) {slot}"),
            ),
        );
        edit(
            &s2,
            &sym,
            memcpy_12,
            (
                &format!("dereferenceable(12) {slot}"),
                &format!("dereferenceable(12) {gep_12_name}"),
            ),
        )
    };

    vec![
        // 1. Clobber `zero_point` output to constant 0.
        Mutant {
            what: "zero_point_const_0",
            ir: edit(
                &sliced,
                &sym,
                store_i8,
                (&format!("store i8 {zp_p}"), "store i8 0"),
            ),
            changes_output: true,
        },
        // 2. Flip `zero_point` low bit (`xor i8 %zero_point, 1`).
        Mutant {
            what: "zero_point_xor_1",
            ir: edit(
                &sliced,
                &sym,
                store_i8,
                (
                    store_i8,
                    &format!(
                        "  %zp.mut = xor i8 {zp_p}, 1\n{}",
                        store_i8.replacen(&format!("store i8 {zp_p}"), "store i8 %zp.mut", 1)
                    ),
                ),
            ),
            changes_output: true,
        },
        // 3. Swap `data` (12B) and `shape` (16B) regions in `sret([32 x i8])`.
        Mutant {
            what: "swap_data_shape_memcpy",
            ir: swap_ir,
            changes_output: true,
        },
        // 4. Invert the `assert_eq!` panic branch polarity (`bb4`/`bb5` swapped).
        Mutant {
            what: "flip_assert_branch",
            ir: edit(&sliced, &sym, br_assert, (br_assert, &flipped_br)),
            changes_output: false,
        },
    ]
}
