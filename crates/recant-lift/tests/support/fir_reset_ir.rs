use crate::key_gen_ir;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

pub fn reset_sym(ir: &str) -> String {
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains("3fir") && s.ends_with("3Fir5reset"))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "unique Fir::reset symbol, found {matches:?}"
    );
    matches[0].to_string()
}

pub fn whole_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let full = key_gen_ir::ir(manifest_dir, tmp_dir);
        let sym = reset_sym(full);
        key_gen_ir::slice(full, &[sym.as_str()])
    })
}

pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let full = key_gen_ir::ir_dbg2(manifest_dir, tmp_dir);
        let sym = reset_sym(full);
        key_gen_ir::slice(full, &[sym.as_str()])
    })
}

fn build_standalone_fir(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("fir-standalone-dbg{debuginfo}");
    let dbg_flag = format!("debuginfo={debuginfo}");
    let fir_src = Path::new(manifest_dir)
        .join("../recant-workloads/src/fir.rs")
        .canonicalize()
        .expect("recant-workloads/src/fir.rs");
    let src_bytes = std::fs::read(&fir_src).expect("read fir.rs");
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
            format!("#![no_std]\nextern crate alloc;\n#[path = {fir_src:?}]\npub mod fir;\n");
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
    let sym = reset_sym(&full);
    key_gen_ir::slice(&full, &[sym.as_str()])
}

pub fn standalone_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_standalone_fir(manifest_dir, tmp_dir, 0))
}

pub fn standalone_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_standalone_fir(manifest_dir, tmp_dir, 2))
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct FirInfo {
    pub self_param: String,
    pub struct_bytes: u32,
    pub hist_ptr_off: u32,
    pub hist_len_off: u32,
    pub hist_ptr_gep: String,
    pub hist_len_gep: String,
    pub hist_ptr_ssa: String,
    pub hist_len_ssa: String,
    pub bytes_ssa: String,
    pub header_scope_id: String,
    pub memset_scope_id: String,
    pub attr_group: String,
    pub memset_line: String,
}

impl FirInfo {
    pub fn rw_spec(&self) -> String {
        format!(
            "{}@{}:{}:mut",
            self.self_param, self.hist_ptr_off, self.hist_len_off
        )
    }

    #[allow(dead_code)]
    pub fn ro_spec(&self) -> String {
        format!(
            "{}@{}:{}",
            self.self_param, self.hist_ptr_off, self.hist_len_off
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

pub(crate) fn meta_id<'a>(raw: &'a str, kind: &str) -> Option<&'a str> {
    let no_cmt = raw.split(';').next().unwrap_or(raw);
    let pat = format!("!{kind} !");
    let rest = no_cmt.split_once(&pat)?.1;
    let end = rest.bytes().take_while(u8::is_ascii_digit).count();
    (end > 0).then(|| &rest[..end])
}

fn ptr_src(rhs: &str) -> Option<&str> {
    let after = rhs.split_once(", ptr %")?.1;
    let end = after.find([',', ' ', ')']).unwrap_or(after.len());
    Some(after[..end].trim_matches('"'))
}

pub fn inspect(ir: &str, sym: &str) -> FirInfo {
    let body = key_gen_ir::body(ir, sym);
    let mut lines = body.lines();
    let head = lines.next().expect("define line");
    let params_str = head
        .split_once(&format!("@{sym}("))
        .expect("define head")
        .1
        .rsplit_once(')')
        .expect("define close")
        .0;
    let p0: Vec<&str> = params_str.split_whitespace().collect();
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
    let after_rparen = head.rsplit_once(')').expect("head )").1;
    let attr_group = after_rparen
        .split_whitespace()
        .find(|t| t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_digit()))
        .expect("attr group")
        .to_string();

    let mut offsets: HashMap<String, u32> = HashMap::from([(self_param.clone(), 0)]);
    let (mut hist_ptr_off, mut hist_len_off) = (0u32, 0u32);
    let (mut hist_ptr_gep, mut hist_len_gep) = (String::new(), String::new());
    let (mut hist_ptr_ssa, mut hist_len_ssa) = (String::new(), String::new());
    let (mut bytes_ssa, mut header_scope_id, mut memset_scope_id, mut memset_line) =
        (String::new(), String::new(), String::new(), String::new());

    for raw in lines {
        let s = strip_tail(raw);
        if s.is_empty() || s.starts_with("#dbg_") || s == "}" {
            continue;
        }
        if s.contains("@llvm.memset.p0.i32(") {
            memset_line = raw.to_string();
            memset_scope_id = meta_id(raw, "alias.scope")
                .expect("memset alias.scope")
                .to_string();
            continue;
        }
        let Some((lhs, rhs)) = s.split_once(" = ") else {
            continue;
        };
        let Some(def) = lhs.trim().strip_prefix('%').map(|n| n.trim_matches('"')) else {
            continue;
        };
        if rhs.starts_with("getelementptr ") {
            if let Some(src) = ptr_src(rhs)
                && let Some(&base_off) = offsets.get(src)
                && let Some(idx_s) = rhs.rsplit_once(", i32 ").map(|(_, t)| t.trim())
                && let Ok(delta) = idx_s.parse::<u32>()
            {
                offsets.insert(def.to_string(), base_off + delta);
            }
        } else if rhs.starts_with("load ptr,")
            && let Some(src) = ptr_src(rhs)
            && let Some(&off) = offsets.get(src)
        {
            hist_ptr_off = off;
            hist_ptr_gep = src.to_string();
            hist_ptr_ssa = def.to_string();
            header_scope_id = meta_id(raw, "alias.scope")
                .expect("ptr alias.scope")
                .to_string();
        } else if rhs.starts_with("load i32,")
            && let Some(src) = ptr_src(rhs)
            && let Some(&off) = offsets.get(src)
        {
            hist_len_off = off;
            hist_len_gep = src.to_string();
            hist_len_ssa = def.to_string();
        } else if rhs.starts_with("shl ") {
            bytes_ssa = def.to_string();
        }
    }

    assert!(!hist_ptr_ssa.is_empty(), "hist_ptr_ssa found");
    assert!(!hist_len_ssa.is_empty(), "hist_len_ssa found");
    assert!(!bytes_ssa.is_empty(), "bytes_ssa found");
    assert!(!memset_line.is_empty(), "memset_line found");

    FirInfo {
        self_param,
        struct_bytes,
        hist_ptr_off,
        hist_len_off,
        hist_ptr_gep,
        hist_len_gep,
        hist_ptr_ssa,
        hist_len_ssa,
        bytes_ssa,
        header_scope_id,
        memset_scope_id,
        attr_group,
        memset_line,
    }
}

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

#[allow(dead_code)]
pub struct Mutant {
    pub what: &'static str,
    pub ir: String,
    pub spec_override: Option<String>,
}

fn guard_memset(ir: &str, sym: &str, info: &FirInfo, prefix: &str, pred: &str) -> String {
    let body = key_gen_ir::body(ir, sym);
    let ms = info.memset_line.as_str();
    let ret = body
        .lines()
        .find(|l| strip_tail(l) == "ret void")
        .expect("ret void");
    let old = format!("{ms}\n{ret}");
    assert!(body.contains(&old), "contiguous memset + ret void");
    let repl = format!(
        "{prefix}  %mut.skip = icmp {pred}\n  br i1 %mut.skip, label %mut.done, label %mut.clear\n\nmut.clear:\n{ms}\n  br label %mut.done\n\nmut.done:\n  ret void"
    );
    let new_body = body.replacen(&old, &repl, 1);
    ir.replacen(body, &new_body, 1)
}

#[allow(dead_code)]
pub fn guarded_empty_equiv(ir: &str) -> String {
    let sym = reset_sym(ir);
    let info = inspect(ir, &sym);
    guard_memset(
        ir,
        &sym,
        &info,
        "",
        &format!("eq i32 %{}, 0", info.hist_len_ssa),
    )
}

pub fn mutants(ir: &str) -> Vec<Mutant> {
    let sym = reset_sym(ir);
    let info = inspect(ir, &sym);
    let len = &info.hist_len_ssa;
    let wrong_len_off = info.hist_ptr_off - 4;
    let len_gep_pat = format!("%{} = getelementptr ", info.hist_len_gep);
    let old_off_s = format!(", i32 {}", info.hist_len_off);
    let new_off_s = format!(", i32 {wrong_len_off}");
    vec![
        Mutant {
            what: "inverted empty guard skips non-empty clear",
            ir: guard_memset(ir, &sym, &info, "", &format!("ne i32 %{len}, 0")),
            spec_override: None,
        },
        Mutant {
            what: "skip clear when len <= 1",
            ir: guard_memset(ir, &sym, &info, "", &format!("ule i32 %{len}, 1")),
            spec_override: None,
        },
        Mutant {
            what: "skip clear when len >= 2",
            ir: guard_memset(ir, &sym, &info, "", &format!("uge i32 %{len}, 2")),
            spec_override: None,
        },
        Mutant {
            what: "clear only when len is odd",
            ir: guard_memset(
                ir,
                &sym,
                &info,
                &format!("  %mut.lsb = and i32 %{len}, 1\n"),
                "eq i32 %mut.lsb, 0",
            ),
            spec_override: None,
        },
        Mutant {
            what: "wrong length field offset (reads cap slot instead of len)",
            ir: edit_line(
                ir,
                &sym,
                |l| l.trim_start().starts_with(&len_gep_pat),
                |l| l.replacen(&old_off_s, &new_off_s, 1),
            ),
            spec_override: Some(format!(
                "{}@{}:{}:mut",
                info.self_param, info.hist_ptr_off, wrong_len_off
            )),
        },
    ]
}
