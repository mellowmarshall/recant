#[path = "pattern_symbols.rs"]
mod pattern_symbols;
use crate::imports::Source;
use recant_ast::span::Span;
use recant_syntax::engine::{Cst, Special, Stream, run, run_recovering};
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};
use recant_syntax::parse::RECOVERY;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Procedure,
    ConstFunction,
    Impl,
    TypeAlias,
    Struct,
    Enum,
    Variant,
    Array,
    Const,
    Variable,
    Field,
}

impl Class {
    pub(crate) fn outline(self) -> u8 {
        match self {
            Self::Procedure | Self::ConstFunction => 12,
            Self::Impl => 5,
            Self::Struct | Self::TypeAlias => 23,
            Self::Enum => 10,
            Self::Variant => 22,
            Self::Array => 18,
            Self::Const => 14,
            Self::Variable => 13,
            Self::Field => 8,
        }
    }

    pub(crate) fn completion(self) -> u8 {
        match self {
            Self::Procedure | Self::ConstFunction => 3,
            Self::Impl => 22,
            Self::Struct | Self::TypeAlias => 22,
            Self::Enum => 13,
            Self::Variant => 20,
            Self::Const => 21,
            Self::Field => 5,
            Self::Array | Self::Variable => 6,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Procedure => "procedure",
            Self::ConstFunction => "const fn",
            Self::Impl => "impl",
            Self::Struct => "struct",
            Self::TypeAlias => "type alias",
            Self::Enum => "enum",
            Self::Variant => "variant",
            Self::Array => "array",
            Self::Const => "constant",
            Self::Variable => "variable",
            Self::Field => "field",
        }
    }
}

pub(crate) struct Symbol {
    pub(crate) name: String,
    pub(crate) class: Class,
    pub(crate) span: Span,
    pub(crate) selection: Span,
    pub(crate) signature: Span,
    pub(crate) scope: Option<Span>,
    pub(crate) owner: Option<String>,
    pub(crate) scalar: Option<String>,
    pub(crate) struct_type: Option<String>,
    pub(crate) initializer: Option<Cst>,
    pub(crate) secret: bool,
}

impl Symbol {
    pub(crate) fn top_level(&self) -> bool {
        self.scope.is_none() && self.owner.is_none()
    }

    pub(crate) fn exported(&self) -> bool {
        self.top_level()
            && self.name != "main"
            && matches!(
                self.class,
                Class::ConstFunction
                    | Class::Const
                    | Class::Struct
                    | Class::Enum
                    | Class::TypeAlias
                    | Class::Procedure
            )
    }

    pub(crate) fn visible(&self, offset: usize) -> bool {
        self.owner.is_none() && self.scope.is_none_or(|scope| contains(scope, offset))
    }
}

pub(crate) fn contains(span: Span, offset: usize) -> bool {
    span.start <= offset && offset < span.end
}

pub(crate) fn token_at(tokens: &[Token], offset: usize) -> Option<usize> {
    let next = tokens.partition_point(|token| token.span.start <= offset);
    let index = next.checked_sub(1)?;
    (offset <= tokens[index].span.end).then_some(index)
}

pub(crate) fn scalar(word: &str) -> bool {
    matches!(
        word,
        "bool" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64"
    )
}

struct Tokens<'a>(&'a [Token]);

impl Stream for Tokens<'_> {
    fn size(&self) -> usize {
        self.0.len()
    }

    fn terminal(&self, index: usize, text: &str) -> Option<usize> {
        let token = self.0.get(index)?;
        token.matches_terminal(text).then_some(index + 1)
    }

    fn class(&self, index: usize, rule: Rule) -> Option<bool> {
        let kind = self.0.get(index).map(|token| token.kind);
        match rule {
            Rule::Identifier => Some(matches!(kind, Some(Kind::Identifier | Kind::Error))),
            Rule::Number => Some(matches!(
                kind,
                Some(Kind::Number(_) | Kind::WideNumber(_) | Kind::Error)
            )),
            Rule::StringLiteral => Some(matches!(kind, Some(Kind::String | Kind::Error))),
            Rule::CharacterLiteral => Some(matches!(kind, Some(Kind::Character(_) | Kind::Error))),
            Rule::ByteStringLiteral => Some(matches!(kind, Some(Kind::ByteString | Kind::Error))),
            _ => None,
        }
    }

    fn special(&self, _: usize, _: Special) -> Option<usize> {
        None
    }

    fn is_keyword(&self, _: usize, _: usize) -> bool {
        false
    }

    fn is_error(&self, index: usize) -> bool {
        self.0
            .get(index)
            .is_some_and(|token| token.kind == Kind::Error)
    }
}

fn child(node: &Cst, rule: Rule) -> Option<&Cst> {
    node.kids.iter().find(|child| child.rule == rule)
}

pub(crate) fn index(source: &Source) -> Vec<Symbol> {
    let tokens = Tokens(&source.tokens);
    let mut index = Index {
        tokens: &source.tokens,
        symbols: Vec::new(),
    };
    let tree = if recant_syntax::edition::is_modern(&source.tokens) {
        Some(recant_syntax::parse::modern_index(
            &source.text,
            &source.tokens,
        ))
    } else {
        recant_syntax::parse::concrete(&source.text)
            .ok()
            .map(|(_, tree)| tree)
            .or_else(|| run_recovering(&tokens, Rule::Program, &RECOVERY).tree)
    };
    if let Some(header) = tree
        .as_ref()
        .and_then(|tree| child(tree, Rule::ModuleHeader))
    {
        index.header(header);
    } else if let Ok(header) = run(&tokens, Rule::ModuleHeader, 0) {
        index.header(&header);
    }
    if let Some(tree) = tree {
        for node in &tree.kids {
            if node.rule == Rule::ImplBlock {
                index.impl_block(node);
            }
            if node.rule == Rule::Procedure {
                index.procedure(node);
            }
        }
        crate::tuple_symbols::index(&tree, &source.tokens, &mut index.symbols);
    } else {
        for (start, token) in source.tokens.iter().enumerate() {
            if token.kind == Kind::Terminal
                && token.text == "procedure"
                && let Ok(proc) = run(&tokens, Rule::Procedure, start)
            {
                index.procedure(&proc);
            }
        }
    }
    index.symbols
}

pub(crate) struct Index<'a> {
    pub(crate) tokens: &'a [Token],
    pub(crate) symbols: Vec<Symbol>,
}

impl Index<'_> {
    fn span(&self, node: &Cst) -> Option<Span> {
        if node.start >= node.end {
            return None;
        }
        Some(
            self.tokens
                .get(node.start)?
                .span
                .to(self.tokens.get(node.end - 1)?.span),
        )
    }

    fn token(&self, node: &Cst) -> Option<&Token> {
        self.tokens.get(node.start)
    }

    fn text(&self, node: &Cst) -> String {
        self.tokens[node.start..node.end]
            .iter()
            .map(|t| t.text.as_str())
            .collect()
    }

    pub(crate) fn symbol(&self, node: &Cst, class: Class, name: &Cst) -> Option<Symbol> {
        let token = self.token(name)?;
        let span = self.span(node)?;
        (token.kind == Kind::Identifier).then(|| Symbol {
            name: token.text.clone(),
            class,
            span,
            selection: token.span,
            signature: span,
            scope: None,
            owner: None,
            scalar: child(node, Rule::ModernType)
                .filter(|_| class == Class::Const)
                .map(|ty| self.text(ty))
                .or_else(|| {
                    child(node, Rule::ScalarType)
                        .and_then(|node| self.token(node))
                        .map(|token| token.text.clone())
                }),
            struct_type: None,
            initializer: None,
            secret: child(node, Rule::SecretQualifier).is_some(),
        })
    }

    fn header(&mut self, header: &Cst) {
        for decl in header
            .kids
            .iter()
            .filter(|node| node.rule == Rule::Declaration)
        {
            if let Some(node) = decl.kids.first() {
                self.declaration(node, None, None);
            }
        }
    }

    fn declaration(&mut self, node: &Cst, scope: Option<Span>, owner: Option<&str>) {
        if node.rule == Rule::ConstFunction {
            self.const_function(node);
            return;
        }
        if node.rule == Rule::ConstDeclaration {
            self.const_scopes(node, Span::default());
        }

        let mut names = node
            .kids
            .iter()
            .filter(|child| child.rule == Rule::Identifier);
        let Some(first) = names.next() else { return };
        let (name, class) = match node.rule {
            Rule::ConstDeclaration => (first, Class::Const),
            Rule::TypeAlias => (first, Class::TypeAlias),
            Rule::ArrayDeclaration => (first, Class::Array),
            Rule::StructDefinition => (first, Class::Struct),
            Rule::EnumDefinition => (first, Class::Enum),
            Rule::EnumVariant => (first, Class::Variant),
            Rule::StructDeclaration | Rule::EnumDeclaration => {
                let Some(name) = names.next() else { return };
                (name, Class::Variable)
            }
            _ => (first, Class::Variable),
        };
        let Some(mut symbol) = self.symbol(node, class, name) else {
            return;
        };
        symbol.owner = owner.map(str::to_owned);
        if owner.is_some() && symbol.class == Class::Variable {
            symbol.class = Class::Field;
        }
        symbol.scope = scope;
        crate::const_generics::index(node, self.tokens, symbol.span, &mut self.symbols);
        if node.rule == Rule::TypeAlias
            && let Some(ty) = child(node, Rule::ModernType)
        {
            symbol.secret |= child(ty, Rule::SecretQualifier).is_some();
            symbol.struct_type = crate::record_array_symbols::record_type(self.tokens, ty);
        } else if node.rule == Rule::ArrayDeclaration {
            symbol.struct_type = crate::record_array_symbols::record_type(self.tokens, node);
            if symbol.struct_type.is_none() {
                symbol.scalar.get_or_insert_with(|| "word".into());
            }
        } else if matches!(node.rule, Rule::StructDeclaration | Rule::EnumDeclaration) {
            symbol.struct_type = self.token(first).map(|_| {
                let text = self.text(first);
                if node.rule == Rule::EnumDeclaration {
                    format!("enum {text}")
                } else if child(node, Rule::ModernNamedType).is_some() {
                    format!("type {text}")
                } else {
                    text
                }
            });
        } else if let Some(ty) = crate::record_array_symbols::record_type(self.tokens, node) {
            symbol.struct_type = Some(ty);
        } else if matches!(
            symbol.class,
            Class::Const | Class::Array | Class::Variable | Class::Field
        ) {
            symbol.scalar.get_or_insert_with(|| "word".into());
        }
        if class == Class::Struct
            && let Some(fields) = child(node, Rule::FieldList)
        {
            for field in fields
                .kids
                .iter()
                .filter(|node| node.rule == Rule::FieldDeclaration)
            {
                if let Some(decl) = field.kids.first() {
                    self.declaration(decl, None, Some(&symbol.name));
                }
            }
        }
        if class == Class::Enum {
            for variant in node.kids.iter().filter(|n| n.rule == Rule::EnumVariant) {
                self.declaration(variant, None, Some(&symbol.name));
            }
        }
        let tag = if class == Class::Enum {
            self.symbol(node, Class::Field, name).map(|mut tag| {
                tag.name = "tag".into();
                tag.scalar = Some("u32".into());
                tag.owner = Some(symbol.name.clone());
                tag
            })
        } else {
            None
        };
        self.symbols.push(symbol);
        self.symbols.extend(tag);
    }

    pub(crate) fn procedure(&mut self, proc: &Cst) {
        let Some(name) = child(proc, Rule::Identifier) else {
            return;
        };
        let Some(mut symbol) = self.symbol(proc, Class::Procedure, name) else {
            return;
        };
        let Some(keyword) = self.tokens[proc.start..name.start]
            .iter()
            .rfind(|token| matches!(token.text.as_str(), "procedure" | "fn"))
        else {
            return;
        };
        symbol.signature = keyword.span.to(symbol.selection);
        if let Some(params) = child(proc, Rule::ParameterList) {
            if let Some(span) = self.span(params) {
                symbol.signature.end = span.end;
            }
            for param in params
                .kids
                .iter()
                .filter(|node| node.rule == Rule::Parameter)
            {
                if let Some(decl) =
                    child(param, Rule::ParameterDeclaration).and_then(|node| node.kids.first())
                {
                    let start = self.symbols.len();
                    self.declaration(decl, Some(symbol.span), None);
                    if let (Some(param_symbol), Some(span)) = (
                        self.symbols.get_mut(start),
                        self.tokens.get(param.start).map(|t| t.span),
                    ) {
                        param_symbol.span.start = span.start;
                        param_symbol.signature.start = span.start;
                        param_symbol.secret |= child(param, Rule::SecretQualifier).is_some();
                    }
                }
            }
        }
        crate::const_generics::index(proc, self.tokens, symbol.span, &mut self.symbols);
        self.symbols.push(symbol);
        if let Some(body) = child(proc, Rule::Statements) {
            self.body(body, None);
        }
    }

    fn body(&mut self, node: &Cst, with_end: Option<usize>) {
        for stmt in node.kids.iter().filter(|node| node.rule == Rule::Statement) {
            let Some(form) = stmt.kids.first() else {
                continue;
            };
            if let Some(name) = child(form, Rule::Identifier) {
                let end = with_end.or_else(|| {
                    self.span(node).map(|s| {
                        if node.end == self.tokens.len() {
                            s.end.saturating_add(1)
                        } else {
                            s.end
                        }
                    })
                });
                self.binding(form, name, end);
            }
            if form.rule == Rule::ModernIfLet {
                self.pattern_bindings(form);
            }
            if form.rule == Rule::MatchStatement {
                for arm in form.kids.iter().filter(|arm| arm.rule == Rule::MatchArm) {
                    self.match_arm(arm);
                }
            }
            let end = (form.rule == Rule::WithStatement)
                .then(|| {
                    self.span(form).map(|span| {
                        span.end
                            .saturating_add(usize::from(form.end == self.tokens.len()))
                    })
                })
                .flatten();
            for (index, body) in form
                .kids
                .iter()
                .filter(|node| node.rule == Rule::Statements)
                .enumerate()
            {
                self.body(body, (index == 0).then_some(end).flatten());
            }
        }
    }

    fn match_arm(&mut self, arm: &Cst) {
        let Some(body) = child(arm, Rule::Statements) else {
            return;
        };
        self.pattern_bindings(arm);
        self.body(body, None);
    }

    fn binding(&mut self, node: &Cst, name: &Cst, with_end: Option<usize>) {
        let Some(mut symbol) = self.symbol(node, Class::Variable, name) else {
            return;
        };
        let mut scope = match node.rule {
            Rule::LetStatement => with_end.map(|end| Span::new(symbol.span.end, end)),
            Rule::LocalStatement => child(node, Rule::Statements)
                .and_then(|body| self.span(body))
                .map(|body| Span::new(body.start, symbol.span.end)),
            Rule::ForStatement => {
                symbol.scalar = Some("word".into());
                child(node, Rule::Statements).and_then(|body| self.span(body))
            }
            _ => return,
        };
        if let Some(span) = &mut scope
            && node.end == self.tokens.len()
        {
            span.end = span.end.saturating_add(1);
        }
        let Some(scope) = scope else { return };
        let header_end = match node.rule {
            Rule::ForStatement => name.end,
            _ => node
                .kids
                .iter()
                .find(|child| child.rule == Rule::Assign)
                .map_or_else(
                    || child(node, Rule::Statements).map_or(node.end, |body| body.start),
                    |node| node.start,
                ),
        };
        symbol.signature.end = self.tokens[header_end - 1].span.end;
        symbol.struct_type = crate::record_array_symbols::record_type(self.tokens, node);
        symbol.initializer = child(node, Rule::Expression).cloned();
        if node.rule == Rule::ForStatement && symbol.initializer.is_some() {
            symbol.scalar = None;
            symbol.initializer = Some(Cst {
                rule: Rule::ModernForRange,
                start: name.end,
                end: node.end,
                kids: node
                    .kids
                    .iter()
                    .filter(|n| n.rule == Rule::Expression)
                    .cloned()
                    .collect(),
            });
        }
        symbol.scope = Some(scope);
        self.symbols.push(symbol);
    }
}
