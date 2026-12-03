use crate::energy::Energy;
use crate::imports::{Buffers, Graph};
use crate::symbols::{self, Class, Symbol};
use crate::utf16::Lines;
use recant_mir::{interp::Site, lower, park, wf};
use recant_syntax::diag::{Code, Diagnostic};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::{KW_EDITION, KW_LEN, Rule};
use recant_syntax::lexer::Kind;
use recant_syntax::span::Span;

pub(crate) struct Analysis {
    pub(crate) graph: Graph,
    pub(crate) indexes: Vec<Vec<Symbol>>,
    pub(crate) lines: Vec<Lines>,
    pub(crate) diagnostics: Vec<Report>,
    pub(crate) energy: Option<Energy>,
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
        Self {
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
        if token.kind != Kind::Identifier {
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
        if let Some(symbol) = self.indexes[file]
            .iter()
            .find(|symbol| symbol.selection == token.span)
        {
            return Some(Resolved {
                file,
                symbol,
                secret: symbol.secret,
            });
        }
        if index >= 2 && tokens[index - 1].text == "::" {
            return self.qualified(file, index, token.span.start);
        }
        let prev = index
            .checked_sub(1)
            .and_then(|prev| tokens.get(prev))
            .map(|token| token.text.as_str());
        match prev {
            Some(".") => self
                .fields(file, index.checked_sub(2)?, token.span.start)?
                .find(|field| field.symbol.name == token.text),
            Some("call" | "uncall") => {
                self.named(file, token.span.start, &token.text, Some(Class::Procedure))
            }
            Some("cant" | "recant") if recant_syntax::edition::is_modern(tokens) => {
                self.named(file, token.span.start, &token.text, Some(Class::Procedure))
            }
            Some("struct") => self.named(file, token.span.start, &token.text, Some(Class::Struct)),
            Some("enum") => self.named(file, token.span.start, &token.text, Some(Class::Enum)),
            Some("::") => self
                .variants(file, index.checked_sub(2)?, token.span.start)?
                .find(|variant| variant.symbol.name == token.text),
            _ if tokens.get(index + 1).is_some_and(|t| t.text == "::") => {
                self.named(file, token.span.start, &token.text, Some(Class::Enum))
            }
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
        let definition = self
            .qualified(file, base, offset)
            .filter(|hit| hit.symbol.class == Class::Enum)?;
        let file = definition.file;
        let owner = definition.symbol;
        Some(
            self.indexes[file]
                .iter()
                .filter(move |symbol| {
                    symbol.class == Class::Variant && symbol.owner.as_deref() == Some(&owner.name)
                })
                .map(move |symbol| Resolved {
                    file,
                    symbol,
                    secret: false,
                }),
        )
    }

    pub(crate) fn fields(
        &self,
        file: usize,
        base: usize,
        offset: usize,
    ) -> Option<impl Iterator<Item = Resolved<'_>>> {
        let tokens = &self.graph.files[file].tokens;
        let mut first = base;
        while first >= 2 && tokens[first - 1].text == "." {
            first -= 2;
        }
        let mut hit = self.named(file, offset, &tokens.get(first)?.text, None)?;
        for part in (first + 2..=base).step_by(2) {
            hit = self
                .members(&hit)?
                .find(|field| field.symbol.name == tokens[part].text)?;
        }
        self.members(&hit)
    }

    fn members<'a>(
        &'a self,
        hit: &Resolved<'_>,
    ) -> Option<impl Iterator<Item = Resolved<'a>> + use<'a>> {
        let ty = hit.symbol.struct_type.as_deref()?;
        let lookup =
            |name, class| self.named(hit.file, hit.symbol.selection.start, name, Some(class));
        let definition = if let Some(name) = ty.strip_prefix("enum ") {
            lookup(name, Class::Enum)
        } else if let Some(name) = ty.strip_prefix("type ") {
            lookup(name, Class::Struct).or_else(|| lookup(name, Class::Enum))
        } else {
            lookup(ty, Class::Struct)
        }?;
        let owner = definition.symbol;
        let class = owner.class;
        let file = definition.file;
        let secret = hit.secret;
        Some(
            self.indexes[file]
                .iter()
                .filter(move |symbol| {
                    symbol.owner.as_deref() == Some(&owner.name)
                        && symbol.class != Class::Variant
                        && (class == Class::Struct || symbol.name == "tag")
                })
                .map(move |symbol| Resolved {
                    file,
                    symbol,
                    secret: secret || symbol.secret,
                }),
        )
    }

    pub(crate) fn scalar_type<'a>(&'a self, file: usize, symbol: &'a Symbol) -> Option<&'a str> {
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
        let expr = symbol.initializer.as_ref()?;
        self.expression_type(file, expr, depth)
            .map(|ty| ty.unwrap_or("word"))
    }

    fn expression_type<'a>(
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
                    Some(None)
                } else {
                    self.binding_type(hit.file, hit.symbol, depth).map(Some)
                }
            }
            Rule::ArrayElement | Rule::Shift => {
                self.expression_type(file, expr.kids.first()?, depth)
            }
            Rule::Comparison | Rule::Expression | Rule::Conjunction if expr.kids.len() > 1 => {
                Some(None)
            }
            Rule::Unary if tokens.get(expr.start)?.text == "!" => Some(None),
            _ => {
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
