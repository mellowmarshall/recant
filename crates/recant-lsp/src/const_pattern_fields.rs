use crate::analysis::{Analysis, Resolved};
use crate::symbols::Class;
use recant_ast::span::Span;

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
        let (owner, span, mutable) = self.index.pattern_field(file, index, shorthand)?;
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
        let symbols = &self.indexes[target.file];
        let symbol = self
            .index
            .by_name(target.file, &source.tokens[index].text)
            .iter()
            .map(|&idx| &symbols[idx])
            .find(|s| s.class == Class::Field && s.owner.as_deref() == Some(&target.symbol.name))?;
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
