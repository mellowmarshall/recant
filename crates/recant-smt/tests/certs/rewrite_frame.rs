use crate::support::z3;
use recant_mir::ir::{
    BinOp, Block, Dir, Expr, Fork, Instr, Label, Link, Module, Proc, Region, UpdateOp, Value,
};
use recant_mir::{lower, wf};
use recant_smt::cert::{self, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::rewrite_cert::rewrite;
use recant_smt::solver;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

fn count_head_decls(query: &str) -> usize {
    query
        .lines()
        .filter(|l| l.starts_with("(declare-const h"))
        .collect::<BTreeSet<_>>()
        .len()
}

fn mk_call_module(
    vars: &[&str],
    main_head: Vec<Value>,
    main_body: Vec<Instr>,
    main_tail: Vec<Value>,
) -> Module {
    let callee = Proc {
        name: "id".into(),
        borrowed: vec![],
        blocks: vec![Arc::new(Block {
            head: Link::Ends((0..vars.len() as u32).map(Value).collect::<Vec<_>>().into()),
            body: Vec::new(),
            tail: Link::Ends((0..vars.len() as u32).map(Value).collect::<Vec<_>>().into()),
        })],
    };
    Module {
        vars: vars.iter().map(|s| (*s).to_owned()).collect(),
        procs: vec![callee],
        main: Proc {
            name: "main".into(),
            borrowed: vec![],
            blocks: vec![Arc::new(Block {
                head: Link::Ends(main_head.into()),
                body: main_body,
                tail: Link::Ends(main_tail.into()),
            })],
        },
    }
}

fn const_tail_fork_pair() -> (Module, Module) {
    let mk = |lit: u32| Module {
        vars: vec!["x".into()],
        procs: Vec::new(),
        main: Proc {
            name: "main".into(),
            borrowed: Vec::new(),
            blocks: vec![
                Arc::new(Block {
                    head: Link::Ends(vec![Value(0)].into()),
                    body: Vec::new(),
                    tail: Link::Fork(Fork {
                        cond: Expr::Lit(lit),
                        labels: [Label(0), Label(1)],
                        region: Region::If,
                        values: vec![Value(0)].into(),
                    }),
                }),
                Arc::new(Block {
                    head: Link::Jump(Label(0), vec![Value(1)].into()),
                    body: Vec::new(),
                    tail: Link::Jump(Label(2), vec![Value(1)].into()),
                }),
                Arc::new(Block {
                    head: Link::Jump(Label(1), vec![Value(2)].into()),
                    body: Vec::new(),
                    tail: Link::Jump(Label(3), vec![Value(2)].into()),
                }),
                Arc::new(Block {
                    head: Link::Fork(Fork {
                        cond: Expr::Lit(0),
                        labels: [Label(2), Label(3)],
                        region: Region::If,
                        values: vec![Value(3)].into(),
                    }),
                    body: Vec::new(),
                    tail: Link::Ends(vec![Value(3)].into()),
                }),
            ],
        },
    };
    (mk(0), mk(1))
}

#[test]
fn filter_showcase_frame_projection_shrinks_untouched_slots() {
    let filter = load_module("spec/lang/ed2027/filter_showcase.rc");
    let (filter_opt, _) = recant_opt::pipeline::optimize(&filter);
    let cs = rewrite(
        &wf::check(&filter).expect("wf"),
        &wf::check(&filter_opt).expect("wf"),
        "filter",
    )
    .expect("filter rewrite");
    assert!(!cs.is_empty());
    let max_width = filter
        .procs
        .iter()
        .chain([&filter.main])
        .flat_map(|p| p.blocks.iter())
        .map(|b| b.head.values().len())
        .max()
        .unwrap_or(0);
    assert!(
        cs.iter().any(|c| count_head_decls(&c.query) < max_width),
        "expected at least one filter_showcase block to drop untouched vars (max_width={max_width})"
    );
}

#[test]
fn asymmetric_call_slots_and_swaps_stay_sound_in_projection() {
    let call_pass = |args: Vec<Value>, res: Vec<Value>| Instr::Call {
        dir: Dir::Forward,
        proc: 0,
        args: args.into(),
        results: res.into(),
    };
    let asym_base = mk_call_module(
        &["a", "b", "c"],
        vec![Value(0), Value(1), Value(2)],
        vec![
            call_pass(
                vec![Value(0), Value(1), Value(2)],
                vec![Value(3), Value(4), Value(5)],
            ),
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(6),
                src: Value(3),
                e: Expr::Lit(0),
            },
        ],
        vec![Value(6), Value(4), Value(5)],
    );
    let asym_same = mk_call_module(
        &["a", "b", "c"],
        vec![Value(0), Value(1), Value(2)],
        vec![
            call_pass(
                vec![Value(0), Value(1), Value(2)],
                vec![Value(3), Value(4), Value(5)],
            ),
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(6),
                src: Value(3),
                e: Expr::Bin(BinOp::Xor, Box::new(Expr::Lit(1)), Box::new(Expr::Lit(1))),
            },
        ],
        vec![Value(6), Value(4), Value(5)],
    );
    let cs = rewrite(
        &wf::check(&asym_base).unwrap(),
        &wf::check(&asym_same).unwrap(),
        "asym",
    )
    .expect("asym certs");
    assert_eq!(cs.len(), 1);
    assert_eq!(count_head_decls(&cs[0].query), 0);
    assert!(
        cs[0]
            .query
            .contains("(declare-const call0_r0 (_ BitVec 32))")
    );
    assert!(!cs[0].query.contains("call0_r1"));

    let swap_a = mk_call_module(
        &["a", "b", "c"],
        vec![Value(0), Value(1), Value(2)],
        vec![call_pass(
            vec![Value(0), Value(1), Value(2)],
            vec![Value(3), Value(4), Value(5)],
        )],
        vec![Value(3), Value(4), Value(5)],
    );
    let swap_b = mk_call_module(
        &["a", "b", "c"],
        vec![Value(0), Value(1), Value(2)],
        vec![call_pass(
            vec![Value(1), Value(0), Value(2)],
            vec![Value(3), Value(4), Value(5)],
        )],
        vec![Value(3), Value(4), Value(5)],
    );
    let swap_cs = rewrite(
        &wf::check(&swap_a).unwrap(),
        &wf::check(&swap_b).unwrap(),
        "call-swap",
    )
    .expect("swap certs");
    assert_eq!(count_head_decls(&swap_cs[0].query), 2);
    assert!(swap_cs[0].query.contains("declare-const h0"));
    assert!(swap_cs[0].query.contains("declare-const h1"));
    assert!(!swap_cs[0].query.contains("declare-const h2"));

    let (fork_a, fork_b) = const_tail_fork_pair();
    let fork_cs = rewrite(
        &wf::check(&fork_a).unwrap(),
        &wf::check(&fork_b).unwrap(),
        "const-fork",
    )
    .expect("const fork certs");
    assert_eq!(fork_cs.len(), 1);
    assert_eq!(count_head_decls(&fork_cs[0].query), 0);
    assert_eq!(fork_cs[0].inputs.len(), 2);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn asymmetric_and_const_fork_frame_rewrites_refute_with_z3() {
    let solver = z3();
    let cache_dir = TempCache::new("smt");
    let cache = cache_dir.cache();
    let call_pass = |args: Vec<Value>, res: Vec<Value>| Instr::Call {
        dir: Dir::Forward,
        proc: 0,
        args: args.into(),
        results: res.into(),
    };
    let asym_a = mk_call_module(
        &["a", "b", "c"],
        vec![Value(0), Value(1), Value(2)],
        vec![
            call_pass(
                vec![Value(0), Value(1), Value(2)],
                vec![Value(3), Value(4), Value(5)],
            ),
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(6),
                src: Value(3),
                e: Expr::Lit(0),
            },
        ],
        vec![Value(6), Value(4), Value(5)],
    );
    let asym_bad = mk_call_module(
        &["a", "b", "c"],
        vec![Value(0), Value(1), Value(2)],
        vec![
            call_pass(
                vec![Value(0), Value(1), Value(2)],
                vec![Value(3), Value(4), Value(5)],
            ),
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(6),
                src: Value(3),
                e: Expr::Lit(1),
            },
        ],
        vec![Value(6), Value(4), Value(5)],
    );
    let asym_cs = rewrite(
        &wf::check(&asym_a).unwrap(),
        &wf::check(&asym_bad).unwrap(),
        "asym-bad",
    )
    .expect("asym bad");
    assert!(matches!(
        cert::prove_in(&solver, &cache, &asym_cs[0], solver::ATTEMPT_RLIMIT)
            .expect("decided")
            .outcome,
        Outcome::Refuted(_)
    ));

    let swap_a = mk_call_module(
        &["a", "b", "c"],
        vec![Value(0), Value(1), Value(2)],
        vec![call_pass(
            vec![Value(0), Value(1), Value(2)],
            vec![Value(3), Value(4), Value(5)],
        )],
        vec![Value(3), Value(4), Value(5)],
    );
    let swap_b = mk_call_module(
        &["a", "b", "c"],
        vec![Value(0), Value(1), Value(2)],
        vec![call_pass(
            vec![Value(1), Value(0), Value(2)],
            vec![Value(3), Value(4), Value(5)],
        )],
        vec![Value(3), Value(4), Value(5)],
    );
    let swap_cs = rewrite(
        &wf::check(&swap_a).unwrap(),
        &wf::check(&swap_b).unwrap(),
        "swap-bad",
    )
    .expect("swap bad");
    assert!(matches!(
        cert::prove_in(&solver, &cache, &swap_cs[0], solver::ATTEMPT_RLIMIT)
            .expect("decided")
            .outcome,
        Outcome::Refuted(_)
    ));

    let (fork_a, fork_b) = const_tail_fork_pair();
    let fork_cs = rewrite(
        &wf::check(&fork_a).unwrap(),
        &wf::check(&fork_b).unwrap(),
        "const-fork-bad",
    )
    .expect("const fork bad");
    assert!(matches!(
        cert::prove_in(&solver, &cache, &fork_cs[0], solver::ATTEMPT_RLIMIT)
            .expect("decided")
            .outcome,
        Outcome::Refuted(_)
    ));
}
