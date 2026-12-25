use crate::const_generic_types::{Expansion, Unit};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::read::{Reader, kids};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub(crate) struct FieldPos {
    pub decl: usize,
    pub list: usize,
    pub field: usize,
}

pub(crate) type FieldIndex = HashMap<String, HashMap<String, FieldPos>>;

impl Unit {
    pub(crate) fn clear_header_indices(&mut self) {
        self.aliases.clear();
        self.struct_fields.clear();
        self.unresolved_consts.clear();
    }

    pub(crate) fn push_header_node(&mut self, node: Cst) -> usize {
        if self.tree.rule == ModuleHeader {
            let idx = self.tree.kids.len();
            self.tree.kids.push(node);
            idx
        } else if let Some(header) = self.tree.kids.iter_mut().find(|n| n.rule == ModuleHeader) {
            let idx = header.kids.len();
            header.kids.push(node);
            idx
        } else {
            self.tree.kids.insert(
                0,
                Cst {
                    rule: ModuleHeader,
                    start: node.start,
                    end: node.end,
                    kids: vec![node],
                },
            );
            0
        }
    }
}

pub(crate) fn header_slice(tree: &Cst) -> &[Cst] {
    if tree.rule == ModuleHeader {
        &tree.kids
    } else {
        tree.kids
            .iter()
            .find(|n| n.rule == ModuleHeader)
            .map_or(&[], |h| h.kids.as_slice())
    }
}

fn index_header_decl(u: &mut Unit, idx: usize) {
    let Some(declaration) = header_slice(&u.tree).get(idx) else {
        return;
    };
    if declaration.rule != Declaration {
        return;
    }
    let Some(d) = declaration.kids.first() else {
        return;
    };
    let reader = Reader::new(&u.tokens);
    match d.rule {
        TypeAlias => {
            if let Some(id) = kids(d, Identifier).first()
                && let Ok(name) = reader.name(id)
                && let Some(ty) = kids(d, ModernType).first()
                && (!kids(ty, ModernArrayType).is_empty() || !kids(ty, ModernNamedType).is_empty())
            {
                u.aliases.entry(name.text).or_insert(idx);
            }
        }
        StructDefinition => {
            if let Some(id) = kids(d, Identifier).first()
                && let Ok(ty_name) = reader.name(id)
            {
                let fields = u.struct_fields.entry(ty_name.text).or_default();
                for (list_idx, list) in d.kids.iter().enumerate() {
                    if list.rule != FieldList {
                        continue;
                    }
                    for (field_idx, f) in list.kids.iter().enumerate() {
                        if f.rule != FieldDeclaration {
                            continue;
                        }
                        for child in &f.kids {
                            let ids = kids(child, Identifier);
                            let field_id = match child.rule {
                                StructDeclaration | EnumDeclaration if ids.len() >= 2 => {
                                    Some(ids[1])
                                }
                                ArrayDeclaration => ids.first().copied(),
                                _ => None,
                            };
                            if let Some(field_id) = field_id
                                && let Ok(field_name) = reader.name(field_id)
                            {
                                fields.entry(field_name.text).or_insert(FieldPos {
                                    decl: idx,
                                    list: list_idx,
                                    field: field_idx,
                                });
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn eval_header_const_at(u: &mut Unit, idx: usize) -> (bool, bool) {
    let Some(declaration) = header_slice(&u.tree).get(idx) else {
        return (false, true);
    };
    if declaration.rule != Declaration {
        return (false, true);
    }
    let Some(d) = declaration.kids.first() else {
        return (false, true);
    };
    if d.rule == ArrayDeclaration {
        let reader = Reader::new(&u.tokens);
        if let (Ok(name), Some(size)) = (
            reader.name(kids(d, Identifier)[0]),
            kids(d, ConstWord).first(),
        ) && let Ok(word) = reader.const_word(size)
            && let Some(len) = crate::structs::resolve_const(&word, &u.layout, &mut Vec::new())
        {
            let mut changed = false;
            let mut dims_ok = false;
            if let Ok(dims) = crate::const_generics_infer::axis_words(d, &u.tokens, &u.layout) {
                if u.layout.array_dims.get(&name.text) != Some(&dims) {
                    u.layout.array_dims.insert(name.text.clone(), dims);
                    changed = true;
                }
                dims_ok = true;
            }
            if u.layout.array_lengths.get(&name.text) != Some(&len) {
                u.layout.array_lengths.insert(name.text, len);
                changed = true;
            }
            return (changed, dims_ok);
        }
        return (false, false);
    }
    if d.rule == ConstDeclaration {
        let reader = Reader::new(&u.tokens);
        if let (Ok(name), Ok(expr)) = (
            reader.name(kids(d, Identifier)[0]),
            reader.const_initializer(d),
        ) && let Some(value) = expr.eval(&u.layout, &mut Vec::new())
        {
            let changed = u.layout.consts.get(&name.text) != Some(&value);
            if changed {
                u.layout.consts.insert(name.text, value);
            }
            return (changed, true);
        }
        return (false, false);
    }
    (false, true)
}

fn retry_unresolved_consts(u: &mut Unit) {
    let limit = u.unresolved_consts.len().saturating_mul(2);
    for _ in 0..limit {
        let mut progress = false;
        let mut remaining = Vec::new();
        for idx in std::mem::take(&mut u.unresolved_consts) {
            let (changed, resolved) = eval_header_const_at(u, idx);
            progress |= changed;
            if !resolved {
                remaining.push(idx);
            }
        }
        u.unresolved_consts = remaining;
        if !progress || u.unresolved_consts.is_empty() {
            break;
        }
    }
}

impl Expansion {
    pub fn add_decl(&mut self, unit: usize, node: Cst) {
        let idx = self.units[unit].push_header_node(node);
        let u = &mut self.units[unit];
        index_header_decl(u, idx);
        let (changed, resolved) = eval_header_const_at(u, idx);
        if !resolved {
            u.unresolved_consts.push(idx);
        }
        if changed && !u.unresolved_consts.is_empty() {
            retry_unresolved_consts(u);
        }
    }

    pub fn rebuild_header_indices(&mut self, unit: usize) {
        let u = &mut self.units[unit];
        u.aliases.clear();
        u.struct_fields.clear();
        let len = header_slice(&u.tree).len();
        for idx in 0..len {
            index_header_decl(u, idx);
        }
    }

    pub fn retry_unresolved(&mut self, unit: usize) {
        retry_unresolved_consts(&mut self.units[unit]);
    }

    pub fn refresh_constants(&mut self, unit: usize) {
        let u = &mut self.units[unit];
        crate::assoc_consts::seed(&u.tree, &u.tokens, &mut u.layout);
        u.unresolved_consts.clear();
        let len = header_slice(&u.tree).len();
        for idx in 0..len {
            let (_, resolved) = eval_header_const_at(u, idx);
            if !resolved {
                u.unresolved_consts.push(idx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::retry_unresolved_consts;
    use crate::const_expr::ConstValue;
    use crate::const_generic_types::{Expansion, Unit};
    use recant_ast::diag::Code;
    use std::collections::{HashMap, HashSet};

    fn run_expansion(src: &str) -> Expansion {
        let parsed = crate::parse::parse_tokens(src, false).expect("parse");
        let visible = HashSet::from([0]);
        let unit = Unit {
            layout: crate::specialize_holes::unit_layout(
                &parsed.tree,
                &parsed.tokens,
                &visible,
                &[],
                0,
            ),
            tree: parsed.tree,
            tokens: parsed.tokens,
            visible,
            visible_units: vec![0],
            aliases: HashMap::new(),
            struct_fields: HashMap::new(),
            unresolved_consts: Vec::new(),
        };
        let mut ex = Expansion {
            units: vec![unit],
            types: HashMap::new(),
            impls: HashMap::new(),
            procs: HashMap::new(),
            concrete: HashMap::new(),
            instances: HashMap::new(),
            active: HashSet::new(),
            taken: HashSet::new(),
            generated: 0,
        };
        ex.run().expect("expansion");
        ex
    }

    #[test]
    fn incremental_add_decl_matches_full_refresh_constants() {
        for src in [
            concat!(
                "edition \"2027\"\n",
                "const BASE = 3\n",
                "const DERIVED = BASE * 2\n",
                "struct P { x: u32 }\n",
                "type AliasP = P\n",
                "struct Ring<const N: u32> { buf: [u32; N] }\n",
                "type Ring4 = Ring<4>\n",
                "const FROM_ASSOC = AliasP::DIMS + Ring4::DOUBLE\n",
                "a: [u32; FROM_ASSOC]\n",
                "b: [u32; len(a) + DERIVED]\n",
                "const TOTAL = len(b) + Ring::<4>::CAP\n",
                "r: Ring<TOTAL>\n",
                "impl P { const DIMS = Self::HALF * 2\n const HALF = BASE }\n",
                "impl<const N: u32> Ring<N> { const CAP = N }\n",
                "impl<const M: u32> Ring<M> { const DOUBLE = Self::CAP * P::DIMS }\n",
                "fn main() { a[0] += TOTAL }\n",
            ),
            concat!(
                "edition \"2027\"\n",
                "const BASE = 3\n",
                "struct P { x: u32 }\n",
                "struct Ring<const N: u32> { buf: [u32; N] }\n",
                "type Ring4 = Ring<4>\n",
                "const FROM_ASSOC = P::DIMS + Ring4::DOUBLE\n",
                "a: [u32; FROM_ASSOC]\n",
                "r: Ring<FROM_ASSOC>\n",
                "impl P { const DIMS = BASE * 2 }\n",
                "impl<const M: u32> Ring<M> { const DOUBLE = Self::CAP * P::DIMS }\n",
                "impl<const N: u32> Ring<N> { const CAP = N }\n",
                "fn main() { a[0] += FROM_ASSOC }\n",
            ),
            concat!(
                "edition \"2027\"\n",
                "const BASE = 3\n",
                "const SCALE = BASE * 2\n",
                "struct Ring<const N: u32> { buf: [u32; N] }\n",
                "type Ring4 = Ring<4>\n",
                "const FROM_ASSOC = SCALE + Ring4::DOUBLE\n",
                "a: [u32; FROM_ASSOC]\n",
                "impl<const M: u32> Ring<M> { const DOUBLE = Self::CAP * SCALE }\n",
                "impl<const N: u32> Ring<N> { const CAP = N }\n",
                "fn main() { a[0] += FROM_ASSOC }\n",
            ),
        ] {
            let mut ex = run_expansion(src);
            let inc_consts = ex.units[0].layout.consts.clone();
            let inc_lengths = ex.units[0].layout.array_lengths.clone();
            let inc_dims = ex.units[0].layout.array_dims.clone();
            assert_eq!(inc_consts.get("FROM_ASSOC"), Some(&ConstValue::Word(30)));
            assert_eq!(inc_lengths.get("a"), Some(&30));

            ex.units[0].layout.consts.clear();
            ex.units[0].layout.array_lengths.clear();
            ex.units[0].layout.array_dims.clear();
            ex.refresh_constants(0);
            retry_unresolved_consts(&mut ex.units[0]);

            assert_eq!(inc_consts, ex.units[0].layout.consts);
            assert_eq!(inc_lengths, ex.units[0].layout.array_lengths);
            assert_eq!(inc_dims, ex.units[0].layout.array_dims);
        }
    }

    #[test]
    fn duplicate_partially_resolved_2d_arrays_terminate_cleanly() {
        let src = concat!(
            "edition \"2027\"\n",
            "struct Ring<const N: u32> { buf: [u32; N] }\n",
            "a: [[u32; MISSING]; 2]\n",
            "a: [[u32; MISSING]; 3]\n",
            "fn main() {}\n",
        );
        let errors = crate::parse_checked(src).expect_err("unresolved duplicate arrays");
        assert!(
            errors.iter().any(|d| d.code == Code::InvalidConst),
            "{errors:?}"
        );
        for d in errors {
            assert!(
                d.span.start <= d.span.end && d.span.end <= src.len(),
                "{d:?}"
            );
        }
    }

    #[test]
    fn non_generic_impl_const_from_generic_assoc_const_elaborates() {
        let src = concat!(
            "edition \"2027\"\n",
            "struct P { x: u32 }\n",
            "struct Ring<const N: u32> { buf: [u32; N] }\n",
            "impl<const N: u32> Ring<N> { const CAP = N }\n",
            "impl P { const DIMS = Ring::<4>::CAP }\n",
            "fn main() {\n",
            "    let r2: Ring<2>\n",
            "    let r: Ring<P::DIMS>\n",
            "}\n",
        );
        let ex = run_expansion(src);
        assert_eq!(
            ex.units[0].layout.consts.get("P::DIMS"),
            Some(&ConstValue::Word(4))
        );
        crate::parse_checked(src).unwrap_or_else(|e| panic!("{e:#?}"));
    }
}
