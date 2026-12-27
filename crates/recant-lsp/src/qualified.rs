use crate::analysis::{Analysis, Resolved};
use crate::spatial_symbols::region_member;
use crate::symbols::Class;

impl Analysis {
    fn path_parts(&self, file: usize, end: usize) -> Vec<&str> {
        let tokens = &self.graph.files[file].tokens;
        let mut at = crate::const_generics::callee(tokens, end + 1).unwrap_or(end);
        let mut parts = vec![tokens[at].text.as_str()];
        while at >= 2 && tokens[at - 1].text == "::" {
            at = crate::const_generics::callee(tokens, at - 1).unwrap_or(at - 2);
            parts.push(tokens[at].text.as_str());
        }
        parts.reverse();
        parts
    }

    pub(crate) fn module(&self, file: usize, alias: &str) -> Option<usize> {
        self.graph.files[file]
            .imports
            .iter()
            .find(|i| i.alias.as_deref() == Some(alias))
            .and_then(|i| i.target)
    }

    pub(crate) fn exported_in(
        &self,
        file: usize,
        name: &str,
        classes: &[Class],
    ) -> Option<Resolved<'_>> {
        std::iter::once(file)
            .chain(self.reachable(file).iter().copied())
            .find_map(|id| {
                let symbols = &self.indexes[id];
                self.index
                    .by_name(id, name)
                    .iter()
                    .map(|&idx| &symbols[idx])
                    .find(|s| s.exported() && (classes.is_empty() || classes.contains(&s.class)))
                    .map(|symbol| Resolved {
                        file: id,
                        symbol,
                        secret: symbol.secret,
                    })
            })
    }

    fn variant_of(&self, ty: Resolved<'_>, variant: &str) -> Option<Resolved<'_>> {
        let symbols = &self.indexes[ty.file];
        let symbol = self
            .index
            .by_name(ty.file, variant)
            .iter()
            .map(|&idx| &symbols[idx])
            .find(|s| {
                matches!(
                    s.class,
                    Class::Variant | Class::Procedure | Class::ConstFunction | Class::Const
                ) && s.owner.as_deref() == Some(ty.symbol.name.as_str())
            })?;
        Some(Resolved {
            file: ty.file,
            symbol,
            secret: false,
        })
    }

    pub(crate) fn qualified(&self, file: usize, end: usize, offset: usize) -> Option<Resolved<'_>> {
        let mut parts = self.path_parts(file, end);
        if parts.first() == Some(&"Self")
            && let Some(owner) = self.indexes[file]
                .iter()
                .find(|s| s.class == Class::Impl && s.span.start <= offset && offset <= s.span.end)
        {
            parts[0] = owner.name.strip_prefix("impl ")?;
        }
        match parts.as_slice() {
            [name] => self.named(file, offset, name, None),
            [first, second] => {
                let module = self.module(file, first);
                if let Some(target) = module
                    && let Some(export) = self.exported_in(target, second, &[])
                {
                    return Some(export);
                }
                let tokens = &self.graph.files[file].tokens;
                let rest = &tokens[end + 1..];
                if recant_syntax::edition::is_spatial(tokens)
                    && let Some(region) = self.named(file, offset, first, Some(Class::Region))
                    && let Some(member) = region_member(self, file, region.symbol, second, rest)
                {
                    return Some(member);
                }
                if module.is_some() {
                    return None;
                }
                let (ty, _) = self
                    .resolve_record(file, offset, first, false)
                    .or_else(|| {
                        self.named(file, offset, first, Some(Class::Enum))
                            .map(|r| (r, false))
                    })?;
                self.variant_of(ty, second)
            }
            [alias, owner, variant] => {
                let target = self.module(file, alias)?;
                let ty = self.exported_in(target, owner, &[Class::Enum, Class::Struct])?;
                self.variant_of(ty, variant)
            }
            _ => None,
        }
    }

    pub(crate) fn module_members(&self, file: usize, end: usize) -> Vec<Resolved<'_>> {
        let parts = self.path_parts(file, end);
        let [alias] = parts.as_slice() else {
            return Vec::new();
        };
        let Some(target) = self.module(file, alias) else {
            return Vec::new();
        };
        std::iter::once(target)
            .chain(self.reachable(target).iter().copied())
            .flat_map(|id| {
                self.indexes[id]
                    .iter()
                    .filter(|s| s.exported())
                    .map(move |symbol| Resolved {
                        file: id,
                        symbol,
                        secret: symbol.secret,
                    })
            })
            .collect()
    }

    pub(crate) fn resolve_record<'a>(
        &'a self,
        mut file: usize,
        mut offset: usize,
        ty: &str,
        mut secret: bool,
    ) -> Option<(Resolved<'a>, bool)> {
        let mut ty = ty.to_owned();
        for _ in 0..16 {
            if ty.starts_with("$tuple") {
                let symbols = &self.indexes[file];
                let symbol = self
                    .index
                    .by_name(file, &ty)
                    .iter()
                    .map(|&idx| &symbols[idx])
                    .find(|s| s.class == Class::Struct)?;
                return Some((
                    Resolved {
                        file,
                        symbol,
                        secret,
                    },
                    secret,
                ));
            }
            let (name, classes): (&str, &[Class]) = if let Some(rest) = ty.strip_prefix("enum ") {
                (rest, &[Class::Enum, Class::TypeAlias])
            } else if let Some(rest) = ty.strip_prefix("type ") {
                (rest, &[Class::Struct, Class::Enum, Class::TypeAlias])
            } else {
                (ty.as_str(), &[Class::Struct, Class::TypeAlias])
            };
            let hit = if let Some((alias, member)) = name.split_once("::") {
                if member.contains("::") {
                    return None;
                }
                let target = self.module(file, alias)?;
                self.exported_in(target, member, classes)?
            } else {
                classes
                    .iter()
                    .find_map(|&class| self.named(file, offset, name, Some(class)))?
            };
            secret |= hit.secret;
            if hit.symbol.class == Class::TypeAlias {
                ty = hit.symbol.struct_type.clone()?;
                file = hit.file;
                offset = hit.symbol.selection.start;
            } else {
                return Some((hit, secret));
            }
        }
        None
    }
}
