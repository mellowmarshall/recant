use crate::analysis::{Analysis, Resolved};
use crate::const_pattern_symbols::ValueType;
use crate::symbols::{Class, Symbol};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

impl Analysis {
    pub(crate) fn const_enum_value(&self, hit: &Resolved<'_>) -> bool {
        let at = hit.symbol.selection;
        matches!(hit.symbol.class, Class::Const | Class::Variant)
            || self.indexes[hit.file].iter().any(|s| {
                s.class == Class::ConstFunction && s.span.start <= at.start && at.end <= s.span.end
            })
    }

    pub(crate) fn unit_variant_owner<'a>(&'a self, hit: &Resolved<'a>) -> Option<Resolved<'a>> {
        let variant = hit.symbol;
        if variant.class != Class::Variant || variant.span != variant.selection {
            return None;
        }
        let owner = variant.owner.as_deref()?;
        let symbol = self.indexes[hit.file]
            .iter()
            .find(|s| s.class == Class::Enum && s.name == owner)?;
        Some(Resolved {
            file: hit.file,
            symbol,
            secret: false,
        })
    }

    pub(crate) fn enum_payload_type<'a>(
        &'a self,
        file: usize,
        symbol: &Symbol,
        alternative: &Cst,
    ) -> Option<ValueType<'a>> {
        self.enum_payload(file, symbol, alternative)
            .map(|(ty, _)| ty)
    }

    pub(crate) fn enum_payload<'a>(
        &'a self,
        file: usize,
        symbol: &Symbol,
        alternative: &Cst,
    ) -> Option<(ValueType<'a>, bool)> {
        let tokens = &self.graph.files[file].tokens;
        let tag = alternative
            .kids
            .iter()
            .find(|n| n.rule == Rule::VariantTag)?;
        let variant = self
            .resolve(file, tag.end.checked_sub(1)?)
            .filter(|hit| hit.symbol.class == Class::Variant)?;
        let pattern = alternative.kids.iter().find(|n| {
            matches!(
                n.rule,
                Rule::TuplePattern | Rule::RecordPattern | Rule::ModernRecordPattern
            )
        })?;
        let binding = pattern
            .kids
            .iter()
            .filter(|n| n.rule == Rule::Identifier)
            .position(|n| tokens[n.start].span == symbol.selection)?;
        let declared = &self.graph.files[variant.file].tokens;
        let span = variant.symbol.span;
        let first = declared.partition_point(|t| t.span.start < span.start);
        let end = declared.partition_point(|t| t.span.end <= span.end);
        let fields: Vec<_> = declared
            .get(first + 2..end.checked_sub(1)?)?
            .split(|t| t.text == ",")
            .filter(|field| !field.is_empty())
            .collect();
        let (ty, qualified) = if pattern.rule == Rule::TuplePattern {
            payload_type(fields.get(binding)?, None)?
        } else {
            let name = &tokens[pattern
                .kids
                .iter()
                .find(|n| n.rule == Rule::Identifier && tokens[n.start].span == symbol.selection)?
                .start]
                .text;
            fields
                .iter()
                .find_map(|field| payload_type(field, Some(name)))?
        };
        let name: String = ty.iter().map(|t| t.text.as_str()).collect();
        let at = ty.first()?.span.start;
        if let Some((record, secret)) =
            self.resolve_record(variant.file, at, &format!("type {name}"), qualified)
        {
            return Some((ValueType::Record(record), secret));
        }
        let secret = qualified || self.alias_secret(variant.file, at, &name);
        match ty {
            [scalar] => Some((ValueType::Scalar(&scalar.text), secret)),
            [alias, sep, member] if sep.text == "::" => {
                let written = &self.graph.files[variant.file].text;
                let path = written.get(alias.span.start..member.span.end)?;
                Some((ValueType::Scalar(path), secret))
            }
            _ => None,
        }
    }
}

fn payload_type<'a>(field: &'a [Token], name: Option<&str>) -> Option<(&'a [Token], bool)> {
    let ty = match (field.iter().position(|t| t.text == ":"), name) {
        (Some(colon), Some(name)) if field.get(colon.checked_sub(1)?)?.text == name => {
            &field[colon + 1..]
        }
        (None, Some(name)) if field.last()?.text == name => &field[..field.len() - 1],
        (None, None) => field,
        _ => return None,
    };
    let skip = ty
        .iter()
        .take_while(|t| matches!(t.text.as_str(), "secret" | "struct" | "enum"))
        .count();
    let secret = ty[..skip].iter().any(|t| t.text == "secret");
    Some((&ty[skip..], secret)).filter(|(ty, _)| !ty.is_empty())
}
