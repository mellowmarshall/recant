use crate::energy::Energy;
use crate::imports::{Buffers, Graph};
use crate::symbols::{self, Class, Symbol};
use crate::utf16::Lines;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use recant_mir::{interp::Site, lower, park, wf};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::{KW_EDITION, KW_LEN, Rule};
use recant_syntax::lexer::Kind;

pub(crate) struct Analysis {
    pub(crate) graph: Graph,
    pub(crate) indexes: Vec<Vec<Symbol>>,
    pub(crate) lines: Vec<Lines>,
    pub(crate) diagnostics: Vec<Report>,
    pub(crate) energy: Option<Energy>,
    pub(crate) call_values: std::collections::BTreeMap<Span, String>,
    pub(crate) const_values: Vec<std::collections::BTreeMap<String, String>>,
    pub(crate) const_types: crate::const_values::Typed,
}

pub(crate) struct Report {
    pub(crate) code: Option<Code>,
    pub(crate) span: Span,
    pub(crate) message: String,
}

impl From<Diagnostic> for Report {
    fn from(diagnostic: Diagnostic) -> Self {
        Self {
            code: Some(diagnostic.code),
            span: diagnostic.span,
            message: diagnostic.message,
        }
    }
}

pub(crate) struct Resolved<'a> {
    pub(crate) file: usize,
    pub(crate) symbol: &'a Symbol,
    pub(crate) secret: bool,
}

impl Analysis {
    pub(crate) fn new(uri: &str, buffers: &Buffers) -> Self {
        std::thread::scope(|scope| {
            match std::thread::Builder::new()
                .stack_size(recant_syntax::parse::PARSE_STACK)
                .spawn_scoped(scope, recant_meter::carry(|| Self::compile(uri, buffers)))
            {
                Ok(thread) => thread
                    .join()
                    .unwrap_or_else(|error| std::panic::resume_unwind(error)),
                Err(_) => Self::compile(uri, buffers),
            }
        })
    }

    fn compile(uri: &str, buffers: &Buffers) -> Self {
        let graph = Graph::load(uri, buffers);
        let lines = graph
            .files
            .iter()
            .map(|file| Lines::new(&file.text))
            .collect();
        let indexes = graph.files.iter().map(symbols::index).collect();
        let program = graph.parse();
        let mut energy = None;
        let diagnostics: Vec<Report> = match program.and_then(|program| {
            lower::lower_contracted(&program).map(|(module, map)| (module, map, program.origins))
        }) {
            Err(diagnostics) => diagnostics.into_iter().map(Report::from).collect(),
            Ok((module, map, origins)) => match wf::check(&module) {
                Err(errors) => errors
                    .into_iter()
                    .map(|error| {
                        let id = module.procs.iter().position(|proc| proc.name == error.proc);
                        let span = map
                            .at(id, Site::Head(error.block.unwrap_or(0)))
                            .map_or(Span::default(), |src| src.span);
                        Report {
                            code: None,
                            span,
                            message: error.to_string(),
                        }
                    })
                    .collect(),
                Ok(checked) => {
                    let diagnostics = park::diagnostics(&checked, &map);
                    if diagnostics.is_empty() {
                        energy = Some(Energy::new(module, map, origins));
                    }
                    diagnostics.into_iter().map(Report::from).collect()
                }
            },
        };
        let (const_values, const_types) = if diagnostics.is_empty() {
            crate::const_values::collect(&graph)
        } else {
            Default::default()
        };
        let root = &graph.files[0];
        let call_values = recant_syntax::const_values::call_sites(
            crate::utf16::file_path(&root.uri).as_deref(),
            &root.text,
            &|path| graph.read(path),
        )
        .unwrap_or_default();
        Self {
            call_values,
            const_values,
            const_types,
            graph,
            indexes,
            lines,
            diagnostics,
            energy,
        }
    }

    pub(crate) fn visible(&self, file: usize, offset: usize) -> impl Iterator<Item = Resolved<'_>> {
        let mut local = self.indexes[file]
            .iter()
            .filter(|symbol| symbol.visible(offset))
            .collect::<Vec<_>>();
        local.sort_by_key(|symbol| {
            symbol
                .scope
                .map_or(usize::MAX, |scope| scope.end - scope.start)
        });
        local
            .into_iter()
            .map(move |symbol| Resolved {
                file,
                symbol,
                secret: symbol.secret,
            })
            .chain(
                self.graph
                    .reachable(file)
                    .into_iter()
                    .flat_map(move |file| {
                        self.indexes[file]
                            .iter()
                            .filter(|symbol| symbol.exported())
                            .map(move |symbol| Resolved {
                                file,
                                symbol,
                                secret: symbol.secret,
                            })
                    }),
            )
    }

    pub(crate) fn resolve(&self, file: usize, index: usize) -> Option<Resolved<'_>> {
        let tokens = &self.graph.files[file].tokens;
        let token = tokens.get(index)?;
        if (token.kind != Kind::Identifier && !crate::tuple_symbols::positional(tokens, index))
            || crate::keyword_docs::retag(tokens, index)
        {
            return None;
        }
        if index == 0
            && token.matches_terminal(KW_EDITION)
            && tokens.get(1).is_some_and(|next| next.kind == Kind::String)
        {
            return None;
        }
        if token.matches_terminal(KW_LEN) && tokens.get(index + 1).is_some_and(|t| t.text == "(") {
            return None;
        }
        if token.matches_terminal("impl")
            && recant_syntax::edition::is_modern(tokens)
            && tokens
                .get(index + 1)
                .is_some_and(|next| next.kind == Kind::Identifier)
            && tokens.get(index + 2).is_some_and(|next| next.text == "{")
        {
            return None;
        }
        if let Some((field, _, _)) = self.const_pattern_field(file, index, false) {
            return Some(field);
        }
        if let Some(field) = self.const_literal_field(file, index) {
            return Some(field);
        }
        if let Some(symbol) = self.indexes[file].iter().find(|symbol| {
            symbol.selection == token.span
                && symbol.class != Class::Impl
                && !(symbol.class == Class::Field
                    && symbol
                        .owner
                        .as_deref()
                        .is_some_and(|o| o.starts_with("$tuple")))
        }) {
            return Some(Resolved {
                file,
                symbol,
                secret: symbol.secret,
            });
        }
        if (index >= 2 && tokens[index - 1].text == "::")
            || (token.text == "Self" && recant_syntax::edition::is_modern(tokens))
        {
            return self.qualified(file, index, token.span.start);
        }
        let prev = index
            .checked_sub(1)
            .and_then(|prev| tokens.get(prev))
            .map(|token| token.text.as_str());
        let next = tokens.get(index + 1).map(|token| token.text.as_str());
        let qualified_member =
            next == Some("::") && tokens.get(index + 2).is_some_and(|t| t.text != "<");
        let dotted_receiver = next == Some(".");
        match prev {
            Some(".") => self
                .fields(file, index.checked_sub(2)?, token.span.start)?
                .find(|field| field.symbol.name == token.text),
            Some("call" | "uncall") if !qualified_member && !dotted_receiver => {
                self.named(file, token.span.start, &token.text, Some(Class::Procedure))
            }
            Some("cant" | "recant")
                if recant_syntax::edition::is_modern(tokens)
                    && !qualified_member
                    && !dotted_receiver =>
            {
                self.named(file, token.span.start, &token.text, Some(Class::Procedure))
            }
            Some("as") => self.named(file, token.span.start, &token.text, Some(Class::TypeAlias)),
            Some("struct") => self.named(file, token.span.start, &token.text, Some(Class::Struct)),
            Some("enum") => self.named(file, token.span.start, &token.text, Some(Class::Enum)),
            Some("::") => self
                .variants(file, index.checked_sub(2)?, token.span.start)?
                .find(|variant| variant.symbol.name == token.text),
            _ if qualified_member => self
                .named(file, token.span.start, &token.text, Some(Class::Enum))
                .or_else(|| self.named(file, token.span.start, &token.text, Some(Class::Struct)))
                .or_else(|| {
                    self.named(file, token.span.start, &token.text, Some(Class::TypeAlias))
                }),
            _ => self.named(file, token.span.start, &token.text, None),
        }
    }

    pub(crate) fn named(
        &self,
        file: usize,
        offset: usize,
        name: &str,
        class: Option<Class>,
    ) -> Option<Resolved<'_>> {
        let matches = |symbol: &&Symbol| {
            symbol.name == name && class.is_none_or(|class| symbol.class == class)
        };
        if let Some(symbol) = self.indexes[file]
            .iter()
            .filter(|symbol| symbol.visible(offset))
            .filter(matches)
            .min_by_key(|symbol| {
                symbol
                    .scope
                    .map_or(usize::MAX, |scope| scope.end - scope.start)
            })
        {
            return Some(Resolved {
                file,
                symbol,
                secret: symbol.secret,
            });
        }
        for file in self.graph.reachable(file) {
            if let Some(symbol) = self.indexes[file]
                .iter()
                .filter(|symbol| symbol.exported())
                .find(matches)
            {
                return Some(Resolved {
                    file,
                    symbol,
                    secret: symbol.secret,
                });
            }
        }
        None
    }

    pub(crate) fn variants(
        &self,
        file: usize,
        base: usize,
        offset: usize,
    ) -> Option<impl Iterator<Item = Resolved<'_>>> {
        let mut definition = self.qualified(file, base, offset)?;
        if definition.symbol.class == Class::TypeAlias {
            definition = self
                .resolve_record(definition.file, offset, &definition.symbol.name, false)?
                .0;
        }
        if !matches!(definition.symbol.class, Class::Enum | Class::Struct) {
            return None;
        }
        let file = definition.file;
        let owner = definition.symbol;
        Some(
            self.indexes[file]
                .iter()
                .filter(move |symbol| {
                    matches!(
                        symbol.class,
                        Class::Variant | Class::Procedure | Class::ConstFunction | Class::Const
                    ) && symbol.owner.as_deref() == Some(&owner.name)
                })
                .map(move |symbol| Resolved {
                    file,
                    symbol,
                    secret: false,
                }),
        )
    }

    pub(crate) fn members<'a>(
        &'a self,
        hit: &Resolved<'a>,
    ) -> Option<impl Iterator<Item = Resolved<'a>> + use<'a>> {
        let (definition, secret) = if let Some(ty) = hit.symbol.struct_type.as_deref() {
            self.resolve_record(hit.file, hit.symbol.selection.start, ty, hit.secret)?
        } else if let Some(crate::const_pattern_symbols::ValueType::Record(owner)) = self
            .const_pattern_type(hit.file, hit.symbol, 64)
            .or_else(|| self.initializer_type(hit.file, hit.symbol, 64))
        {
            (owner, hit.secret)
        } else {
            (self.unit_variant_owner(hit)?, false)
        };
        let owner = definition.symbol;
        let class = owner.class;
        let tagged = !self.const_enum_value(hit);
        let file = definition.file;
        Some(
            self.indexes[file]
                .iter()
                .filter(move |symbol| {
                    symbol.owner.as_deref() == Some(&owner.name)
                        && !matches!(symbol.class, Class::Variant | Class::Const)
                        && (symbol.class != Class::ConstFunction || self.has_receiver(file, symbol))
                        && (class == Class::Struct
                            || (tagged && symbol.name == "tag")
                            || matches!(symbol.class, Class::Procedure | Class::ConstFunction))
                        && (symbol.class != Class::Procedure || symbol.struct_type.is_some())
                })
                .map(move |symbol| Resolved {
                    file,
                    symbol,
                    secret: secret || symbol.secret,
                }),
        )
    }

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
        ) {
            return None;
        }
        self.expression_type(file, expr, depth)
            .map(|ty| ty.unwrap_or("word"))
    }

    fn call_result<'a>(&'a self, file: usize, expr: &Cst) -> Option<&'a str> {
        let tokens = &self.graph.files[file].tokens;
        let close = expr.end.checked_sub(1)?;
        if expr.rule != Rule::ConstCall || tokens.get(close)?.text != ")" {
            return None;
        }
        let open = crate::const_receiver::opener(tokens, close)?;
        let callee = crate::const_generics::callee(tokens, open)?;
        if callee > 0 && tokens[callee - 1].text == "." {
            return None;
        }
        let hit = self.resolve(file, callee)?;
        let ty = hit.symbol.scalar.as_deref()?;
        (hit.symbol.class == Class::ConstFunction && crate::symbols::scalar(ty)).then_some(ty)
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
                    return Some(Some(ty));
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
