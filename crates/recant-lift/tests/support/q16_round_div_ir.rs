//! Production `recant_workloads::q16::round_div` (#1730) on RV32IM LLVM IR from
//! the whole `recant-workloads` library (`debuginfo=0` and `debuginfo=2`) and
//! from `q16.rs` alone (`debuginfo=0` and `debuginfo=2`), its structural line
//! locator, and its semantic IR mutants. Every edit finds its line by shape
//! (zero hardcoded SSA names), so tests work identically under
//! `CARGO_INCREMENTAL=0` and `1`. Shared between `recant-lift` and `recant-smt`.

use crate::key_gen_ir;
use crate::q16_div_ir;

/// Whole `recant-workloads` at `debuginfo=0` (RV32IM).
#[allow(dead_code)]
pub fn whole_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    key_gen_ir::ir(manifest_dir, tmp_dir)
}

/// Whole `recant-workloads` at `debuginfo=2` (RV32IM), sliced to `q16::round_div`.
#[allow(dead_code)]
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let raw = key_gen_ir::ir_dbg2(manifest_dir, tmp_dir);
        let sym = round_div(raw);
        key_gen_ir::slice(raw, &[sym.as_str()])
    })
}

/// `q16.rs` alone at `debuginfo=0` (RV32IM).
#[allow(dead_code)]
pub fn standalone_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    q16_div_ir::standalone_dbg0(manifest_dir, tmp_dir)
}

/// `q16.rs` alone at `debuginfo=2` (RV32IM).
#[allow(dead_code)]
pub fn standalone_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    q16_div_ir::standalone_dbg2(manifest_dir, tmp_dir)
}

/// `q16::round_div`'s symbol in `ir`.
pub fn round_div(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "q16", "round_div")
}

/// The one line of `body` that `pred` takes.
pub(crate) fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let ls: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(ls.len(), 1, "one `{what}` line, found {}", ls.len());
    ls[0]
}

/// Defined SSA name (`%name`) on an assignment line.
pub(crate) fn def(line: &str) -> &str {
    line.trim_start().split_once(" = ").expect("a definition").0
}

/// `ir` with line `line` of `sym` changed from `from` to `to`, sliced to `sym`.
pub(crate) fn edit(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

/// `ir` with two lines of `sym` changed, sliced to `sym`.
#[allow(dead_code)]
pub(crate) fn edit2(
    ir: &str,
    sym: &str,
    a: (&str, (&str, &str)),
    b: (&str, (&str, &str)),
) -> String {
    let one = key_gen_ir::edit_whole(ir, sym, a.0, |l| {
        assert!(l.contains(a.1.0), "`{}` in `{l}`", a.1.0);
        l.replacen(a.1.0, a.1.1, 1)
    });
    let two = key_gen_ir::edit_whole(&one, sym, b.0, |l| {
        assert!(l.contains(b.1.0), "`{}` in `{l}`", b.1.0);
        l.replacen(b.1.0, b.1.1, 1)
    });
    key_gen_ir::slice(&two, &[sym])
}

/// Structural lines of `q16::round_div`.
#[allow(dead_code)]
pub struct RoundDivLines<'a> {
    pub head: &'a str,
    pub slot: String,
    pub n_param: String,
    pub d_param: String,
    pub eq0: &'a str,
    pub dbz_gep: &'a str,
    pub dbz_store: &'a str,
    pub d_neg: &'a str,
    pub tag_phi: &'a str,
    pub tag_store: &'a str,
    pub n_min: &'a str,
    pub neg_n: &'a str,
    pub sel_n: &'a str,
    pub d_min: &'a str,
    pub neg_d: &'a str,
    pub sel_d: &'a str,
    pub sel_d2: &'a str,
    pub ovf_gep: &'a str,
    pub ovf_store: &'a str,
    pub freeze_n: &'a str,
    pub freeze_d: &'a str,
    pub sdiv: &'a str,
    pub mul: &'a str,
    pub rem_sub: &'a str,
    pub rem_lt0: &'a str,
    pub rem_ashr: &'a str,
    pub q_euclid: &'a str,
    pub abs_call: &'a str,
    pub rem_add: &'a str,
    pub rem_phi: &'a str,
    pub d_minus_r: &'a str,
    pub round_sge: &'a str,
    pub round_zext: &'a str,
    pub round_add: &'a str,
    pub ok_gep: &'a str,
    pub ok_store: &'a str,
}

/// Locate every structural line of `q16::round_div` by instruction shape.
pub fn round_div_lines(body: &str) -> RoundDivLines<'_> {
    let head = unique(body, "define", |l| l.starts_with("define "));
    let after_open = head.split_once('(').expect("define (").1;
    let params_str = after_open.rsplit_once(')').expect("define )").0;
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, ch) in params_str.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(params_str[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(params_str[start..].trim());
    let name_of = |p: &str| p.split_whitespace().last().expect("param name").to_string();
    let slot = name_of(parts.iter().find(|p| p.contains("sret(")).expect("sret"));
    let i128s: Vec<String> = parts
        .iter()
        .filter(|p| p.starts_with("i128 "))
        .map(|p| name_of(p))
        .collect();
    assert_eq!(i128s.len(), 2, "two i128 params");
    let (n_param, d_param) = (i128s[0].clone(), i128s[1].clone());

    let eq0 = unique(body, "d == 0", |l| {
        l.contains(&format!(" = icmp eq i128 {d_param}, 0"))
    });
    let d_neg = unique(body, "d < 0", |l| {
        l.contains(&format!(" = icmp slt i128 {d_param}, 0"))
    });
    let dbz_store = unique(body, "Err(DivisionByZero) store", |l| {
        l.trim_start().starts_with("store i8 1, ptr %")
    });
    let dbz_ptr = dbz_store
        .split("ptr ")
        .nth(1)
        .and_then(|r| r.split_once(','))
        .expect("dbz ptr")
        .0;
    let dbz_gep = unique(body, "Err(DivisionByZero) gep", |l| {
        l.trim_start().starts_with(&format!("{dbz_ptr} = "))
    });
    let ovf_store = unique(body, "Err(Overflow) store", |l| {
        l.trim_start().starts_with("store i8 0, ptr %")
    });
    let ovf_ptr = ovf_store
        .split("ptr ")
        .nth(1)
        .and_then(|r| r.split_once(','))
        .expect("ovf ptr")
        .0;
    let ovf_gep = unique(body, "Err(Overflow) gep", |l| {
        l.trim_start().starts_with(&format!("{ovf_ptr} = "))
    });
    let tag_phi = unique(body, "tag phi", |l| l.contains(" = phi i8 "));
    let tag_def = def(tag_phi);
    let tag_store = unique(body, "tag store", |l| {
        l.trim_start()
            .starts_with(&format!("store i8 {tag_def}, ptr {slot},"))
    });
    let min_str = "-170141183460469231731687303715884105728";
    let n_min = unique(body, "n == MIN", |l| {
        l.contains(&format!(" = icmp eq i128 {n_param}, {min_str}"))
    });
    let neg_n = unique(body, "0 - n", |l| {
        l.contains(&format!(" = sub nsw i128 0, {n_param}"))
    });
    let neg_n_def = def(neg_n);
    let sel_n = unique(body, "select undef, -n", |l| {
        l.contains(" = select i1 ") && l.contains(&format!(", i128 undef, i128 {neg_n_def}"))
    });
    let d_min = unique(body, "d == MIN", |l| {
        l.contains(&format!(" = icmp eq i128 {d_param}, {min_str}"))
    });
    let neg_d = unique(body, "0 - d", |l| {
        l.contains(&format!(" = sub nsw i128 0, {d_param}"))
    });
    let neg_d_def = def(neg_d);
    let sel_d = unique(body, "select undef, -d", |l| {
        l.contains(" = select i1 ") && l.contains(&format!(", i128 undef, i128 {neg_d_def}"))
    });
    let sel_d2 = unique(body, "bb7 select undef, d2", |l| {
        l.contains(" = select i1 ") && l.contains(", i128 undef, i128 ") && l != sel_n && l != sel_d
    });
    let sel_d2_def = def(sel_d2);
    let sdiv = unique(body, "sdiv i128", |l| l.contains(" = sdiv i128 "));
    let (fn_def, fd_def) = sdiv
        .split_once(" = sdiv i128 ")
        .expect("sdiv")
        .1
        .split_once(", ")
        .expect("sdiv ops");
    let freeze_n = unique(body, "freeze n", |l| {
        l.trim_start()
            .starts_with(&format!("{fn_def} = freeze i128 "))
    });
    let freeze_d = unique(body, "freeze d", |l| {
        l.trim_start()
            .starts_with(&format!("{fd_def} = freeze i128 "))
    });
    let sdiv_def = def(sdiv);
    let mul = unique(body, "mul i128", |l| {
        l.contains(&format!(" = mul i128 {sdiv_def}, {fd_def}"))
    });
    let mul_def = def(mul);
    let rem_sub = unique(body, "rem sub", |l| {
        l.contains(&format!(" = sub i128 {fn_def}, {mul_def}"))
    });
    let rem_sub_def = def(rem_sub);
    let rem_lt0 = unique(body, "rem < 0", |l| {
        l.contains(&format!(" = icmp slt i128 {rem_sub_def}, 0"))
    });
    let rem_ashr = unique(body, "rem ashr 127", |l| {
        l.contains(&format!(" = ashr i128 {rem_sub_def}, 127"))
    });
    let rem_ashr_def = def(rem_ashr);
    let q_euclid = unique(body, "euclid q add", |l| {
        l.contains(&format!(" = add i128 {sdiv_def}, {rem_ashr_def}"))
    });
    let q_euclid_def = def(q_euclid);
    let abs_call = unique(body, "llvm.abs.i128", |l| {
        l.contains(&format!(
            " = tail call i128 @llvm.abs.i128(i128 {sel_d2_def}, i1 false)"
        ))
    });
    let abs_def = def(abs_call);
    let rem_add = unique(body, "rem + abs", |l| {
        l.contains(&format!(" = add i128 {rem_sub_def}, {abs_def}"))
    });
    let rem_add_def = def(rem_add);
    let rem_phi = unique(body, "rem phi", |l| {
        l.contains(" = phi i128 ") && l.contains(rem_add_def)
    });
    let rem_phi_def = def(rem_phi);
    let d_minus_r = unique(body, "d - r", |l| {
        l.contains(&format!(" = sub i128 {sel_d2_def}, {rem_phi_def}"))
    });
    let d_minus_r_def = def(d_minus_r);
    let round_sge = unique(body, "rounding sge", |l| {
        l.contains(&format!(" = icmp sge i128 {rem_phi_def}, {d_minus_r_def}"))
    });
    let round_sge_def = def(round_sge);
    let round_zext = unique(body, "zext i1 to i128", |l| {
        l.contains(&format!(" = zext i1 {round_sge_def} to i128"))
    });
    let round_zext_def = def(round_zext);
    let round_add = unique(body, "round add", |l| {
        l.contains(&format!(" = add i128 {q_euclid_def}, {round_zext_def}"))
    });
    let round_add_def = def(round_add);
    let ok_store = unique(body, "Ok store i128", |l| {
        l.trim_start()
            .starts_with(&format!("store i128 {round_add_def}, ptr %"))
    });
    let ok_ptr = ok_store
        .split("ptr ")
        .nth(1)
        .and_then(|r| r.split_once(','))
        .expect("ok ptr")
        .0;
    let ok_gep = unique(body, "Ok gep +8", |l| {
        l.trim_start().starts_with(&format!("{ok_ptr} = "))
    });
    RoundDivLines {
        head,
        slot,
        n_param,
        d_param,
        eq0,
        dbz_gep,
        dbz_store,
        d_neg,
        tag_phi,
        tag_store,
        n_min,
        neg_n,
        sel_n,
        d_min,
        neg_d,
        sel_d,
        sel_d2,
        ovf_gep,
        ovf_store,
        freeze_n,
        freeze_d,
        sdiv,
        mul,
        rem_sub,
        rem_lt0,
        rem_ashr,
        q_euclid,
        abs_call,
        rem_add,
        rem_phi,
        d_minus_r,
        round_sge,
        round_zext,
        round_add,
        ok_gep,
        ok_store,
    }
}

/// A real semantic IR mutant of `q16::round_div` (lifts cleanly in both readers,
/// disagrees with native, refused by `lift-struct`, refuted by Z3).
pub struct Mutant {
    pub what: &'static str,
    pub ir: String,
    pub sym: String,
}

/// 7 semantic IR mutants of `q16::round_div`.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let s = round_div(ir);
    let body = key_gen_ir::body(ir, &s);
    let q = round_div_lines(body);
    let m = |what, edited: String| Mutant {
        what,
        ir: edited,
        sym: s.clone(),
    };
    let rem_phi_def = def(q.rem_phi);
    let d_minus_r_def = def(q.d_minus_r);
    vec![
        m(
            "Err(DivisionByZero) writes Err(Overflow)",
            edit(ir, &s, q.dbz_store, ("store i8 1,", "store i8 0,")),
        ),
        m(
            "Err(Overflow) writes Err(DivisionByZero)",
            edit(ir, &s, q.ovf_store, ("store i8 0,", "store i8 1,")),
        ),
        m(
            "half-up tie operands swapped (d - r >= r instead of r >= d - r)",
            edit(
                ir,
                &s,
                q.round_sge,
                (
                    &format!("icmp sge i128 {rem_phi_def}, {d_minus_r_def}"),
                    &format!("icmp sge i128 {d_minus_r_def}, {rem_phi_def}"),
                ),
            ),
        ),
        m(
            "euclidean quotient adjust subtracts lobit instead of adding",
            edit(ir, &s, q.q_euclid, (" = add i128 ", " = sub i128 ")),
        ),
        m(
            "euclidean remainder correction subtracts abs(d) instead of adding",
            edit(ir, &s, q.rem_add, (" = add i128 ", " = sub i128 ")),
        ),
        m(
            "rounding carry subtracted instead of added",
            edit(ir, &s, q.round_add, (" = add i128 ", " = sub i128 ")),
        ),
        m(
            "d == 0 guard checks d == 1 instead",
            edit(ir, &s, q.eq0, (", 0", ", 1")),
        ),
    ]
}
