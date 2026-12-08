use crate::cleanup::{Source, children};
use crate::engine::Cst;
use crate::grammar::Rule;
use std::collections::BTreeMap;

type Names = BTreeMap<String, Option<String>>;

pub(crate) struct Widths {
    names: Names,
    aliases: Names,
    fields: BTreeMap<String, Names>,
}

impl Widths {
    pub(crate) fn new(source: &Source<'_>, tree: &Cst) -> Self {
        let mut widths = Self {
            names: Names::new(),
            aliases: Names::new(),
            fields: BTreeMap::new(),
        };
        widths.collect(source, tree);
        widths
    }

    pub(crate) fn place(&self, source: &Source<'_>, place: &Cst) -> Option<u32> {
        let words: Vec<_> = source.words(place).collect();
        let mut parts = words.split(|w| *w == ".");
        let [first] = parts.next()? else { return None };
        let mut ty = self.names.get(*first)?.clone()?;
        for part in parts {
            let [field] = part else { return None };
            let named = self.resolve(&ty, 0)?;
            ty = self.fields.get(&named)?.get(*field)?.clone()?;
        }
        match self.resolve(&ty, 0)?.as_str() {
            "u32" | "i32" | "word" => Some(32),
            "u64" | "i64" => Some(64),
            _ => None,
        }
    }

    fn resolve(&self, ty: &str, depth: usize) -> Option<String> {
        match self.aliases.get(ty) {
            Some(target) if depth < 16 => self.resolve(target.as_deref()?, depth + 1),
            Some(_) => None,
            None => Some(ty.to_owned()),
        }
    }

    fn collect(&mut self, source: &Source<'_>, node: &Cst) {
        match node.rule {
            Rule::TypeAlias => {
                if let (Some(name), Some(ty)) = (
                    children(node, Rule::Identifier).next(),
                    children(node, Rule::ModernType).next(),
                ) {
                    insert(&mut self.aliases, source, name, type_name(source, ty));
                }
                return;
            }
            Rule::StructDefinition => {
                if let Some(name) = children(node, Rule::Identifier).next() {
                    let mut fields = Names::new();
                    for list in children(node, Rule::FieldList) {
                        declarations(source, list, &mut fields);
                    }
                    let key = name_text(source, name);
                    if self.fields.insert(key.clone(), fields).is_some() {
                        self.fields.insert(key, Names::new());
                    }
                }
                return;
            }
            _ => {}
        }
        bind(source, node, &mut self.names);
        for child in &node.kids {
            self.collect(source, child);
        }
    }
}

fn declarations(source: &Source<'_>, node: &Cst, names: &mut Names) {
    bind(source, node, names);
    for child in &node.kids {
        declarations(source, child, names);
    }
}

fn bind(source: &Source<'_>, node: &Cst, names: &mut Names) {
    let ids: Vec<_> = children(node, Rule::Identifier).collect();
    let typed = || {
        node.kids
            .iter()
            .find(|n| {
                matches!(
                    n.rule,
                    Rule::ScalarType | Rule::ModernScalarType | Rule::ModernType
                )
            })
            .and_then(|ty| type_name(source, ty))
    };
    match node.rule {
        Rule::VariableDeclaration | Rule::LocalStatement | Rule::LetStatement => {
            let Some(name) = ids.first() else { return };
            let ty = typed().or_else(|| (!source.modern).then(|| "word".to_owned()));
            insert(names, source, name, ty);
        }
        Rule::ModernTypedDeclaration => {
            if let Some(name) = ids.first() {
                insert(names, source, name, typed());
            }
        }
        Rule::StructDeclaration | Rule::EnumDeclaration => {
            if let [ty, name] = ids.as_slice() {
                insert(names, source, name, Some(name_text(source, ty)));
            }
        }
        Rule::ForStatement | Rule::ConstFor | Rule::WithStatement => {
            for name in ids {
                insert(names, source, name, None);
            }
        }
        _ => {}
    }
}

fn insert(names: &mut Names, source: &Source<'_>, name: &Cst, ty: Option<String>) {
    let key = name_text(source, name);
    match names.get(&key) {
        Some(previous) if *previous != ty => {
            names.insert(key, None);
        }
        _ => {
            names.insert(key, ty);
        }
    }
}

fn name_text(source: &Source<'_>, node: &Cst) -> String {
    source.words(node).collect()
}

fn type_name(source: &Source<'_>, node: &Cst) -> Option<String> {
    let words: Vec<_> = source.words(node).filter(|w| *w != "secret").collect();
    match words.as_slice() {
        [word] => Some((*word).to_owned()),
        _ => None,
    }
}
