use crate::analysis_index::AnalysisIndex;
use crate::energy::Energy;
use crate::imports::{Buffers, Graph};
use crate::spatial_symbols::region_member;
use crate::symbols::{self, Class, Symbol};
use crate::utf16::Lines;
use recant_ast::contracts::Contracted;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use recant_mir::{interp::Site, lower, park, wf};
use recant_syntax::const_typed::TypedConst;
use recant_syntax::grammar::KW_EDITION;
use recant_syntax::lexer::Kind;
use std::cell::{Cell, Ref};

const NESTING: usize = 12;

#[doc = "Which analysis stage produced a compilation's diagnostics."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stage {
    Parse,
    Wf,
    Park,
}

pub(crate) struct Analysis {
    pub(crate) graph: Graph,
    pub(crate) spatial: crate::spatial_model::SpatialModel,
    pub(crate) indexes: Vec<Vec<Symbol>>,
    pub(crate) index: AnalysisIndex,
    pub(crate) lines: Vec<Lines>,
    pub(crate) stage: Stage,
    pub(crate) diagnostics: Vec<Report>,
    pub(crate) energy: Option<Energy>,
    consts: crate::const_values::Cache,
    nesting: Cell<usize>,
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

#[doc = "Run on a thread with the parse stack, or here when no thread starts."]
pub(crate) fn deep<T: Send>(run: impl Fn() -> T + Send + Copy) -> T {
    std::thread::scope(|scope| {
        match std::thread::Builder::new()
            .stack_size(recant_syntax::parse::PARSE_STACK)
            .spawn_scoped(scope, recant_meter::carry(run))
        {
            Ok(thread) => thread
                .join()
                .unwrap_or_else(|error| std::panic::resume_unwind(error)),
            Err(_) => run(),
        }
    })
}

fn diagnose_program(
    program: Result<Contracted, Vec<Diagnostic>>,
    build_energy: bool,
) -> (Stage, Vec<Report>, Option<Energy>) {
    let mut energy = None;
    let (stage, diagnostics) = match program.and_then(|program| {
        lower::lower_contracted(&program).map(|(module, map)| (module, map, program.origins))
    }) {
        Err(diagnostics) => (
            Stage::Parse,
            diagnostics.into_iter().map(Report::from).collect(),
        ),
        Ok((module, map, origins)) => match wf::check(&module) {
            Err(errors) => (
                Stage::Wf,
                errors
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
            ),
            Ok(checked) => {
                let diagnostics = park::diagnostics(&checked, &map);
                if build_energy && diagnostics.is_empty() {
                    energy = Some(Energy::new(module, map, origins));
                }
                (
                    Stage::Park,
                    diagnostics.into_iter().map(Report::from).collect(),
                )
            }
        },
    };
    (stage, diagnostics, energy)
}

fn diagnose(graph: &Graph) -> (Stage, Vec<Report>, Option<Energy>) {
    diagnose_program(graph.parse(), true)
}

#[doc = "Diagnostics and stage for `graph` with `text` replacing the root buffer."]
pub(crate) fn diagnose_root(graph: &Graph, text: &str) -> (Stage, Vec<Report>) {
    let (stage, diagnostics, _) = diagnose_program(graph.parse_root(text), false);
    (stage, diagnostics)
}

pub(crate) struct Resolved<'a> {
    pub(crate) file: usize,
    pub(crate) symbol: &'a Symbol,
    pub(crate) secret: bool,
}

impl Analysis {
    pub(crate) fn new(uri: &str, buffers: &Buffers) -> Self {
        deep(|| Self::compile(uri, buffers))
    }

    fn compile(uri: &str, buffers: &Buffers) -> Self {
        let mut graph = Graph::load(uri, buffers);
        for file in &mut graph.files {
            file.exact_tree = crate::syntax_nodes::parse(file);
        }
        let lines = graph
            .files
            .iter()
            .map(|file| Lines::new(&file.text))
            .collect();
        let spatial = crate::spatial_model::SpatialModel::build(&graph.files[0]);
        let indexes: Vec<Vec<Symbol>> = graph.files.iter().map(symbols::index).collect();
        let index = AnalysisIndex::new(&graph, &indexes);
        let (stage, diagnostics, energy) = diagnose(&graph);
        let consts = crate::const_values::Cache::new(graph.files.len());
        let mut doc = Self {
            graph,
            spatial,
            indexes,
            index,
            lines,
            stage,
            diagnostics,
            energy,
            consts,
            nesting: Cell::new(0),
        };
        doc.resolve_capacities();
        doc
    }

    pub(crate) fn reachable(&self, file: usize) -> &[usize] {
        self.index.reachable(file)
    }

    pub(crate) fn call_value(&self, span: Span) -> Option<String> {
        self.consts.call_value(&self.graph, &self.indexes, span)
    }

    pub(crate) fn const_value(&self, file: usize, name: &str) -> Option<String> {
        self.consts.const_value(
            &self.graph,
            &self.indexes,
            self.diagnostics.is_empty(),
            file,
            name,
        )
    }

    pub(crate) fn const_types(&self) -> Ref<'_, [TypedConst]> {
        self.consts
            .const_types(&self.graph, &self.indexes, self.diagnostics.is_empty())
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
        let reachable = self.reachable(file);
        local
            .into_iter()
            .map(move |symbol| Resolved {
                file,
                symbol,
                secret: symbol.secret,
            })
            .chain(reachable.iter().copied().flat_map(move |file| {
                self.indexes[file]
                    .iter()
                    .filter(|symbol| symbol.exported())
                    .map(move |symbol| Resolved {
                        file,
                        symbol,
                        secret: symbol.secret,
                    })
            }))
    }

    fn nested<T>(&self, run: impl FnOnce() -> Option<T>) -> Option<T> {
        let depth = self.nesting.get();
        if depth >= NESTING {
            return None;
        }
        self.nesting.set(depth + 1);
        let found = run();
        self.nesting.set(depth);
        found
    }

    pub(crate) fn resolve(&self, file: usize, index: usize) -> Option<Resolved<'_>> {
        self.nested(|| self.located(file, index))
    }

    fn located(&self, file: usize, index: usize) -> Option<Resolved<'_>> {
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
        if crate::keyword_docs::len_call(tokens, index) {
            return None;
        }
        if crate::keyword_docs::impl_header(tokens, index) {
            return None;
        }
        if let Some(hit) = crate::spatial_symbols::resolve_spatial(self, file, index) {
            return hit;
        }
        if let Some((field, _, _)) = self.const_pattern_field(file, index, false) {
            return Some(field);
        }
        if let Some(field) = self.const_literal_field(file, index) {
            return Some(field);
        }
        if let Some(symbol) = self
            .index
            .by_selection(file, token.span)
            .map(|idx| &self.indexes[file][idx])
        {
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
        let receiver = matches!(next, Some("." | "["));
        match prev {
            Some(".") => self
                .fields(file, index.checked_sub(2)?, token.span.start)?
                .find(|field| field.symbol.name == token.text),
            Some("call" | "uncall") if !qualified_member && !receiver => {
                self.named_matching(file, token.span.start, &token.text, Symbol::callable)
            }
            Some("cant" | "recant")
                if recant_syntax::edition::is_modern(tokens) && !qualified_member && !receiver =>
            {
                self.named_matching(file, token.span.start, &token.text, Symbol::callable)
            }
            Some("for")
                if index >= 3
                    && !qualified_member
                    && tokens[index - 3].text == "proof"
                    && tokens[index - 2].kind == Kind::Identifier =>
            {
                self.named_matching(file, token.span.start, &token.text, Symbol::callable)
            }
            Some("as") => self.named(file, token.span.start, &token.text, Some(Class::TypeAlias)),
            Some("trait") => self.named(file, token.span.start, &token.text, Some(Class::Trait)),
            Some("struct") => self.named(file, token.span.start, &token.text, Some(Class::Struct)),
            Some("enum") => self.named(file, token.span.start, &token.text, Some(Class::Enum)),
            Some("::") => self
                .variants(file, index.checked_sub(2)?, token.span.start)?
                .find(|variant| variant.symbol.name == token.text),
            _ if next == Some("for") => self
                .named(file, token.span.start, &token.text, Some(Class::Trait))
                .or_else(|| self.named(file, token.span.start, &token.text, None)),
            _ if qualified_member => {
                let named = |class| self.named(file, token.span.start, &token.text, Some(class));
                let mut region = None;
                if recant_syntax::edition::is_spatial(tokens) {
                    let (member, rest) = tokens[index + 2..].split_first()?;
                    if let Some(target) = self.module(file, &token.text)
                        && self.exported_in(target, &member.text, &[]).is_some()
                    {
                        return None;
                    }
                    region = named(Class::Region);
                    if let Some(hit) = &region
                        && region_member(self, file, hit.symbol, &member.text, rest).is_some()
                    {
                        return region;
                    }
                }
                named(Class::Enum)
                    .or_else(|| named(Class::Struct))
                    .or_else(|| named(Class::Trait))
                    .or_else(|| named(Class::TypeAlias))
                    .or_else(|| named(Class::TypeParam))
                    .or(region)
            }
            _ if receiver => self.named_matching(file, token.span.start, &token.text, |symbol| {
                matches!(symbol.class, Class::Variable | Class::Array | Class::Const)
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
        self.named_matching(file, offset, name, |symbol| {
            class.is_none_or(|class| symbol.class == class)
        })
    }

    #[doc = "The innermost visible symbol the predicate accepts, else the first exported one of a reachable file."]
    pub(crate) fn named_matching(
        &self,
        file: usize,
        offset: usize,
        name: &str,
        matches: impl Fn(&Symbol) -> bool,
    ) -> Option<Resolved<'_>> {
        let symbols = &self.indexes[file];
        if let Some(symbol) = self
            .index
            .by_name(file, name)
            .iter()
            .map(|&idx| &symbols[idx])
            .filter(|symbol| symbol.visible(offset) && matches(symbol))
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
        for &file in self.reachable(file) {
            let symbols = &self.indexes[file];
            if let Some(symbol) = self
                .index
                .by_name(file, name)
                .iter()
                .map(|&idx| &symbols[idx])
                .find(|symbol| symbol.exported() && matches(symbol))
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
        let symbols = &self.indexes[file];
        Some(
            self.index
                .by_owner(file, &owner.name)
                .iter()
                .map(move |&idx| &symbols[idx])
                .filter(|symbol| {
                    matches!(
                        symbol.class,
                        Class::Variant | Class::Procedure | Class::ConstFunction | Class::Const
                    )
                })
                .map(move |symbol| Resolved {
                    file,
                    symbol,
                    secret: false,
                }),
        )
    }

    pub(crate) fn inferred_record<'a>(&'a self, hit: &Resolved<'a>) -> Option<Resolved<'a>> {
        match self.nested(|| {
            self.const_pattern_type(hit.file, hit.symbol, 64)
                .or_else(|| self.initializer_type(hit.file, hit.symbol, 64))
        })? {
            crate::const_pattern_symbols::ValueType::Record(owner) => Some(owner),
            _ => None,
        }
    }

    pub(crate) fn members<'a>(
        &'a self,
        hit: &Resolved<'a>,
    ) -> Option<impl Iterator<Item = Resolved<'a>> + use<'a>> {
        let tainted = self.tainted(hit);
        let (definition, secret) = if let Some(ty) = hit.symbol.struct_type.as_deref() {
            self.resolve_record(hit.file, hit.symbol.selection.start, ty, tainted)?
        } else if let Some(owner) = self.inferred_record(hit) {
            (owner, tainted)
        } else {
            (self.unit_variant_owner(hit)?, false)
        };
        let owner = definition.symbol;
        let class = owner.class;
        let tagged = !self.const_enum_value(hit);
        let file = definition.file;
        let symbols = &self.indexes[file];
        Some(
            self.index
                .by_owner(file, &owner.name)
                .iter()
                .map(move |&idx| &symbols[idx])
                .filter(move |symbol| {
                    !matches!(symbol.class, Class::Variant | Class::Const)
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
}
