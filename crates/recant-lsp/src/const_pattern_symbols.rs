use crate::analysis::{Analysis, Resolved};
use crate::symbols::{Class, Index, Symbol};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Kind;

fn child(node: &Cst, rule: Rule) -> Option<&Cst> {
    node.kids.iter().find(|n| n.rule == rule)
}

pub(crate) fn name(node: &Cst) -> Option<&Cst> {
    child(node, Rule::Identifier).or_else(|| {
        name(
            child(node, Rule::ConstBindingPattern)
                .or_else(|| child(node, Rule::ConstNamePattern))?,
        )
    })
}

impl Index<'_> {
    pub(crate) fn const_pattern_bindings(&mut self, node: &Cst, scope: Span, named: bool) -> bool {
        let Some(pattern) = child(node, Rule::ConstBindingPattern) else {
            return false;
        };
        if !named && child(pattern, Rule::ConstNamePattern).is_some() {
            return false;
        }
        crate::syntax_nodes::walk(pattern, &mut |part| {
            if part.rule != Rule::ConstNamePattern {
                return;
            }
            let Some(name) = child(part, Rule::Identifier) else {
                return;
            };
            if self.tokens[name.start].text == "_" {
                return;
            }
            if let Some(mut symbol) = self.symbol(part, Class::Variable, name) {
                symbol.scope = Some(scope);
                symbol.initializer = Some(node.clone());
                self.symbols.push(symbol);
            }
        });
        true
    }
}

fn element(ty: &str) -> &str {
    let Some(inner) = ty.strip_prefix('[') else {
        return ty;
    };
    let mut depth = 0usize;
    for (index, ch) in inner.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => return &inner[..index],
            _ => {}
        }
    }
    ty
}

pub(crate) enum ValueType<'a> {
    Scalar(&'a str),
    Record(Resolved<'a>),
    Rows(&'a str, usize),
    Array(Box<ValueType<'a>>),
    Pair(Box<ValueType<'a>>, Box<ValueType<'a>>),
}

impl<'a> ValueType<'a> {
    fn listed(self) -> Self {
        match self {
            Self::Scalar(ty) => Self::Rows(ty, 1),
            Self::Rows(ty, layers) => Self::Rows(ty, layers + 1),
            Self::Record(record) => Self::Record(record),
            other => Self::Array(Box::new(other)),
        }
    }

    pub(crate) fn is_array(&self) -> bool {
        match self {
            Self::Array(_) | Self::Rows(..) | Self::Record(_) => true,
            Self::Scalar(ty) => ty.starts_with('['),
            Self::Pair(..) => false,
        }
    }

    pub(crate) fn is_nested_array(&self) -> bool {
        match self {
            Self::Array(inner) => inner.is_array(),
            Self::Rows(_, layers) => *layers >= 2,
            Self::Scalar(ty) => ty.starts_with("[["),
            Self::Record(_) | Self::Pair(..) => false,
        }
    }

    pub(crate) fn item(self) -> Self {
        match self {
            Self::Scalar(ty) => Self::Scalar(element(ty)),
            Self::Rows(ty, 1) => Self::Scalar(ty),
            Self::Rows(ty, layers) => Self::Rows(ty, layers - 1),
            Self::Array(inner) => *inner,
            other => other,
        }
    }
}

impl Analysis {
    pub(crate) fn const_pattern_type<'a>(
        &'a self,
        file: usize,
        symbol: &'a Symbol,
        depth: usize,
    ) -> Option<ValueType<'a>> {
        let depth = depth.checked_sub(1)?;
        let node = symbol.initializer.as_ref()?;
        if matches!(
            node.rule,
            Rule::ModernPatternAlternative | Rule::MatchPattern
        ) {
            return self.enum_payload_type(file, symbol, node);
        }
        if !matches!(
            node.rule,
            Rule::ConstLet
                | Rule::ConstFor
                | Rule::ConstComprehension
                | Rule::ConstFunctionParameter
        ) {
            return None;
        }
        let pattern = child(node, Rule::ConstBindingPattern)?;
        let value = if let Some(ty) = child(node, Rule::ModernType) {
            self.pattern_source_type(file, ty, depth)?
        } else {
            self.pattern_source_type(file, child(node, Rule::Expression)?, depth)?
        };
        let value = if matches!(node.rule, Rule::ConstFor | Rule::ConstComprehension) {
            value.item()
        } else {
            value
        };
        self.pattern_projection(file, pattern, symbol.selection, value, depth)
    }

    pub(crate) fn initializer_type<'a>(
        &'a self,
        file: usize,
        symbol: &'a Symbol,
        depth: usize,
    ) -> Option<ValueType<'a>> {
        self.pattern_source_type(file, symbol.initializer.as_ref()?, depth)
    }

    pub(crate) fn record_field<'a>(
        &'a self,
        owner: &Resolved<'a>,
        field: &str,
        depth: usize,
    ) -> Option<ValueType<'a>> {
        let symbol = self.indexes[owner.file]
            .iter()
            .find(|s| s.owner.as_deref() == Some(&owner.symbol.name) && s.name == field)?;
        let hit = Resolved {
            file: owner.file,
            symbol,
            secret: false,
        };
        self.pattern_symbol_type(hit, depth)
    }

    pub(crate) fn pattern_symbol_type<'a>(
        &'a self,
        hit: Resolved<'a>,
        depth: usize,
    ) -> Option<ValueType<'a>> {
        if let Some(ty) = hit.symbol.struct_type.as_deref() {
            return self
                .resolve_record(hit.file, hit.symbol.selection.start, ty, false)
                .map(|(r, _)| ValueType::Record(r));
        }
        if let Some(ty) = hit.symbol.scalar.as_deref() {
            let value = hit.symbol.initializer.as_ref();
            return match value.filter(|_| ty == "word" && hit.symbol.class == Class::Const) {
                Some(value) => self.pattern_source_type(hit.file, value, depth),
                None => Some(ValueType::Scalar(ty)),
            };
        }
        if let Some(ty) = self.const_pattern_type(hit.file, hit.symbol, depth) {
            return Some(ty);
        }
        self.pattern_source_type(hit.file, hit.symbol.initializer.as_ref()?, depth)
    }

    pub(crate) fn pattern_source_type<'a>(
        &'a self,
        file: usize,
        node: &'a Cst,
        depth: usize,
    ) -> Option<ValueType<'a>> {
        let depth = depth.checked_sub(1)?;
        let tokens = &self.graph.files[file].tokens;
        if let Some(ty) = crate::record_array_symbols::record_type(tokens, node) {
            return self
                .resolve_record(file, tokens[node.start].span.start, &ty, false)
                .map(|(hit, _)| ValueType::Record(hit));
        }
        if node.rule == Rule::VariantTag
            && let Some(hit) = self.resolve(file, node.end - 1)
            && hit.symbol.class == Class::Const
        {
            return self.pattern_symbol_type(hit, depth);
        }
        if let Some(value) = self.combinator_type(file, node, depth) {
            return Some(value);
        }
        match node.rule {
            Rule::ConstTupleLiteral => {
                let key = crate::tuple_symbols::key(node);
                let symbol = self.indexes[file].iter().find(|s| s.name == key)?;
                Some(ValueType::Record(Resolved {
                    file,
                    symbol,
                    secret: false,
                }))
            }
            Rule::ConstRecordLiteral => {
                let id = child(node, Rule::Identifier)?;
                let hit = self.qualified(file, id.end - 1, tokens[id.start].span.start)?;
                if hit.symbol.class == Class::TypeAlias {
                    self.resolve_record(
                        hit.file,
                        hit.symbol.selection.start,
                        &hit.symbol.name,
                        false,
                    )
                    .map(|(r, _)| ValueType::Record(r))
                } else {
                    Some(ValueType::Record(hit))
                }
            }
            Rule::Place | Rule::ConstCall => {
                let id = if node.rule == Rule::ConstCall {
                    let call = node
                        .kids
                        .iter()
                        .rev()
                        .find(|n| n.rule == Rule::ConstMethodSuffix)
                        .unwrap_or(node);
                    let open = child(call, Rule::LeftParenthesis)?;
                    crate::const_generics::callee(tokens, open.start)?
                } else {
                    node.end - 1
                };
                let hit = self.resolve(file, id).or_else(|| {
                    let start = tokens[node.start].span.start;
                    Some(self.chain(file, node.end - 1, start)?.0)
                })?;
                self.pattern_symbol_type(hit, depth)
            }
            Rule::ArrayElement if tokens[node.end - 1].text != "]" => {
                self.pattern_symbol_type(self.resolve(file, node.end - 1)?, depth)
            }
            Rule::ArrayElement | Rule::ConstArrayLiteral => {
                let first = node.kids.iter().find(|n| n.rule.terminal().is_none())?;
                let item = self.pattern_source_type(file, first, depth)?;
                Some(if node.rule == Rule::ConstArrayLiteral {
                    item.listed()
                } else {
                    item
                })
            }
            Rule::ScalarLimit => {
                let owner = tokens[node.start].text.as_str();
                let sized = matches!(tokens[node.end - 1].text.as_str(), "BITS" | "BYTES");
                Some(ValueType::Scalar(if sized { "u32" } else { owner }))
            }
            Rule::Unary if tokens[node.start].text == "!" => Some(ValueType::Scalar("bool")),
            Rule::ScalarType => Some(ValueType::Scalar(&tokens[node.start].text)),
            Rule::ModernArrayType => self.graph.files[file]
                .text
                .get(tokens[node.start].span.start..tokens[node.end - 1].span.end)
                .map(ValueType::Scalar),
            _ if node.end == node.start + 1 && tokens[node.start].kind == Kind::ByteString => None,
            Rule::Expression | Rule::Conjunction | Rule::Comparison if node.kids.len() > 1 => {
                Some(ValueType::Scalar("bool"))
            }
            _ => {
                let children: Vec<_> = node
                    .kids
                    .iter()
                    .filter(|n| n.rule.terminal().is_none())
                    .collect();
                if let [only] = children.as_slice() {
                    return self.pattern_source_type(file, only, depth);
                }
                self.expression_type(file, node, depth)
                    .map(|t| ValueType::Scalar(t.unwrap_or("u32")))
            }
        }
    }

    fn pattern_projection<'a>(
        &'a self,
        file: usize,
        pattern: &'a Cst,
        selection: Span,
        value: ValueType<'a>,
        depth: usize,
    ) -> Option<ValueType<'a>> {
        let depth = depth.checked_sub(1)?;
        let tokens = &self.graph.files[file].tokens;
        match pattern.rule {
            Rule::ConstBindingPattern => {
                self.pattern_projection(file, pattern.kids.first()?, selection, value, depth)
            }
            Rule::ConstNamePattern => {
                (tokens[name(pattern)?.start].span == selection).then_some(value)
            }
            Rule::ConstArrayPattern => {
                let part = pattern.kids.iter().find(|part| {
                    part.rule == Rule::ConstBindingPattern
                        && tokens[part.start].span.start <= selection.start
                        && selection.end <= tokens[part.end - 1].span.end
                })?;
                self.pattern_projection(file, part, selection, value.item(), depth)
            }
            Rule::ConstTuplePattern | Rule::ConstStructPattern => {
                let tuple = pattern.rule == Rule::ConstTuplePattern;
                let (index, part) = pattern
                    .kids
                    .iter()
                    .filter(|n| {
                        matches!(n.rule, Rule::ConstBindingPattern | Rule::ConstFieldPattern)
                    })
                    .enumerate()
                    .find(|(_, part)| {
                        tokens[part.start].span.start <= selection.start
                            && selection.end <= tokens[part.end - 1].span.end
                    })?;
                let ty = match value {
                    ValueType::Pair(left, _) if tuple && index == 0 => *left,
                    ValueType::Pair(_, right) if tuple && index == 1 => *right,
                    ValueType::Record(owner) => {
                        let field = if tuple {
                            index.to_string()
                        } else {
                            tokens[name(part)?.start].text.clone()
                        };
                        self.record_field(&owner, &field, depth)?
                    }
                    _ => return None,
                };
                let part = if part.rule == Rule::ConstFieldPattern {
                    child(part, Rule::ConstBindingPattern)
                        .or_else(|| child(part, Rule::ConstNamePattern))?
                } else {
                    part
                };
                self.pattern_projection(file, part, selection, ty, depth)
            }
            _ => None,
        }
    }
}
