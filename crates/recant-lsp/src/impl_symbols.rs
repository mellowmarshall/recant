use crate::symbols::{Class, Index};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

impl Index<'_> {
    pub(crate) fn impl_block(&mut self, block: &Cst) {
        let trait_head = block.kids.iter().find(|n| n.rule == Rule::ImplTraitHeader);
        let name_node = block
            .kids
            .iter()
            .find(|n| n.rule == Rule::Identifier)
            .or_else(|| {
                block
                    .kids
                    .iter()
                    .find(|n| n.rule == Rule::ModernType)
                    .map(|ty| find_first_ident(ty).unwrap_or(ty))
            });
        let Some(name) = name_node else {
            return;
        };
        let Some(mut owner) = self.symbol(block, Class::Impl, name) else {
            return;
        };
        let ty = owner.name.clone();
        crate::const_generics::index(block, self.tokens, owner.span, &mut self.symbols);
        owner.name = if let Some(head) = trait_head
            && let Some(tid) = head.kids.iter().find(|n| n.rule == Rule::Identifier)
            && let Some(tok) = self.tokens.get(tid.start)
        {
            format!("impl {} for {ty}", tok.text)
        } else {
            format!("impl {ty}")
        };
        for constant in block
            .kids
            .iter()
            .filter(|n| n.rule == Rule::ConstDeclaration)
        {
            if let Some(id) = constant.kids.iter().find(|n| n.rule == Rule::Identifier)
                && let Some(mut symbol) = self.symbol(constant, Class::Const, id)
            {
                symbol.struct_type =
                    crate::record_array_symbols::record_type(self.tokens, constant).map(|t| {
                        if t == "type Self" {
                            format!("type {ty}")
                        } else {
                            t
                        }
                    });
                symbol.owner = Some(ty.clone());
                symbol.scope = Some(owner.span);
                symbol.initializer = constant
                    .kids
                    .iter()
                    .find(|n| matches!(n.rule, Rule::ConstArrayValue | Rule::Expression))
                    .cloned();
                self.symbols.push(symbol);
            }
        }
        for proc in block
            .kids
            .iter()
            .filter(|p| matches!(p.rule, Rule::Procedure | Rule::ConstFunction))
        {
            let start = self.symbols.len();
            if proc.rule == Rule::ConstFunction {
                self.const_function(proc);
            } else {
                self.procedure(proc);
            }
            let receiver = proc
                .kids
                .iter()
                .find(|p| matches!(p.rule, Rule::ParameterList | Rule::ConstFunctionParameters))
                .and_then(|p| {
                    p.kids.iter().find_map(|n| {
                        if n.rule == Rule::ReceiverParameter {
                            Some(n)
                        } else {
                            n.kids
                                .iter()
                                .find(|n| n.rule == Rule::ConstReceiverParameter)
                        }
                    })
                });
            let scope = self.symbols[start..]
                .iter_mut()
                .find(|s| matches!(s.class, Class::Procedure | Class::ConstFunction))
                .map(|method| {
                    method.owner = Some(ty.clone());
                    method.scope = Some(owner.span);
                    if proc.rule == Rule::Procedure {
                        method.struct_type = receiver.map(|_| format!("type {ty}"));
                    }
                    method.span
                });
            for symbol in &mut self.symbols[start..] {
                if symbol.struct_type.as_deref() == Some("type Self") {
                    symbol.struct_type = Some(format!("type {ty}"));
                }
            }
            if let Some(receiver) = receiver {
                let name = Cst {
                    rule: Rule::Identifier,
                    start: receiver.end - 1,
                    end: receiver.end,
                    kids: Vec::new(),
                };
                if let Some(mut symbol) = self.symbol(receiver, Class::Variable, &name) {
                    symbol.scope = scope.map(|span| {
                        if proc.end == self.tokens.len() {
                            recant_ast::span::Span::new(span.start, span.end.saturating_add(1))
                        } else {
                            span
                        }
                    });
                    symbol.struct_type = Some(format!("type {ty}"));
                    self.symbols.push(symbol);
                }
            }
        }
        self.symbols.push(owner);
    }
}

impl crate::analysis::Analysis {
    pub(crate) fn has_receiver(&self, file: usize, method: &crate::symbols::Symbol) -> bool {
        self.indexes[file].iter().any(|p| {
            p.class == Class::Variable
                && p.name == "self"
                && p.selection.start > method.selection.end
                && p.selection.end <= method.signature.end
        })
    }
}

fn find_first_ident(node: &Cst) -> Option<&Cst> {
    if node.rule == Rule::Identifier {
        return Some(node);
    }
    node.kids.iter().find_map(find_first_ident)
}
