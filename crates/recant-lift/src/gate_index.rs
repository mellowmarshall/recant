use crate::position::Positions;
use recant_ast::span::Span;
use std::collections::HashMap;

#[derive(Debug)]
pub(crate) struct Define<'a> {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) sym: Option<&'a str>,
    pub(crate) line: &'a str,
}

#[derive(Debug)]
pub(crate) struct ModuleIndex<'a> {
    lines: Vec<&'a str>,
    positions: Positions,
    defines: Vec<Define<'a>>,
    define_by_sym: HashMap<&'a str, usize>,
    declares: HashMap<Vec<u8>, usize>,
    declares_num: HashMap<&'a str, usize>,
    attrs: HashMap<&'a str, usize>,
    globals: HashMap<&'a str, usize>,
    metas: HashMap<&'a str, &'a str>,
    noreturn: Vec<String>,
}

impl<'a> ModuleIndex<'a> {
    pub(crate) fn lines(&self) -> &[&'a str] {
        &self.lines
    }

    pub(crate) fn positions(&self) -> &Positions {
        &self.positions
    }

    pub(crate) fn defines(&self) -> &[Define<'a>] {
        &self.defines
    }

    pub(crate) fn has_define_named(&self, f: &str) -> bool {
        if self.define_by_sym.contains_key(f) {
            return true;
        }
        let head = format!("@{f}(");
        self.defines
            .iter()
            .any(|d| d.line.starts_with("define ") && d.line.contains(&head))
    }

    pub(crate) fn find_define_by_sym(&self, f: &str) -> Option<&Define<'a>> {
        if let Some(&idx) = self.define_by_sym.get(f) {
            return Some(&self.defines[idx]);
        }
        let head = format!("@{f}(");
        self.defines
            .iter()
            .find(|d| d.line.starts_with("define ") && d.line.contains(&head))
    }

    pub(crate) fn declare(&self, sym: &str) -> Option<usize> {
        if !sym.is_empty() && sym.bytes().all(|b| b.is_ascii_digit()) {
            self.declares_num.get(sym).copied()
        } else {
            self.declares.get(sym.as_bytes()).copied()
        }
    }

    pub(crate) fn attr(&self, num: &str) -> Option<usize> {
        self.attrs.get(num).copied()
    }

    pub(crate) fn global(&self, name: &str) -> Option<usize> {
        self.globals.get(name).copied()
    }

    pub(crate) fn metas(&self) -> &HashMap<&'a str, &'a str> {
        &self.metas
    }

    pub(crate) fn noreturn(&self) -> &[String] {
        &self.noreturn
    }
}

pub(crate) struct ModuleIndexBuilder<'a> {
    lines: Vec<&'a str>,
    spans: Vec<Span>,
    defines: Vec<Define<'a>>,
    define_by_sym: HashMap<&'a str, usize>,
    declares: HashMap<Vec<u8>, usize>,
    declares_num: HashMap<&'a str, usize>,
    declare_lines: Vec<usize>,
    attrs: HashMap<&'a str, usize>,
    attr_lines: Vec<usize>,
    globals: HashMap<&'a str, usize>,
    metas: HashMap<&'a str, &'a str>,
}

impl<'a> ModuleIndexBuilder<'a> {
    pub(crate) fn new(line_count: usize, spans: Vec<Span>) -> Self {
        ModuleIndexBuilder {
            lines: Vec::with_capacity(line_count),
            spans,
            defines: Vec::new(),
            define_by_sym: HashMap::new(),
            declares: HashMap::new(),
            declares_num: HashMap::new(),
            declare_lines: Vec::new(),
            attrs: HashMap::new(),
            attr_lines: Vec::new(),
            globals: HashMap::new(),
            metas: HashMap::new(),
        }
    }

    pub(crate) fn push_line(&mut self, line: &'a str) {
        self.lines.push(line);
    }

    pub(crate) fn record_define(&mut self, k: usize, line: &'a str) {
        let sym = if line.starts_with("define ") {
            line.find(" @")
                .and_then(|at| line[at + 2..].find('(').map(|e| &line[at + 2..at + 2 + e]))
        } else {
            None
        };
        let idx = self.defines.len();
        if line.starts_with("define ")
            && let Some(at) = line.find('@')
            && let Some(end) = line[at + 1..].find('(')
        {
            self.define_by_sym
                .entry(&line[at + 1..at + 1 + end])
                .or_insert(idx);
        }
        self.defines.push(Define {
            start: k,
            end: k,
            sym,
            line,
        });
    }

    pub(crate) fn close_define(&mut self, k: usize) {
        if let Some(last) = self.defines.last_mut() {
            last.end = k;
        }
    }

    pub(crate) fn record_declare(&mut self, k: usize, raw: &'a str, sigil: u8, body: &[u8]) {
        self.declare_lines.push(k);
        if sigil == b'0' {
            if let Some(num) = raw.strip_prefix('@') {
                self.declares_num.insert(num, k);
            }
        } else {
            self.declares.insert(body.to_vec(), k);
        }
    }

    pub(crate) fn record_attr(&mut self, group: &'a str, k: usize) {
        if let Some(num) = group.strip_prefix('#') {
            self.attrs.insert(num, k);
            self.attr_lines.push(k);
        }
    }

    pub(crate) fn record_global(&mut self, k: usize, line: &'a str) {
        if let Some((head, _)) = line.split_once(" = ")
            && let Some(name) = head.strip_prefix('@')
        {
            self.globals.insert(name, k);
        }
    }

    pub(crate) fn record_meta(&mut self, code: &'a str) {
        if let Some((h, r)) = code.split_once('=')
            && let Some(id) = h.trim_end().strip_prefix('!')
            && crate::gate_define::number(id)
        {
            self.metas.insert(id, r.trim());
        }
    }

    pub(crate) fn finish(self) -> ModuleIndex<'a> {
        let noreturn = crate::panic::noreturn(&self.lines, &self.attr_lines, &self.declare_lines);
        ModuleIndex {
            lines: self.lines,
            positions: Positions::from_spans(self.spans),
            defines: self.defines,
            define_by_sym: self.define_by_sym,
            declares: self.declares,
            declares_num: self.declares_num,
            attrs: self.attrs,
            globals: self.globals,
            metas: self.metas,
            noreturn,
        }
    }
}
