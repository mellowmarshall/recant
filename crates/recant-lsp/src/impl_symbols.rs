use crate::symbols::{Class, Index};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

impl Index<'_> {
    pub(crate) fn impl_block(&mut self, block: &Cst) {
        let Some(name) = block.kids.iter().find(|n| n.rule == Rule::Identifier) else {
            return;
        };
        let Some(mut owner) = self.symbol(block, Class::Impl, name) else {
            return;
        };
        let ty = owner.name.clone();
        crate::const_generics::index(block, self.tokens, owner.span, &mut self.symbols);
        owner.name = format!("impl {ty}");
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
        for proc in block.kids.iter().filter(|p| p.rule == Rule::Procedure) {
            let start = self.symbols.len();
            self.procedure(proc);
            let receiver = proc
                .kids
                .iter()
                .find(|p| p.rule == Rule::ParameterList)
                .and_then(|p| p.kids.iter().find(|n| n.rule == Rule::ReceiverParameter));
            let scope = self.symbols[start..]
                .iter_mut()
                .find(|s| s.class == Class::Procedure)
                .map(|method| {
                    method.owner = Some(ty.clone());
                    method.scope = Some(owner.span);
                    method.struct_type = receiver.map(|_| format!("type {ty}"));
                    method.span
                });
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
