//! Real RV32IM LLVM IR of untouched production
//! `recant_workloads::fir::round_sat_q15` and
//! `recant_workloads::iir::round_sat_q14` (#1383), 24 real-IR near misses,
//! and 6 semantic IR mutants. Every lookup is structural (zero hardcoded
//! compiler-chosen SSA names) so every test behaves identically under
//! `CARGO_INCREMENTAL=0` and `1`. Shared between
//! `recant-lift/tests/lift/round_sat.rs` and
//! `recant-smt/tests/certs/round_sat.rs`.

use crate::key_gen_ir;

/// The two real functions covered by #1383: `(module, func, shift)`.
pub const TARGETS: [(&str, &str, u32); 2] =
    [("fir", "round_sat_q15", 15), ("iir", "round_sat_q14", 14)];

/// The whole `recant-workloads` library compiled with `-C debuginfo=2`,
/// sliced to `fir::round_sat_q15` and `iir::round_sat_q14`.
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let text = key_gen_ir::ir_dbg2(manifest_dir, tmp_dir);
        let syms: Vec<String> = TARGETS.iter().map(|(m, f, _)| symbol(text, m, f)).collect();
        let refs: Vec<&str> = syms.iter().map(String::as_str).collect();
        key_gen_ir::slice(text, &refs)
    })
}

/// Unique symbol of `recant_workloads::<module>::<func>` in `ir`.
pub fn symbol(ir: &str, module: &str, func: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", module, func)
}

fn unique<'a>(text: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let ls: Vec<&str> = text.lines().filter(|l| pred(l)).collect();
    assert_eq!(ls.len(), 1, "one `{what}` line, found {}", ls.len());
    ls[0]
}

fn lhs_name(line: &str) -> &str {
    line.trim()
        .split_once(" = ")
        .expect("assignment line")
        .0
        .trim()
        .strip_prefix('%')
        .expect("local lhs")
}

fn param_name(def: &str, sym: &str) -> String {
    let inner = def
        .split_once(&format!("@{sym}("))
        .expect("define head")
        .1
        .split_once(')')
        .expect("define close")
        .0;
    inner
        .split_whitespace()
        .last()
        .expect("param name")
        .strip_prefix('%')
        .expect("local param")
        .to_string()
}

fn attr_group(line: &str) -> String {
    line.rsplit(')')
        .next()
        .and_then(|t| t.split_whitespace().find(|w| w.starts_with('#')))
        .expect("attribute group")
        .to_string()
}

fn edit(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

fn edit_module_line(ir: &str, match_line: &str, (from, to): (&str, &str)) -> String {
    let mut hits = 0usize;
    let out: Vec<String> = ir
        .lines()
        .map(|l| {
            if l == match_line {
                hits += 1;
                assert!(l.contains(from), "`{from}` in `{l}`");
                l.replacen(from, to, 1)
            } else {
                l.to_string()
            }
        })
        .collect();
    assert_eq!(
        hits, 1,
        "one matching module line `{match_line}`, got {hits}"
    );
    out.join("\n") + "\n"
}

fn edit_attr(ir: &str, grp: &str, change: (&str, &str)) -> String {
    let head = format!("attributes {grp} = ");
    let line = unique(ir, &head, |l| l.starts_with(&head));
    edit_module_line(ir, line, change)
}

fn drop_line_and_edit(ir: &str, sym: &str, drop: &str, target: &str, replacement: &str) -> String {
    let body = key_gen_ir::body(ir, sym);
    let (mut dropped, mut edited) = (0usize, 0usize);
    let new_body: Vec<String> = body
        .lines()
        .filter_map(|l| {
            if l == drop {
                dropped += 1;
                None
            } else if l == target {
                edited += 1;
                Some(replacement.to_string())
            } else {
                Some(l.to_string())
            }
        })
        .collect();
    assert_eq!((dropped, edited), (1, 1), "drop/edit counts");
    let replaced = ir.replacen(body, &new_body.join("\n"), 1);
    key_gen_ir::slice(&replaced, &[sym])
}

struct Parts {
    module: &'static str,
    func: &'static str,
    sym: String,
    sliced: String,
    def: String,
    param: String,
    add: String,
    add_v: String,
    ashr: String,
    ashr_v: String,
    smax: String,
    smax_v: String,
    smin: String,
    smin_v: String,
    trunc: String,
    trunc_v: String,
    ret: String,
    smax_decl: String,
    smin_decl: String,
    decl_grp: String,
}

impl Parts {
    fn inspect(ir: &str, module: &'static str, func: &'static str) -> Self {
        let sym = symbol(ir, module, func);
        let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
        let body = key_gen_ir::body(&sliced, &sym);
        let def = unique(body, "define", |l| l.starts_with("define ")).to_string();
        let param = param_name(&def, &sym);
        let add = unique(body, "add i64", |l| l.contains(" = add i64 ")).to_string();
        let ashr = unique(body, "ashr i64", |l| l.contains(" = ashr i64 ")).to_string();
        let smax = unique(body, "smax.i64", |l| l.contains("@llvm.smax.i64(")).to_string();
        let smin = unique(body, "smin.i64", |l| l.contains("@llvm.smin.i64(")).to_string();
        let trunc = unique(body, "trunc", |l| l.contains(" = trunc ")).to_string();
        let ret = unique(body, "ret i16", |l| l.trim_start().starts_with("ret i16 ")).to_string();
        let smax_decl = unique(&sliced, "declare smax.i64", |l| {
            l.starts_with("declare ") && l.contains("@llvm.smax.i64(")
        })
        .to_string();
        let smin_decl = unique(&sliced, "declare smin.i64", |l| {
            l.starts_with("declare ") && l.contains("@llvm.smin.i64(")
        })
        .to_string();
        let decl_grp = attr_group(&smax_decl);
        Self {
            module,
            func,
            sym,
            sliced,
            def,
            param,
            add_v: lhs_name(&add).to_string(),
            add,
            ashr_v: lhs_name(&ashr).to_string(),
            ashr,
            smax_v: lhs_name(&smax).to_string(),
            smax,
            smin_v: lhs_name(&smin).to_string(),
            smin,
            trunc_v: lhs_name(&trunc).to_string(),
            trunc,
            ret,
            smax_decl,
            smin_decl,
            decl_grp,
        }
    }

    fn edit(&self, line: &str, change: (&str, &str)) -> String {
        edit(&self.sliced, &self.sym, line, change)
    }

    fn whole(&self, what: &'static str, ir: String, msg: String) -> NearMiss {
        NearMiss {
            what,
            module: self.module,
            func: self.func,
            ir,
            reading: Reading::Whole,
            lifter: msg.clone(),
            checker: msg,
        }
    }

    fn two(&self, what: &'static str, ir: String, lifter: String, checker: String) -> NearMiss {
        NearMiss {
            what,
            module: self.module,
            func: self.func,
            ir,
            reading: Reading::TwoWord,
            lifter,
            checker,
        }
    }

    fn ashr_two(&self, what: &'static str, from: &str, to: &str) -> NearMiss {
        self.two(
            what,
            self.edit(&self.ashr, (from, to)),
            format!("64-bit `ashr` `%{}` outside the two-word form", self.ashr_v),
            format!(
                "64-bit instruction `%{}` outside the two-word form",
                self.ashr_v
            ),
        )
    }

    fn mutant(&self, what: &'static str, ir: String) -> Mutant {
        Mutant {
            what,
            module: self.module,
            func: self.func,
            ir,
        }
    }
}

/// Which reading names a near miss's specific refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Refused directly by `recant_lift::lift` and `recant_smt::llvm_ir::read`.
    Whole,
    /// Refused as `type `i64`` by whole-function entrypoints and by name by
    /// `recant_lift::two64::read` and `recant_smt::llvm_two64::read`.
    TwoWord,
}

/// A real-IR near miss refused by both independent readers.
pub struct NearMiss {
    pub what: &'static str,
    pub module: &'static str,
    pub func: &'static str,
    pub ir: String,
    pub reading: Reading,
    lifter: String,
    checker: String,
}

impl NearMiss {
    pub fn expected(&self, checker: bool) -> &str {
        if checker { &self.checker } else { &self.lifter }
    }
}

/// 24 real-IR near misses built structurally from untouched RV32IM
/// `fir::round_sat_q15` and `iir::round_sat_q14`.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let f = Parts::inspect(ir, "fir", "round_sat_q15");
    let i = Parts::inspect(ir, "iir", "round_sat_q14");
    let trunc_ret_i8 = {
        let m1 = f.edit(&f.trunc, (" to i16", " to i8"));
        edit(&m1, &f.sym, &f.ret, ("ret i16 ", "ret i8 "))
    };
    let ret_i64 = {
        let m1 = i.edit(&i.def, ("noundef i16 @", "noundef i64 @"));
        edit(
            &m1,
            &i.sym,
            &i.ret,
            (&i.ret, &format!("  ret i64 %{}", i.smin_v)),
        )
    };
    let umax_ir = {
        let m1 = edit_module_line(
            &f.sliced,
            &f.smax_decl,
            ("@llvm.smax.i64(", "@llvm.umax.i64("),
        );
        edit(&m1, &f.sym, &f.smax, ("@llvm.smax.i64(", "@llvm.umax.i64("))
    };
    let umin_ir = {
        let m1 = edit_module_line(
            &i.sliced,
            &i.smin_decl,
            ("@llvm.smin.i64(", "@llvm.umin.i64("),
        );
        edit(&m1, &i.sym, &i.smin, ("@llvm.smin.i64(", "@llvm.umin.i64("))
    };
    let smax_i32_arg = f.edit(
        &f.smax,
        (
            &format!("(i64 %{},", f.ashr_v),
            &format!("(i32 %{},", f.ashr_v),
        ),
    );
    vec![
        f.whole(
            "fir: smax.i32 called at i64 width",
            f.edit(&f.smax, ("@llvm.smax.i64(", "@llvm.smax.i32(")),
            format!("@llvm.smax.i32(i64 %{}, i64 -32768)` (intrinsic `llvm.smax`)", f.ashr_v),
        ),
        f.whole(
            "fir: smax.i128 called at i64 width",
            f.edit(&f.smax, ("@llvm.smax.i64(", "@llvm.smax.i128(")),
            format!("@llvm.smax.i128(i64 %{}, i64 -32768)` (intrinsic `llvm.smax`)", f.ashr_v),
        ),
        i.whole(
            "iir: smin.i32 called at i64 width",
            i.edit(&i.smin, ("@llvm.smin.i64(", "@llvm.smin.i32(")),
            format!("@llvm.smin.i32(i64 %{}, i64 32767)` (intrinsic `llvm.smin`)", i.smax_v),
        ),
        f.whole(
            "fir: smax.i64 missing second argument",
            f.edit(&f.smax, (", i64 -32768)", ")")),
            format!("@llvm.smax.i64(i64 %{})` (intrinsic `llvm.smax`)", f.ashr_v),
        ),
        i.whole(
            "iir: smin.i64 extra third argument",
            i.edit(&i.smin, (", i64 32767)", ", i64 32767, i64 0)")),
            ", i64 32767, i64 0)` (intrinsic `llvm.smin`)".into(),
        ),
        f.whole(
            "fir: smax.i64 without tail marker",
            f.edit(&f.smax, ("= tail call i64", "= call i64")),
            format!("= call i64 @llvm.smax.i64(i64 %{}, i64 -32768)` (intrinsic `llvm.smax`)", f.ashr_v),
        ),
        f.whole(
            "fir: smax.i64 with i32 first argument type",
            smax_i32_arg,
            format!("@llvm.smax.i64(i32 %{}, i64 -32768)` (intrinsic `llvm.smax`)", f.ashr_v),
        ),
        f.whole(
            "fir: declare smax.i64 with i32 return type",
            edit_module_line(&f.sliced, &f.smax_decl, ("declare i64 ", "declare i32 ")),
            "the declaration of `@llvm.smax.i64`: a line of no allowed shape: `declare i32 @llvm.smax.i64(i64, i64)".into(),
        ),
        f.whole(
            "fir: declare smax.i64 with i32 parameter",
            edit_module_line(&f.sliced, &f.smax_decl, ("(i64, i64)", "(i32, i64)")),
            "the declaration of `@llvm.smax.i64`: a line of no allowed shape: `declare i64 @llvm.smax.i64(i32, i64)".into(),
        ),
        i.whole(
            "iir: declare smin.i64 with single parameter",
            edit_module_line(&i.sliced, &i.smin_decl, ("(i64, i64)", "(i64)")),
            "the declaration of `@llvm.smin.i64`: a line of no allowed shape: `declare i64 @llvm.smin.i64(i64)".into(),
        ),
        i.whole(
            "iir: declare smin/smax attribute group with alwaysinline",
            edit_attr(&i.sliced, &i.decl_grp, ("{ ", "{ alwaysinline ")),
            format!(
                "the attribute group `{}` of `@llvm.smax.i64`: a line of no allowed shape: `attributes {} = {{ alwaysinline ",
                i.decl_grp, i.decl_grp
            ),
        ),
        f.whole(
            "fir: ashr exact flag refused at gate",
            f.edit(&f.ashr, ("= ashr i64", "= ashr exact i64")),
            format!("ashr exact i64 %{}, 15` (`ashr i64`)", f.add_v),
        ),
        f.ashr_two("fir: ashr i64 by 64 (out of range)", ", 15", ", 64"),
        i.ashr_two("iir: ashr i64 by -1 (negative shift)", ", 14", ", -1"),
        f.ashr_two("fir: ashr i64 by 32 (outside 0..=31|63)", ", 15", ", 32"),
        i.ashr_two("iir: ashr i64 by runtime shift amount", ", 14", &format!(", %{}", i.param)),
        f.two(
            "fir: unsigned umax.i64 outside two-word form",
            umax_ir,
            "type `i64`".into(),
            format!("64-bit instruction `%{}` outside the two-word form", f.smax_v),
        ),
        i.two(
            "iir: unsigned umin.i64 outside two-word form",
            umin_ir,
            "type `i64`".into(),
            format!("64-bit instruction `%{}` outside the two-word form", i.smin_v),
        ),
        f.whole(
            "fir: non-narrowing trunc i64 to i64",
            f.edit(&f.trunc, (" to i16", " to i64")),
            "to i64` (`trunc i64`)".into(),
        ),
        i.whole(
            "iir: unsupported trunc i64 to i24",
            i.edit(&i.trunc, (" to i16", " to i24")),
            "to i24` (`trunc i64`)".into(),
        ),
        f.two(
            "fir: trunc to i8 and ret i8 on i16 signature",
            trunc_ret_i8,
            "the return's width is not the signature's".into(),
            "the return's width is not the signature's".into(),
        ),
        f.two(
            "fir: i64 parameter without noundef",
            f.edit(&f.def, ("(i64 noundef %", "(i64 %")),
            format!("64-bit parameter `i64 %{}` other than `i64 noundef %name`", f.param),
            format!("64-bit parameter `%{}` other than `i64 noundef %{}`", f.param, f.param),
        ),
        i.whole("iir: direct i64 return signature", ret_i64, "(a `i64` result)".into()),
        f.whole(
            "fir: out-of-range i64 literal 2^63 in add",
            f.edit(&f.add, (", 16384", ", 9223372036854775808")),
            format!("add i64 %{}, 9223372036854775808` (`add i64`)", f.param),
        ),
    ]
}

/// A real-IR semantic mutant that lifts cleanly with the original shape,
/// disagrees with native Rust, fails `lift-struct`, and refutes live on Z3.
pub struct Mutant {
    pub what: &'static str,
    pub module: &'static str,
    pub func: &'static str,
    pub ir: String,
}

/// 6 real-IR semantic mutants across `fir::round_sat_q15` and `iir::round_sat_q14`.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let f = Parts::inspect(ir, "fir", "round_sat_q15");
    let i = Parts::inspect(ir, "iir", "round_sat_q14");
    let swap_iir = {
        let m1 = i.edit(&i.smax, ("@llvm.smax.i64(", "@llvm.smin.i64("));
        edit(&m1, &i.sym, &i.smin, ("@llvm.smin.i64(", "@llvm.smax.i64("))
    };
    let drop_smin_fir = drop_line_and_edit(
        &f.sliced,
        &f.sym,
        &f.smin,
        &f.trunc,
        &format!("  %{} = trunc i64 %{} to i16", f.trunc_v, f.smax_v),
    );
    vec![
        f.mutant(
            "fir_round_const_16383",
            f.edit(&f.add, (", 16384", ", 16383")),
        ),
        f.mutant("fir_ashr_14", f.edit(&f.ashr, (", 15", ", 14"))),
        f.mutant(
            "fir_clamp_max_32766",
            f.edit(&f.smin, (", i64 32767)", ", i64 32766)")),
        ),
        f.mutant("fir_drop_smin_clamp", drop_smin_fir),
        i.mutant("iir_round_const_8191", i.edit(&i.add, (", 8192", ", 8191"))),
        i.mutant("iir_swap_smax_smin", swap_iir),
    ]
}
