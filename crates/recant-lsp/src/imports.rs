use crate::utf16::{file_path, file_uri};
use recant_ast::contracts::Contracted;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use recant_syntax::contracts;
use recant_syntax::grammar::KW_EDITION;
use recant_syntax::lexer::{Kind, Token, lex};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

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
    pub(crate) alias: Option<String>,
    pub(crate) target: Option<usize>,
}

pub(crate) struct Graph {
    pub(crate) files: Vec<Source>,
    path: Option<PathBuf>,
    imports: HashMap<PathBuf, Option<usize>>,
    watched: HashSet<PathBuf>,
}

pub(crate) type Buffers = BTreeMap<String, Buffer>;

pub(crate) struct Buffer {
    pub(crate) text: String,
    pub(crate) version: i32,
}

impl Source {
    fn new(uri: String, text: String) -> Self {
        let tokens = lex(&text).tokens;
        let modern = recant_syntax::edition::is_modern(&tokens);
        let rest = match tokens.as_slice() {
            [first, second, tail @ ..]
                if first.matches_terminal(KW_EDITION) && second.kind == Kind::String =>
            {
                tail
            }
            other => other,
        };
        let mut rest = rest;
        let mut imports = Vec::new();
        loop {
            if modern {
                rest = &rest[rest.iter().take_while(|t| t.text == ";").count()..];
            }
            let [keyword, literal, tail @ ..] = rest else {
                break;
            };
            if keyword.text != "import" || literal.kind != Kind::String {
                break;
            }
            let (alias, tail) = match tail {
                [as_token, name, rest @ ..]
                    if as_token.text == "as" && name.kind == Kind::Identifier =>
                {
                    (Some(name.text.clone()), rest)
                }
                _ => (None, tail),
            };
            let Some(path) = literal
                .text
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
            else {
                break;
            };
            imports.push(Import {
                alias,
                span: literal.span,
                path: path.into(),
                target: None,
            });
            rest = tail;
        }
        Self {
            uri,
            text,
            tokens,
            imports,
        }
    }
}

pub(crate) fn path_key(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let mut cur = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => cur.push(prefix.as_os_str()),
            Component::RootDir => cur.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if let Ok(canon) = fs::canonicalize(&cur) {
                    cur = canon;
                }
                cur.pop();
                if let Ok(canon) = fs::canonicalize(&cur) {
                    cur = canon;
                }
            }
            Component::Normal(segment) => {
                cur.push(segment);
                if let Ok(canon) = fs::canonicalize(&cur) {
                    cur = canon;
                }
            }
        }
    }
    cur
}

#[doc = "True when a named import suffix stays strictly inside its module root."]
pub(crate) fn valid_named_module(module: &Path) -> bool {
    !module.as_os_str().is_empty()
        && !module.as_os_str().as_encoded_bytes().contains(&b'\\')
        && module
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

#[doc = "Canonicalize the parent directory of `path` while keeping the leaf entry name intact."]
pub(crate) fn entry_key(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => path_key(parent).join(name),
        _ => path_key(path),
    }
}

impl Graph {
    pub(crate) fn load(uri: &str, buffers: &Buffers) -> Self {
        let path = file_path(uri);
        let mut graph = Self {
            files: vec![Source::new(uri.into(), buffers[uri].text.clone())],
            path,
            imports: HashMap::new(),
            watched: HashSet::new(),
        };
        if let Some(path) = graph.path.clone() {
            graph.imports.insert(path_key(&path), Some(0));
            graph.load_imports(0, &path, buffers);
        }
        graph
    }

    pub(crate) fn depends_on(&self, path: &Path) -> bool {
        self.imports.contains_key(path) || self.watched.contains(path)
    }

    pub(crate) fn has_loaded(&self, path: &Path) -> bool {
        matches!(self.imports.get(path), Some(Some(_)))
    }

    #[doc = "True when this graph references any path under `dir`."]
    pub(crate) fn depends_under(&self, dir: &Path) -> bool {
        self.imports
            .keys()
            .chain(&self.watched)
            .any(|path| path.starts_with(dir))
    }

    fn watch_path(&mut self, path: &Path) {
        self.watched.insert(entry_key(path));
        self.watched.insert(path_key(path));
    }

    fn watch_candidates(
        &mut self,
        path: &Path,
        dir: &Path,
        manifest: Option<&recant_syntax::manifest::Manifest>,
        raw: &str,
    ) {
        if raw.is_empty() {
            return;
        }
        let relative = Path::new(raw);
        if relative.has_root() || matches!(relative.components().next(), Some(Component::Prefix(_)))
        {
            return;
        }
        if let Some((name, suffix)) = raw.split_once('/') {
            let module = Path::new(suffix);
            if name == "std" {
                if valid_named_module(module) {
                    for root in recant_syntax::stdlib_roots(path) {
                        self.watch_path(&root.join(module));
                    }
                }
                return;
            }
            if let Some(project) = manifest
                && let Some(root) = project.dependencies.get(name)
            {
                if valid_named_module(module) {
                    let dep_root = project.root().join(root);
                    self.watch_path(&dep_root.join(module));
                    self.watch_path(&dep_root.join("src").join(module));
                }
                return;
            }
        }
        self.watch_path(&dir.join(relative));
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
                .filter(|import| import.alias.is_none())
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
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let manifest = recant_syntax::manifest::Manifest::discover(dir)
            .ok()
            .flatten();
        if let Some(project) = &manifest {
            self.watch_path(&project.root().join("recant.toml"));
        }
        for index in 0..self.files[id].imports.len() {
            let raw = self.files[id].imports[index].path.clone();
            self.watch_candidates(path, dir, manifest.as_ref(), &raw);
            let Ok(resolved) = recant_syntax::resolve_import(path, &raw) else {
                continue;
            };
            self.watch_path(&resolved);
            let key = path_key(&resolved);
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
                    Some((uri, buffer)) => Some(Source::new(uri.clone(), buffer.text.clone())),
                    None => fs::read_to_string(&resolved)
                        .ok()
                        .map(|text| Source::new(file_uri(&key), text)),
                };
                self.imports.insert(key, file.as_ref().map(|_| next));
                file.map(|file| {
                    self.files.push(file);
                    self.load_imports(next, &resolved, buffers);
                    next
                })
            };
            self.files[id].imports[index].target = target;
        }
    }

    pub(crate) fn parse(&self) -> Result<Contracted, Vec<Diagnostic>> {
        let source = &self.files[0].text;
        let Some(path) = &self.path else {
            return contracts::parse(source);
        };
        contracts::parse_file_with(path, source, &|import| self.read(import))
    }

    pub(crate) fn read(&self, import: &Path) -> std::io::Result<String> {
        match self.imports.get(&path_key(import)).copied().flatten() {
            Some(id) => Ok(self.files[id].text.clone()),
            None => fs::read_to_string(import),
        }
    }
}
