//! The parser: runs the syntactic productions of the grammar over the
//! tokens, recovering from syntax errors ([`engine::run_recovering`] with
//! [`RECOVERY`]), then reads the concrete tree into the AST
//! ([`crate::read`]) when there is no error.

use crate::contracts::Found;
use crate::edition::{self, DEFAULT_EDITION};
use crate::engine::{self, Cst, Expected, Rules, Special, Stream};
use crate::grammar::{
    HASH, KW_DELOCAL, KW_DO, KW_ELSE, KW_END, KW_FI, KW_FOR, KW_FROM, KW_IF, KW_LOCAL, KW_LOOP,
    KW_PROCEDURE, KW_ROF, KW_UNTIL, KW_WITH, Rule, SEMICOLON,
};
use crate::lexer::{Kind, Token, lex};
use crate::read::{Reader, too_deep};
use recant_ast::ast::Program;
use recant_ast::diag::{Code, Diagnostic, MAX_DIAGNOSTICS, bound};
use recant_ast::span::Span;
use std::path::Path;

/// The reading rules of recovery (spec/lang/README.md, Diagnostics): a
/// broken statement is skipped to a statement boundary, a broken procedure
/// to the next `procedure` (or `#` attribute starting one).
pub static RECOVERY: Rules = Rules {
    item: Rule::Statement,
    unit: Rule::Procedure,
    unit_starts: &[KW_PROCEDURE, HASH],
    separator: SEMICOLON,
    boundaries: &[
        SEMICOLON, KW_ELSE, KW_FI, KW_LOOP, KW_UNTIL, KW_DELOCAL, KW_ROF, KW_DO, KW_END,
    ],
    blocks: &[
        (KW_IF, KW_FI),
        (KW_FROM, KW_UNTIL),
        (KW_LOCAL, KW_DELOCAL),
        (KW_FOR, KW_ROF),
        (KW_WITH, KW_END),
    ],
    max_errors: MAX_DIAGNOSTICS,
};

pub(crate) struct Tokens<'a> {
    pub(crate) toks: &'a [Token],
    pub(crate) source: Option<&'a str>,
}

impl Stream for Tokens<'_> {
    fn size(&self) -> usize {
        self.toks.len()
    }

    fn terminal(&self, i: usize, t: &str) -> Option<usize> {
        let k = self.toks.get(i)?;
        k.matches_terminal(t).then_some(i + 1)
    }

    fn class(&self, i: usize, r: Rule) -> Option<bool> {
        let want = |k: &Kind| match r {
            Rule::Identifier => Some(matches!(k, Kind::Identifier | Kind::Error)),
            Rule::Number => Some(matches!(
                k,
                Kind::Number(_) | Kind::WideNumber(_) | Kind::Error
            )),
            Rule::StringLiteral => Some(matches!(k, Kind::String | Kind::Error)),
            Rule::CharacterLiteral => Some(matches!(k, Kind::Character(_) | Kind::Error)),
            Rule::ByteStringLiteral => Some(matches!(k, Kind::ByteString | Kind::Error)),
            _ => None,
        };
        match self.toks.get(i) {
            Some(t) => want(&t.kind),
            None => want(&Kind::Terminal).map(|_| false),
        }
    }

    fn special(&self, i: usize, special: Special) -> Option<usize> {
        if special == Special::ModernEdition {
            return edition::is_modern(self.toks).then_some(i);
        }
        let src = self.source?;
        if special != Special::LineBoundary {
            return None;
        }
        let start = i
            .checked_sub(1)
            .and_then(|prev| self.toks.get(prev))
            .map_or(0, |tok| tok.span.end);
        let end = self.toks.get(i).map(|tok| tok.span.start);
        end.is_none_or(|end| {
            src.get(start..end)
                .is_some_and(|gap| gap.contains(['\r', '\n']))
        })
        .then_some(i)
    }

    fn is_keyword(&self, _: usize, _: usize) -> bool {
        false
    }

    fn is_error(&self, i: usize) -> bool {
        self.toks.get(i).is_some_and(|t| t.kind == Kind::Error)
    }
}

/// Parse a program (syntax only: names are not resolved): the program, or
/// every lexical and syntax error, in source order, at most
/// [`MAX_DIAGNOSTICS`]. A lexical error in text skipped after an earlier
/// syntax error is not reported.
///
/// The parse runs on a thread of its own with a stack of [`PARSE_STACK`]
/// bytes, so the depth limit ([`engine::MAX_DEPTH`]) does not depend on
/// the caller's stack.
pub fn parse(src: &str) -> Result<Program, Vec<Diagnostic>> {
    parse_contracted(src).map(|(p, _, _)| p)
}

/// Parse `src` as the file at `path`, resolving relative `import "path.rc"`
/// directives against `path`'s parent directory.
pub fn parse_file(path: &Path, src: &str) -> Result<Program, Vec<Diagnostic>> {
    parse_file_contracted(path, src).map(|(p, _, _)| p)
}

/// [`parse`], and the contracts the program erases ([`crate::contracts`]).
pub(crate) fn parse_contracted(
    src: &str,
) -> Result<(Program, Found, &'static str), Vec<Diagnostic>> {
    run_on_parse_stack(src, None)
}

/// [`parse_file`], and the contracts the program erases ([`crate::contracts`]).
pub(crate) fn parse_file_contracted(
    path: &Path,
    src: &str,
) -> Result<(Program, Found, &'static str), Vec<Diagnostic>> {
    parse_file_contracted_layout(path, src, false)
}

#[doc = "Parse `src` as `path` and optionally capture the tagged host layout in the same pass."]
pub(crate) fn parse_file_contracted_layout(
    path: &Path,
    src: &str,
    capture_layout: bool,
) -> Result<(Program, Found, &'static str), Vec<Diagnostic>> {
    parse_file_contracted_layout_manifest(path, src, capture_layout, None)
}

#[doc = "Parse `src` as `path` with an optional pre-validated manifest and optionally capture the tagged host layout in the same pass."]
pub(crate) fn parse_file_contracted_layout_manifest(
    path: &Path,
    src: &str,
    capture_layout: bool,
    manifest: Option<Option<crate::manifest::Manifest>>,
) -> Result<(Program, Found, &'static str), Vec<Diagnostic>> {
    let read = |path: &Path| std::fs::read_to_string(path);
    parse_file_contracted_configured(
        path,
        src,
        &read,
        None,
        capture_layout,
        false,
        manifest,
        Vec::new(),
    )
    .map_err(|err| err.diagnostics)
}

#[doc = "Parse `src` as `path` once for host binding generation, capturing its C++-ordered layout and optional root constants."]
pub(crate) fn parse_file_contracted_bindgen(
    path: &Path,
    src: &str,
    capture_consts: bool,
    read: &ReadImport<'_>,
) -> Result<(Program, Found, &'static str), Vec<Diagnostic>> {
    let mut file = FileContext::new(path, read).map_err(|d| vec![d])?;
    file.capture_layout = true;
    file.layout_cpp = true;
    file.capture_consts = capture_consts;
    run_on_parse_stack(src, Some(&file))
}

#[doc = "Parse `src` as `path` with a custom reader, optional virtual overlay predicate, optional pre-validated manifest, cached manifests, and layout/doc capture flags."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_file_contracted_configured(
    path: &Path,
    src: &str,
    read: &ReadImport<'_>,
    has_virtual: Option<&HasVirtual<'_>>,
    capture_layout: bool,
    capture_doc: bool,
    manifest: Option<Option<crate::manifest::Manifest>>,
    known_manifests: Vec<crate::manifest::Manifest>,
) -> Result<(Program, Found, &'static str), Box<crate::contracts::ParseFileError>> {
    let mut file = match manifest {
        Some(manifest) => FileContext::with_manifests(
            path,
            read,
            has_virtual,
            manifest,
            known_manifests,
            capture_layout,
            capture_doc,
        ),
        None => {
            FileContext::new_reusing(path, read, has_virtual, known_manifests).map_err(|d| {
                Box::new(crate::contracts::ParseFileError {
                    diagnostics: vec![d],
                    imports: Default::default(),
                })
            })?
        }
    };
    file.capture_layout = capture_layout;
    file.capture_doc = capture_doc;
    run_on_parse_stack_full(src, Some(&file))
}

pub(crate) type ReadImport<'a> = dyn Fn(&Path) -> std::io::Result<String> + Sync + 'a;
pub(crate) type HasVirtual<'a> = dyn Fn(&Path) -> bool + Sync + 'a;

pub(crate) struct FileContext<'a> {
    pub(crate) path: &'a Path,
    pub(crate) read: &'a ReadImport<'a>,
    pub(crate) has_virtual: Option<&'a HasVirtual<'a>>,
    pub(crate) manifest: Option<crate::manifest::Manifest>,
    pub(crate) known_manifests: Vec<crate::manifest::Manifest>,
    pub(crate) capture_layout: bool,
    pub(crate) layout_cpp: bool,
    pub(crate) capture_consts: bool,
    pub(crate) capture_doc: bool,
}

impl<'a> FileContext<'a> {
    pub(crate) fn new(path: &'a Path, read: &'a ReadImport<'a>) -> Result<Self, Diagnostic> {
        Self::new_reusing(path, read, None, Vec::new())
    }

    pub(crate) fn new_reusing(
        path: &'a Path,
        read: &'a ReadImport<'a>,
        has_virtual: Option<&'a HasVirtual<'a>>,
        known_manifests: Vec<crate::manifest::Manifest>,
    ) -> Result<Self, Diagnostic> {
        let manifest = crate::manifest::Manifest::discover_reusing(
            crate::imports_path::directory(path),
            &known_manifests,
        )
        .map_err(|e| Diagnostic::new(Code::Import, Span::default(), e.to_string()))?;
        Ok(Self::with_manifests(
            path,
            read,
            has_virtual,
            manifest,
            known_manifests,
            false,
            false,
        ))
    }

    pub(crate) fn with_manifests(
        path: &'a Path,
        read: &'a ReadImport<'a>,
        has_virtual: Option<&'a HasVirtual<'a>>,
        manifest: Option<crate::manifest::Manifest>,
        mut known_manifests: Vec<crate::manifest::Manifest>,
        capture_layout: bool,
        capture_doc: bool,
    ) -> Self {
        if let Some(m) = &manifest
            && !known_manifests.iter().any(|k| k.path() == m.path())
        {
            known_manifests.push(m.clone());
        }
        Self {
            path,
            read,
            has_virtual,
            manifest,
            known_manifests,
            capture_layout,
            layout_cpp: false,
            capture_consts: false,
            capture_doc,
        }
    }

    pub(crate) fn child_reusing(
        &self,
        path: &'a Path,
        known_manifests: &mut Vec<crate::manifest::Manifest>,
    ) -> Result<Self, Diagnostic> {
        let manifest = crate::manifest::Manifest::discover_reusing(
            crate::imports_path::directory(path),
            known_manifests,
        )
        .map_err(|e| Diagnostic::new(Code::Import, Span::default(), e.to_string()))?;
        if let Some(m) = &manifest
            && !known_manifests.iter().any(|k| k.path() == m.path())
        {
            known_manifests.push(m.clone());
        }
        Ok(Self {
            path,
            read: self.read,
            has_virtual: self.has_virtual,
            manifest,
            known_manifests: known_manifests.clone(),
            capture_layout: false,
            layout_cpp: false,
            capture_consts: false,
            capture_doc: false,
        })
    }
}

pub(crate) fn parse_file_with(
    path: &Path,
    src: &str,
    read: &ReadImport<'_>,
) -> Result<(Program, Found, &'static str), Vec<Diagnostic>> {
    let file = FileContext::new(path, read).map_err(|d| vec![d])?;
    run_on_parse_stack(src, Some(&file))
}

fn run_on_parse_stack(
    src: &str,
    file: Option<&FileContext<'_>>,
) -> Result<(Program, Found, &'static str), Vec<Diagnostic>> {
    run_on_parse_stack_full(src, file).map_err(|err| err.diagnostics)
}

fn run_on_parse_stack_full(
    src: &str,
    file: Option<&FileContext<'_>>,
) -> Result<(Program, Found, &'static str), Box<crate::contracts::ParseFileError>> {
    on_parse_stack(src, || parse_here_full(src, file))
}

fn on_parse_stack<T: Send>(src: &str, read: impl Fn() -> T + Send + Copy) -> T {
    recant_meter::charge(recant_meter::Unit::Parse, src.len() as u64);
    std::thread::scope(|s| {
        match std::thread::Builder::new()
            .stack_size(PARSE_STACK)
            .spawn_scoped(s, recant_meter::carry(read))
        {
            Ok(h) => h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
            Err(_) => read(),
        }
    })
}

/// The stack of the parse thread: room for [`engine::MAX_DEPTH`] nested
/// productions in a debug build, with a wide margin.
pub const PARSE_STACK: usize = 64 << 20;

#[doc = "The source tokens and concrete grammar tree, before desugaring."]
pub fn concrete(src: &str) -> Result<(Vec<Token>, Cst), Vec<Diagnostic>> {
    with_concrete(src, |tokens, tree| (tokens, tree))
}

#[doc = "Use a module's source tokens and concrete tree on the parser stack."]
pub fn with_concrete<T: Send>(
    src: &str,
    visit: impl Fn(Vec<Token>, Cst) -> T + Send + Copy,
) -> Result<T, Vec<Diagnostic>> {
    on_parse_stack(src, move || {
        parse_tokens(src, true).map(|p| visit(p.tokens, p.tree))
    })
}

#[doc = "Read the header and procedure declarations of an edition 2027 editor buffer."]
#[doc = "Run this on the editor's parser stack. Incomplete bodies retain their signatures."]
pub fn modern_index(src: &str, tokens: &[Token]) -> Cst {
    recant_meter::charge(recant_meter::Unit::Parse, src.len() as u64);
    crate::ed2027_parse::index(src, tokens)
}

#[derive(Clone)]
pub(crate) struct Parsed {
    pub(crate) tokens: Vec<Token>,
    pub(crate) tree: Cst,
    pub(crate) edition: Option<&'static str>,
}

impl Parsed {
    pub(crate) fn project_edition(
        &self,
        manifest: Option<&crate::manifest::Manifest>,
    ) -> Result<&'static str, Diagnostic> {
        let selected = self.edition.unwrap_or(DEFAULT_EDITION);
        if let Some(pinned) = manifest.and_then(|m| m.edition)
            && selected != pinned
        {
            let span = if self.edition.is_some() {
                self.tokens[1].span
            } else {
                Span::point(self.tokens.first().map_or(0, |t| t.span.start))
            };
            return Err(Diagnostic::new(
                Code::UnknownEdition,
                span,
                format!("edition {selected:?} differs from the project edition {pinned:?}"),
            ));
        }
        Ok(selected)
    }
}

/// Lex and parse `src` into tokens and a concrete syntax tree. When
/// `allow_header_only` is true (an imported library file), a file with only
/// imports and declarations (`Rule::ModuleHeader`) is also accepted.
pub(crate) fn parse_tokens(src: &str, allow_header_only: bool) -> Result<Parsed, Vec<Diagnostic>> {
    let lexed = lex(src);
    let toks = &lexed.tokens;
    edition::check_leading(toks).map_err(|d| vec![d])?;
    if edition::is_modern(toks) {
        return crate::ed2027_parse::parse(src, lexed, allow_header_only);
    }
    if let Some(pair) = toks
        .windows(2)
        .find(|p| p[0].text == "const" && p[1].text == "fn")
    {
        return Err(vec![Diagnostic::new(
            Code::InvalidConst,
            pair[0].span.to(pair[1].span),
            "const fn requires edition 2027",
        )]);
    }
    let has_proc = toks
        .iter()
        .any(|t| t.kind == Kind::Terminal && (t.text == KW_PROCEDURE || t.text == HASH));
    let start_rule = if allow_header_only && !has_proc {
        Rule::ModuleHeader
    } else {
        Rule::Program
    };
    let span_at = |k: usize| toks.get(k).map_or(Span::point(lexed.end), |t| t.span);
    let r = engine::run_recovering(&Tokens { toks, source: None }, start_rule, &RECOVERY);
    let mut ds: Vec<Diagnostic> = r
        .errors
        .iter()
        .map(|e| syntax(e.at, &e.expected, toks, lexed.end))
        .collect();
    // text skipped after a syntax error, and the text after the point
    // where reading stopped as too deep
    let mut skipped: Vec<(usize, usize)> = r
        .errors
        .iter()
        .map(|e| (span_at(e.at).start, span_at(e.resume).start))
        .collect();
    if let Some(at) = r.too_deep {
        ds.push(too_deep(span_at(at), true));
        skipped.push((span_at(at).start, usize::MAX));
    }
    ds.extend(lexed.errors.into_iter().filter(|l| {
        !skipped
            .iter()
            .any(|&(a, b)| a < l.span.start && l.span.start < b)
    }));
    ds.sort_by_key(|d| d.span.start);
    match (r.tree, ds.is_empty()) {
        (Some(tree), true) => {
            let edition = edition::declared(toks, &tree)
                .map_err(|d| vec![d])?
                .map(|e| e.name);
            Ok(Parsed {
                tree: crate::ed2027_lower::normalize(tree, toks),
                tokens: lexed.tokens,
                edition,
            })
        }
        (None, true) => Err(vec![Diagnostic::new(
            Code::Syntax,
            Span::point(lexed.end),
            "the parse stopped without a diagnostic",
        )]),
        _ => Err(bound(ds, r.too_many)),
    }
}

fn parse_here_full(
    src: &str,
    file: Option<&FileContext<'_>>,
) -> Result<(Program, Found, &'static str), Box<crate::contracts::ParseFileError>> {
    let fail_with = |diagnostics, imports| {
        Box::new(crate::contracts::ParseFileError {
            diagnostics,
            imports,
        })
    };
    let base_snapshot = || {
        file.map_or_else(Default::default, |f| {
            crate::contracts::ImportSnapshot::from_loaded(&f.known_manifests, &[])
        })
    };
    let parsed = parse_tokens(src, false).map_err(|ds| fail_with(ds, base_snapshot()))?;
    let edition = parsed
        .project_edition(file.and_then(|s| s.manifest.as_ref()))
        .map_err(|d| fail_with(vec![d], base_snapshot()))?;
    let reader = Reader::new(&parsed.tokens);
    let p = match reader.program(&parsed.tree, file) {
        Ok(p) => p,
        Err(ds) => {
            let mut snap = reader.contracts.take().imported_sources;
            snap.merge(base_snapshot());
            return Err(fail_with(bound(ds, false), snap));
        }
    };
    let mut found = reader.contracts.take();
    if file.is_some_and(|f| f.capture_doc) {
        found.doc_surface = Some(crate::doc_surface::DocSurface {
            tokens: parsed.tokens,
            tree: parsed.tree,
            const_values: std::mem::take(&mut found.doc_consts),
            type_names: std::mem::take(&mut found.doc_types),
        });
    }
    Ok((p, found, edition))
}

/// The diagnostic of a syntax error: what could come where it was found,
/// and what is there.
pub(crate) fn syntax(
    at: usize,
    expected: &std::collections::BTreeSet<Expected>,
    toks: &[Token],
    end: usize,
) -> Diagnostic {
    let mut want: Vec<String> = expected
        .iter()
        .map(|x| match x {
            Expected::Term(t) => format!("\"{t}\""),
            Expected::Class(r) => r.name().to_string(),
            Expected::End => String::from("end of input"),
        })
        .collect();
    want.sort();
    let list = match &want[..] {
        [] => String::from("nothing"),
        [one] => one.clone(),
        [init @ .., last] => format!("{} or {last}", init.join(", ")),
    };
    let (span, found) = match toks.get(at) {
        Some(t) => (t.span, format!("`{}`", t.text)),
        None => (Span::point(end), String::from("the end of input")),
    };
    let mut d = Diagnostic::new(
        Code::Syntax,
        span,
        format!("expected {list}, found {found}"),
    );
    d.expected = want;
    d
}
