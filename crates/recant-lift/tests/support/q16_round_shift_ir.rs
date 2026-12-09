use crate::key_gen_ir;
use std::path::Path;
use std::process::Command;

fn build_inc_workloads_ir(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("workloads-rs-inc-dbg{debuginfo}");
    let dbg_flag = format!("debuginfo={debuginfo}");
    let opt_flags: Vec<&str> = recant_lift::llvm::RUSTC_FLAGS
        .iter()
        .copied()
        .filter(|f| !["--edition", "2024"].contains(f))
        .collect();
    let mut keys: Vec<&[u8]> = vec![
        recant_lift::llvm::RUSTC_TARGET.as_bytes(),
        dbg_flag.as_bytes(),
        b"inc=1",
    ];
    for f in &opt_flags {
        keys.push(f.as_bytes());
    }
    let text = crate::ir::cached_build(&tag, &keys, || {
        let dir = Path::new(tmp_dir).join(format!("{tag}-{}", std::process::id()));
        let out = dir.join(format!("{tag}.ll"));
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let status = Command::new(cargo)
            .current_dir(Path::new(manifest_dir).join("../.."))
            .env("RUSTC_WRAPPER", "")
            .env("RUSTC_WORKSPACE_WRAPPER", "")
            .env("CARGO_INCREMENTAL", "1")
            .env_remove("CARGO_PROFILE_DEV_DEBUG")
            .args(["rustc", "--locked", "--quiet", "-p", "recant-workloads"])
            .args(["--lib", "--no-default-features", "--target"])
            .arg(recant_lift::llvm::RUSTC_TARGET)
            .arg("--target-dir")
            .arg(dir.join("target"))
            .arg("--")
            .arg(format!("--emit=llvm-ir={}", out.display()))
            .args(&opt_flags)
            .args(["-C", &dbg_flag])
            .status()
            .expect("cargo runs");
        assert!(
            status.success(),
            "cargo rustc --emit=llvm-ir ({tag}) failed"
        );
        let ir = std::fs::read_to_string(&out).expect("read IR");
        let _ = std::fs::remove_dir_all(&dir);
        ir
    });
    let sym = symbol(&text);
    key_gen_ir::slice(&text, &[sym.as_str()])
}

pub fn whole_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_inc_workloads_ir(manifest_dir, tmp_dir, 0))
}

pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_inc_workloads_ir(manifest_dir, tmp_dir, 2))
}

pub fn try_symbol(ir: &str) -> Option<String> {
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains("3q16") && s.ends_with("11round_shift"))
        .collect();
    (matches.len() == 1).then(|| matches[0].to_string())
}

pub fn symbol(ir: &str) -> String {
    try_symbol(ir).expect("unique recant_workloads::q16::round_shift symbol")
}

fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let ls: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(ls.len(), 1, "one `{what}` line, found {}", ls.len());
    ls[0]
}

fn def(line: &str) -> &str {
    line.trim_start().split_once(" = ").expect("a definition").0
}

fn edit(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

fn edit2(ir: &str, sym: &str, a: (&str, (&str, &str)), b: (&str, (&str, &str))) -> String {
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

#[allow(dead_code)]
pub struct RoundShiftLines<'a> {
    pub head: &'a str,
    pub v_param: String,
    pub s_param: String,
    pub eq0: &'a str,
    pub and_s: &'a str,
    pub zext_s: &'a str,
    pub ashr: &'a str,
    pub add_127: &'a str,
    pub and_s1: &'a str,
    pub zext_s1: &'a str,
    pub lshr: &'a str,
    pub and_1: &'a str,
    pub add_round: &'a str,
    pub phi: &'a str,
}

pub fn lines(body: &str) -> RoundShiftLines<'_> {
    let head = unique(body, "define", |l| l.starts_with("define "));
    let after_open = head.split_once('(').expect("define (").1;
    let params_str = after_open.rsplit_once(')').expect("define )").0;
    let mut v_param = None;
    let mut s_param = None;
    let mut depth = 0i32;
    let mut start = 0;
    let mut parts = Vec::new();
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
    for p in parts {
        let name = p.split_whitespace().last().expect("param name").to_string();
        if p.starts_with("i128 ") {
            v_param = Some(name);
        } else if p.starts_with("i32 ") {
            s_param = Some(name);
        }
    }
    let v_param = v_param.expect("i128 param");
    let s_param = s_param.expect("i32 param");
    let eq0 = unique(body, "icmp eq s, 0", |l| {
        l.contains(&format!(" = icmp eq i32 {s_param}, 0"))
    });
    let and_s = unique(body, "and i32 s, 127", |l| {
        l.contains(&format!(" = and i32 {s_param}, 127"))
    });
    let and_s_def = def(and_s).to_string();
    let zext_s = unique(body, "zext s to i128", |l| {
        l.contains(&format!(" = zext nneg i32 {and_s_def} to i128"))
    });
    let ashr = unique(body, "ashr i128", |l| l.contains(" = ashr i128 "));
    let add_127 = unique(body, "add i32 s, 127", |l| {
        l.contains(&format!(" = add i32 {s_param}, 127"))
    });
    let add_127_def = def(add_127).to_string();
    let and_s1 = unique(body, "and i32 s-1, 127", |l| {
        l.contains(&format!(" = and i32 {add_127_def}, 127"))
    });
    let and_s1_def = def(and_s1).to_string();
    let zext_s1 = unique(body, "zext s-1 to i128", |l| {
        l.contains(&format!(" = zext nneg i32 {and_s1_def} to i128"))
    });
    let lshr = unique(body, "lshr i128", |l| l.contains(" = lshr i128 "));
    let and_1 = unique(body, "and i128 1", |l| {
        l.contains(" = and i128 ") && l.contains(", 1")
    });
    let add_round = unique(body, "add i128", |l| l.contains(" = add i128 "));
    let phi = unique(body, "phi i128", |l| l.contains(" = phi i128 "));
    RoundShiftLines {
        head,
        v_param,
        s_param,
        eq0,
        and_s,
        zext_s,
        ashr,
        add_127,
        and_s1,
        zext_s1,
        lshr,
        and_1,
        add_round,
        phi,
    }
}

#[allow(dead_code)]
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub read: String,
    pub lifter: String,
    pub checker: String,
    pub lowered: bool,
}

pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let s = symbol(ir);
    let body = key_gen_ir::body(ir, &s);
    let q = lines(body);
    let eq0_def = def(q.eq0);
    let and_s_def = def(q.and_s);
    let zext_s_def = def(q.zext_s);
    let zext_s1_def = def(q.zext_s1);
    let ashr_def = def(q.ashr);
    let v = q.v_param.as_str();
    let nm = |what, ir: String, names: &str| NearMiss {
        what,
        ir,
        read: s.clone(),
        lifter: names.to_string(),
        checker: names.to_string(),
        lowered: false,
    };
    let split_nm = |what, ir: String, lifter: &str, checker: &str| NearMiss {
        what,
        ir,
        read: s.clone(),
        lifter: lifter.to_string(),
        checker: checker.to_string(),
        lowered: false,
    };
    let ed = |line: &str, from: &str, to: &str| edit(ir, &s, line, (from, to));
    let low = |what, ir: String, names: &str| NearMiss {
        lowered: true,
        ..nm(what, ir, names)
    };
    let swapped_zext_ashr = {
        let block = format!("{}\n{}", q.zext_s, q.ashr);
        let rev = format!("{}\n{}", q.ashr, q.zext_s);
        assert!(body.contains(&block), "zext immediately before ashr");
        key_gen_ir::slice(&ir.replacen(&block, &rev, 1), &[s.as_str()])
    };
    let zext_i64_ir = ed(
        q.zext_s,
        q.zext_s,
        &format!("  %z64 = zext i32 {and_s_def} to i64\n  {zext_s_def} = zext i64 %z64 to i128"),
    );
    let arith_shift_ir = ed(
        q.lshr,
        q.lshr,
        &format!(
            "  %sh_add = add i128 {zext_s1_def}, 1\n{}",
            q.lshr.replacen(&format!(", {zext_s1_def}"), ", %sh_add", 1)
        ),
    );
    let zext_s_rhs = format!("zext nneg i32 {and_s_def} to i128");
    let zext_i1_rhs = format!("zext i1 {eq0_def} to i128");
    let lshr_from = format!("lshr i128 {v}, {zext_s1_def}");
    let lshr_to = format!("lshr i128 {ashr_def}, {v}");
    let c_zs = format!(", {zext_s_def}");
    let c_zs1 = format!(", {zext_s1_def}");
    let c_v = format!(", {v}");
    let phi_v = format!("[ {v},");
    let sret16 = "sret([16 x i8]) align 8 captures(none) dereferenceable(16)";
    let sret8 = "sret([8 x i8]) align 8 captures(none) dereferenceable(8)";
    let no_z32 = "no `zext i32` value";
    vec![
        low(
            "ashr i128 by sext i32 local",
            ed(q.zext_s, "zext nneg i32", "sext i32"),
            no_z32,
        ),
        low(
            "lshr i128 by sext i32 local",
            ed(q.zext_s1, "zext nneg i32", "sext i32"),
            no_z32,
        ),
        low(
            "ashr i128 by zext i1 local",
            ed(q.zext_s, &zext_s_rhs, &zext_i1_rhs),
            no_z32,
        ),
        low("ashr i128 by zext i64 local", zext_i64_ir, no_z32),
        low(
            "lshr i128 by non-zext i128 param %v",
            ed(q.lshr, &lshr_from, &lshr_to),
            no_z32,
        ),
        low(
            "lshr i128 by arithmetic result local",
            arith_shift_ir,
            no_z32,
        ),
        low(
            "zext i32 defined after ashr i128 use",
            swapped_zext_ashr,
            no_z32,
        ),
        nm(
            "self-shift ashr i128 %v, %v",
            ed(q.ashr, &c_zs, &c_v),
            "`ashr i128`",
        ),
        nm(
            "self-shift lshr i128 %v, %v",
            ed(q.lshr, &c_zs1, &c_v),
            "`lshr i128`",
        ),
        nm(
            "variable shl i128 %v, %2",
            ed(q.ashr, "ashr i128", "shl i128"),
            "`shl i128`",
        ),
        nm(
            "ashr exact i128 %v, %2",
            ed(q.ashr, "ashr i128", "ashr exact i128"),
            "`ashr i128`",
        ),
        nm(
            "lshr exact i128 %v, %4",
            ed(q.lshr, "lshr i128", "lshr exact i128"),
            "`lshr i128`",
        ),
        nm(
            "ashr i128 by out-of-range constant 128",
            ed(q.ashr, &c_zs, ", 128"),
            "`ashr i128`",
        ),
        nm(
            "lshr i128 by out-of-range constant 128",
            ed(q.lshr, &c_zs1, ", 128"),
            "`lshr i128`",
        ),
        nm(
            "ashr i128 by negative constant -1",
            ed(q.ashr, &c_zs, ", -1"),
            "`ashr i128`",
        ),
        nm(
            "lshr i128 by negative constant -1",
            ed(q.lshr, &c_zs1, ", -1"),
            "`lshr i128`",
        ),
        nm(
            "phi i128 with undef",
            ed(q.phi, &phi_v, "[ undef,"),
            "`phi i128`",
        ),
        nm(
            "phi i128 with poison",
            ed(q.phi, &phi_v, "[ poison,"),
            "`phi i128`",
        ),
        split_nm(
            "initializes((0, 17)) past 16-byte sret",
            ed(q.head, "initializes((0, 16))", "initializes((0, 17))"),
            "type `i128`",
            "invalid `initializes((0, 17))` for 16 bytes",
        ),
        split_nm(
            "inverted initializes((8, 0)) on 16-byte sret",
            ed(q.head, "initializes((0, 16))", "initializes((8, 0))"),
            "type `i128`",
            "invalid `initializes((8, 0))` for 16 bytes",
        ),
        split_nm(
            "undersized sret([8 x i8]) with initializes((0, 16))",
            ed(q.head, sret16, sret8),
            "type `i128`",
            "invalid `initializes((0, 16))` for 8 bytes",
        ),
        nm(
            "undersized sret([8 x i8]) with initializes((0, 8)) on 16-byte store",
            ed(
                q.head,
                &format!("{sret16} initializes((0, 16))"),
                &format!("{sret8} initializes((0, 8))"),
            ),
            "i128",
        ),
    ]
}

pub struct Mutant {
    pub what: &'static str,
    pub sym: String,
    pub ir: String,
}

pub fn mutants(ir: &str) -> Vec<Mutant> {
    let s = symbol(ir);
    let q = lines(key_gen_ir::body(ir, &s));
    let m = |what, ir| Mutant {
        what,
        sym: s.clone(),
        ir,
    };
    vec![
        m(
            "ashr -> lshr on main shift",
            edit(ir, &s, q.ashr, ("ashr i128", "lshr i128")),
        ),
        m(
            "and 127 -> 63 on ashr shift count",
            edit(ir, &s, q.and_s, (", 127", ", 63")),
        ),
        m(
            "and 127 -> 63 on lshr shift count",
            edit(ir, &s, q.and_s1, (", 127", ", 63")),
        ),
        m(
            "add 127 -> 126 on s - 1",
            edit(ir, &s, q.add_127, (", 127", ", 126")),
        ),
        m(
            "and 1 -> 3 on round bit",
            edit(ir, &s, q.and_1, (", 1", ", 3")),
        ),
        m(
            "icmp eq -> ne on s == 0 guard",
            edit(ir, &s, q.eq0, ("icmp eq i32", "icmp ne i32")),
        ),
    ]
}

#[allow(dead_code)]
pub fn lshr_to_ashr_structural(ir: &str) -> Mutant {
    let s = symbol(ir);
    let q = lines(key_gen_ir::body(ir, &s));
    Mutant {
        what: "lshr -> ashr on rounding bit shift",
        sym: s.clone(),
        ir: edit(ir, &s, q.lshr, ("lshr i128", "ashr i128")),
    }
}

#[allow(dead_code)]
pub fn lshr_to_ashr_unmasked_pair(ir: &str) -> (String, Mutant) {
    let s = symbol(ir);
    let q = lines(key_gen_ir::body(ir, &s));
    let base = edit(ir, &s, q.and_1, (", 1", ", -1"));
    let bad = edit2(
        ir,
        &s,
        (q.and_1, (", 1", ", -1")),
        (q.lshr, ("lshr i128", "ashr i128")),
    );
    (
        base,
        Mutant {
            what: "lshr -> ashr (unmasked shift result)",
            sym: s,
            ir: bad,
        },
    )
}
