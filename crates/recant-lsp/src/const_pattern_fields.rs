use crate::analysis::{Analysis, Resolved};
use crate::symbols::Class;
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;

impl Analysis {
    pub(crate) fn const_pattern_field(
        &self,
        file: usize,
        index: usize,
        shorthand: bool,
    ) -> Option<(Resolved<'_>, Span, bool)> {
        let source = &self.graph.files[file];
        let next = source.tokens.get(index + 1)?.text.as_str();
        if (!shorthand && next != ":") || (shorthand && !matches!(next, "," | "}")) {
            return None;
        }
        let tree = crate::syntax_nodes::tree(source)?;
        let mut found = None;
        crate::syntax_nodes::walk(&tree, &mut |node| {
            if node.rule != Rule::ConstStructPattern {
                return;
            }
            let Some(owner) = node.kids.iter().find(|n| n.rule == Rule::Identifier) else {
                return;
            };
            for field in node
                .kids
                .iter()
                .filter(|n| n.rule == Rule::ConstFieldPattern)
            {
                let short = field.kids.iter().find(|n| n.rule == Rule::ConstNamePattern);
                if short.is_some() != shorthand {
                    continue;
                }
                let Some(name) = crate::const_pattern_symbols::name(field) else {
                    continue;
                };
                if name.start == index {
                    found = Some((
                        owner.end - 1,
                        source.tokens[field.start]
                            .span
                            .to(source.tokens[name.start].span),
                        short.is_some_and(|n| n.start < name.start),
                    ));
                }
            }
        });
        let (owner, span, mutable) = found?;
        let mut target = self.qualified(file, owner, source.tokens[owner].span.start)?;
        if target.symbol.class == Class::TypeAlias {
            target = self
                .resolve_record(
                    target.file,
                    target.symbol.selection.start,
                    &target.symbol.name,
                    false,
                )?
                .0;
        }
        let symbol = self.indexes[target.file].iter().find(|s| {
            s.class == Class::Field
                && s.owner.as_deref() == Some(&target.symbol.name)
                && s.name == source.tokens[index].text
        })?;
        Some((
            Resolved {
                file: target.file,
                symbol,
                secret: symbol.secret,
            },
            span,
            mutable,
        ))
    }
}
