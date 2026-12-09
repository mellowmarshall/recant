//! Structural-only real RV32IM LLVM IR helpers and semantic mutants for
//! untouched production `recant_workloads::qconv::Conv2dParams::output_size`,
//! `recant_workloads::qcnn::weight`, and `recant_workloads::qcnn::bias`.
//!
//! Zero hardcoded compiler-chosen SSA names or struct field offsets: every
//! symbol, field offset, load, division, and branch is discovered structurally
//! so tests behave identically under `CARGO_INCREMENTAL=0` and `1` and across
//! `debuginfo=0` and `2`. Shared between `recant-lift/tests/lift/conv_qcnn.rs`
//! and `recant-smt/tests/certs/conv_qcnn.rs`.

use crate::key_gen_ir;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

fn build_inc_workloads_ir(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("workloads-conv-qcnn-inc-dbg{debuginfo}");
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
    let os = output_size_sym(&text);
    let wt = weight_sym(&text);
    let bs = bias_sym(&text);
    key_gen_ir::slice(&text, &[os.as_str(), wt.as_str(), bs.as_str()])
}

/// Untouched `recant-workloads` compiled with `-C debuginfo=0` and
/// `CARGO_INCREMENTAL=1`, sliced to `Conv2dParams::output_size`,
/// `qcnn::weight`, and `qcnn::bias`.
pub fn whole_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_inc_workloads_ir(manifest_dir, tmp_dir, 0))
}

/// Untouched `recant-workloads` compiled with `-C debuginfo=2` and
/// `CARGO_INCREMENTAL=1`, sliced to `Conv2dParams::output_size`,
/// `qcnn::weight`, and `qcnn::bias`.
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

pub fn output_size_sym(ir: &str) -> String {
    find_sym(ir, "5qconv", "12Conv2dParams11output_size")
}

pub fn weight_sym(ir: &str) -> String {
    find_sym(ir, "4qcnn", "6weight")
}

pub fn bias_sym(ir: &str) -> String {
    find_sym(ir, "4qcnn", "4bias")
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

fn ptr_src(rhs: &str) -> Option<&str> {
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

fn bin_ops<'a>(rhs: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    let rest = rhs.strip_prefix(prefix)?;
    let (a, b) = rest.split_once(", ")?;
    Some((
        a.trim().trim_start_matches('%').trim_matches('"'),
        b.trim().trim_start_matches('%').trim_matches('"'),
    ))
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

/// Structurally discovered byte offsets and SSA names of `Conv2dParams::output_size`.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct OutputSizeInfo {
    pub self_param: String,
    pub sret_param: String,
    pub h_param: String,
    pub struct_bytes: u32,
    pub pad_top_off: u32,
    pub pad_bottom_off: u32,
    pub pad_left_off: u32,
    pub pad_right_off: u32,
    pub stride_h_off: u32,
    pub stride_w_off: u32,
    pub pad_top_ssa: String,
    pub ph_ssa: String,
    pub kh_param: String,
    pub stride_h_ssa: String,
    pub stride_w_ssa: String,
    pub udiv_h_ssa: String,
}

/// Discover `Conv2dParams` byte offsets and SSA names structurally from `@sym`.
#[allow(dead_code)]
pub fn inspect_output_size(ir: &str, sym: &str) -> OutputSizeInfo {
    let body = key_gen_ir::body(ir, sym);
    let def_line = body.lines().next().expect("define line");
    let params = split_params(def_line, sym);
    assert_eq!(params.len(), 6, "sret, self, h, w, kh, kw");
    let sret_param = param_name(params[0]);
    let self_param = param_name(params[1]);
    let h_param = param_name(params[2]);
    let w_param = param_name(params[3]);
    let kh_param = param_name(params[4]);
    let kw_param = param_name(params[5]);
    let struct_bytes: u32 = params[1]
        .split_once("dereferenceable(")
        .and_then(|(_, r)| r.split_once(')'))
        .and_then(|(n, _)| n.parse().ok())
        .expect("dereferenceable bytes");

    let mut gep_off: HashMap<String, u32> = HashMap::from([(self_param.clone(), 0)]);
    let mut load_off: HashMap<String, u32> = HashMap::new();
    let mut adds: Vec<(String, String, String)> = Vec::new();
    let mut subs: Vec<(String, String, String)> = Vec::new();
    let mut udivs: Vec<(String, String, String)> = Vec::new();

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
        } else if rhs.starts_with("load i32,") {
            if let Some(src) = ptr_src(rhs)
                && let Some(&off) = gep_off.get(src)
            {
                load_off.insert(name.to_string(), off);
            }
        } else if let Some((a, b)) = bin_ops(rhs, "add i32 ") {
            adds.push((name.to_string(), a.to_string(), b.to_string()));
        } else if let Some((a, b)) = bin_ops(rhs, "sub i32 ") {
            subs.push((name.to_string(), a.to_string(), b.to_string()));
        } else if let Some((a, b)) = bin_ops(rhs, "udiv i32 ") {
            udivs.push((name.to_string(), a.to_string(), b.to_string()));
        }
    }

    let find_pad_pair = |dim: &str| -> (u32, u32, String, String) {
        let (mid, first_ssa) = adds
            .iter()
            .find_map(|(r, a, b)| {
                if a == dim && load_off.contains_key(b) {
                    Some((r.as_str(), b.as_str()))
                } else if b == dim && load_off.contains_key(a) {
                    Some((r.as_str(), a.as_str()))
                } else {
                    None
                }
            })
            .expect("first pad add");
        let (padded, second_ssa) = adds
            .iter()
            .find_map(|(r, a, b)| {
                if a == mid && load_off.contains_key(b) {
                    Some((r.as_str(), b.as_str()))
                } else if b == mid && load_off.contains_key(a) {
                    Some((r.as_str(), a.as_str()))
                } else {
                    None
                }
            })
            .expect("second pad add");
        (
            load_off[first_ssa],
            load_off[second_ssa],
            first_ssa.to_string(),
            padded.to_string(),
        )
    };

    let (pad_top_off, pad_bottom_off, pad_top_ssa, ph_ssa) = find_pad_pair(&h_param);
    let (pad_left_off, pad_right_off, _, pw_ssa) = find_pad_pair(&w_param);

    let find_stride = |padded: &str, k: &str| -> (u32, String, String) {
        let diff = subs
            .iter()
            .find_map(|(r, a, b)| (a == padded && b == k).then_some(r.as_str()))
            .expect("padded - kernel sub");
        let (udiv_res, div) = udivs
            .iter()
            .find_map(|(r, a, b)| (a == diff).then_some((r.as_str(), b.as_str())))
            .expect("udiv by stride");
        (load_off[div], div.to_string(), udiv_res.to_string())
    };

    let (stride_h_off, stride_h_ssa, udiv_h_ssa) = find_stride(&ph_ssa, &kh_param);
    let (stride_w_off, stride_w_ssa, _) = find_stride(&pw_ssa, &kw_param);

    let mut all = [
        pad_top_off,
        pad_bottom_off,
        pad_left_off,
        pad_right_off,
        stride_h_off,
        stride_w_off,
    ];
    all.sort_unstable();
    assert_eq!(all, [0, 4, 8, 12, 16, 20], "6 distinct i32 fields in 24 B");

    OutputSizeInfo {
        self_param,
        sret_param,
        h_param,
        struct_bytes,
        pad_top_off,
        pad_bottom_off,
        pad_left_off,
        pad_right_off,
        stride_h_off,
        stride_w_off,
        pad_top_ssa,
        ph_ssa,
        kh_param,
        stride_h_ssa,
        stride_w_ssa,
        udiv_h_ssa,
    }
}

/// Which production function a mutant targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum TargetFn {
    OutputSize,
    Weight,
    Bias,
}

/// A real-IR semantic mutant that lifts cleanly, fails `lift-struct`,
/// disagrees in execution, and refutes live in Z3 on `lift` and `lift-sim`.
#[allow(dead_code)]
pub struct Mutant {
    pub what: &'static str,
    pub target: TargetFn,
    pub sym: String,
    pub ir: String,
}

/// 11 real-IR semantic mutants across `output_size` (5), `weight` (3), `bias` (3).
#[allow(dead_code)]
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let os_sym = output_size_sym(ir);
    let os_ir = key_gen_ir::slice(ir, &[os_sym.as_str()]);
    let os_body = key_gen_ir::body(&os_ir, &os_sym);
    let info = inspect_output_size(&os_ir, &os_sym);

    let gep_sh = unique(os_body, "stride_h gep", |l| {
        l.contains(&format!(
            "ptr %{}, i32 {}",
            info.self_param, info.stride_h_off
        ))
    });
    let gep_sw = unique(os_body, "stride_w gep", |l| {
        l.contains(&format!(
            "ptr %{}, i32 {}",
            info.self_param, info.stride_w_off
        ))
    });
    let swapped_strides = {
        let sh_s = format!(", i32 {}", info.stride_h_off);
        let sw_s = format!(", i32 {}", info.stride_w_off);
        let s1 = edit_line(&os_ir, &os_sym, gep_sh, (&sh_s, ", i32 __SW__"));
        let s2 = edit_line(&s1, &os_sym, gep_sw, (&sw_s, &sh_s));
        edit_line(
            &s2,
            &os_sym,
            &gep_sh.replacen(&sh_s, ", i32 __SW__", 1),
            (", i32 __SW__", &sw_s),
        )
    };
    let udiv_h = unique(os_body, "udiv height", |l| {
        l.contains(&format!("%{} = udiv i32 ", info.udiv_h_ssa))
    });
    let add1_h = unique(os_body, "height + 1", |l| {
        l.contains(&format!(" = add i32 %{}, 1", info.udiv_h_ssa))
    });
    let pad_top_add = unique(os_body, "top + h", |l| {
        l.contains(" = add i32 ")
            && l.contains(&format!("%{}", info.pad_top_ssa))
            && l.contains(&format!("%{}", info.h_param))
    });
    let sub_h = unique(os_body, "ph - kh", |l| {
        l.contains(&format!(" = sub i32 %{}, %{}", info.ph_ssa, info.kh_param))
    });

    let wt_sym = weight_sym(ir);
    let wt_ir = key_gen_ir::slice(ir, &[wt_sym.as_str()]);
    let wt_body = key_gen_ir::body(&wt_ir, &wt_sym);
    let wt_urem = unique(wt_body, "weight urem 251", |l| l.contains(" = urem i32 "));
    let wt_mul37 = unique(wt_body, "weight mul 37", |l| l.contains(", 37"));
    let wt_add125 = unique(wt_body, "weight add -125", |l| l.contains(", -125"));

    let bs_sym = bias_sym(ir);
    let bs_ir = key_gen_ir::slice(ir, &[bs_sym.as_str()]);
    let bs_body = key_gen_ir::body(&bs_ir, &bs_sym);
    let bs_urem = unique(bs_body, "bias urem 201", |l| l.contains(" = urem i32 "));
    let bs_mul13 = unique(bs_body, "bias mul 13", |l| l.contains(", 13"));
    let bs_add2000 = unique(bs_body, "bias add -2000", |l| l.contains(", -2000"));

    vec![
        Mutant {
            what: "output_size: stride load offset swap (16 <-> 20)",
            target: TargetFn::OutputSize,
            sym: os_sym.clone(),
            ir: swapped_strides,
        },
        Mutant {
            what: "output_size: + 1 -> + 2 on output height",
            target: TargetFn::OutputSize,
            sym: os_sym.clone(),
            ir: edit_line(&os_ir, &os_sym, add1_h, (", 1", ", 2")),
        },
        Mutant {
            what: "output_size: udiv -> urem on output height",
            target: TargetFn::OutputSize,
            sym: os_sym.clone(),
            ir: edit_line(&os_ir, &os_sym, udiv_h, (" = udiv i32 ", " = urem i32 ")),
        },
        Mutant {
            what: "output_size: pad_top add -> sub",
            target: TargetFn::OutputSize,
            sym: os_sym.clone(),
            ir: edit_line(&os_ir, &os_sym, pad_top_add, (" = add i32 ", " = sub i32 ")),
        },
        Mutant {
            what: "output_size: ph - kh -> ph + kh",
            target: TargetFn::OutputSize,
            sym: os_sym,
            ir: edit_line(
                &os_ir,
                &output_size_sym(ir),
                sub_h,
                (" = sub i32 ", " = add i32 "),
            ),
        },
        Mutant {
            what: "qcnn::weight: urem 251 -> 252",
            target: TargetFn::Weight,
            sym: wt_sym.clone(),
            ir: edit_line(&wt_ir, &wt_sym, wt_urem, (", 251", ", 252")),
        },
        Mutant {
            what: "qcnn::weight: mul 37 -> 38",
            target: TargetFn::Weight,
            sym: wt_sym.clone(),
            ir: edit_line(&wt_ir, &wt_sym, wt_mul37, (", 37", ", 38")),
        },
        Mutant {
            what: "qcnn::weight: add -125 -> -124",
            target: TargetFn::Weight,
            sym: wt_sym,
            ir: edit_line(&wt_ir, &weight_sym(ir), wt_add125, (", -125", ", -124")),
        },
        Mutant {
            what: "qcnn::bias: urem 201 -> 202",
            target: TargetFn::Bias,
            sym: bs_sym.clone(),
            ir: edit_line(&bs_ir, &bs_sym, bs_urem, (", 201", ", 202")),
        },
        Mutant {
            what: "qcnn::bias: mul 13 -> 14",
            target: TargetFn::Bias,
            sym: bs_sym.clone(),
            ir: edit_line(&bs_ir, &bs_sym, bs_mul13, (", 13", ", 14")),
        },
        Mutant {
            what: "qcnn::bias: add -2000 -> -1999",
            target: TargetFn::Bias,
            sym: bs_sym,
            ir: edit_line(&bs_ir, &bias_sym(ir), bs_add2000, (", -2000", ", -1999")),
        },
    ]
}

/// 2 structural panic-guard inversion mutants on `Conv2dParams::output_size`
/// (each lifts cleanly with inverted panic predicate and fails `lift-struct`).
#[allow(dead_code)]
pub fn panic_guard_mutants(ir: &str) -> Vec<Mutant> {
    let os_sym = output_size_sym(ir);
    let os_ir = key_gen_ir::slice(ir, &[os_sym.as_str()]);
    let os_body = key_gen_ir::body(&os_ir, &os_sym);
    let info = inspect_output_size(&os_ir, &os_sym);
    let eq_sh = unique(os_body, "stride_h == 0", |l| {
        l.contains(&format!(" = icmp eq i32 %{}, 0", info.stride_h_ssa))
    });
    let uge_ph = unique(os_body, "ph >= kh", |l| {
        l.contains(&format!(
            " = icmp uge i32 %{}, %{}",
            info.ph_ssa, info.kh_param
        ))
    });
    vec![
        Mutant {
            what: "output_size: stride[0] == 0 guard inverted (icmp eq -> ne)",
            target: TargetFn::OutputSize,
            sym: os_sym.clone(),
            ir: edit_line(
                &os_ir,
                &os_sym,
                eq_sh,
                (" = icmp eq i32 ", " = icmp ne i32 "),
            ),
        },
        Mutant {
            what: "output_size: ph >= kh guard inverted (icmp uge -> ult)",
            target: TargetFn::OutputSize,
            sym: os_sym,
            ir: edit_line(
                &os_ir,
                &output_size_sym(ir),
                uge_ph,
                (" = icmp uge i32 ", " = icmp ult i32 "),
            ),
        },
    ]
}
