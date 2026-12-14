use crate::const_generic_procs::Scope;
use crate::const_generic_types::{Expansion, Failure};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use recant_ast::diag::Code;

impl Expansion {
    /// Put the unit's own const fns over the ones it imports, so a const
    /// argument such as `(f(N))` folds in an imported module as in the root.
    pub fn register_const_fns(&mut self, unit: usize) {
        let u = &mut self.units[unit];
        let reader = Reader::new(&u.tokens);
        for declaration in header_kids(&u.tree, Declaration) {
            if declaration.kids[0].rule == ConstFunction
                && let Ok(crate::structs::TopDecl::ConstFunction(f)) = reader.top_decl(declaration)
            {
                u.layout.const_fns.insert(f.name.text.clone(), f);
            }
        }
    }

    pub fn refresh_constants(&mut self, unit: usize) {
        let u = &mut self.units[unit];
        crate::assoc_consts::seed(&u.tree, &u.tokens, &mut u.layout);
        let reader = Reader::new(&u.tokens);
        for declaration in header_kids(&u.tree, Declaration) {
            let d = &declaration.kids[0];
            if d.rule == ArrayDeclaration
                && let (Ok(name), Some(size)) = (
                    reader.name(kids(d, Identifier)[0]),
                    kids(d, ConstWord).first(),
                )
                && let Ok(word) = reader.const_word(size)
                && let Some(len) = crate::structs::resolve_const(&word, &u.layout, &mut Vec::new())
            {
                if let Ok(dims) = crate::const_generics_infer::axis_words(d, &u.tokens, &u.layout) {
                    u.layout.array_dims.insert(name.text.clone(), dims);
                }
                u.layout.array_lengths.insert(name.text, len);
            }
            if d.rule != ConstDeclaration {
                continue;
            }
            if let (Ok(name), Ok(expr)) = (
                reader.name(kids(d, Identifier)[0]),
                reader.const_initializer(d),
            ) && let Some(value) = expr.eval(&u.layout, &mut Vec::new())
            {
                u.layout.consts.insert(name.text, value);
            }
        }
    }

    pub fn global_scope(&self, unit: usize) -> Result<Scope, Failure> {
        let mut scope = Scope::new();
        for d in header_kids(&self.units[unit].tree, Declaration) {
            self.bind_scope(unit, d, &mut scope)?;
        }
        Ok(scope)
    }

    pub fn bind_scope(&self, unit: usize, node: &Cst, scope: &mut Scope) -> Result<(), Failure> {
        let ids = kids(node, Identifier);
        match node.rule {
            StructDeclaration | EnumDeclaration if ids.len() >= 2 => {
                scope.insert(
                    self.name(unit, ids[1])?,
                    self.alias_type(unit, &self.name(unit, ids[0])?, 0)?,
                );
            }
            ArrayDeclaration => {
                scope.insert(
                    self.name(unit, ids[0])?,
                    self.array_scope_type(unit, node, 0, &self.units[unit].layout)?,
                );
            }
            LocalStatement | LetStatement => {
                if let Some(array) = kids(node, ModernArrayType).first() {
                    let mut layout = self.units[unit].layout.clone();
                    for (name, ty) in scope.iter() {
                        if let Some((_, len)) = crate::record_arrays::parts(ty)
                            && let Ok(len) = len.parse()
                        {
                            layout.array_lengths.insert(name.clone(), len);
                            let mut rest = ty.as_str();
                            let mut dims = Vec::new();
                            while let Some((element, length)) = crate::record_arrays::parts(rest) {
                                if let Ok(len) = length.parse() {
                                    dims.push(len);
                                }
                                rest = element;
                            }
                            layout.array_dims.insert(name.clone(), dims);
                        }
                    }
                    scope.insert(
                        self.name(unit, ids[0])?,
                        self.array_scope_type(unit, array, 0, &layout)?,
                    );
                }
                if let Some(ty) = kids(node, ModernScalarType)
                    .first()
                    .and_then(|n| kids(n, ModernNamedType).first().copied())
                    .or_else(|| kids(node, ModernNamedType).first().copied())
                {
                    scope.insert(
                        self.name(unit, ids[0])?,
                        self.alias_type(unit, &self.name(unit, kids(ty, Identifier)[0])?, 0)?,
                    );
                }
            }
            Declaration | ParameterList | Parameter | ParameterDeclaration => {
                for k in &node.kids {
                    self.bind_scope(unit, k, scope)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn alias_type(&self, unit: usize, name: &str, depth: usize) -> Result<String, Failure> {
        if depth >= 64 {
            return Err(self.error(
                unit,
                &self.units[unit].tree,
                Code::UnknownStruct,
                "cyclic type alias",
            ));
        }
        for i in 0..self.units.len() {
            if !self.units[unit].visible.contains(&i) {
                continue;
            }
            for d in header_kids(&self.units[i].tree, Declaration) {
                let d = &d.kids[0];
                if d.rule != TypeAlias || self.name(i, kids(d, Identifier)[0])? != name {
                    continue;
                }
                let ty = kids(d, ModernType)[0];
                if let Some(array) = kids(ty, ModernArrayType).first() {
                    return self.array_scope_type(i, array, depth + 1, &self.units[i].layout);
                }
                if let Some(named) = kids(ty, ModernNamedType).first() {
                    return self.alias_type(
                        i,
                        &self.name(i, kids(named, Identifier)[0])?,
                        depth + 1,
                    );
                }
            }
        }
        Ok(name.to_owned())
    }

    fn array_scope_type(
        &self,
        unit: usize,
        node: &Cst,
        depth: usize,
        layout: &crate::structs::StructLayout,
    ) -> Result<String, Failure> {
        if depth >= 64 {
            return Err(self.error(unit, node, Code::TooDeep, "array type nesting is too deep"));
        }
        let element = if let Some(inner) = kids(node, ModernArrayType).first() {
            self.array_scope_type(unit, inner, depth + 1, layout)?
        } else if let Some(id) = kids(node, ModernScalarType)
            .first()
            .and_then(|n| kids(n, ModernNamedType).first().copied())
            .and_then(|n| kids(n, Identifier).first().copied())
        {
            self.alias_type(unit, &self.name(unit, id)?, depth + 1)?
        } else {
            "u32".into()
        };
        Ok(format!(
            "[{element};{}]",
            crate::const_generics_infer::word(
                kids(node, ConstWord)[0],
                &self.units[unit].tokens,
                layout
            )
            .map_err(|d| (unit, d))?
        ))
    }

    pub fn resolve_associated(&self, unit: usize, name: &str) -> Result<String, Failure> {
        if let Some((ty, method)) = name.rsplit_once("::") {
            Ok(format!("{}::{method}", self.alias_type(unit, ty, 0)?))
        } else {
            Ok(name.to_owned())
        }
    }

    pub fn rewrite_const_alias(&mut self, unit: usize, node: &mut Cst) -> Result<(), Failure> {
        if let Some(id) = node.kids.iter_mut().find(|n| n.rule == Identifier) {
            let text = self.name(unit, id)?;
            if let Some((owner, member)) = text.rsplit_once("::") {
                let resolved = self.alias_type(unit, owner, 0)?;
                if resolved != owner {
                    crate::const_generics_check::replace(
                        id,
                        &mut self.units[unit].tokens,
                        format!("{resolved}::{member}"),
                        None,
                    );
                }
            }
        }
        Ok(())
    }

    pub fn place_type(&self, unit: usize, place: &Cst, scope: &Scope) -> Result<String, Failure> {
        let ids = kids(place, Identifier);
        let head = self.name(unit, ids[0])?;
        let mut ty = scope.get(&head).cloned().unwrap_or_default();
        for id in &ids[1..] {
            ty = self
                .field_type(&ty, &self.name(unit, id)?)?
                .unwrap_or_default();
        }
        Ok(ty)
    }

    pub fn receiver_type(
        &self,
        unit: usize,
        target: &Cst,
        scope: &Scope,
    ) -> Result<String, Failure> {
        let ids = kids(target, Identifier);
        let mut ty;
        let fields;
        if let Some(place) = kids(target, Place).first() {
            ty = self.place_type(unit, place, scope)?;
            ty = crate::record_arrays::parts(&ty)
                .map(|(t, _)| t.to_owned())
                .unwrap_or(ty);
            fields = &ids[..ids.len() - 1];
        } else {
            ty = scope
                .get(&self.name(unit, ids[0])?)
                .cloned()
                .unwrap_or_default();
            fields = &ids[1..ids.len() - 1];
        }
        for id in fields {
            ty = self
                .field_type(&ty, &self.name(unit, id)?)?
                .unwrap_or_default();
        }
        Ok(ty)
    }

    fn field_type(&self, ty: &str, field: &str) -> Result<Option<String>, Failure> {
        for (unit, u) in self.units.iter().enumerate() {
            for d in header_kids(&u.tree, Declaration) {
                let d = &d.kids[0];
                if d.rule != StructDefinition || self.name(unit, kids(d, Identifier)[0])? != ty {
                    continue;
                }
                for list in kids(d, FieldList) {
                    for f in kids(list, FieldDeclaration) {
                        let mut scope = Scope::new();
                        for child in &f.kids {
                            self.bind_scope(unit, child, &mut scope)?;
                        }
                        if let Some(ty) = scope.remove(field) {
                            return Ok(Some(ty));
                        }
                    }
                }
            }
        }
        Ok(None)
    }
}
