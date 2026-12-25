use crate::arrays::ArrayAccessKind;
use crate::params::{Arg, RawProc, RawStmt, VarKind};
use crate::structs::StructLayout;
use recant_ast::ast::{Stmt, StmtKind};
use recant_ast::check::MAIN;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct SymId(u32);

#[derive(Default)]
pub(super) struct SymInterner {
    to_id: HashMap<String, SymId>,
    to_str: Vec<String>,
}

impl SymInterner {
    pub(super) fn intern(&mut self, s: &str) -> SymId {
        if let Some(&id) = self.to_id.get(s) {
            return id;
        }
        let id = SymId(self.to_str.len() as u32);
        let owned = s.to_owned();
        self.to_str.push(owned.clone());
        self.to_id.insert(owned, id);
        id
    }

    pub(super) fn get(&self, s: &str) -> Option<SymId> {
        self.to_id.get(s).copied()
    }

    pub(super) fn resolve(&self, id: SymId) -> &str {
        &self.to_str[id.0 as usize]
    }
}

#[derive(Default)]
pub(super) struct ProcWrites {
    pub(super) globals: HashSet<SymId>,
    pub(super) param_fields: HashSet<(usize, Option<SymId>)>,
}

pub(crate) struct WriteTable {
    pub(super) interner: SymInterner,
    pub(super) by_name: HashMap<String, usize>,
    pub(super) param_counts: Vec<usize>,
    pub(super) param_maps: Vec<HashMap<String, usize>>,
    pub(super) writes: Vec<ProcWrites>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum DirectTarget {
    Global(SymId),
    Param(usize, Option<SymId>),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum ArgTransfer {
    Scalar {
        param: usize,
        target: DirectTarget,
    },
    Instance {
        param: usize,
        key: SymId,
    },
    ParamDirect {
        param: usize,
        caller: usize,
    },
    ParamPrefixed {
        param: usize,
        caller: usize,
        pre: SymId,
    },
    LocalStruct {
        param: usize,
        base: SymId,
    },
}

impl ArgTransfer {
    pub(super) fn callee_param(&self) -> usize {
        match *self {
            Self::Scalar { param, .. }
            | Self::Instance { param, .. }
            | Self::ParamDirect { param, .. }
            | Self::ParamPrefixed { param, .. }
            | Self::LocalStruct { param, .. } => param,
        }
    }
}

pub(super) struct CallEdge {
    pub(super) dst: usize,
    pub(super) transfers: Vec<ArgTransfer>,
}

#[derive(Default)]
pub(super) struct ProcSummary {
    pub(super) edges: Vec<CallEdge>,
    edge_index: HashMap<usize, usize>,
    seen_transfers: HashSet<(usize, ArgTransfer)>,
}

impl ProcSummary {
    fn add_callee(&mut self, dst: usize) -> usize {
        if let Some(&pos) = self.edge_index.get(&dst) {
            return pos;
        }
        let pos = self.edges.len();
        self.edges.push(CallEdge {
            dst,
            transfers: Vec::new(),
        });
        self.edge_index.insert(dst, pos);
        pos
    }

    fn add_transfer(&mut self, dst: usize, transfer: ArgTransfer) {
        let pos = self.add_callee(dst);
        if self.seen_transfers.insert((dst, transfer)) {
            self.edges[pos].transfers.push(transfer);
        }
    }
}

pub(super) fn classify_direct(
    name: &str,
    pmap: &HashMap<String, usize>,
    interner: &mut SymInterner,
) -> DirectTarget {
    if let Some(&k) = pmap.get(name) {
        DirectTarget::Param(k, None)
    } else if let Some((base, field)) = name.split_once('.')
        && let Some(&k) = pmap.get(base)
    {
        DirectTarget::Param(k, Some(interner.intern(field)))
    } else {
        DirectTarget::Global(interner.intern(name))
    }
}

fn struct_instance_transfer(
    structs: &StructLayout,
    interner: &mut SymInterner,
    k: usize,
    key: &str,
) -> Option<ArgTransfer> {
    if !structs.instances.contains_key(key) {
        return None;
    }
    Some(ArgTransfer::Instance {
        param: k,
        key: interner.intern(key),
    })
}

struct SummaryBuilder<'a> {
    by_name: &'a HashMap<String, usize>,
    param_counts: &'a [usize],
    param_maps: &'a [HashMap<String, usize>],
    structs: &'a StructLayout,
    interner: &'a mut SymInterner,
}

impl SummaryBuilder<'_> {
    fn extract_proc(
        &mut self,
        proc_idx: usize,
        body: &[RawStmt],
        direct: &mut ProcWrites,
        summary: &mut ProcSummary,
    ) {
        for s in body {
            match s {
                RawStmt::PendingWith(w) => {
                    self.extract_proc(proc_idx, &w.block.setup, direct, summary);
                    self.extract_proc(proc_idx, &w.block.body, direct, summary);
                }
                RawStmt::Core(st) => {
                    self.extract_core(proc_idx, st, direct, summary);
                }
                RawStmt::If { t, f, .. } => {
                    self.extract_proc(proc_idx, t, direct, summary);
                    self.extract_proc(proc_idx, f, direct, summary);
                }
                RawStmt::Loop { b, r, .. } => {
                    self.extract_proc(proc_idx, b, direct, summary);
                    self.extract_proc(proc_idx, r, direct, summary);
                }
                RawStmt::ArrayAccess { kind, .. } => {
                    let name = match kind {
                        ArrayAccessKind::Mem { x, .. } | ArrayAccessKind::Counted { x, .. } => {
                            x.text.as_str()
                        }
                        ArrayAccessKind::Update { slot, .. } => slot.text.as_str(),
                    };
                    self.record_direct(proc_idx, name, direct);
                }
                RawStmt::Call { proc, args, .. } => {
                    self.record_call(proc_idx, &proc.text, args, summary);
                }
            }
        }
    }

    fn extract_core(
        &mut self,
        proc_idx: usize,
        st: &Stmt,
        direct: &mut ProcWrites,
        summary: &mut ProcSummary,
    ) {
        match &st.kind {
            StmtKind::Skip
            | StmtKind::Park { .. }
            | StmtKind::Wake { .. }
            | StmtKind::OutCommit(_) => {}
            StmtKind::Update { x, .. }
            | StmtKind::Mem { x, .. }
            | StmtKind::Burn(x)
            | StmtKind::InExch(x)
            | StmtKind::InEnd(x) => {
                self.record_direct(proc_idx, &x.text, direct);
            }
            StmtKind::Swap(x, y) => {
                self.record_direct(proc_idx, &x.text, direct);
                self.record_direct(proc_idx, &y.text, direct);
            }
            StmtKind::If { t, f, .. } => {
                for s in t {
                    self.extract_core(proc_idx, s, direct, summary);
                }
                for s in f {
                    self.extract_core(proc_idx, s, direct, summary);
                }
            }
            StmtKind::Loop { b, r, .. } => {
                for s in b {
                    self.extract_core(proc_idx, s, direct, summary);
                }
                for s in r {
                    self.extract_core(proc_idx, s, direct, summary);
                }
            }
            StmtKind::Call(p) | StmtKind::Uncall(p) => {
                if p.text != MAIN
                    && let Some(&dst) = self.by_name.get(p.text.as_str())
                {
                    summary.add_callee(dst);
                }
            }
        }
    }

    fn record_direct(&mut self, proc_idx: usize, name: &str, direct: &mut ProcWrites) {
        match classify_direct(name, &self.param_maps[proc_idx], self.interner) {
            DirectTarget::Global(sym) => {
                direct.globals.insert(sym);
            }
            DirectTarget::Param(k, field) => {
                direct.param_fields.insert((k, field));
            }
        }
    }

    fn record_call(
        &mut self,
        proc_idx: usize,
        proc_name: &str,
        args: &[Arg],
        summary: &mut ProcSummary,
    ) {
        if proc_name == MAIN {
            return;
        }
        let Some(&dst) = self.by_name.get(proc_name) else {
            return;
        };
        summary.add_callee(dst);
        if args.len() != self.param_counts[dst] {
            return;
        }
        let pmap = &self.param_maps[proc_idx];
        for (k, arg) in args.iter().enumerate() {
            let transfer = match &arg.kind {
                VarKind::Global(_)
                | VarKind::GlobalField(_)
                | VarKind::Local { .. }
                | VarKind::Param(_)
                | VarKind::ParamField(_) => Some(ArgTransfer::Scalar {
                    param: k,
                    target: classify_direct(&arg.name.text, pmap, self.interner),
                }),
                VarKind::GlobalStruct(_) => {
                    struct_instance_transfer(self.structs, self.interner, k, &arg.name.text)
                }
                VarKind::StructParam(_) if self.structs.payloads.contains(&arg.name.text) => {
                    struct_instance_transfer(self.structs, self.interner, k, &arg.name.text)
                }
                VarKind::StructParam(_) => {
                    let text = arg.name.text.as_str();
                    if let Some(&caller) = pmap.get(text) {
                        Some(ArgTransfer::ParamDirect { param: k, caller })
                    } else if let Some((base, prefix)) = text.split_once('.')
                        && let Some(&caller) = pmap.get(base)
                    {
                        Some(ArgTransfer::ParamPrefixed {
                            param: k,
                            caller,
                            pre: self.interner.intern(prefix),
                        })
                    } else {
                        Some(ArgTransfer::LocalStruct {
                            param: k,
                            base: self.interner.intern(text),
                        })
                    }
                }
                _ => None,
            };
            if let Some(t) = transfer {
                summary.add_transfer(dst, t);
            }
        }
    }
}

impl WriteTable {
    pub(super) fn extract(procs: &[RawProc], structs: &StructLayout) -> (Self, Vec<ProcSummary>) {
        let n = procs.len();
        let mut by_name = HashMap::with_capacity(n);
        for (i, p) in procs.iter().enumerate() {
            by_name.entry(p.name.text.clone()).or_insert(i);
        }
        let param_counts: Vec<usize> = procs.iter().map(|p| p.params.len()).collect();
        let param_maps: Vec<HashMap<String, usize>> = procs
            .iter()
            .map(|p| {
                p.params
                    .iter()
                    .enumerate()
                    .map(|(k, param)| (param.name.text.clone(), k))
                    .collect()
            })
            .collect();
        let mut interner = SymInterner::default();
        let mut writes: Vec<ProcWrites> = (0..n).map(|_| ProcWrites::default()).collect();
        let mut summaries: Vec<ProcSummary> = (0..n).map(|_| ProcSummary::default()).collect();
        {
            let mut builder = SummaryBuilder {
                by_name: &by_name,
                param_counts: &param_counts,
                param_maps: &param_maps,
                structs,
                interner: &mut interner,
            };
            for (i, p) in procs.iter().enumerate() {
                builder.extract_proc(i, &p.body, &mut writes[i], &mut summaries[i]);
            }
        }
        for summary in &mut summaries {
            for edge in &mut summary.edges {
                let transfers = &mut edge.transfers;
                transfers.sort_unstable_by_key(ArgTransfer::callee_param);
            }
        }
        (
            Self {
                interner,
                by_name,
                param_counts,
                param_maps,
                writes,
            },
            summaries,
        )
    }

    pub(super) fn proc_writes_global(&self, proc_idx: usize, name: &str) -> bool {
        self.interner
            .get(name)
            .is_some_and(|id| self.writes[proc_idx].globals.contains(&id))
    }
}
