use recant_mir::ir::{BinOp, Block, Expr, FlagOp, Instr, Module};
use recant_mir::{lower, wf};
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::rewrite_cert::rewrite;
use recant_smt::solver::{self, Z3};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

struct TempCache(PathBuf);

impl TempCache {
    fn new(tag: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cold-rewrite-frame-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create cold cache dir");
        Self(dir)
    }

    fn cache(&self) -> Cache {
        Cache::at(&self.0, &solver::pin())
    }
}

impl Drop for TempCache {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_module(rel: &str) -> Module {
    let path = repo_root().join(rel);
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let prog =
        recant_syntax::parse_file_checked(&path, &src).unwrap_or_else(|d| panic!("{rel}: {d:?}"));
    lower::lower(&prog).unwrap_or_else(|e| panic!("{rel}: {e:?}"))
}

fn is_io(op: FlagOp) -> bool {
    matches!(
        op,
        FlagOp::InExch
            | FlagOp::InEnd
            | FlagOp::OutCommit
            | FlagOp::UnInExch
            | FlagOp::UnInEnd
            | FlagOp::UnOutCommit
    )
}

fn block_has_io(b: &Block) -> bool {
    b.body
        .iter()
        .any(|i| matches!(i, Instr::Flag { op, .. } if is_io(*op)))
}

fn block_has_call(b: &Block) -> bool {
    b.body.iter().any(|i| matches!(i, Instr::Call { .. }))
}

fn block_has_assert(b: &Block) -> bool {
    b.body
        .iter()
        .any(|i| matches!(i, Instr::Update { e, .. } if e.can_assert()))
}

fn block_has_update(b: &Block) -> bool {
    b.body.iter().any(|i| matches!(i, Instr::Update { .. }))
}

fn xor_first_update(m: &Module, want_call: bool, mask: u32) -> Module {
    let mut out = m.clone();
    let proc_count = out.procs.len();
    for idx in 0..=proc_count {
        let proc = if idx < proc_count {
            &mut out.procs[idx]
        } else {
            &mut out.main
        };
        for b in &mut proc.blocks {
            if b.head.values().len() < 100
                || block_has_io(b)
                || block_has_assert(b)
                || block_has_call(b) != want_call
                || !block_has_update(b)
            {
                continue;
            }
            if let Some(Instr::Update { e, .. }) = Arc::make_mut(b)
                .body
                .iter_mut()
                .find(|i| matches!(i, Instr::Update { .. }))
            {
                *e = Expr::Bin(BinOp::Xor, Box::new(e.clone()), Box::new(Expr::Lit(mask)));
                return out;
            }
        }
    }
    panic!("no matching wide block with want_call={want_call}");
}

fn count_head_decls(query: &str) -> usize {
    query
        .lines()
        .filter(|l| l.starts_with("(declare-const h"))
        .collect::<BTreeSet<_>>()
        .len()
}

fn auv_case(want_call: bool, mask: u32, tag: &str) -> (Module, Vec<Certificate>) {
    let base = load_module("spec/apps/auv_nav_tick.rc");
    let rewritten = xor_first_update(&base, want_call, mask);
    let cb = wf::check(&base).expect("base wf");
    let cr = wf::check(&rewritten).expect("rewritten wf");
    let certs = rewrite(&cb, &cr, tag).expect("rewrite certs");
    assert!(!certs.is_empty(), "{tag}: expected certs");
    (base, certs)
}

#[test]
fn auv_nav_tick_frame_projection_shrinks_call_free_and_call_blocks() {
    for want_call in [false, true] {
        let (base, certs) = auv_case(want_call, 0, if want_call { "call" } else { "pure" });
        let width = base.main.blocks[0].head.values().len();
        assert!(width > 1000, "expected wide auv store, got {width}");
        for c in &certs {
            let decls = count_head_decls(&c.query);
            assert!(
                decls < 64 && decls < width / 20,
                "{}: expected sharp frame reduction from {width}, got {decls} decls",
                c.name
            );
            assert!(
                c.query.len() < 40_000,
                "{}: expected compact query, got {} bytes",
                c.name,
                c.query.len()
            );
        }
    }
}

pub(crate) fn verify_with_solver() {
    let solver = Z3::from_env().expect("Z3: scripts/smt/setup.sh");
    let cache_dir = TempCache::new("auv");
    let cache = cache_dir.cache();
    for want_call in [false, true] {
        let tag = if want_call { "auv-call" } else { "auv-pure" };
        let (_, ok_cs) = auv_case(want_call, 0, tag);
        let t0 = Instant::now();
        for c in &ok_cs {
            let v = cert::prove_in(&solver, &cache, c, solver::ATTEMPT_RLIMIT).expect("decided");
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{}: {:?}",
                c.name,
                v.outcome
            );
        }
        let elapsed_ms = t0.elapsed().as_millis();
        let bytes: usize = ok_cs.iter().map(|c| c.query.len()).sum();
        let decls: usize = ok_cs.iter().map(|c| count_head_decls(&c.query)).sum();
        eprintln!(
            "{tag}: {} certs, {decls} head decls, {bytes} query bytes, {elapsed_ms} ms cold Z3",
            ok_cs.len()
        );

        let (_, bad_cs) = auv_case(want_call, 1, &format!("{tag}-bad"));
        for c in &bad_cs {
            let v = cert::prove_in(&solver, &cache, c, solver::ATTEMPT_RLIMIT).expect("decided");
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{}: {:?}",
                c.name,
                v.outcome
            );
        }
    }
}
