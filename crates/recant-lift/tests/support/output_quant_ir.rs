//! Structural-only real RV32IM LLVM IR helpers and semantic mutants for
//! untouched production `recant_workloads::qgemm::OutputQuant::channel` and
//! `recant_workloads::qgemm::OutputQuant::apply` (#1488).
//!
//! Zero hardcoded compiler-chosen SSA names or struct field offsets: every
//! symbol, offset, pointer load, length load, and bounds check is discovered
//! structurally so every test behaves identically under `CARGO_INCREMENTAL=0`
//! and `1`. Shared between `recant-lift/tests/lift/output_quant.rs` and
//! `recant-smt/tests/certs/output_quant.rs`.

use crate::key_gen_ir;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

fn build_inc_workloads_ir(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("workloads-oq-inc-dbg{debuginfo}");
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
    let ch = channel_sym(&text);
    let ap = apply_sym(&text);
    let mb = multiplier_sym(&text);
    key_gen_ir::slice(&text, &[ch.as_str(), ap.as_str(), mb.as_str()])
}

/// The untouched `recant-workloads` library compiled with `-C debuginfo=0`
/// and `CARGO_INCREMENTAL=1` (so `rustc` emits both `OutputQuant::channel`
/// and `OutputQuant::apply` deterministically even when outer CI runs with
/// `CARGO_INCREMENTAL=0`), sliced to `channel`, `apply`, and
/// `quant::multiply_by_quantized_multiplier`.
pub fn whole_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_inc_workloads_ir(manifest_dir, tmp_dir, 0))
}

/// The untouched `recant-workloads` library compiled with `-C debuginfo=2`
/// and `CARGO_INCREMENTAL=1`, sliced to `OutputQuant::channel`,
/// `OutputQuant::apply`, and `quant::multiply_by_quantized_multiplier`.
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_inc_workloads_ir(manifest_dir, tmp_dir, 2))
}

fn find_sym(ir: &str, module_pat: &str, suffix: &str) -> String {
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains(module_pat) && s.ends_with(suffix))
        .collect();
    assert_eq!(matches.len(), 1, "unique `{suffix}`, found {matches:?}");
    matches[0].to_string()
}

/// `OutputQuant::channel` symbol if emitted in `ir` (omitted by `rustc` in
/// whole-crate `recant-workloads` when `CARGO_INCREMENTAL=0` inlines it into
/// `OutputQuant::apply`).
#[allow(dead_code)]
pub fn try_channel_sym(ir: &str) -> Option<String> {
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains("5qgemm") && s.ends_with("11OutputQuant7channel"))
        .collect();
    (matches.len() == 1).then(|| matches[0].to_string())
}

/// Unique symbol of `recant_workloads::qgemm::OutputQuant::channel` in `ir`.
pub fn channel_sym(ir: &str) -> String {
    find_sym(ir, "5qgemm", "11OutputQuant7channel")
}

/// Unique symbol of `recant_workloads::qgemm::OutputQuant::apply` in `ir`.
pub fn apply_sym(ir: &str) -> String {
    find_sym(ir, "5qgemm", "11OutputQuant5apply")
}

/// Unique symbol of `recant_workloads::quant::multiply_by_quantized_multiplier`.
pub fn multiplier_sym(ir: &str) -> String {
    find_sym(ir, "5quant", "32multiply_by_quantized_multiplier")
}

/// Structurally discovered layout and SSA names of `OutputQuant::{channel, apply}`.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct OqInfo {
    pub self_param: String,
    pub struct_bytes: u32,
    pub ptr_off: u32,
    pub len_off: u32,
    pub len_ssa: String,
    pub j_param: String,
    pub zero_point_off: Option<u32>,
    pub act_min_off: Option<u32>,
    pub act_max_off: Option<u32>,
}

impl OqInfo {
    /// Caller field-slice declaration string `"<self>@<ptr_off>:<len_off>"`.
    pub fn spec(&self) -> String {
        format!("{}@{}:{}", self.self_param, self.ptr_off, self.len_off)
    }
}

pub(crate) fn strip_tail(raw: &str) -> &str {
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

pub(crate) fn def_name(line: &str) -> Option<&str> {
    let (lhs, _) = line.split_once(" = ")?;
    lhs.trim().strip_prefix('%').map(|s| s.trim_matches('"'))
}

pub(crate) fn ptr_src(rhs: &str) -> Option<&str> {
    let after = rhs.split_once(", ptr %")?.1;
    let end = after.find([',', ' ', ')']).unwrap_or(after.len());
    Some(after[..end].trim_matches('"'))
}

fn split_params<'a>(def_line: &'a str, sym: &str) -> Vec<&'a str> {
    let after = def_line
        .split_once(&format!("@{sym}("))
        .expect("define head")
        .1
        .rsplit_once(')')
        .expect("define close")
        .0;
    let (mut depth, mut start, mut out) = (0usize, 0, Vec::new());
    for (i, ch) in after.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(after[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    if !after[start..].trim().is_empty() {
        out.push(after[start..].trim());
    }
    out
}

fn param_name(p: &str) -> String {
    p.split_whitespace()
        .last()
        .and_then(|t| t.strip_prefix('%'))
        .expect("param name")
        .trim_matches('"')
        .to_string()
}

/// Discover `self_param`, struct size, `(ptr_off, len_off)`, and `apply` scalar
/// field offsets structurally from `@sym`'s IR body (works on `dbg0` and `dbg2`).
pub fn inspect(ir: &str, sym: &str) -> OqInfo {
    let body = key_gen_ir::body(ir, sym);
    let def_line = body.lines().next().expect("define line");
    let params = split_params(def_line, sym);
    assert!(
        params.len() == 2 || params.len() == 3,
        "expected 2 or 3 params in `{sym}`"
    );
    let self_param = param_name(params[0]);
    let j_param = param_name(params[params.len() - 1]);
    let struct_bytes: u32 = params[0]
        .split_once("dereferenceable(")
        .and_then(|(_, r)| r.split_once(')'))
        .and_then(|(n, _)| n.parse().ok())
        .expect("dereferenceable bytes");

    let mut gep_off: HashMap<String, u32> = HashMap::from([(self_param.clone(), 0)]);
    let mut load_i32_off: HashMap<String, u32> = HashMap::new();
    let mut load_i8_off: HashMap<String, u32> = HashMap::new();
    let mut ptr_off: Option<u32> = None;
    let mut bounds_len: Option<String> = None;
    let mut act_cmp: Option<(String, String)> = None;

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
            let off = gep_off[src];
            assert!(
                ptr_off.is_none_or(|prev| prev == off),
                "consistent ptr_off in `{sym}`"
            );
            ptr_off = Some(off);
        } else if rhs.starts_with("load i32,") {
            if let Some(src) = ptr_src(rhs)
                && let Some(&off) = gep_off.get(src)
            {
                load_i32_off.insert(name.to_string(), off);
            }
        } else if rhs.starts_with("load i8,") {
            if let Some(src) = ptr_src(rhs)
                && let Some(&off) = gep_off.get(src)
            {
                load_i8_off.insert(name.to_string(), off);
            }
        } else if let Some(rest) = rhs.strip_prefix("icmp ult i32 ") {
            let (_, b) = rest.split_once(", ").expect("icmp ult ops");
            bounds_len = Some(b.trim().strip_prefix('%').expect("len").to_string());
        } else if let Some(rest) = rhs.strip_prefix("icmp sgt i8 ") {
            let (a, b) = rest.split_once(", ").expect("icmp sgt ops");
            act_cmp = Some((
                a.trim().strip_prefix('%').expect("act min").to_string(),
                b.trim().strip_prefix('%').expect("act max").to_string(),
            ));
        }
    }

    let ptr_off = ptr_off.expect("load ptr offset");
    let len_ssa = bounds_len.expect("icmp ult len");
    let len_off = load_i32_off[&len_ssa];
    let (act_min_off, act_max_off, zero_point_off) = if let Some((amin, amax)) = act_cmp {
        let min_o = load_i8_off[&amin];
        let max_o = load_i8_off[&amax];
        let mut zps: Vec<u32> = load_i8_off
            .iter()
            .filter(|(k, _)| *k != &amin && *k != &amax)
            .map(|(_, &v)| v)
            .collect();
        assert_eq!(zps.len(), 1, "unique zero_point byte field in `{sym}`");
        (Some(min_o), Some(max_o), Some(zps.pop().unwrap()))
    } else {
        (None, None, None)
    };

    OqInfo {
        self_param,
        struct_bytes,
        ptr_off,
        len_off,
        len_ssa,
        j_param,
        zero_point_off,
        act_min_off,
        act_max_off,
    }
}

pub(crate) fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let hits: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(hits.len(), 1, "expected 1 `{what}`, found {}", hits.len());
    hits[0]
}

pub(crate) fn edit_line(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` not in `{l}`");
        l.replacen(from, to, 1)
    })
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
    pub is_apply: bool,
}

/// 6 real-IR semantic mutants (3 on `OutputQuant::channel`, 3 on `OutputQuant::apply`).
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let csym = channel_sym(ir);
    let cir = key_gen_ir::slice(ir, &[csym.as_str()]);
    let cbody = key_gen_ir::body(&cir, &csym);
    let cinfo = inspect(&cir, &csym);
    let cspec = cinfo.spec();

    let c_phi_l = unique(cbody, "channel phi ptr", |l| l.contains(" = phi ptr "));
    let c_phi = def_name(strip_tail(c_phi_l)).expect("phi");
    let c_f4_gep = unique(cbody, "channel +4 gep", |l| {
        l.contains(&format!("i8, ptr %{c_phi}, i32 4"))
    });
    let c_f0_load = unique(cbody, "channel +0 load", |l| {
        l.contains(&format!(" = load i32, ptr %{c_phi},"))
    });
    let c_f4_ssa = def_name(strip_tail(c_f4_gep)).expect("+4 gep");
    let c_f4_load = unique(cbody, "channel +4 load", |l| {
        l.contains(&format!(" = load i32, ptr %{c_f4_ssa},"))
    });
    let c_v0 = def_name(strip_tail(c_f0_load)).expect("v0");
    let c_v4 = def_name(strip_tail(c_f4_load)).expect("v4");
    let c_ins0 = unique(cbody, "channel insertvalue 0", |l| {
        l.contains(&format!(
            "insertvalue {{ i32, i32 }} poison, i32 %{c_v0}, 0"
        ))
    });
    let c_ins1 = unique(cbody, "channel insertvalue 1", |l| {
        l.contains(&format!(", i32 %{c_v4}, 1"))
    });
    let c_swapped = {
        let s1 = edit_line(
            &cir,
            &csym,
            c_ins0,
            (&format!("%{c_v0}, 0"), "%__SWAP__, 0"),
        );
        let s2 = edit_line(
            &s1,
            &csym,
            c_ins1,
            (&format!("%{c_v4}, 1"), &format!("%{c_v0}, 1")),
        );
        edit_line(
            &s2,
            &csym,
            &c_ins0.replacen(&format!("%{c_v0}, 0"), "%__SWAP__, 0", 1),
            ("%__SWAP__, 0", &format!("%{c_v4}, 0")),
        )
    };
    let c_eq1 = unique(cbody, "channel len == 1", |l| {
        l.contains(&format!(" = icmp eq i32 %{}, 1", cinfo.len_ssa))
    });

    let asym = apply_sym(ir);
    let msym = multiplier_sym(ir);
    let air = key_gen_ir::slice(ir, &[asym.as_str(), msym.as_str()]);
    let abody = key_gen_ir::body(&air, &asym);
    let ainfo = inspect(&air, &asym);
    let aspec = ainfo.spec();
    let a_phi_l = unique(abody, "apply phi ptr", |l| l.contains(" = phi ptr "));
    let a_phi = def_name(strip_tail(a_phi_l)).expect("apply phi");
    let a_f4_gep = unique(abody, "apply +4 gep", |l| {
        l.contains(&format!("i8, ptr %{a_phi}, i32 4"))
    });
    let a_eq1 = unique(abody, "apply len == 1", |l| {
        l.contains(&format!(" = icmp eq i32 %{}, 1", ainfo.len_ssa))
    });
    let a_add64 = unique(abody, "apply zp add i64", |l| l.contains(" = add nsw i64 "));
    let a_edit = |line: &str, (from, to): (&str, &str)| {
        let ed = key_gen_ir::edit_whole(&air, &asym, line, |l| {
            assert!(l.contains(from), "`{from}` not in `{l}`");
            l.replacen(from, to, 1)
        });
        key_gen_ir::slice(&ed, &[asym.as_str(), msym.as_str()])
    };

    vec![
        Mutant {
            what: "channel: swapped +0/+4 field loads",
            sym: csym.clone(),
            spec: cspec.clone(),
            ir: c_swapped,
            is_apply: false,
        },
        Mutant {
            what: "channel: len == 2 broadcast arm",
            sym: csym.clone(),
            spec: cspec.clone(),
            ir: edit_line(&cir, &csym, c_eq1, (", 1", ", 2")),
            is_apply: false,
        },
        Mutant {
            what: "channel: duplicate +0 field load",
            sym: csym,
            spec: cspec,
            ir: edit_line(&cir, &channel_sym(ir), c_f4_gep, (", i32 4", ", i32 0")),
            is_apply: false,
        },
        Mutant {
            what: "apply: duplicate +0 field load (shift = multiplier)",
            sym: asym.clone(),
            spec: aspec.clone(),
            ir: a_edit(a_f4_gep, (", i32 4", ", i32 0")),
            is_apply: true,
        },
        Mutant {
            what: "apply: len == 2 broadcast arm",
            sym: asym.clone(),
            spec: aspec.clone(),
            ir: a_edit(a_eq1, (", 1", ", 2")),
            is_apply: true,
        },
        Mutant {
            what: "apply: zero point subtracted",
            sym: asym.clone(),
            spec: aspec,
            ir: a_edit(a_add64, (" = add nsw i64 ", " = sub nsw i64 ")),
            is_apply: true,
        },
    ]
}
