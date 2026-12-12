use super::rules::children;
use super::uncompute::{
    Analyzer, Binding, Borrow, Context, Location, ParamInfo, ProcInfo, Scope, Summary, read_borrow,
};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule as Syntax;
use std::collections::BTreeSet;

impl<'a> Analyzer<'a> {
    pub(super) fn collect_headers(&mut self) {
        let mut alias_defs = Vec::new();
        let mut struct_defs = Vec::new();
        let mut nodes = vec![self.tree];
        while let Some(node) = nodes.pop() {
            match node.rule {
                Syntax::TypeAlias => alias_defs.push(node),
                Syntax::StructDefinition => struct_defs.push(node),
                _ => {}
            }
            nodes.extend(&node.kids);
        }
        for _ in 0..alias_defs.len() {
            for def in &alias_defs {
                if let (Some(name), Some(ty)) = (
                    children(def, Syntax::Identifier).next(),
                    children(def, Syntax::ModernType).next(),
                ) && let Some(target) = self.extract_named_type(ty)
                {
                    let resolved = self.resolve_alias(&target);
                    self.type_aliases.insert(self.ident_text(name), resolved);
                }
            }
        }
        for def in struct_defs {
            self.collect_struct_fields(def);
        }
        for header in children(self.tree, Syntax::ModuleHeader) {
            for decl in children(header, Syntax::Declaration) {
                if let Some((name, ty)) = self.decl_type(decl, None) {
                    self.global_types.insert(name, ty);
                }
            }
        }
    }

    fn collect_struct_fields(&mut self, node: &Cst) {
        let Some(struct_name) = children(node, Syntax::Identifier).next() else {
            return;
        };
        let struct_name = self.ident_text(struct_name);
        for list in children(node, Syntax::FieldList) {
            for field in children(list, Syntax::FieldDeclaration) {
                if let Some((fname, fty)) = self.decl_type(field, None) {
                    self.struct_fields.insert((struct_name.clone(), fname), fty);
                }
            }
        }
    }

    fn decl_type(&self, wrapper: &Cst, impl_type: Option<&str>) -> Option<(String, String)> {
        let decl = wrapper.kids.first()?;
        match decl.rule {
            Syntax::StructDeclaration | Syntax::EnumDeclaration => {
                let ids: Vec<_> = children(decl, Syntax::Identifier).collect();
                let [ty, name] = ids.as_slice() else {
                    return None;
                };
                Some((
                    self.ident_text(name),
                    self.resolve_type_name(&self.ident_text(ty), impl_type),
                ))
            }
            Syntax::ArrayDeclaration => {
                let name = children(decl, Syntax::Identifier).next()?;
                let ty = self.extract_named_type(decl)?;
                Some((
                    self.ident_text(name),
                    self.resolve_type_name(&ty, impl_type),
                ))
            }
            _ => None,
        }
    }

    pub(super) fn extract_named_type(&self, node: &Cst) -> Option<String> {
        if node.rule == Syntax::ModernNamedType {
            return children(node, Syntax::Identifier)
                .next()
                .map(|id| self.ident_text(id));
        }
        if matches!(node.rule, Syntax::ScalarType | Syntax::ModernTupleType) {
            return None;
        }
        for child in &node.kids {
            if let Some(found) = self.extract_named_type(child) {
                return Some(found);
            }
        }
        None
    }

    pub(super) fn resolve_alias(&self, name: &str) -> String {
        let mut cur = name;
        for _ in 0..=self.type_aliases.len() {
            match self.type_aliases.get(cur) {
                Some(next) if next != cur => cur = next,
                _ => break,
            }
        }
        cur.to_string()
    }

    fn resolve_type_name(&self, raw: &str, impl_type: Option<&str>) -> String {
        if raw == "Self"
            && let Some(ty) = impl_type
        {
            return ty.to_string();
        }
        self.resolve_alias(raw)
    }

    pub(super) fn collect_procs(&mut self) {
        for child in &self.tree.kids {
            match child.rule {
                Syntax::Procedure => self.add_proc(child, None, BTreeSet::new()),
                Syntax::ImplBlock => {
                    let impl_ty = children(child, Syntax::Identifier)
                        .next()
                        .map(|id| self.resolve_alias(&self.ident_text(id)));
                    let mut impl_const_params = BTreeSet::new();
                    self.collect_const_params(child, &mut impl_const_params);
                    for proc in children(child, Syntax::Procedure) {
                        self.add_proc(proc, impl_ty.clone(), impl_const_params.clone());
                    }
                }
                _ => {}
            }
        }
        self.sums = vec![Summary::default(); self.procs.len()];
    }

    fn collect_const_params(&self, node: &Cst, out: &mut BTreeSet<String>) {
        for params in children(node, Syntax::ConstParameters) {
            for param in children(params, Syntax::ConstParameter) {
                if let Some(id) = children(param, Syntax::Identifier).next() {
                    out.insert(self.ident_text(id));
                }
            }
        }
    }

    fn add_proc(
        &mut self,
        proc: &'a Cst,
        impl_type: Option<String>,
        mut const_params: BTreeSet<String>,
    ) {
        let Some(name_node) = children(proc, Syntax::Identifier).next() else {
            return;
        };
        let name = self.ident_text(name_node);
        let key = match &impl_type {
            Some(ty) => format!("{ty}::{name}"),
            None => name,
        };
        self.collect_const_params(proc, &mut const_params);
        let mut params = Vec::new();
        for list in children(proc, Syntax::ParameterList) {
            for param in &list.kids {
                match param.rule {
                    Syntax::ReceiverParameter => {
                        params.push(ParamInfo {
                            name: "self".to_string(),
                            borrow: read_borrow(param),
                            ty: impl_type.clone(),
                        });
                    }
                    Syntax::Parameter => {
                        if let Some(info) = self.read_param(param, impl_type.as_deref()) {
                            params.push(info);
                        }
                    }
                    _ => {}
                }
            }
        }
        let body = children(proc, Syntax::Statements).next();
        let idx = self.procs.len();
        self.procs.push(ProcInfo {
            impl_type,
            const_params,
            params,
            body,
        });
        self.by_name.entry(key).or_insert(idx);
    }

    fn read_param(&self, param: &Cst, impl_type: Option<&str>) -> Option<ParamInfo> {
        let decl_wrap = children(param, Syntax::ParameterDeclaration).next()?;
        let decl = decl_wrap.kids.first()?;
        let borrow = read_borrow(param);
        let (name, ty) = match decl.rule {
            Syntax::StructDeclaration | Syntax::EnumDeclaration => {
                let ids: Vec<_> = children(decl, Syntax::Identifier).collect();
                let [ty, name] = ids.as_slice() else {
                    return None;
                };
                (
                    self.ident_text(name),
                    Some(self.resolve_type_name(&self.ident_text(ty), impl_type)),
                )
            }
            Syntax::ArrayDeclaration => {
                let name = children(decl, Syntax::Identifier).next()?;
                let ty = self
                    .extract_named_type(decl)
                    .map(|t| self.resolve_type_name(&t, impl_type));
                (self.ident_text(name), ty)
            }
            Syntax::VariableDeclaration => {
                let name = children(decl, Syntax::Identifier).next()?;
                (self.ident_text(name), None)
            }
            _ => return None,
        };
        Some(ParamInfo { name, borrow, ty })
    }

    pub(super) fn proc_context(&self, proc_idx: usize) -> Context {
        let proc = &self.procs[proc_idx];
        let mut ctx = Context {
            impl_type: proc.impl_type.clone(),
            const_params: proc.const_params.clone(),
            runtime_bindings: BTreeSet::new(),
            shared_params: BTreeSet::new(),
            var_types: self.global_types.clone(),
            scope: Scope::default(),
        };
        for p in &proc.params {
            ctx.const_params.remove(&p.name);
            ctx.runtime_bindings.insert(p.name.clone());
            if p.borrow == Borrow::Shared {
                ctx.shared_params.insert(p.name.clone());
            }
            if let Some(ty) = &p.ty {
                ctx.var_types.insert(p.name.clone(), ty.clone());
            } else {
                ctx.var_types.remove(&p.name);
            }
        }
        ctx
    }

    pub(super) fn context_at(&self, target: &Cst) -> Context {
        let mut ctx = Context {
            impl_type: None,
            const_params: BTreeSet::new(),
            runtime_bindings: BTreeSet::new(),
            shared_params: BTreeSet::new(),
            var_types: self.global_types.clone(),
            scope: Scope::default(),
        };
        self.descend_context(self.tree, target, &mut ctx);
        ctx
    }

    fn descend_context(&self, node: &Cst, target: &Cst, ctx: &mut Context) -> bool {
        if node.start == target.start && node.end == target.end && node.rule == target.rule {
            return true;
        }
        if target.start < node.start || target.end > node.end {
            return false;
        }
        match node.rule {
            Syntax::ImplBlock => {
                ctx.impl_type = children(node, Syntax::Identifier)
                    .next()
                    .map(|id| self.resolve_alias(&self.ident_text(id)));
            }
            Syntax::Procedure => {
                if let Some(idx) = self.procs.iter().position(|p| {
                    p.body
                        .is_some_and(|b| b.start >= node.start && b.end <= node.end)
                }) {
                    *ctx = self.proc_context(idx);
                }
            }
            Syntax::LocalStatement => {
                if let Some(name) = children(node, Syntax::Identifier).next() {
                    let name = self.ident_text(name);
                    self.update_local_type(node, &name, ctx);
                }
            }
            Syntax::ForStatement => {
                if let Some(name) = children(node, Syntax::Identifier).next() {
                    let name = self.ident_text(name);
                    ctx.const_params.remove(&name);
                    ctx.runtime_bindings.insert(name.clone());
                    ctx.shared_params.remove(&name);
                    ctx.scope.bindings.remove(&name);
                    ctx.var_types.remove(&name);
                }
            }
            Syntax::Statements => {
                for stmt in children(node, Syntax::Statement) {
                    if target.start >= stmt.start && target.end <= stmt.end {
                        return self.descend_context(stmt, target, ctx);
                    }
                    self.note_let_binding(stmt, ctx);
                }
                return false;
            }
            Syntax::WithStatement => {
                let blocks: Vec<_> = children(node, Syntax::Statements).collect();
                if let [setup, body] = blocks.as_slice() {
                    if target.start >= setup.start && target.end <= setup.end {
                        return self.descend_context(setup, target, ctx);
                    }
                    if target.start >= body.start && target.end <= body.end {
                        for stmt in children(setup, Syntax::Statement) {
                            self.note_let_binding(stmt, ctx);
                        }
                        return self.descend_context(body, target, ctx);
                    }
                }
                return false;
            }
            Syntax::MatchStatement => {
                let subject = self.match_subject_location(node, ctx);
                for arm in children(node, Syntax::MatchArm) {
                    if target.start >= arm.start && target.end <= arm.end {
                        if let Some(pat) = children(arm, Syntax::MatchPattern).next() {
                            self.bind_pattern_aliases(pat, subject.as_ref(), ctx);
                        }
                        return self.descend_context(arm, target, ctx);
                    }
                }
                return false;
            }
            Syntax::ModernIfLet => {
                let subject = self.if_let_subject_location(node, ctx);
                let blocks: Vec<_> = children(node, Syntax::Statements).collect();
                if let Some(then_block) = blocks.first()
                    && target.start >= then_block.start
                    && target.end <= then_block.end
                {
                    if let Some(pat) = children(node, Syntax::MatchPattern).next() {
                        self.bind_pattern_aliases(pat, subject.as_ref(), ctx);
                    }
                    return self.descend_context(then_block, target, ctx);
                }
                if let Some(else_block) = blocks.get(1)
                    && target.start >= else_block.start
                    && target.end <= else_block.end
                {
                    return self.descend_context(else_block, target, ctx);
                }
                return false;
            }
            _ => {}
        }
        for child in &node.kids {
            if target.start >= child.start && target.end <= child.end {
                return self.descend_context(child, target, ctx);
            }
        }
        false
    }

    fn note_let_binding(&self, stmt: &Cst, ctx: &mut Context) {
        if let Some(binding) = stmt.kids.first().filter(|k| k.rule == Syntax::LetStatement)
            && let Some(name) = children(binding, Syntax::Identifier).next()
        {
            let name = self.ident_text(name);
            self.update_local_type(binding, &name, ctx);
        }
    }

    pub(super) fn update_local_type(&self, node: &Cst, name: &str, ctx: &mut Context) {
        ctx.const_params.remove(name);
        ctx.runtime_bindings.insert(name.to_string());
        ctx.shared_params.remove(name);
        ctx.scope.bindings.remove(name);
        if let Some(ty) = self.extract_named_type(node) {
            let resolved = self.resolve_type_name(&ty, ctx.impl_type.as_deref());
            ctx.var_types.insert(name.to_string(), resolved);
        } else {
            ctx.var_types.remove(name);
        }
    }

    pub(super) fn match_subject_location(&self, node: &Cst, ctx: &Context) -> Option<Location> {
        if let Some(place) = children(node, Syntax::Place).next() {
            return ctx.scope.resolve(Location::Place(self.place_path(place)));
        }
        let expr = children(node, Syntax::Expression).next()?;
        let mut cur = expr;
        while !matches!(cur.rule, Syntax::Place | Syntax::ArrayElement) {
            let [child] = cur.kids.as_slice() else {
                return None;
            };
            cur = child;
        }
        let raw = if cur.rule == Syntax::ArrayElement {
            Location::Place(self.array_element_path(cur)?)
        } else {
            Location::Place(self.place_path(cur))
        };
        ctx.scope.resolve(raw)
    }

    pub(super) fn if_let_subject_location(&self, node: &Cst, ctx: &Context) -> Option<Location> {
        let raw = if let Some(el) = children(node, Syntax::ArrayElement).next() {
            Location::Place(self.array_element_path(el)?)
        } else {
            let place = children(node, Syntax::Place).next()?;
            Location::Place(self.place_path(place))
        };
        ctx.scope.resolve(raw)
    }

    pub(super) fn bind_pattern_aliases(
        &self,
        pattern: &Cst,
        subject: Option<&Location>,
        ctx: &mut Context,
    ) {
        let mut stack = vec![pattern];
        while let Some(node) = stack.pop() {
            if matches!(node.rule, Syntax::TuplePattern | Syntax::RecordPattern) {
                for id in children(node, Syntax::Identifier) {
                    let name = self.ident_text(id);
                    if name == "_" {
                        continue;
                    }
                    let binding = match subject {
                        Some(Location::Place(base)) => {
                            let mut path = base.clone();
                            path.push(format!("$pat_{name}"));
                            Binding::Alias(Location::Place(path))
                        }
                        Some(Location::Memory) => Binding::Alias(Location::Memory),
                        None => Binding::Shadowed,
                    };
                    ctx.scope.bindings.insert(name.clone(), binding);
                    ctx.const_params.remove(&name);
                    ctx.runtime_bindings.insert(name.clone());
                    ctx.shared_params.remove(&name);
                    ctx.var_types.remove(&name);
                }
                continue;
            }
            stack.extend(&node.kids);
        }
    }

    pub(super) fn resolve_receiver_type(&self, ctx: &Context, path: &[String]) -> Option<String> {
        let mut ty = if path[0] == "self" {
            ctx.impl_type.clone()?
        } else {
            ctx.var_types.get(&path[0])?.clone()
        };
        for field in &path[1..] {
            ty = self.struct_fields.get(&(ty, field.clone()))?.clone();
        }
        Some(ty)
    }
}
