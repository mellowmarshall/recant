use crate::analysis::{Analysis, Resolved};
use crate::symbols::Class;
use recant_syntax::grammar::Rule;

impl Analysis {
    pub(crate) fn const_literal_field(&self, file: usize, index: usize) -> Option<Resolved<'_>> {
        let source = &self.graph.files[file];
        if source.tokens.get(index + 1)?.text != ":" {
            return None;
        }
        let tree = crate::syntax_nodes::tree(source)?;
        let mut owner = None;
        crate::syntax_nodes::walk(&tree, &mut |node| {
            if node.rule == Rule::ConstRecordLiteral {
                for field in node
                    .kids
                    .iter()
                    .filter(|n| n.rule == Rule::ConstRecordField)
                {
                    if field.start == index {
                        owner = node
                            .kids
                            .iter()
                            .find(|n| n.rule == Rule::Identifier)
                            .map(|n| n.end - 1);
                    }
                }
            }
        });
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
        let symbol = self.indexes[target.file].iter().find(|s| {
            s.class == Class::Field
                && s.owner.as_deref() == Some(&target.symbol.name)
                && s.name == source.tokens[index].text
        })?;
        Some(Resolved {
            file: target.file,
            symbol,
            secret: symbol.secret,
        })
    }
}
