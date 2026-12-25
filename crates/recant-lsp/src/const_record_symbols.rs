use crate::analysis::{Analysis, Resolved};
use crate::symbols::Class;

impl Analysis {
    pub(crate) fn const_literal_field(&self, file: usize, index: usize) -> Option<Resolved<'_>> {
        if self.graph.files[file].tokens.get(index + 1)?.text != ":" {
            return None;
        }
        self.const_record_field(file, index).map(|(hit, _)| hit)
    }

    pub(crate) fn const_record_field(
        &self,
        file: usize,
        index: usize,
    ) -> Option<(Resolved<'_>, bool)> {
        let source = &self.graph.files[file];
        let (owner, shorthand) = self.index.record_field(file, index)?;
        let target = self.qualified(file, owner?, source.tokens[index].span.start)?;
        let target = if target.symbol.class == Class::TypeAlias {
            self.resolve_record(
                target.file,
                target.symbol.selection.start,
                &target.symbol.name,
                false,
            )?
            .0
        } else {
            target
        };
        let symbols = &self.indexes[target.file];
        let symbol = self
            .index
            .by_name(target.file, &source.tokens[index].text)
            .iter()
            .map(|&idx| &symbols[idx])
            .find(|s| {
                matches!(s.class, Class::Field | Class::Array)
                    && s.owner.as_deref() == Some(&target.symbol.name)
            })?;
        Some((
            Resolved {
                file: target.file,
                symbol,
                secret: symbol.secret,
            },
            shorthand,
        ))
    }
}
