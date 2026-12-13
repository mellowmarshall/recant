use super::rules::children;
use super::uncompute::{Analyzer, Binding, Borrow, Context, Effects, Key, Location, read_borrow};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule as Syntax;

impl Analyzer<'_> {
    pub(super) fn walk_statements(&self, node: &Cst, ctx: &mut Context, effects: &mut Effects) {
        for stmt in children(node, Syntax::Statement) {
            self.walk_statement(stmt, ctx, effects);
        }
    }

    pub(super) fn walk_statement(&self, stmt: &Cst, ctx: &mut Context, effects: &mut Effects) {
        let Some(node) = stmt.kids.first() else {
            return;
        };
        match node.rule {
            Syntax::SkipStatement => {}
            Syntax::Update => {
                if let Some(place) = children(node, Syntax::Place).next() {
                    self.record_read_write(Location::Place(self.place_path(place)), ctx, effects);
                }
                if let Some(expr) = children(node, Syntax::Expression).next() {
                    self.walk_expr(expr, ctx, effects);
                }
            }
            Syntax::Swap => {
                for place in children(node, Syntax::Place) {
                    self.record_read_write(Location::Place(self.place_path(place)), ctx, effects);
                }
            }
            Syntax::MemoryExchange => {
                if let Some(place) = children(node, Syntax::Place).next() {
                    self.record_read_write(Location::Place(self.place_path(place)), ctx, effects);
                }
                self.record_read_write(Location::Memory, ctx, effects);
                self.walk_memory_index(node, ctx, effects);
            }
            Syntax::MemoryXor => {
                if let Some(place) = children(node, Syntax::Place).next() {
                    self.record_read_write(Location::Place(self.place_path(place)), ctx, effects);
                }
                self.record_read(Location::Memory, ctx, effects);
                self.walk_memory_index(node, ctx, effects);
            }
            Syntax::ArrayExchange => {
                if let Some(place) = children(node, Syntax::Place).next() {
                    self.record_read_write(Location::Place(self.place_path(place)), ctx, effects);
                }
                if let Some(el) = children(node, Syntax::ArrayElement).next() {
                    self.walk_array_element(el, true, ctx, effects);
                }
            }
            Syntax::IndexedSwap => {
                for place in children(node, Syntax::Place) {
                    self.record_read_write(Location::Place(self.place_path(place)), ctx, effects);
                }
                for el in children(node, Syntax::ArrayElement) {
                    self.walk_array_element(el, true, ctx, effects);
                }
            }
            Syntax::ArrayXor => {
                if let Some(place) = children(node, Syntax::Place).next() {
                    self.record_read_write(Location::Place(self.place_path(place)), ctx, effects);
                }
                if let Some(el) = children(node, Syntax::ArrayElement).next() {
                    self.walk_array_element(el, false, ctx, effects);
                }
            }
            Syntax::ArrayUpdate => {
                if let Some(el) = children(node, Syntax::ArrayElement).next() {
                    self.walk_array_element(el, true, ctx, effects);
                }
                if let Some(expr) = children(node, Syntax::Expression).next() {
                    self.walk_expr(expr, ctx, effects);
                }
            }
            Syntax::RetagStatement => {
                if let Some(el) = children(node, Syntax::ArrayElement).next() {
                    self.walk_array_element(el, true, ctx, effects);
                }
                if let Some(place) = children(node, Syntax::Place).next() {
                    self.record_read_write(Location::Place(self.place_path(place)), ctx, effects);
                }
            }
            Syntax::ParkStatement
            | Syntax::WakeStatement
            | Syntax::InExchStatement
            | Syntax::InEndStatement => {
                if let Some(place) = children(node, Syntax::Place).next() {
                    self.record_read_write(Location::Place(self.place_path(place)), ctx, effects);
                }
                effects.irreversible = true;
            }
            Syntax::BurnStatement => {
                if let Some(place) = children(node, Syntax::Place).next() {
                    self.record_write(Location::Place(self.place_path(place)), ctx, effects);
                }
                effects.irreversible = true;
            }
            Syntax::OutCommitStatement => {
                if let Some(place) = children(node, Syntax::Place).next() {
                    self.record_read(Location::Place(self.place_path(place)), ctx, effects);
                }
                effects.irreversible = true;
            }
            Syntax::AssertStatement => {
                for expr in children(node, Syntax::Expression) {
                    self.walk_expr(expr, ctx, effects);
                }
            }
            Syntax::IfStatement | Syntax::LoopStatement => {
                for expr in children(node, Syntax::Expression) {
                    self.walk_expr(expr, ctx, effects);
                }
                for block in children(node, Syntax::Statements) {
                    let mut inner = ctx.clone();
                    self.walk_statements(block, &mut inner, effects);
                }
            }
            Syntax::ForStatement => {
                for expr in children(node, Syntax::Expression) {
                    self.walk_expr(expr, ctx, effects);
                }
                let mut inner = ctx.clone();
                if let Some(id) = children(node, Syntax::Identifier).next() {
                    let name = self.ident_text(id);
                    inner.const_params.remove(&name);
                    inner.runtime_bindings.insert(name.clone());
                    inner.scope.bindings.insert(name.clone(), Binding::Shadowed);
                    inner.shared_params.remove(&name);
                    inner.var_types.remove(&name);
                }
                if let Some(body) = children(node, Syntax::Statements).next() {
                    self.walk_statements(body, &mut inner, effects);
                }
            }
            Syntax::LocalStatement => {
                for child in &node.kids {
                    if matches!(child.rule, Syntax::Expression | Syntax::ConstArrayValue) {
                        self.walk_expr(child, ctx, effects);
                    }
                }
                let mut inner = ctx.clone();
                if let Some(id) = children(node, Syntax::Identifier).next() {
                    let name = self.ident_text(id);
                    self.update_local_type(node, &name, &mut inner);
                    inner.scope.bindings.insert(name, Binding::Shadowed);
                }
                if let Some(body) = children(node, Syntax::Statements).next() {
                    self.walk_statements(body, &mut inner, effects);
                }
            }
            Syntax::WithStatement => {
                let blocks: Vec<_> = children(node, Syntax::Statements).collect();
                if let [setup, body] = blocks.as_slice() {
                    let mut inner = ctx.clone();
                    self.walk_statements(setup, &mut inner, effects);
                    self.walk_statements(body, &mut inner, effects);
                }
            }
            Syntax::LetStatement => {
                for child in &node.kids {
                    if matches!(child.rule, Syntax::Expression | Syntax::ConstArrayValue) {
                        self.walk_expr(child, ctx, effects);
                    }
                }
                if let Some(id) = children(node, Syntax::Identifier).next() {
                    let name = self.ident_text(id);
                    self.update_local_type(node, &name, ctx);
                    ctx.scope.bindings.insert(name, Binding::Shadowed);
                }
            }
            Syntax::MatchStatement => self.walk_match(node, ctx, effects),
            Syntax::ModernIfLet => self.walk_if_let(node, ctx, effects),
            Syntax::CallStatement | Syntax::UncallStatement => {
                self.walk_call(node, ctx, effects);
            }
            _ => {}
        }
    }

    fn walk_match(&self, node: &Cst, ctx: &Context, effects: &mut Effects) {
        let subject = if let Some(expr) = children(node, Syntax::Expression).next() {
            self.walk_expr(expr, ctx, effects);
            self.match_subject_location(node, ctx)
        } else if let Some(place) = children(node, Syntax::Place).next() {
            let loc = Location::Place(self.place_path(place));
            self.record_read(loc.clone(), ctx, effects);
            ctx.scope.resolve(loc)
        } else {
            None
        };
        for arm in children(node, Syntax::MatchArm) {
            let mut inner = ctx.clone();
            if let Some(pat) = children(arm, Syntax::MatchPattern).next() {
                self.bind_pattern_aliases(pat, subject.as_ref(), &mut inner);
            }
            for guard in children(arm, Syntax::MatchGuard) {
                for expr in children(guard, Syntax::Expression) {
                    self.walk_expr(expr, &inner, effects);
                }
            }
            if let Some(body) = children(arm, Syntax::Statements).next() {
                self.walk_statements(body, &mut inner, effects);
            }
        }
    }

    fn walk_if_let(&self, node: &Cst, ctx: &Context, effects: &mut Effects) {
        if let Some(el) = children(node, Syntax::ArrayElement).next() {
            self.walk_array_element(el, false, ctx, effects);
        } else if let Some(place) = children(node, Syntax::Place).next() {
            self.record_read(Location::Place(self.place_path(place)), ctx, effects);
        }
        let subject = self.if_let_subject_location(node, ctx);
        let blocks: Vec<_> = children(node, Syntax::Statements).collect();
        if let Some(then_block) = blocks.first() {
            let mut inner = ctx.clone();
            if let Some(pat) = children(node, Syntax::MatchPattern).next() {
                self.bind_pattern_aliases(pat, subject.as_ref(), &mut inner);
            }
            self.walk_statements(then_block, &mut inner, effects);
        }
        if let Some(else_block) = blocks.get(1) {
            let mut inner = ctx.clone();
            self.walk_statements(else_block, &mut inner, effects);
        }
    }

    fn walk_call(&self, node: &Cst, ctx: &Context, effects: &mut Effects) {
        let mut args: Vec<(Option<Location>, Borrow)> = Vec::new();
        let callee_idx = if let Some(target) = children(node, Syntax::MethodTarget).next() {
            let (recv_path, method) = self.method_target(target, ctx, effects);
            let recv_loc = recv_path.as_ref().map(|p| Location::Place(p.clone()));
            args.push((recv_loc, Borrow::Bare));
            recv_path
                .as_deref()
                .and_then(|path| self.resolve_receiver_type(ctx, path))
                .and_then(|ty| self.by_name.get(&format!("{ty}::{method}")).copied())
        } else if let Some(assoc) = children(node, Syntax::AssociatedTarget).next() {
            let ids: Vec<_> = children(assoc, Syntax::Identifier).collect();
            if let [owner, method] = ids.as_slice() {
                let owner_name = self.ident_text(owner);
                let owner_resolved = if owner_name == "Self" {
                    ctx.impl_type.clone()
                } else {
                    Some(self.resolve_alias(&owner_name))
                };
                owner_resolved.and_then(|ty| {
                    self.by_name
                        .get(&format!("{ty}::{}", self.ident_text(method)))
                        .copied()
                })
            } else {
                None
            }
        } else if let Some(id) = children(node, Syntax::Identifier).next() {
            let raw = self.ident_text(id);
            let resolved = if let Some(rest) = raw.strip_prefix("Self::") {
                ctx.impl_type.as_ref().map(|ty| format!("{ty}::{rest}"))
            } else if let Some((owner, rest)) = raw.split_once("::") {
                Some(format!("{}::{rest}", self.resolve_alias(owner)))
            } else {
                Some(raw)
            };
            resolved.and_then(|key| self.by_name.get(&key).copied())
        } else {
            None
        };
        for list in children(node, Syntax::ArgumentList) {
            for arg in children(list, Syntax::Argument) {
                let borrow = read_borrow(arg);
                let loc = if let Some(el) = children(arg, Syntax::ArrayElement).next() {
                    for expr in children(el, Syntax::Expression) {
                        self.walk_expr(expr, ctx, effects);
                    }
                    self.array_element_path(el).map(Location::Place)
                } else {
                    children(arg, Syntax::Place)
                        .next()
                        .map(|p| Location::Place(self.place_path(p)))
                };
                args.push((loc, borrow));
            }
        }
        if let Some(idx) = callee_idx
            && args.len() == self.procs[idx].params.len()
        {
            let sum = &self.sums[idx];
            if sum.irreversible {
                effects.irreversible = true;
            }
            for k in &sum.reads {
                self.apply_callee_key(k, &args, ctx, &mut effects.reads);
            }
            for k in &sum.writes {
                self.apply_callee_key(k, &args, ctx, &mut effects.writes);
            }
            return;
        }
        for (loc, borrow) in args {
            let Some(loc) = loc else { continue };
            match borrow {
                Borrow::Shared => self.record_read(loc, ctx, effects),
                Borrow::Exclusive => self.record_read_write(loc, ctx, effects),
                Borrow::Bare => {
                    let is_shared = matches!(&loc, Location::Place(p)
                        if !ctx.scope.bindings.contains_key(&p[0])
                            && ctx.shared_params.contains(&p[0]));
                    if is_shared {
                        self.record_read(loc, ctx, effects);
                    } else {
                        self.record_read_write(loc, ctx, effects);
                    }
                }
            }
        }
    }

    fn method_target(
        &self,
        target: &Cst,
        ctx: &Context,
        effects: &mut Effects,
    ) -> (Option<Vec<String>>, String) {
        let ids: Vec<_> = children(target, Syntax::Identifier).collect();
        let Some((method_node, rest)) = ids.split_last() else {
            return (None, String::new());
        };
        let method = self.ident_text(method_node);
        if let Some(place) = children(target, Syntax::Place).next() {
            for expr in children(target, Syntax::Expression) {
                self.walk_expr(expr, ctx, effects);
            }
            let mut path = self.place_path(place);
            for field in rest {
                path.push(self.ident_text(field));
            }
            (Some(path), method)
        } else {
            let path: Vec<String> = rest.iter().map(|id| self.ident_text(id)).collect();
            ((!path.is_empty()).then_some(path), method)
        }
    }

    fn walk_memory_index(&self, node: &Cst, ctx: &Context, effects: &mut Effects) {
        for word in children(node, Syntax::MemoryWord) {
            for expr in children(word, Syntax::Expression) {
                self.walk_expr(expr, ctx, effects);
            }
        }
    }

    fn walk_array_element(&self, el: &Cst, write: bool, ctx: &Context, effects: &mut Effects) {
        for expr in children(el, Syntax::Expression) {
            self.walk_expr(expr, ctx, effects);
        }
        if let Some(path) = self.array_element_path(el) {
            if write {
                self.record_read_write(Location::Place(path), ctx, effects);
            } else {
                self.record_read(Location::Place(path), ctx, effects);
            }
        }
    }

    pub(super) fn walk_expr(&self, node: &Cst, ctx: &Context, effects: &mut Effects) {
        match node.rule {
            Syntax::ByteLength
            | Syntax::ByteLiteralRead
            | Syntax::ScalarLimit
            | Syntax::VariantTag
            | Syntax::ConstCall
            | Syntax::OldValue => return,
            Syntax::MemoryWord | Syntax::MemoryRead => {
                self.record_read(Location::Memory, ctx, effects);
                for expr in children(node, Syntax::Expression) {
                    self.walk_expr(expr, ctx, effects);
                }
                return;
            }
            Syntax::ArrayElement => {
                self.walk_array_element(node, false, ctx, effects);
                return;
            }
            Syntax::Place => {
                self.record_read(Location::Place(self.place_path(node)), ctx, effects);
                return;
            }
            _ => {}
        }
        for child in &node.kids {
            self.walk_expr(child, ctx, effects);
        }
    }

    pub(super) fn array_element_path(&self, el: &Cst) -> Option<Vec<String>> {
        let place = children(el, Syntax::Place).next()?;
        let mut path = self.place_path(place);
        for field in children(el, Syntax::Identifier) {
            path.push(self.ident_text(field));
        }
        Some(path)
    }

    pub(super) fn place_path(&self, place: &Cst) -> Vec<String> {
        children(place, Syntax::Identifier)
            .map(|id| self.ident_text(id))
            .collect()
    }

    pub(super) fn ident_text(&self, node: &Cst) -> String {
        self.source.words(node).collect()
    }

    fn record_read(&self, loc: Location, ctx: &Context, effects: &mut Effects) {
        if let Some(resolved) = ctx.scope.resolve(loc) {
            effects.reads.insert(resolved);
        }
    }

    fn record_write(&self, loc: Location, ctx: &Context, effects: &mut Effects) {
        if let Some(resolved) = ctx.scope.resolve(loc) {
            effects.writes.insert(resolved);
        }
    }

    fn apply_callee_key(
        &self,
        key: &Key,
        args: &[(Option<Location>, Borrow)],
        ctx: &Context,
        target: &mut std::collections::BTreeSet<Location>,
    ) {
        match key {
            Key::Memory => {
                target.insert(Location::Memory);
            }
            Key::Global(path) => {
                target.insert(Location::Place(path.clone()));
            }
            Key::Param(k, sub) => {
                let Some(arg) = args.get(*k).and_then(|(loc, _)| loc.clone()) else {
                    return;
                };
                if let Some(resolved) = ctx.scope.resolve(arg) {
                    let loc = match resolved {
                        Location::Memory => Location::Memory,
                        Location::Place(mut base) => {
                            base.extend(sub.iter().cloned());
                            Location::Place(base)
                        }
                    };
                    target.insert(loc);
                }
            }
        }
    }

    fn record_read_write(&self, loc: Location, ctx: &Context, effects: &mut Effects) {
        if let Some(resolved) = ctx.scope.resolve(loc) {
            effects.reads.insert(resolved.clone());
            effects.writes.insert(resolved);
        }
    }
}
