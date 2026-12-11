//! Structural-only real RV32IM LLVM IR helpers and semantic mutants for
//! untouched production `recant_workloads::iir::CascadeQ14::push` (#1825).
//!
//! Zero hardcoded compiler-chosen SSA names or struct field offsets: every
//! symbol, offset, pointer/length load, scope ID, GEP, and loop guard is
//! discovered structurally so every test behaves identically under
//! `CARGO_INCREMENTAL=0` and `1`. Shared between
//! `recant-lift/tests/lift/iir_push.rs` and
//! `recant-smt/tests/certs/iir_push.rs`.

use crate::key_gen_ir;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

/// Unique symbol of `recant_workloads::iir::CascadeQ14::push` in `ir`.
pub fn push_sym(ir: &str) -> String {
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains("3iir") && s.ends_with("10CascadeQ144push"))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "unique CascadeQ14::push symbol, found {matches:?}"
    );
    matches[0].to_string()
}

/// Whole-crate `recant-workloads` compiled on RV32IM with `-C debuginfo=0`,
/// sliced to `CascadeQ14::push` and its transitive attributes/metadata.
pub fn whole_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let full = key_gen_ir::ir(manifest_dir, tmp_dir);
        let sym = push_sym(full);
        key_gen_ir::slice(full, &[sym.as_str()])
    })
}

/// Whole-crate `recant-workloads` compiled on RV32IM with `-C debuginfo=2`,
/// sliced to `CascadeQ14::push` and its transitive attributes/metadata.
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let full = key_gen_ir::ir_dbg2(manifest_dir, tmp_dir);
        let sym = push_sym(full);
        key_gen_ir::slice(full, &[sym.as_str()])
    })
}

fn build_standalone_iir(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("iir-standalone-dbg{debuginfo}");
    let dbg_flag = format!("debuginfo={debuginfo}");
    let iir_src = Path::new(manifest_dir)
        .join("../recant-workloads/src/iir.rs")
        .canonicalize()
        .expect("recant-workloads/src/iir.rs");
    let src_bytes = std::fs::read(&iir_src).expect("read iir.rs");
    let mut keys: Vec<&[u8]> = vec![
        recant_lift::llvm::RUSTC_TARGET.as_bytes(),
        dbg_flag.as_bytes(),
        &src_bytes,
    ];
    for f in recant_lift::llvm::RUSTC_FLAGS {
        keys.push(f.as_bytes());
    }
    let full = crate::ir::cached_build(&tag, &keys, || {
        let dir = Path::new(tmp_dir).join(format!("{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let root_rs = dir.join("lib.rs");
        let out = dir.join(format!("{tag}.ll"));
        let wrapper =
            format!("#![no_std]\nextern crate alloc;\n#[path = {iir_src:?}]\npub mod iir;\n");
        std::fs::write(&root_rs, wrapper).expect("write wrapper");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let status = Command::new(rustc)
            .current_dir(Path::new(manifest_dir).join("../.."))
            .args(["--crate-type=lib", "--crate-name", "recant_workloads"])
            .arg("--emit=llvm-ir")
            .args(["--target", recant_lift::llvm::RUSTC_TARGET])
            .args(recant_lift::llvm::RUSTC_FLAGS)
            .args(["-C", &dbg_flag, "-o"])
            .arg(&out)
            .arg(&root_rs)
            .status()
            .expect("rustc runs");
        assert!(status.success(), "rustc --emit=llvm-ir ({tag}) failed");
        let ir = std::fs::read_to_string(&out).expect("read standalone IR");
        let _ = std::fs::remove_dir_all(&dir);
        ir
    });
    let sym = push_sym(&full);
    key_gen_ir::slice(&full, &[sym.as_str()])
}

/// Standalone `crates/recant-workloads/src/iir.rs` compiled on RV32IM with
/// `-C debuginfo=0`, sliced to `CascadeQ14::push`.
pub fn standalone_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_standalone_iir(manifest_dir, tmp_dir, 0))
}

/// Standalone `crates/recant-workloads/src/iir.rs` compiled on RV32IM with
/// `-C debuginfo=2`, sliced to `CascadeQ14::push`.
pub fn standalone_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_standalone_iir(manifest_dir, tmp_dir, 2))
}

/// Structurally discovered layout, SSA names, and alias-scope IDs of
/// `CascadeQ14::push`.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct IirInfo {
    pub self_param: String,
    pub struct_bytes: u32,
    pub x_param: String,
    pub sec_ptr_off: u32,
    pub sec_len_off: u32,
    pub sec_ptr_ssa: String,
    pub sec_len_ssa: String,
    pub sec_elem_ssa: String,
    pub st_ptr_off: u32,
    pub st_len_off: u32,
    pub st_ptr_ssa: String,
    pub st_len_ssa: String,
    pub st_elem_ssa: String,
    pub umin_ssa: String,
    pub entry_cmp_ssa: String,
    pub iter_phi_ssa: String,
    pub iter_inc_ssa: String,
    pub exit_cmp_ssa: String,
    pub sec_scope_id: String,
    pub st_scope_id: String,
    pub st_noalias_id: String,
    pub store_scope_id: String,
    pub attr_group: String,
}

impl IirInfo {
    /// Read-only `sections` field-slice declaration (`<self>@<ptr>:<len>`).
    pub fn ro_spec(&self) -> String {
        format!(
            "{}@{}:{}",
            self.self_param, self.sec_ptr_off, self.sec_len_off
        )
    }

    /// Mutable `state` field-slice declaration (`<self>@<ptr>:<len>:mut`).
    pub fn rw_spec(&self) -> String {
        format!(
            "{}@{}:{}:mut",
            self.self_param, self.st_ptr_off, self.st_len_off
        )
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

pub(crate) fn meta_id<'a>(raw: &'a str, kind: &str) -> Option<&'a str> {
    let no_cmt = raw.split(';').next().unwrap_or(raw);
    let pat = format!("!{kind} !");
    let rest = no_cmt.split_once(&pat)?.1;
    let end = rest.bytes().take_while(u8::is_ascii_digit).count();
    (end > 0).then(|| &rest[..end])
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

/// Structurally discover `CascadeQ14::push` field offsets, SSA names, and
/// alias-scope IDs from real LLVM IR.
pub fn inspect(ir: &str, sym: &str) -> IirInfo {
    let body = key_gen_ir::body(ir, sym);
    let mut lines = body.lines();
    let head = lines.next().expect("define line");
    let params = split_params(head, sym);
    assert_eq!(params.len(), 2, "CascadeQ14::push has 2 params: {params:?}");
    let p0: Vec<&str> = params[0].split_whitespace().collect();
    let self_param = p0
        .last()
        .and_then(|t| t.strip_prefix('%'))
        .expect("self param")
        .trim_matches('"')
        .to_string();
    let struct_bytes = p0
        .iter()
        .find_map(|t| t.strip_prefix("dereferenceable(")?.strip_suffix(')'))
        .and_then(|n| n.parse::<u32>().ok())
        .expect("dereferenceable(N)");
    let x_param = params[1]
        .split_whitespace()
        .last()
        .and_then(|t| t.strip_prefix('%'))
        .expect("x param")
        .trim_matches('"')
        .to_string();
    let after_rparen = head.rsplit_once(')').expect("head )").1;
    let attr_group = after_rparen
        .split_whitespace()
        .find(|t| t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_digit()))
        .expect("attr group")
        .to_string();

    let mut offsets: HashMap<String, u32> = HashMap::from([(self_param.clone(), 0)]);
    let mut ptr_loads: HashMap<String, (u32, String, Option<String>)> = HashMap::new();
    let mut i32_loads: Vec<(String, u32, String)> = Vec::new();
    let (mut sec_elem, mut sec_ptr_ssa) = (String::new(), String::new());
    let (mut st_elem, mut st_ptr_ssa) = (String::new(), String::new());
    let (mut umin_ssa, mut entry_cmp_ssa) = (String::new(), String::new());
    let (mut iter_phi_ssa, mut iter_inc_ssa, mut exit_cmp_ssa) =
        (String::new(), String::new(), String::new());
    let mut store_scope_id = String::new();

    for raw in lines {
        let s = strip_tail(raw);
        if s.is_empty() || s.starts_with("#dbg_") || s == "}" {
            continue;
        }
        if s.starts_with("store i16 ") && store_scope_id.is_empty() {
            store_scope_id = meta_id(raw, "alias.scope")
                .expect("store alias.scope")
                .to_string();
            continue;
        }
        let Some((lhs, rhs)) = s.split_once(" = ") else {
            continue;
        };
        let Some(def) = def_name(s) else {
            continue;
        };
        let _ = lhs;
        if rhs.starts_with("getelementptr ") {
            if let Some(src) = ptr_src(rhs)
                && let Some(&base_off) = offsets.get(src)
                && let Some(idx_s) = rhs.rsplit_once(", i32 ").map(|(_, t)| t.trim())
                && let Ok(delta) = idx_s.parse::<u32>()
            {
                offsets.insert(def.to_string(), base_off + delta);
                continue;
            }
            if rhs.contains("[10 x i8], ptr %")
                && let Some(src) = ptr_src(rhs)
            {
                sec_elem = def.to_string();
                sec_ptr_ssa = src.to_string();
            } else if rhs.contains("[8 x i8], ptr %")
                && let Some(src) = ptr_src(rhs)
            {
                st_elem = def.to_string();
                st_ptr_ssa = src.to_string();
            }
        } else if rhs.starts_with("load ptr,")
            && let Some(src) = ptr_src(rhs)
            && let Some(&off) = offsets.get(src)
        {
            let sc = meta_id(raw, "alias.scope")
                .expect("ptr alias.scope")
                .to_string();
            let na = meta_id(raw, "noalias").map(str::to_string);
            ptr_loads.insert(def.to_string(), (off, sc, na));
        } else if rhs.starts_with("load i32,")
            && let Some(src) = ptr_src(rhs)
            && let Some(&off) = offsets.get(src)
        {
            let sc = meta_id(raw, "alias.scope")
                .expect("len alias.scope")
                .to_string();
            i32_loads.push((def.to_string(), off, sc));
        } else if rhs.contains("@llvm.umin.i32(") {
            umin_ssa = def.to_string();
        } else if rhs.starts_with("phi i32 ") {
            iter_phi_ssa = def.to_string();
        } else if rhs.starts_with("add ") && rhs.ends_with(", 1") {
            iter_inc_ssa = def.to_string();
        } else if rhs.starts_with("icmp eq i32 ") {
            if rhs.ends_with(", 0") {
                entry_cmp_ssa = def.to_string();
            } else {
                exit_cmp_ssa = def.to_string();
            }
        }
    }

    let (sec_ptr_off, sec_scope_id, _) = ptr_loads[&sec_ptr_ssa].clone();
    let (st_ptr_off, st_scope_id, st_noalias) = ptr_loads[&st_ptr_ssa].clone();
    let (sec_len_ssa, sec_len_off, _) = i32_loads
        .iter()
        .find(|(_, _, sc)| sc == &sec_scope_id)
        .expect("sections len load")
        .clone();
    let (st_len_ssa, st_len_off, _) = i32_loads
        .iter()
        .find(|(_, _, sc)| sc == &st_scope_id)
        .expect("state len load")
        .clone();
    IirInfo {
        self_param,
        struct_bytes,
        x_param,
        sec_ptr_off,
        sec_len_off,
        sec_ptr_ssa,
        sec_len_ssa,
        sec_elem_ssa: sec_elem,
        st_ptr_off,
        st_len_off,
        st_ptr_ssa,
        st_len_ssa,
        st_elem_ssa: st_elem,
        umin_ssa,
        entry_cmp_ssa,
        iter_phi_ssa,
        iter_inc_ssa,
        exit_cmp_ssa,
        sec_scope_id,
        st_scope_id,
        st_noalias_id: st_noalias.expect("state noalias"),
        store_scope_id,
        attr_group,
    }
}

/// Replace the single body line of `sym` matching `pred` with `f(line)`.
pub fn edit_line(
    ir: &str,
    sym: &str,
    pred: impl Fn(&str) -> bool,
    f: impl FnOnce(&str) -> String,
) -> String {
    let body = key_gen_ir::body(ir, sym);
    let hits: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(hits.len(), 1, "expected 1 matching line, got {hits:?}");
    let target = hits[0];
    let next = f(target);
    let new_body = body.replacen(target, &next, 1);
    ir.replacen(body, &new_body, 1)
}

/// A valid-IR semantic mutant of `CascadeQ14::push`.
pub struct Mutant {
    pub what: &'static str,
    pub ir: String,
}

/// Real-IR semantic mutants of `CascadeQ14::push` (every mutant lifts cleanly
/// and disagrees with native Rust on valid inputs).
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let sym = push_sym(ir);
    let info = inspect(ir, &sym);
    let body = key_gen_ir::body(ir, &sym);
    let swap_two = |a_pred: &dyn Fn(&str) -> bool,
                    b_pred: &dyn Fn(&str) -> bool,
                    a_to: &dyn Fn(&str) -> String,
                    b_to: &dyn Fn(&str) -> String| {
        let la: Vec<&str> = body.lines().filter(|l| a_pred(l)).collect();
        let lb: Vec<&str> = body.lines().filter(|l| b_pred(l)).collect();
        assert_eq!((la.len(), lb.len()), (1, 1), "swap lines: {la:?} / {lb:?}");
        let mut nb = body.replacen(la[0], "__SWAP_A__", 1);
        nb = nb.replacen(lb[0], &b_to(lb[0]), 1);
        nb = nb.replacen("__SWAP_A__", &a_to(la[0]), 1);
        ir.replacen(body, &nb, 1)
    };
    let stores: Vec<&str> = body
        .lines()
        .filter(|l| l.trim_start().starts_with("store i16 "))
        .collect();
    assert_eq!(stores.len(), 4, "4 state stores in CascadeQ14::push");
    let swap_store_vals = |i: usize, j: usize| {
        let (sa, sb) = (stores[i], stores[j]);
        let (va, ra) = sa.split_once(", ptr ").expect("store a");
        let (vb, rb) = sb.split_once(", ptr ").expect("store b");
        let mut nb = body.replacen(sa, "__ST_A__", 1);
        nb = nb.replacen(sb, &format!("{va}, ptr {rb}"), 1);
        nb = nb.replacen("__ST_A__", &format!("{vb}, ptr {ra}"), 1);
        ir.replacen(body, &nb, 1)
    };
    let sec_pat = format!("ptr %{}, i32 ", info.sec_elem_ssa);
    vec![
        Mutant {
            what: "rounding bias 8192 -> 8191",
            ir: edit_line(
                ir,
                &sym,
                |l| l.contains("add nsw i64 ") && l.contains(", 8192"),
                |l| l.replacen(", 8192", ", 8191", 1),
            ),
        },
        Mutant {
            what: "Q14 shift 14 -> 13",
            ir: edit_line(
                ir,
                &sym,
                |l| l.contains("ashr i64 ") && l.contains(", 14"),
                |l| l.replacen(", 14", ", 13", 1),
            ),
        },
        Mutant {
            what: "lower clamp -32768 -> -32767",
            ir: edit_line(
                ir,
                &sym,
                |l| l.contains("@llvm.smax.i64(") && l.contains("-32768"),
                |l| l.replacen("-32768", "-32767", 1),
            ),
        },
        Mutant {
            what: "upper clamp 32767 -> 32766",
            ir: edit_line(
                ir,
                &sym,
                |l| l.contains("@llvm.smin.i64(") && l.contains("32767"),
                |l| l.replacen("32767", "32766", 1),
            ),
        },
        Mutant {
            what: "feedback sign sub -> add",
            ir: edit_line(
                ir,
                &sym,
                |l| l.contains(" = sub nsw i64 "),
                |l| l.replacen(" = sub nsw i64 ", " = add nsw i64 ", 1),
            ),
        },
        Mutant {
            what: "swap b1/b2 coefficient offsets (+2 <-> +4)",
            ir: swap_two(
                &|l| l.contains(&format!("{sec_pat}2")),
                &|l| l.contains(&format!("{sec_pat}4")),
                &|l| l.replacen(&format!("{sec_pat}2"), &format!("{sec_pat}4"), 1),
                &|l| l.replacen(&format!("{sec_pat}4"), &format!("{sec_pat}2"), 1),
            ),
        },
        Mutant {
            what: "swap x1/x2 delay stores",
            ir: swap_store_vals(0, 1),
        },
        Mutant {
            what: "swap y1/y2 delay stores",
            ir: swap_store_vals(2, 3),
        },
    ]
}
