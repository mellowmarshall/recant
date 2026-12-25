//! Shared test harness for consolidated `recant-syntax` integration tests.

use recant_ast::ast::{MemOp, Program, Stmt, StmtKind};
use recant_ast::diag::{Code, Diagnostic};
use recant_syntax::{contracts, parse_checked, parse_file_checked};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct TempDir {
    pub(crate) path: PathBuf,
}

impl TempDir {
    pub(crate) fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("recant-syntax-{tag}-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir { path: dir }
    }

    pub(crate) fn write(&self, rel: &str, content: &str) -> PathBuf {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(&full, content).expect("write temp rc file");
        full
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(crate) fn parse_temp(path: &Path) -> Result<Program, Vec<Diagnostic>> {
    let src = std::fs::read_to_string(path).expect("read temp file");
    parse_file_checked(path, &src)
}

pub(crate) fn ed2027_with(prelude: &str, decls: &str, body: &str) -> String {
    format!("{prelude}{decls}\nout: u32\nfn main() {{\n  {body}\n}}\n")
}

pub(crate) fn ed2027_decls(decls: &str) -> String {
    ed2027_with("edition \"2027\"\n", decls, "out += 1")
}

pub(crate) fn check_ok(src: &str) -> Program {
    parse_checked(src).unwrap_or_else(|ds| panic!("{src}\n{ds:?}"))
}

pub(crate) fn check_decls(prelude: &str, decls: &str) {
    check_ok(&ed2027_with(prelude, decls, "out += 1"));
}

pub(crate) fn check_holds(prelude: &str, assertions: &[&str]) {
    for assertion in assertions {
        check_decls(prelude, &format!("const assert {assertion}"));
    }
}

pub(crate) fn check_terms(prelude: &str, label: &str, terms: &[String]) {
    let decls: String = terms
        .chunks(16)
        .map(|chunk| format!("const assert {}\n", chunk.join(" && ")))
        .collect();
    let program = ed2027_with(prelude, &decls, "out += 1");
    parse_checked(&program).unwrap_or_else(|ds| panic!("{label}: {ds:?}\n{decls}"));
}

pub(crate) fn reject_code(src: &str, code: Code) -> Vec<Diagnostic> {
    let ds = parse_checked(src).expect_err(src);
    assert!(
        ds.iter().any(|d| d.code == code),
        "expected {code:?} for:\n{src}\ngot: {ds:?}"
    );
    ds
}

pub(crate) fn reject_msg(src: &str, code: Code, needle: &str) -> Vec<Diagnostic> {
    let ds = parse_checked(src).expect_err(src);
    let matches = |d: &Diagnostic| d.code == code && d.message.contains(needle);
    assert!(
        ds.iter().any(matches),
        "expected {code:?} containing {needle:?} for:\n{src}\ngot: {ds:?}"
    );
    ds
}

pub(crate) fn reject_const(prelude: &str, decls: &str, needle: &str) {
    let src = ed2027_with(prelude, decls, "out += 1");
    reject_msg(&src, Code::InvalidConst, needle);
}

pub(crate) fn reject_const_code(prelude: &str, decls: &str) {
    let src = ed2027_with(prelude, decls, "out += 1");
    reject_code(&src, Code::InvalidConst);
}

pub(crate) fn reject_clean(src: &str, expected: Code) {
    let errors = reject_code(src, expected);
    for d in &errors {
        assert!(
            d.span.start <= d.span.end && d.span.end <= src.len(),
            "invalid span {d:?} for:\n{src}"
        );
        assert!(
            !d.message.contains("$indexed") && !d.message.contains("$local"),
            "internal slot leaked in diagnostic {d:?}"
        );
    }
}

pub(crate) fn check_with_lib(lib: &str, src: &str) -> Program {
    let read = |path: &Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    let path = Path::new("main.rc");
    let res = contracts::parse_file_with(path, src, &read);
    let contracted = res.unwrap_or_else(|ds| panic!("{src}\n{ds:?}"));
    contracted.program
}

pub(crate) fn parse_err_with_lib(lib: &str, src: &str) -> Vec<Diagnostic> {
    let read = |path: &Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    let path = Path::new("main.rc");
    contracts::parse_file_with(path, src, &read).expect_err(src)
}

pub(crate) fn collect_mem_ops(stmts: &[Stmt], out: &mut Vec<MemOp>) {
    for st in stmts {
        match &st.kind {
            StmtKind::Mem { op, .. } => out.push(*op),
            StmtKind::If { t, f, .. } => {
                collect_mem_ops(t, out);
                collect_mem_ops(f, out);
            }
            StmtKind::Loop { b, r, .. } => {
                collect_mem_ops(b, out);
                collect_mem_ops(r, out);
            }
            _ => {}
        }
    }
}
