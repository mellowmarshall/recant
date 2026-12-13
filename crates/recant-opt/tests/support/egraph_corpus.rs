use recant_ast::diag::Code;
use recant_mir::ir::{Expr, Instr, Module};
use recant_opt::pass::Place;
use recant_opt::shape::Shape;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct Program {
    pub name: String,
    pub module: Module,
}

pub fn programs() -> Vec<Program> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang");
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in ["examples", "examples/scoped", "ed2027"] {
        let mut here: Vec<PathBuf> = std::fs::read_dir(root.join(dir))
            .expect("the examples")
            .map(|e| e.expect("an entry").path())
            .filter(|p| p.extension().is_some_and(|x| x == "rc"))
            .collect();
        here.sort();
        files.extend(here);
    }
    files
        .iter()
        .filter_map(|path| {
            let name = path.strip_prefix(&root).expect("under spec/lang");
            let name = name.display().to_string();
            let src = std::fs::read_to_string(path).expect("readable");
            let ast = match recant_syntax::parse_file_checked(path, &src) {
                Err(d) if d.iter().all(|d| d.code == Code::NoMain) => return None,
                parsed => parsed.unwrap_or_else(|d| panic!("{name}: {d:?}")),
            };
            let module = recant_mir::lower::lower(&ast).unwrap_or_else(|d| panic!("{name}: {d:?}"));
            Some(Program { name, module })
        })
        .collect()
}

pub fn operands(programs: &[Program]) -> Vec<Expr> {
    let (mut seen, mut out) = (HashSet::new(), Vec::new());
    for m in programs.iter().map(|p| &p.module) {
        for place in Place::all(m) {
            for i in place.of(m).blocks.iter().flat_map(|b| &b.body) {
                if let Instr::Update { e, .. } = i
                    && !matches!(e, Expr::Val(_))
                    && !e.can_assert()
                {
                    let expr = Shape::of(e).expr;
                    if seen.insert(expr.clone()) {
                        out.push(expr);
                    }
                }
            }
        }
    }
    out
}
