use crate::analysis::Analysis;
use crate::symbols::{Class, Symbol};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Kind;

impl Analysis {
    pub(crate) fn scalar_type<'a>(&'a self, file: usize, symbol: &'a Symbol) -> Option<&'a str> {
        if crate::runtime_bool::binding(self, file, symbol) {
            return Some("bool");
        }
        self.binding_type(file, symbol, 64)
    }

    fn binding_type<'a>(
        &'a self,
        file: usize,
        symbol: &'a Symbol,
        depth: usize,
    ) -> Option<&'a str> {
        if let Some(scalar) = symbol.scalar.as_deref() {
            return Some(scalar);
        }
        if let Some(shape) = crate::const_pattern_shape::shape(self, file, symbol, depth.min(32)) {
            return shape.and_then(|ty| crate::const_pattern_shape::scalar(&ty));
        }
        if let Some(crate::const_pattern_symbols::ValueType::Scalar(ty)) =
            self.const_pattern_type(file, symbol, depth)
        {
            return Some(ty);
        }
        if symbol.struct_type.is_some() {
            return None;
        }
        let expr = symbol.initializer.as_ref()?;
        if matches!(
            expr.rule,
            Rule::ConstLet
                | Rule::ConstFor
                | Rule::ConstComprehension
                | Rule::ModernPatternAlternative
                | Rule::MatchPattern
        ) {
            return None;
        }
        self.expression_type(file, expr, depth)
            .map(|ty| ty.unwrap_or("word"))
    }

    fn sequence_receiver(&self, file: usize, base: usize) -> bool {
        let tokens = &self.graph.files[file].tokens;
        let offset = tokens[base].span.start;
        if file == 0
            && crate::const_receiver::receiver(self, base, offset)
                .is_some_and(crate::const_receiver::Receiver::sequence)
        {
            return true;
        }
        if tokens[base].kind == Kind::ByteString
            || self
                .chain(file, base, offset)
                .is_some_and(|(_, layers)| layers > 0)
            || (tokens[base].text == "]"
                && crate::const_receiver::opener(tokens, base).is_some_and(|open| {
                    open == 0 || !crate::const_receiver::operand(&tokens[open - 1])
                }))
        {
            return true;
        }
        if tokens[base].kind == Kind::Identifier
            && let Some(hit) = self.resolve(file, base)
        {
            if crate::const_receiver::sequence(self, hit.file, hit.symbol, 0).is_some() {
                return true;
            }
            if matches!(
                self.const_pattern_type(hit.file, hit.symbol, 32),
                Some(
                    crate::const_pattern_symbols::ValueType::Array(_)
                        | crate::const_pattern_symbols::ValueType::Rows(..)
                )
            ) {
                return true;
            }
        }
        false
    }

    fn call_result<'a>(&'a self, file: usize, expr: &Cst) -> Option<Option<&'a str>> {
        let tokens = &self.graph.files[file].tokens;
        let close = expr.end.checked_sub(1)?;
        if !matches!(expr.rule, Rule::ConstCall | Rule::Primary | Rule::ConstAtom)
            || tokens.get(close)?.text != ")"
        {
            return None;
        }
        let open = crate::const_receiver::opener(tokens, close)?;
        if open <= expr.start {
            return None;
        }
        let callee = crate::const_generics::callee(tokens, open)?;
        if callee < expr.start {
            return None;
        }
        if callee > expr.start && tokens[callee - 1].text == "." {
            if let Some(hit) = self.resolve(file, callee) {
                if hit.symbol.class != Class::ConstFunction {
                    return None;
                }
                let ty = hit
                    .symbol
                    .scalar
                    .as_deref()
                    .filter(|ty| crate::symbols::scalar(ty));
                return Some(ty);
            }
            if tokens[callee].text == "len" {
                let builtin = callee + 1 == open
                    && open + 1 == close
                    && callee >= expr.start + 2
                    && self.sequence_receiver(file, callee - 2);
                return Some(builtin.then_some("u32"));
            }
            return None;
        }
        if expr.rule != Rule::ConstCall {
            return None;
        }
        let hit = self.resolve(file, callee)?;
        if hit.symbol.class != Class::ConstFunction {
            return None;
        }
        let ty = hit
            .symbol
            .scalar
            .as_deref()
            .filter(|ty| crate::symbols::scalar(ty));
        Some(ty)
    }

    pub(crate) fn expression_type<'a>(
        &'a self,
        file: usize,
        expr: &Cst,
        depth: usize,
    ) -> Option<Option<&'a str>> {
        let depth = depth.checked_sub(1)?;
        let tokens = &self.graph.files[file].tokens;
        match expr.rule {
            Rule::Number
            | Rule::CharacterLiteral
            | Rule::VariantTag
            | Rule::ByteLiteralRead
            | Rule::ByteLength => Some(None),
            Rule::MemoryRead => Some(Some("word")),
            Rule::Place => {
                let hit = self.resolve(file, expr.end.checked_sub(1)?)?;
                if hit.symbol.class == Class::Const {
                    let declared = hit.symbol.scalar.as_deref();
                    let value = hit.symbol.initializer.as_ref();
                    match declared.filter(|ty| crate::symbols::scalar(ty)) {
                        Some(ty) => Some(Some(ty)),
                        None => Some(
                            value
                                .and_then(|value| self.expression_type(hit.file, value, depth))
                                .flatten(),
                        ),
                    }
                } else {
                    self.binding_type(hit.file, hit.symbol, depth).map(Some)
                }
            }
            Rule::ArrayElement | Rule::Shift => {
                self.expression_type(file, expr.kids.first()?, depth)
            }
            Rule::Cast if expr.kids.len() > 1 => {
                let target = expr.kids.iter().rfind(|n| n.rule == Rule::CastType)?;
                let ty = tokens.get(target.start)?.text.as_str();
                (target.end == target.start + 1 && crate::symbols::scalar(ty)).then_some(Some(ty))
            }
            Rule::Comparison | Rule::Expression | Rule::Conjunction if expr.kids.len() > 1 => {
                Some(None)
            }
            Rule::Unary if tokens.get(expr.start)?.text == "!" => Some(None),
            Rule::ConstRecordLiteral
            | Rule::ConstArrayLiteral
            | Rule::ConstTupleLiteral
            | Rule::ByteStringLiteral => Some(None),
            _ => {
                if let Some(ty) = self.call_result(file, expr) {
                    return ty.map(Some);
                }
                let mut known = None;
                for child in expr
                    .kids
                    .iter()
                    .filter(|child| !child.kids.is_empty() || child.rule == Rule::Number)
                {
                    let candidate = self.expression_type(file, child, depth)?;
                    if let Some(candidate) = candidate {
                        if known.is_some_and(|current| current != candidate) {
                            return None;
                        }
                        known = Some(candidate);
                    }
                }
                Some(known)
            }
        }
    }
}
