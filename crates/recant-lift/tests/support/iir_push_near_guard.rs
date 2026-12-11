//! Dual-reader near misses (Part 2: multi-field `i16` GEP, width, alignment,
//! RO-write, pointer escape, and `0..umin(len_a, len_b)` loop-guard boundaries)
//! for real RV32IM `recant_workloads::iir::CascadeQ14::push` IR (#1825).

use crate::iir_push_ir::{IirInfo, edit_line};
use crate::iir_push_near::NearMiss;
use crate::key_gen_ir;

pub(crate) fn guard_near_misses(
    ir: &str,
    sym: &str,
    info: &IirInfo,
    base_opts: &[(String, u32)],
) -> Vec<NearMiss> {
    let body = key_gen_ir::body(ir, sym);
    let first_store = body
        .lines()
        .find(|l| l.trim_start().starts_with("store i16 "))
        .expect("first store")
        .to_string();
    let sec_load_0 = body
        .lines()
        .find(|l| l.contains(&format!("load i16, ptr %{}, align 2", info.sec_elem_ssa)))
        .expect("sec load 0")
        .to_string();
    let sec_gep_2 = body
        .lines()
        .find(|l| l.contains(&format!("ptr %{}, i32 2", info.sec_elem_ssa)))
        .expect("sec gep +2")
        .to_string();
    let st_gep_2 = body
        .lines()
        .find(|l| l.contains(&format!("ptr %{}, i32 2", info.st_elem_ssa)))
        .expect("st gep +2")
        .to_string();
    let sec_elem_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = getelementptr ", info.sec_elem_ssa))
        })
        .expect("sec elem gep")
        .to_string();
    let st_elem_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = getelementptr ", info.st_elem_ssa))
        })
        .expect("st elem gep")
        .to_string();
    let umin_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = ", info.umin_ssa))
        })
        .expect("umin line")
        .to_string();
    let entry_cmp_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = ", info.entry_cmp_ssa))
        })
        .expect("entry cmp line")
        .to_string();
    let entry_br_line = body
        .lines()
        .find(|l| l.contains(&format!("br i1 %{}, ", info.entry_cmp_ssa)))
        .expect("entry br line")
        .to_string();
    let iter_phi_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = phi i32 ", info.iter_phi_ssa))
        })
        .expect("iter phi line")
        .to_string();
    let iter_inc_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = add ", info.iter_inc_ssa))
        })
        .expect("iter inc line")
        .to_string();
    let exit_cmp_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = icmp ", info.exit_cmp_ssa))
        })
        .expect("exit cmp line")
        .to_string();
    let exit_br_line = body
        .lines()
        .find(|l| l.contains(&format!("br i1 %{}, ", info.exit_cmp_ssa)))
        .expect("exit br line")
        .to_string();

    let mut out = Vec::new();
    let mut push = |what, edited: String, msg: &'static str| {
        out.push(NearMiss {
            what,
            ir: edited,
            opts: base_opts.to_vec(),
            lifter: msg,
            checker: msg,
        });
    };

    // --- 3. Multi-field i16 GEP / width / alignment / RO-write boundaries ---
    push(
        "out-of-stride field offset +10 on [10 x i8]",
        edit_line(
            ir,
            sym,
            |l| l == sec_gep_2,
            |l| l.replacen("i32 2", "i32 10", 1),
        ),
        "misaligned or out-of-range field offset",
    );
    push(
        "misaligned odd field offset +3 on [10 x i8]",
        edit_line(
            ir,
            sym,
            |l| l == sec_gep_2,
            |l| l.replacen("i32 2", "i32 3", 1),
        ),
        "misaligned or out-of-range field offset",
    );
    push(
        "out-of-stride field offset +8 on [8 x i8]",
        edit_line(
            ir,
            sym,
            |l| l == st_gep_2,
            |l| l.replacen("i32 2", "i32 8", 1),
        ),
        "misaligned or out-of-range field offset",
    );
    push(
        "misaligned odd field offset +1 on [8 x i8]",
        edit_line(
            ir,
            sym,
            |l| l == st_gep_2,
            |l| l.replacen("i32 2", "i32 1", 1),
        ),
        "misaligned or out-of-range field offset",
    );
    push(
        "runtime i8 field GEP on [10 x i8]",
        edit_line(
            ir,
            sym,
            |l| l == sec_gep_2,
            |l| l.replacen("i32 2", &format!("i32 %{}", info.iter_phi_ssa), 1),
        ),
        "run-time `i8` `getelementptr`",
    );
    push(
        "unsupported [12 x i8] element stride",
        edit_line(
            ir,
            sym,
            |l| l == sec_elem_line,
            |l| l.replacen("[10 x i8]", "[12 x i8]", 1),
        ),
        "getelementptr",
    );
    push(
        "wrong align 4 on i16 load",
        edit_line(
            ir,
            sym,
            |l| l == sec_load_0,
            |l| l.replacen("align 2", "align 4", 1),
        ),
        "expected `align 2`",
    );
    push(
        "wrong align 4 on i16 store",
        edit_line(
            ir,
            sym,
            |l| l == first_store,
            |l| l.replacen("align 2", "align 4", 1),
        ),
        "expected `align 2`",
    );
    push(
        "unsupported load i8 on i16 field slice",
        edit_line(
            ir,
            sym,
            |l| l == sec_load_0,
            |l| {
                format!(
                    "{l}\n  %bad.i8 = load i8, ptr %{}, align 1",
                    info.sec_elem_ssa
                )
            },
        ),
        "unsupported load (`load i8`)",
    );
    push(
        "unsupported store i8 into i16 field slice",
        edit_line(
            ir,
            sym,
            |l| l == first_store,
            |l| {
                format!(
                    "{l}\n  store i8 0, ptr %{}, align 1, !alias.scope !{}",
                    info.st_elem_ssa, info.store_scope_id
                )
            },
        ),
        "unsupported store (`store i8`)",
    );
    push(
        "write (store i16) into RO sections field slice",
        edit_line(
            ir,
            sym,
            |l| l == first_store,
            |l| {
                format!(
                    "{l}\n  store i16 0, ptr %{}, align 2, !alias.scope !{}",
                    info.sec_elem_ssa, info.store_scope_id
                )
            },
        ),
        "into read-only field slice",
    );
    push(
        "stray store into %self struct header",
        edit_line(
            ir,
            sym,
            |l| l == first_store,
            |l| format!("{l}\n  store i32 0, ptr %{}, align 4", info.self_param),
        ),
        "outside declared mutable field slices",
    );
    push(
        "escaped state pointer in icmp",
        edit_line(
            ir,
            sym,
            |l| l == st_elem_line,
            |l| {
                format!(
                    "{l}\n  %esc = icmp eq ptr %{}, %{}",
                    info.st_elem_ssa, info.sec_elem_ssa
                )
            },
        ),
        "disallowed use of field-slice pointer",
    );

    // --- 4. Loop / umin bounds-guard boundaries ---
    push(
        "umin replaced with umax",
        ir.replace("@llvm.umin.i32", "@llvm.umax.i32"),
        "not guarded by unsigned bounds check",
    );
    push(
        "umin ignores state len (umin(sec_len, sec_len))",
        edit_line(
            ir,
            sym,
            |l| l == umin_line,
            |l| {
                l.replacen(
                    &format!("%{}", info.st_len_ssa),
                    &format!("%{}", info.sec_len_ssa),
                    1,
                )
            },
        ),
        "not guarded by unsigned bounds check",
    );
    push(
        "entry guard checks == 1 instead of == 0",
        edit_line(
            ir,
            sym,
            |l| l == entry_cmp_line,
            |l| l.replacen(", 0", ", 1", 1),
        ),
        "not guarded by unsigned bounds check",
    );
    push(
        "inverted entry guard icmp ne",
        edit_line(
            ir,
            sym,
            |l| l == entry_cmp_line,
            |l| l.replacen("icmp eq ", "icmp ne ", 1),
        ),
        "not guarded by unsigned bounds check",
    );
    push(
        "swapped entry branch targets",
        edit_line(
            ir,
            sym,
            |l| l == entry_br_line,
            |l| {
                let (h, rest) = l.split_once(", label ").expect("br targets");
                let (t, f) = rest.split_once(", label ").expect("two labels");
                format!("{h}, label {f}, label {t}")
            },
        ),
        "not guarded by unsigned bounds check",
    );
    push(
        "loop counter init 1 instead of 0",
        edit_line(
            ir,
            sym,
            |l| l == iter_phi_line,
            |l| l.replacen("[ 0,", "[ 1,", 1),
        ),
        "not guarded by unsigned bounds check",
    );
    push(
        "loop counter step +2 instead of +1",
        edit_line(
            ir,
            sym,
            |l| l == iter_inc_line,
            |l| l.replacen(", 1", ", 2", 1),
        ),
        "not guarded by unsigned bounds check",
    );
    push(
        "exit check compares pre-increment iter",
        edit_line(
            ir,
            sym,
            |l| l == exit_cmp_line,
            |l| {
                l.replacen(
                    &format!("%{}", info.iter_inc_ssa),
                    &format!("%{}", info.iter_phi_ssa),
                    1,
                )
            },
        ),
        "not guarded by unsigned bounds check",
    );
    push(
        "inverted exit guard icmp ne",
        edit_line(
            ir,
            sym,
            |l| l == exit_cmp_line,
            |l| l.replacen("icmp eq ", "icmp ne ", 1),
        ),
        "not guarded by unsigned bounds check",
    );
    push(
        "swapped exit branch targets",
        edit_line(
            ir,
            sym,
            |l| l == exit_br_line,
            |l| {
                let (h, rest) = l.split_once(", label ").expect("br targets");
                let (t, f) = rest.split_once(", label ").expect("two labels");
                format!("{h}, label {f}, label {t}")
            },
        ),
        "not guarded by unsigned bounds check",
    );

    out
}
