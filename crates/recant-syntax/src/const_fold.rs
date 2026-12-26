use recant_ast::ast::{ExprKind, Program, Stmt, StmtKind, UpdateOp};
use recant_ast::diag::Diagnostic;
use std::collections::HashSet;
use std::path::Path;

#[path = "const_fold_eval.rs"]
mod eval;
#[path = "const_fold_render.rs"]
mod render;

/// Options for early simplification of a desugared core program.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FoldConfig {
    /// Replace zero add, subtract and xor updates of always-live variables with skip.
    pub fold_noop_updates: bool,
}

/// Counts for one folding pass, including nested statements in all procedures.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FoldReport {
    /// Nonliteral expressions replaced by literals, including wide lanes.
    pub exprs_folded: usize,
    /// Constant wide lanes replaced by literals.
    pub wide_ops_folded: usize,
    /// Operators removed while retaining their nonconstant operand.
    pub identities_simplified: usize,
    /// Zero updates replaced by skip.
    pub noop_updates_eliminated: usize,
    /// Conditionals replaced by the arm selected in both directions.
    pub constant_branches_collapsed: usize,
    /// Invalid constant operations and mismatched constant assertions retained.
    pub traps_preserved: usize,
    /// Statement count before simplification, including discarded arms.
    pub stmts_before: usize,
    /// Statement count after simplification, including skips.
    pub stmts_after: usize,
}

/// Parse and fold a string. The ordinary parser never applies this pass.
pub fn parse_folded(
    src: &str,
    config: FoldConfig,
) -> Result<(Program, FoldReport), Vec<Diagnostic>> {
    let mut program = crate::parse(src)?;
    let report = fold_program(&mut program, config);
    Ok((program, report))
}

/// Parse a file and fold its assembled program, including imported procedures.
pub fn parse_file_folded(
    path: &Path,
    src: &str,
    config: FoldConfig,
) -> Result<(Program, FoldReport), Vec<Diagnostic>> {
    let mut program = crate::parse_file(path, src)?;
    let report = fold_program(&mut program, config);
    Ok((program, report))
}

/// Fold checked core expressions in place. Leave an ill-formed program intact
/// so removing an arm or write cannot conceal a binding or reversibility error.
/// Store variables start live. Any park or wake anywhere in the program
/// disqualifies its variable from write removal, including across inverse calls.
pub fn fold_program(program: &mut Program, config: FoldConfig) -> FoldReport {
    let mut pass = Pass {
        config,
        parked: HashSet::new(),
        report: FoldReport::default(),
    };
    for proc in &program.procs {
        pass.inspect(&proc.body);
    }
    if recant_ast::check::check(program).is_err() {
        pass.report.stmts_after = pass.report.stmts_before;
        return pass.report;
    }
    for proc in &mut program.procs {
        pass.body(&mut proc.body);
    }
    pass.report
}

struct Pass {
    config: FoldConfig,
    parked: HashSet<String>,
    report: FoldReport,
}

impl Pass {
    fn inspect(&mut self, body: &[Stmt]) {
        self.report.stmts_before += body.len();
        for stmt in body {
            match &stmt.kind {
                StmtKind::Park { x, .. } | StmtKind::Wake { x, .. }
                    if self.config.fold_noop_updates =>
                {
                    self.parked.insert(x.text.clone());
                }
                StmtKind::If { t, f, .. } | StmtKind::Loop { b: t, r: f, .. } => {
                    self.inspect(t);
                    self.inspect(f);
                }
                _ => {}
            }
        }
    }

    fn body(&mut self, body: &mut Vec<Stmt>) {
        let mut out = Vec::with_capacity(body.len());
        for mut stmt in std::mem::take(body) {
            match &mut stmt.kind {
                StmtKind::Update { op, x, e } => {
                    self.report.fold_expr(e);
                    if self.config.fold_noop_updates
                        && matches!(op, UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor)
                        && matches!(e.kind, ExprKind::Lit(0))
                        && !self.parked.contains(&x.text)
                    {
                        stmt.kind = StmtKind::Skip;
                        self.report.noop_updates_eliminated += 1;
                    }
                }
                StmtKind::Mem { e, .. } => self.report.fold_expr(e),
                StmtKind::If { c, t, f, d } => {
                    self.report.fold_expr(c);
                    self.report.fold_expr(d);
                    if let (ExprKind::Lit(entry), ExprKind::Lit(exit)) = (&c.kind, &d.kind) {
                        if (*entry != 0) == (*exit != 0) {
                            self.report.constant_branches_collapsed += 1;
                            let arm = if *entry != 0 { t } else { f };
                            self.body(arm);
                            out.append(arm);
                            continue;
                        }
                        self.report.traps_preserved += 1;
                    }
                    self.body(t);
                    self.body(f);
                }
                StmtKind::Loop { a, b, r, c } => {
                    self.report.fold_expr(a);
                    self.body(b);
                    self.body(r);
                    self.report.fold_expr(c);
                }
                StmtKind::Skip
                | StmtKind::Swap(..)
                | StmtKind::Park { .. }
                | StmtKind::Wake { .. }
                | StmtKind::Burn(_)
                | StmtKind::Call(_)
                | StmtKind::Uncall(_)
                | StmtKind::InExch(_)
                | StmtKind::InEnd(_)
                | StmtKind::OutCommit(_) => {}
            }
            self.report.stmts_after += 1;
            out.push(stmt);
        }
        *body = out;
    }
}
