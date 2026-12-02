use crate::utf16::{file_path, file_uri};
use recant_syntax::contracts::{self, Contracted};
use recant_syntax::diag::{Code, Diagnostic};
use recant_syntax::grammar::KW_EDITION;
use recant_syntax::lexer::{Kind, Token, lex};
use recant_syntax::span::Span;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, DirBuilder};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_MODULES: usize = 256;

pub(crate) struct Source {
    pub(crate) uri: String,
    pub(crate) text: String,
    pub(crate) tokens: Vec<Token>,
    pub(crate) imports: Vec<Import>,
}

pub(crate) struct Import {
    pub(crate) span: Span,
    pub(crate) path: String,
    pub(crate) target: Option<usize>,
}

pub(crate) struct Graph {
    pub(crate) files: Vec<Source>,
    path: Option<PathBuf>,
    imports: HashMap<PathBuf, Option<usize>>,
    live: bool,
}

pub(crate) type Buffers = BTreeMap<String, Buffer>;

pub(crate) struct Buffer {
    pub(crate) text: String,
    pub(crate) version: i32,
}

impl Source {
    fn new(uri: String, text: String) -> Self {
        let tokens = lex(&text).tokens;
        let rest = match tokens.as_slice() {
            [first, second, tail @ ..]
                if first.matches_terminal(KW_EDITION) && second.kind == Kind::String =>
            {
                tail
            }
            other => other,
        };
        let imports = rest
            .as_chunks::<2>()
            .0
            .iter()
            .take_while(|pair| pair[0].text == "import" && pair[1].kind == Kind::String)
            .map(|pair| Import {
                span: pair[1].span,
                path: pair[1].text[1..pair[1].text.len() - 1].into(),
                target: None,
            })
            .collect();
        Self {
            uri,
            text,
            tokens,
            imports,
        }
    }
}

pub(crate) fn path_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        let mut normalized = PathBuf::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    normalized.pop();
                }
                other => normalized.push(other),
            }
        }
        normalized
    })
}

impl Graph {
    pub(crate) fn load(uri: &str, buffers: &Buffers) -> Self {
        let path = file_path(uri);
        let mut graph = Self {
            files: vec![Source::new(uri.into(), buffers[uri].text.clone())],
            path,
            imports: HashMap::new(),
            live: false,
        };
        if let Some(path) = graph.path.clone() {
            graph.imports.insert(path_key(&path), Some(0));
            graph.load_imports(0, &path, buffers);
        }
        graph
    }

    pub(crate) fn depends_on(&self, path: &Path) -> bool {
        self.imports.contains_key(path)
    }

    pub(crate) fn reachable(&self, root: usize) -> Vec<usize> {
        let mut visited = vec![false; self.files.len()];
        visited[root] = true;
        let mut files = Vec::new();
        let mut pending = vec![root];
        while let Some(file) = pending.pop() {
            for target in self.files[file]
                .imports
                .iter()
                .filter_map(|import| import.target)
            {
                if !std::mem::replace(&mut visited[target], true) {
                    files.push(target);
                    pending.push(target);
                }
            }
        }
        files
    }

    fn load_imports(&mut self, id: usize, path: &Path, buffers: &Buffers) {
        let Some(parent) = path.parent() else { return };
        for index in 0..self.files[id].imports.len() {
            let name = Path::new(&self.files[id].imports[index].path);
            if name.is_absolute() || name.as_os_str().is_empty() {
                continue;
            }
            let path = parent.join(name);
            let key = path_key(&path);
            let target = if let Some(&cached) = self.imports.get(&key) {
                cached
            } else if self.files.len() > MAX_MODULES {
                None
            } else {
                let next = self.files.len();
                let source = buffers
                    .iter()
                    .find(|(uri, _)| file_path(uri).is_some_and(|p| path_key(&p) == key));
                let file = match source {
                    Some((uri, buffer)) => {
                        self.live = true;
                        Some(Source::new(uri.clone(), buffer.text.clone()))
                    }
                    None => fs::read_to_string(&path)
                        .ok()
                        .map(|text| Source::new(file_uri(&key), text)),
                };
                self.imports.insert(key, file.as_ref().map(|_| next));
                file.map(|file| {
                    self.files.push(file);
                    self.load_imports(next, &path, buffers);
                    next
                })
            };
            self.files[id].imports[index].target = target;
        }
    }

    pub(crate) fn parse(&self) -> (Parsed, SourceEdits) {
        let source = &self.files[0].text;
        let Some(path) = &self.path else {
            return (contracts::parse(source), SourceEdits::default());
        };
        if !self.live {
            return (contracts::parse_file(path, source), SourceEdits::default());
        }
        match self.stage() {
            Ok((stage, mut root)) => {
                let text = std::mem::take(&mut root.text);
                let mut result = contracts::parse_file(&stage.file(0), &text);
                if let Err(diagnostics) = &mut result {
                    for diagnostic in diagnostics {
                        for (file, display) in &stage.originals {
                            diagnostic.message = diagnostic.message.replace(file, display);
                        }
                    }
                }
                (result, root)
            }
            Err(error) => (
                Err(vec![Diagnostic {
                    code: Code::Import,
                    span: self.files[0]
                        .imports
                        .first()
                        .map_or(Span::default(), |import| import.span),
                    message: format!("cannot analyze unsaved imports: {error}"),
                    expected: Vec::new(),
                }]),
                SourceEdits::default(),
            ),
        }
    }

    fn stage(&self) -> io::Result<(Stage, SourceEdits)> {
        let mut stage = Stage::new()?;
        let mut root = None;
        for (id, source) in self.files.iter().enumerate() {
            let mut edits = SourceEdits {
                text: String::new(),
                spans: Vec::new(),
            };
            let mut end = 0;
            for import in &source.imports {
                if Path::new(&import.path).is_absolute() || import.path.is_empty() {
                    continue;
                }
                let file = import.target.map_or_else(
                    || format!("missing-{id}-{}.rc", import.span.start),
                    Stage::name,
                );
                edits.text.push_str(&source.text[end..import.span.start]);
                let start = edits.text.len();
                edits.text.push('"');
                edits.text.push_str(&file);
                edits.text.push('"');
                edits
                    .spans
                    .push((import.span, Span::new(start, edits.text.len())));
                end = import.span.end;
                stage
                    .originals
                    .entry(file)
                    .or_insert_with(|| import.path.clone());
            }
            edits.text.push_str(&source.text[end..]);
            fs::write(stage.file(id), &edits.text)?;
            if id == 0 {
                root = Some(edits);
            }
        }
        if let Some(name) = self.path.as_deref().and_then(Path::file_name) {
            stage
                .originals
                .insert(Stage::name(0), name.to_string_lossy().into_owned());
        }
        Ok((stage, root.expect("graph has a root file")))
    }
}

struct Stage {
    dir: PathBuf,
    originals: BTreeMap<String, String>,
}

impl Stage {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        loop {
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("recant-lsp-{}-{sequence}", std::process::id()));
            match builder.create(&dir) {
                Ok(()) => {
                    return Ok(Self {
                        dir,
                        originals: BTreeMap::new(),
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn name(id: usize) -> String {
        format!("lsp-module-{id}.rc")
    }

    fn file(&self, id: usize) -> PathBuf {
        self.dir.join(Self::name(id))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

type Parsed = Result<Contracted, Vec<Diagnostic>>;

#[derive(Clone, Default)]
pub(crate) struct SourceEdits {
    text: String,
    spans: Vec<(Span, Span)>,
}

impl SourceEdits {
    fn original(&self, offset: usize) -> usize {
        let mut previous = (0, 0);
        for (before, after) in &self.spans {
            if offset <= after.start {
                break;
            }
            if offset < after.end {
                return before.start;
            }
            previous = (before.end, after.end);
        }
        previous.0 + (offset - previous.1)
    }

    pub(crate) fn span(&self, span: Span) -> Span {
        Span::new(self.original(span.start), self.original(span.end))
    }
}
