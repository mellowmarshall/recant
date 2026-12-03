use crate::imports::Source;
use recant_syntax::engine::{Cst, Special, Stream, run, run_recovering};
use recant_syntax::grammar::{Rule, TERMINALS};
use recant_syntax::lexer::{Kind, Token};
use recant_syntax::parse::RECOVERY;
use recant_syntax::span::Span;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Procedure,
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
            Self::Procedure => 12,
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
            Self::Procedure => 3,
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
                Class::Const | Class::Struct | Class::Enum | Class::TypeAlias | Class::Procedure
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

pub(crate) fn keywords(modern: bool) -> impl Iterator<Item = &'static str> {
    TERMINALS
        .into_iter()
        .filter(|word| word.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .filter(move |word| {
            if modern {
                !matches!(
                    *word,
                    "procedure" | "call" | "uncall" | "then" | "to" | "rof" | "end"
                )
            } else {
                !recant_syntax::edition::modern_only(word)
            }
        })
}

pub(crate) fn keyword_detail(word: &str) -> &'static str {
    match word {
        "bool" => "Boolean scalar type with values 0 and 1.",
        "u8" | "u16" | "u32" | "u64" => "Unsigned integer scalar type.",
        "i8" | "i16" | "i32" | "i64" => "Signed integer scalar type.",
        "secret" => {
            "Marks data as secret. Secret data cannot control branches or memory addresses (L8)."
        }
        "declassify" => "Explicitly releases a secret expression as public data (L8).",
        "with" | "end" => "Delimits reversible setup and automatic uncomputation (L6).",
        "let" => "Declares a temporary in the setup of a with block (L6).",
        "local" | "delocal" => "Declares or clears a local variable with a scoped lifetime.",
        "procedure" | "call" | "uncall" => {
            "Declares or invokes a reversible procedure. The uncall form runs it backward."
        }
        "fn" => "Declares a reversible procedure.",
        "cant" => "Runs a reversible procedure forward.",
        "recant" => "Runs a reversible procedure backward.",
        "in" => "Introduces the constant range of a counted loop.",
        "park" | "parkz" | "wake" | "wakez" => "Changes the charge state of a word (L7).",
        "requires" | "ensures" | "old" => "Describes a procedure's entry or exit contract.",
        "from" | "loop" | "until" | "invariant" | "decreases" => {
            "Describes a reversible loop or its contract."
        }
        "for" | "to" | "rof" => "Delimits a counting loop with constant bounds.",
        "if" | "then" | "else" | "fi" => {
            "Delimits a reversible conditional with entry and exit conditions."
        }
        "import" => "Makes exported declarations from a relative Recant file available here.",
        "edition" => "Declares the language edition for this module (L12).",
        "enum" => "Defines a tagged enumeration or declares a value of that type.",
        "match" => "Selects an exhaustive branch by the enum tag.",
        "len" => "Returns the length of a constant byte string.",
        "struct" => "Defines a record type or declares a value of that type.",
        "array" => "Declares a fixed-size array.",
        "const" => "Declares a compile-time word constant.",
        "do" => "Starts the body of a scoped statement.",
        "assert" => "Checks a condition during execution.",
        "burn" => "Erases a public word.",
        "in_exch" => "Exchanges a zeroed public word with the next input stream word.",
        "out_commit" => "Commits a public word to the output stream.",
        "skip" => "Leaves the store unchanged.",
        "m" => "Accesses a word in data memory.",
        _ => "Recant keyword.",
    }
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
        for proc in tree.kids.iter().filter(|node| node.rule == Rule::Procedure) {
            index.procedure(proc);
        }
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

struct Index<'a> {
    tokens: &'a [Token],
    symbols: Vec<Symbol>,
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

    fn symbol(&self, node: &Cst, class: Class, name: &Cst) -> Option<Symbol> {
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
            scalar: child(node, Rule::ScalarType)
                .and_then(|node| self.token(node))
                .map(|token| token.text.clone()),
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
        if node.rule == Rule::TypeAlias
            && let Some(ty) = child(node, Rule::ModernType)
        {
            symbol.secret |= child(ty, Rule::SecretQualifier).is_some();
            if let Some(named) = child(ty, Rule::ModernNamedType)
                && let Some(id) = child(named, Rule::Identifier)
            {
                let text = self.text(id);
                symbol.struct_type = Some(match self.tokens[named.start].text.as_str() {
                    "enum" => format!("enum {text}"),
                    "struct" => text,
                    _ => format!("type {text}"),
                });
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

    fn procedure(&mut self, proc: &Cst) {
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
                self.binding(form, name, with_end);
            }
            if form.rule == Rule::MatchStatement {
                for arm in form.kids.iter().filter(|arm| arm.rule == Rule::MatchArm) {
                    self.match_arm(arm);
                }
            }
            let end = (form.rule == Rule::WithStatement)
                .then(|| self.span(form).map(|span| span.end))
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
        let fields = child(arm, Rule::MatchPattern)
            .and_then(|p| child(p, Rule::TuplePattern).or_else(|| child(p, Rule::RecordPattern)));
        if let (Some(fields), Some(scope)) = (fields, self.span(body)) {
            for name in fields.kids.iter().filter(|n| n.rule == Rule::Identifier) {
                if let Some(mut symbol) = self.symbol(name, Class::Variable, name) {
                    symbol.scope = Some(scope);
                    self.symbols.push(symbol);
                }
            }
        }
        self.body(body, None);
    }

    fn binding(&mut self, node: &Cst, name: &Cst, with_end: Option<usize>) {
        let Some(mut symbol) = self.symbol(node, Class::Variable, name) else {
            return;
        };
        let scope = match node.rule {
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
        let Some(scope) = scope else { return };
        let header_end = match node.rule {
            Rule::ForStatement => name.end,
            _ => node
                .kids
                .iter()
                .find(|child| child.rule == Rule::Assign)
                .map_or(name.end, |node| node.start),
        };
        symbol.signature.end = self.tokens[header_end - 1].span.end;
        symbol.initializer = child(node, Rule::Expression).cloned();
        symbol.scope = Some(scope);
        self.symbols.push(symbol);
    }
}
