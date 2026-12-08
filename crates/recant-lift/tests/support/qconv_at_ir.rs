//! Structural-only real RV32IM LLVM IR helpers, near misses, and semantic
//! mutants for untouched production `recant_workloads::qconv::QTensor::at` and
//! `recant_workloads::qconv::Filter::at` (#1458).
//!
//! Zero hardcoded compiler-chosen SSA names or struct field offsets: every
//! symbol, offset, pointer load, length load, and bounds check is discovered
//! structurally so every test behaves identically under `CARGO_INCREMENTAL=0`
//! and `1`. Shared between `recant-lift/tests/lift/qconv_at.rs` and
//! `recant-smt/tests/certs/qconv_at.rs`.

use crate::key_gen_ir;
use std::collections::HashMap;

/// The whole `recant-workloads` library compiled with `-C debuginfo=2`,
/// sliced to `QTensor::at` and `Filter::at`.
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let text = key_gen_ir::ir_dbg2(manifest_dir, tmp_dir);
        let q = qtensor_at(text);
        let f = filter_at(text);
        key_gen_ir::slice(text, &[q.as_str(), f.as_str()])
    })
}

fn find_sym(ir: &str, suffix: &str) -> String {
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains("5qconv") && s.ends_with(suffix))
        .collect();
    assert_eq!(matches.len(), 1, "unique `{suffix}`, found {matches:?}");
    matches[0].to_string()
}

/// Unique symbol of `recant_workloads::qconv::QTensor::at` in `ir`.
pub fn qtensor_at(ir: &str) -> String {
    find_sym(ir, "7QTensor2at")
}

/// Unique symbol of `recant_workloads::qconv::Filter::at` in `ir`.
pub fn filter_at(ir: &str) -> String {
    find_sym(ir, "6Filter2at")
}

/// Structurally discovered layout and SSA names of `QTensor::at` / `Filter::at`.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct AtInfo {
    pub self_param: String,
    pub struct_bytes: u32,
    pub ptr_off: u32,
    pub len_off: u32,
    pub shape_offs: [u32; 3],
    pub len_ssa: String,
    pub ptr_ssa: String,
    pub idx_ssa: String,
}

impl AtInfo {
    /// Caller field-slice declaration string `"<self>@<ptr_off>:<len_off>"`.
    pub fn spec(&self) -> String {
        format!("{}@{}:{}", self.self_param, self.ptr_off, self.len_off)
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

fn first_param_text<'a>(def_line: &'a str, sym: &str) -> &'a str {
    let after = def_line
        .split_once(&format!("@{sym}("))
        .expect("define head")
        .1
        .rsplit_once(')')
        .expect("define close")
        .0;
    let mut depth = 0usize;
    for (i, ch) in after.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => return after[..i].trim(),
            _ => {}
        }
    }
    after.trim()
}

/// Discover `self_param`, struct size, `(ptr_off, len_off)`, and shape field
/// offsets structurally from `@sym`'s IR body (works on `dbg0` and `dbg2`).
pub fn inspect(ir: &str, sym: &str) -> AtInfo {
    let body = key_gen_ir::body(ir, sym);
    let def_line = body.lines().next().expect("define line");
    let first = first_param_text(def_line, sym);
    let self_param = first
        .split_whitespace()
        .last()
        .and_then(|t| t.strip_prefix('%'))
        .expect("self param")
        .trim_matches('"')
        .to_string();
    let struct_bytes: u32 = first
        .split_once("dereferenceable(")
        .and_then(|(_, r)| r.split_once(')'))
        .and_then(|(n, _)| n.parse().ok())
        .expect("dereferenceable bytes");

    let mut gep_off: HashMap<String, u32> = HashMap::from([(self_param.clone(), 0)]);
    let mut load_off: HashMap<String, u32> = HashMap::new();
    let mut ptr_load: Option<(String, u32)> = None;
    let mut bounds: Option<(String, String)> = None;
    let mut muls: Vec<(String, String)> = Vec::new();

    for raw in body.lines().skip(1) {
        let s = strip_tail(raw);
        let Some((lhs, rhs)) = s.split_once(" = ") else {
            continue;
        };
        let Some(name) = lhs.strip_prefix('%').map(|x| x.trim_matches('"')) else {
            continue;
        };
        if rhs.starts_with("getelementptr ") {
            if let Some(src) = ptr_src(rhs)
                && let Some(&base_off) = gep_off.get(src)
                && let Some(k) = rhs
                    .rsplit_once(", i32 ")
                    .and_then(|(_, v)| v.trim().parse::<u32>().ok())
            {
                gep_off.insert(name.to_string(), base_off + k);
            }
        } else if rhs.starts_with("load ptr,") {
            let src = ptr_src(rhs).expect("load ptr src");
            ptr_load = Some((name.to_string(), gep_off[src]));
        } else if rhs.starts_with("load i32,") {
            if let Some(src) = ptr_src(rhs)
                && let Some(&off) = gep_off.get(src)
            {
                load_off.insert(name.to_string(), off);
            }
        } else if let Some(rest) = rhs.strip_prefix("icmp ult i32 ") {
            let (a, b) = rest.split_once(", ").expect("icmp ops");
            bounds = Some((
                a.trim().strip_prefix('%').expect("idx").to_string(),
                b.trim().strip_prefix('%').expect("len").to_string(),
            ));
        } else if let Some(rest) = rhs.strip_prefix("mul i32 ") {
            let (a, b) = rest.split_once(", ").expect("mul ops");
            muls.push((
                a.trim().strip_prefix('%').expect("mul a").to_string(),
                b.trim().strip_prefix('%').expect("mul b").to_string(),
            ));
        }
    }
    let (ptr_ssa, ptr_off) = ptr_load.expect("one load ptr");
    let (idx_ssa, len_ssa) = bounds.expect("one icmp ult");
    let len_off = load_off[&len_ssa];
    assert_eq!(muls.len(), 3, "three index muls in `{sym}`");
    let shape_of = |(a, b): &(String, String)| {
        load_off
            .get(a)
            .or_else(|| load_off.get(b))
            .copied()
            .expect("mul uses loaded shape word")
    };
    AtInfo {
        self_param,
        struct_bytes,
        ptr_off,
        len_off,
        shape_offs: [shape_of(&muls[0]), shape_of(&muls[1]), shape_of(&muls[2])],
        len_ssa,
        ptr_ssa,
        idx_ssa,
    }
}

fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let hits: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(hits.len(), 1, "expected 1 `{what}`, found {}", hits.len());
    hits[0]
}

fn edit(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` not in `{l}`");
        l.replacen(from, to, 1)
    })
}

/// A real-IR near miss refused by both lifter and independent checker.
#[allow(dead_code)]
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub spec: Option<String>,
    pub cap: u32,
    pub lifter: &'static str,
    pub checker: &'static str,
}

fn same(
    what: &'static str,
    ir: String,
    spec: Option<String>,
    cap: u32,
    why: &'static str,
) -> NearMiss {
    NearMiss {
        what,
        ir,
        spec,
        cap,
        lifter: why,
        checker: why,
    }
}

/// 33 real-IR near misses on `QTensor::at` covering every soundness invariant.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = qtensor_at(ir);
    let sl = key_gen_ir::slice(ir, &[sym.as_str()]);
    let body = key_gen_ir::body(&sl, &sym);
    let info = inspect(&sl, &sym);
    let spec = info.spec();
    let ok = || Some(spec.clone());

    let def_l = unique(body, "define", |l| l.starts_with("define "));
    let panic_l = unique(body, "panic", |l| l.contains("panic_bounds_check("));
    let icmp_l = unique(body, "icmp ult", |l| l.contains(" = icmp ult i32 "));
    let br_l = unique(body, "cond br", |l| l.trim_start().starts_with("br i1 "));
    let load_ptr_l = unique(body, "load ptr", |l| l.contains(" = load ptr, "));
    let elem_gep_l = unique(body, "elem gep", |l| {
        l.contains(&format!(", ptr %{}, i32 %{}", info.ptr_ssa, info.idx_ssa))
    });
    let elem_ssa = def_name(strip_tail(elem_gep_l)).expect("elem gep ssa");
    let load_i8_l = unique(body, "load i8", |l| {
        l.contains(&format!(" = load i8, ptr %{elem_ssa},"))
    });
    let i8_ssa = def_name(strip_tail(load_i8_l)).expect("load i8 ssa");
    let ptr_gep_ssa = ptr_src(strip_tail(load_ptr_l)).expect("ptr gep ssa");
    let h_gep_l = unique(body, "h gep", |l| {
        l.contains(&format!(
            ", ptr %{}, i32 {}",
            info.self_param, info.shape_offs[0]
        ))
    });
    let h_gep_ssa = def_name(strip_tail(h_gep_l)).expect("h gep ssa");
    let h_load_l = unique(body, "h load", |l| {
        l.contains(&format!(" = load i32, ptr %{h_gep_ssa},"))
    });
    let h_ssa = def_name(strip_tail(h_load_l)).expect("h load ssa");
    let nn_id = load_ptr_l
        .split_once("!nonnull ")
        .expect("!nonnull")
        .1
        .split([',', ' '])
        .next()
        .expect("nonnull id");
    let bp: Vec<&str> = strip_tail(br_l)
        .strip_prefix("br ")
        .expect("br")
        .split(", ")
        .collect();
    let ok_lbl = bp[1].strip_prefix("label %").expect("ok lbl");
    let pan_lbl = bp[2].strip_prefix("label %").expect("panic lbl");
    let ok_hdr = unique(body, "ok hdr", |l| l.starts_with(&format!("{ok_lbl}:")));
    let pan_hdr = unique(body, "pan hdr", |l| l.starts_with(&format!("{pan_lbl}:")));
    let swap_br = format!("  br {}, {}, {}", bp[0], bp[2], bp[1]);

    const SHAPE: &str = "no allowed shape";
    const STORE: &str = "a `store` in a function with a read-only field slice";
    const PTR_USE: &str = "disallowed use of field-slice pointer";
    const GUARD: &str = "not guarded by unsigned bounds check";
    const UNDECL: &str = "undeclared pointer load (`load ptr`)";
    let rng = "range(i32 0, -2147483648)";

    let mut out: Vec<NearMiss> = [
        ("panic range wrong type", "range(i64 0, -2147483648)"),
        ("panic range empty bounds", "range(i32 0, 0)"),
        ("panic range missing bound", "range(i32 0)"),
        ("panic range non-int bound", "range(i32 0, foo)"),
        ("panic range extra token", "range(i32 0, -2147483648, 1)"),
    ]
    .into_iter()
    .map(|(w, to)| same(w, edit(&sl, &sym, panic_l, (rng, to)), ok(), 16, SHAPE))
    .collect();

    let ins =
        |line: &str, extra: String| key_gen_ir::edit(&sl, &sym, line, |l| format!("{l}\n{extra}"));
    let pre =
        |line: &str, extra: String| key_gen_ir::edit(&sl, &sym, line, |l| format!("{extra}\n{l}"));
    let unguarded = {
        let moved = key_gen_ir::edit(&sl, &sym, br_l, |_| {
            format!(
                "  %ep4 = getelementptr inbounds nuw i8, ptr %{}, i32 {}\n  %ep = load ptr, ptr %ep4, align 4\n  %ee = getelementptr inbounds nuw i8, ptr %ep, i32 %{}\n  %ev = load i8, ptr %ee, align 1\n  ret i8 %ev",
                info.self_param, info.ptr_off, info.idx_ssa
            )
        });
        let cut = moved
            .find(ok_hdr)
            .expect("ok")
            .min(moved.find(pan_hdr).expect("pan"));
        let close = moved[cut..].find("\n}\n").expect("end") + cut;
        format!("{}\n}}\n{}", moved[..cut].trim_end(), &moved[close + 3..])
    };
    let p = &info.ptr_ssa;
    let s = &info.self_param;
    let l_off = info.len_off;
    let p_off = info.ptr_off;

    let prof_on_load_ptr = format!(
        "{}!99999 = !{{!\"branch_weights\", i32 1, i32 2000}}\n",
        edit(
            &sl,
            &sym,
            load_ptr_l,
            ("align 4,", "align 4, !prof !99999,")
        )
    );
    out.extend([
        same("invalid !prof on load ptr", prof_on_load_ptr, ok(), 16, "invalid `!prof` metadata"),
        same("invalid !nonnull on load i32", edit(&sl, &sym, h_load_l, (", !noundef ", &format!(", !nonnull {nn_id}, !noundef "))), ok(), 16, "invalid `!nonnull` metadata"),
        same("non-readonly %self", edit(&sl, &sym, def_l, ("readonly ", "")), ok(), 16, "is not `readonly`"),
        same("store through loaded ptr", pre(load_i8_l, format!("  store i8 0, ptr %{elem_ssa}, align 1")), ok(), 16, STORE),
        same("store into %self struct", pre(load_i8_l, format!("  store i32 0, ptr %{h_gep_ssa}, align 4")), ok(), 16, STORE),
        same("phi ptr using loaded ptr", ins(load_ptr_l, format!("  br label %fjoin\nfjoin:\n  %p_phi = phi ptr [ %{p}, %{ok_lbl} ]")), ok(), 16, PTR_USE),
        same("icmp ptr on loaded ptr", ins(load_ptr_l, format!("  %p_cmp = icmp eq ptr %{p}, %{p}")), ok(), 16, PTR_USE),
        same("loaded ptr passed to call", ins(load_ptr_l, format!("  call void @llvm.lifetime.end.p0(ptr nonnull %{p})")), ok(), 16, PTR_USE),
        same("ptrtoint on loaded ptr", ins(load_ptr_l, format!("  %p_int = ptrtoint ptr %{p} to i32")), ok(), 16, SHAPE),
        same("duplicate load ptr", ins(load_ptr_l, format!("  %p_dup = load ptr, ptr %{ptr_gep_ssa}, align 4")), ok(), 16, "duplicate `load ptr`"),
        same("non-1-byte load i16", key_gen_ir::edit(&sl, &sym, load_i8_l, |_| format!("  %w16 = load i16, ptr %{elem_ssa}, align 2\n  %{i8_ssa} = trunc i16 %w16 to i8")), ok(), 16, "non-1-byte load (`load i16`)"),
        same("non-1-byte load i32", key_gen_ir::edit(&sl, &sym, load_i8_l, |_| format!("  %w32 = load i32, ptr %{elem_ssa}, align 4\n  %{i8_ssa} = trunc i32 %w32 to i8")), ok(), 16, "non-1-byte load (`load i32`)"),
        same("over-aligned byte load (align 2)", edit(&sl, &sym, load_i8_l, ("align 1", "align 2")), ok(), 16, "over-aligned byte load"),
        same("runtime gep on %self struct", ins(h_load_l, format!("  %self_dyn = getelementptr inbounds nuw i8, ptr %{s}, i32 %{h_ssa}")), ok(), 16, "run-time `getelementptr`"),
        same("non-1-byte gep [2 x i8]", edit(&sl, &sym, elem_gep_l, ("inbounds nuw i8,", "inbounds nuw [2 x i8],")), ok(), 16, "non-1-byte `getelementptr` (`[2 x i8]`)"),
        same("wrong bounds-guard length reg", edit(&sl, &sym, icmp_l, (&format!(", %{}", info.len_ssa), &format!(", %{h_ssa}"))), ok(), 16, GUARD),
        same("wrong bounds-guard pred (ule)", edit(&sl, &sym, icmp_l, ("icmp ult i32", "icmp ule i32")), ok(), 16, GUARD),
        same("wrong bounds-guard pred (slt)", edit(&sl, &sym, icmp_l, ("icmp ult i32", "icmp slt i32")), ok(), 16, GUARD),
        same("swapped panic/ok branch", key_gen_ir::edit(&sl, &sym, br_l, |_| swap_br.clone()), ok(), 16, GUARD),
        same("int load overlaps ptr slot P", ins(load_ptr_l, format!("  %pk = load i32, ptr %{ptr_gep_ssa}, align 4")), ok(), 16, "overlaps field-slice pointer slot"),
        same("undeclared load ptr", sl.clone(), None, 0, UNDECL),
        same("wrong declared P offset", sl.clone(), Some(format!("{s}@0:{l_off}")), 16, UNDECL),
        same("wrong declared L offset", sl.clone(), Some(format!("{s}@{p_off}:{}", info.shape_offs[0])), 16, GUARD),
        same("overlapping P and L", sl.clone(), Some(format!("{s}@{p_off}:{p_off}")), 16, "overlapping field-slice pointer offset"),
        same("out-of-range P offset", sl.clone(), Some(format!("{s}@{}:{l_off}", info.struct_bytes)), 16, "misaligned or out of range"),
        same("zero field-slice capacity", sl.clone(), ok(), 0, "field-slice capacity 0"),
        same("malformed field-slice spec", sl.clone(), Some(format!("{s}@{p_off}")), 16, "malformed field-slice option"),
        same("unguarded entry load", unguarded, ok(), 16, GUARD),
    ]);
    out
}

/// A real-IR semantic mutant that lifts cleanly with the exact same signature
/// and memory layout, disagrees with native Rust, fails `lift-struct`, and
/// refutes live on Z3 (`lift` and `lift-sim`).
#[allow(dead_code)]
pub struct Mutant {
    pub what: &'static str,
    pub sym: String,
    pub spec: String,
    pub ir: String,
    pub is_filter: bool,
}

/// 6 real-IR semantic mutants (5 on `QTensor::at`, 1 on `Filter::at`).
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let qsym = qtensor_at(ir);
    let qir = key_gen_ir::slice(ir, &[qsym.as_str()]);
    let qbody = key_gen_ir::body(&qir, &qsym);
    let qinfo = inspect(&qir, &qsym);
    let qspec = qinfo.spec();
    let muls: Vec<&str> = qbody
        .lines()
        .filter(|l| l.contains(" = mul i32 "))
        .collect();
    let adds: Vec<&str> = qbody
        .lines()
        .filter(|l| l.contains(" = add i32 "))
        .collect();
    assert_eq!((muls.len(), adds.len()), (3, 3));

    let h_gep = unique(qbody, "h gep", |l| {
        l.contains(&format!(
            ", ptr %{}, i32 {}",
            qinfo.self_param, qinfo.shape_offs[0]
        ))
    });
    let w_gep = unique(qbody, "w gep", |l| {
        l.contains(&format!(
            ", ptr %{}, i32 {}",
            qinfo.self_param, qinfo.shape_offs[1]
        ))
    });
    let (ho, wo) = (
        format!("i32 {}", qinfo.shape_offs[0]),
        format!("i32 {}", qinfo.shape_offs[1]),
    );
    let s1 = edit(&qir, &qsym, h_gep, (&ho, "i32 9999"));
    let s2 = edit(&s1, &qsym, w_gep, (&wo, &ho));
    let swapped_hw = edit(
        &s2,
        &qsym,
        &h_gep.replacen(&ho, "i32 9999", 1),
        ("i32 9999", &wo),
    );

    let fsym = filter_at(ir);
    let fir = key_gen_ir::slice(ir, &[fsym.as_str()]);
    let fbody = key_gen_ir::body(&fir, &fsym);
    let finfo = inspect(&fir, &fsym);
    let fmuls: Vec<&str> = fbody
        .lines()
        .filter(|l| l.contains(" = mul i32 "))
        .collect();
    assert_eq!(fmuls.len(), 3);

    vec![
        Mutant {
            what: "qtensor_at: mul->add on b * h",
            sym: qsym.clone(),
            spec: qspec.clone(),
            ir: edit(&qir, &qsym, muls[0], (" = mul i32 ", " = add i32 ")),
            is_filter: false,
        },
        Mutant {
            what: "qtensor_at: add->sub on + y",
            sym: qsym.clone(),
            spec: qspec.clone(),
            ir: edit(&qir, &qsym, adds[0], (" = add i32 ", " = sub i32 ")),
            is_filter: false,
        },
        Mutant {
            what: "qtensor_at: mul->add on * w",
            sym: qsym.clone(),
            spec: qspec.clone(),
            ir: edit(&qir, &qsym, muls[1], (" = mul i32 ", " = add i32 ")),
            is_filter: false,
        },
        Mutant {
            what: "qtensor_at: add->xor on + c",
            sym: qsym.clone(),
            spec: qspec.clone(),
            ir: edit(&qir, &qsym, adds[2], (" = add i32 ", " = xor i32 ")),
            is_filter: false,
        },
        Mutant {
            what: "qtensor_at: swapped h and w shape field offsets",
            sym: qsym,
            spec: qspec,
            ir: swapped_hw,
            is_filter: false,
        },
        Mutant {
            what: "filter_at: mul->add on o * kh",
            sym: fsym.clone(),
            spec: finfo.spec(),
            ir: edit(&fir, &fsym, fmuls[0], (" = mul i32 ", " = add i32 ")),
            is_filter: true,
        },
    ]
}
