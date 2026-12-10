use crate::arrays::ArrayInfo;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::structs::{FieldDecl, MAX_STRUCT_LEAVES, StructLayout, TopDecl, existing_kind};
use crate::structs_instance::define_struct;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

const MAX_VARIANTS: usize = 256;

pub(crate) enum Payload<T> {
    Unit,
    Tuple(Vec<T>),
    Record(Vec<(Name, T)>),
}

pub(crate) struct VariantDecl {
    name: Name,
    payload: Payload<(crate::enum_records::PayloadType, bool)>,
}

#[derive(Clone, Debug)]
pub(crate) struct Variant {
    pub(crate) name: String,
    pub(crate) fields: VariantFields,
}

#[derive(Clone, Debug)]
pub(crate) enum VariantFields {
    Unit,
    Tuple(Vec<Field>),
    Record(Vec<(String, Field)>),
}

#[derive(Clone, Debug)]
pub(crate) struct Field {
    pub(crate) offset: usize,
    pub(crate) ty: ScalarType,
    pub(crate) record: Option<String>,
}

pub(crate) fn unit_only(declarations: &[VariantDecl]) -> bool {
    declarations
        .iter()
        .all(|d| matches!(d.payload, Payload::Unit))
}

pub(crate) fn type_key(name: &str) -> String {
    format!("enum {name}")
}

pub(crate) fn tag(layout: &StructLayout, ty: &Name, variant: &Name) -> Option<u32> {
    let variants = layout.types.get(&ty.text)?.variants.as_ref()?;
    variants
        .iter()
        .position(|v| v.name == variant.text)
        .map(|i| i as u32)
}

pub(crate) fn unknown_variant(ty: &Name, variant: &Name) -> Diagnostic {
    Diagnostic::new(
        Code::UnknownField,
        ty.span.to(variant.span),
        format!("unknown variant {} of {}", variant.text, ty.text),
    )
}

impl Reader<'_> {
    pub(crate) fn variant_tag(&self, n: &Cst) -> Result<(Name, Name), Diagnostic> {
        let [ty, variant] = kids(n, Rule::Identifier)[..] else {
            return Err(self.odd(n));
        };
        let mut ty = self.name(ty)?;
        let aliases = &self.locals.borrow().structs.aliases;
        if let Some(crate::type_alias::Alias {
            kind: crate::type_alias::AliasKind::Named(target, true),
            ..
        }) = aliases.get(&ty.text)
        {
            ty.text = target.clone();
        }
        ty.text = type_key(&ty.text);
        Ok((ty, self.name(variant)?))
    }

    pub(crate) fn enum_definition(&self, n: &Cst) -> Result<TopDecl, Diagnostic> {
        let [name] = kids(n, Rule::Identifier)[..] else {
            return Err(self.odd(n));
        };
        let mut name = self.name(name)?;
        name.text = type_key(&name.text);
        let variants = kids(n, Rule::EnumVariant)
            .into_iter()
            .map(|n| self.variant_decl(n))
            .collect::<Result<_, _>>()?;
        Ok(TopDecl::EnumDef { name, variants })
    }

    fn variant_decl(&self, n: &Cst) -> Result<VariantDecl, Diagnostic> {
        let [name] = kids(n, Rule::Identifier)[..] else {
            return Err(self.odd(n));
        };
        let payload = match (
            &kids(n, Rule::TupleVariant)[..],
            &kids(n, Rule::RecordVariant)[..],
        ) {
            ([tuple], []) => Payload::Tuple(
                tuple
                    .kids
                    .iter()
                    .filter(|n| matches!(n.rule, Rule::ScalarType | Rule::ModernNamedType))
                    .map(|ty| crate::enum_records::payload(self, ty))
                    .collect::<Result<_, _>>()?,
            ),
            ([], [record]) => Payload::Record(
                kids(record, Rule::VariantField)
                    .into_iter()
                    .map(|f| {
                        let [name] = kids(f, Rule::Identifier)[..] else {
                            return Err(self.odd(f));
                        };
                        let ty = f
                            .kids
                            .iter()
                            .find(|n| matches!(n.rule, Rule::ScalarType | Rule::ModernNamedType))
                            .ok_or_else(|| self.odd(f))?;
                        let (payload, secret) = crate::enum_records::payload(self, ty)?;
                        Ok((self.name(name)?, (payload, secret || self.secret(f))))
                    })
                    .collect::<Result<_, _>>()?,
            ),
            ([], []) => Payload::Unit,
            _ => return Err(self.odd(n)),
        };
        Ok(VariantDecl {
            name: self.name(name)?,
            payload,
        })
    }
}

pub(crate) fn define(
    name: &Name,
    declarations: &[VariantDecl],
    layout: &mut StructLayout,
    arrays: &HashMap<String, ArrayInfo>,
    errors: &mut Vec<Diagnostic>,
) {
    if existing_kind(&name.text, layout, arrays).is_some()
        || layout
            .aliases
            .contains_key(name.text.strip_prefix("enum ").unwrap_or(&name.text))
    {
        errors.push(Diagnostic::new(
            Code::Duplicate,
            name.span,
            format!("{} is declared twice", name.text),
        ));
        return;
    }
    if declarations.is_empty() || declarations.len() > MAX_VARIANTS {
        errors.push(Diagnostic::new(
            Code::EnumDefinition,
            name.span,
            format!("{} requires 1 to {MAX_VARIANTS} variants", name.text),
        ));
        layout.bad_types.insert(name.text.clone());
        return;
    }

    for declaration in declarations {
        let types: Vec<_> = match &declaration.payload {
            Payload::Unit => Vec::new(),
            Payload::Tuple(types) => types.iter().collect(),
            Payload::Record(types) => types.iter().map(|(_, ty)| ty).collect(),
        };
        for (ty, _) in types {
            if let crate::enum_records::PayloadType::Record(payload) = ty {
                crate::tuples::ensure(layout, payload, errors);
            }
        }
    }
    let mut variants = Vec::new();
    let mut names = HashSet::new();
    let mut max_words = 0;
    let mut secret_words = HashSet::new();
    for declaration in declarations {
        if !names.insert(&declaration.name.text) {
            errors.push(Diagnostic::new(
                Code::Duplicate,
                declaration.name.span,
                format!("variant {} is declared twice", declaration.name.text),
            ));
            continue;
        }
        let mut offset = 0;
        let mut payload_errors = Vec::new();
        let mut field = |(ty, secret): &(crate::enum_records::PayloadType, bool)| {
            let start = offset;
            let (ty, record) = match ty {
                crate::enum_records::PayloadType::Scalar(ty) => {
                    offset += ty.words() as usize;
                    if *secret {
                        secret_words.extend(start..offset);
                    }
                    (*ty, None)
                }
                crate::enum_records::PayloadType::Record(payload) => {
                    let resolved = layout.record_key(&payload.text, true).into_owned();
                    if let Some(leaves) = (resolved != name.text)
                        .then(|| crate::enum_records::leaves(layout, &resolved, "", *secret))
                        .flatten()
                    {
                        for (_, ty, secret) in leaves {
                            let begin = offset;
                            offset += ty.words() as usize;
                            if secret {
                                secret_words.extend(begin..offset);
                            }
                        }
                    } else {
                        payload_errors.push(Diagnostic::new(
                            Code::UnknownStruct,
                            payload.span,
                            "enum record payload must be a known record without arrays",
                        ));
                    }
                    (ScalarType::Word, Some(resolved))
                }
            };
            Field {
                offset: start,
                ty,
                record,
            }
        };
        let fields = match &declaration.payload {
            Payload::Unit => VariantFields::Unit,
            Payload::Tuple(types) => VariantFields::Tuple(types.iter().map(field).collect()),
            Payload::Record(types) => {
                let mut fields = HashSet::new();
                let named = types
                    .iter()
                    .map(|(name, ty)| {
                        if !fields.insert(&name.text) {
                            errors.push(Diagnostic::new(
                                Code::Duplicate,
                                name.span,
                                format!("variant field {} is declared twice", name.text),
                            ));
                        }
                        (name.text.clone(), field(ty))
                    })
                    .collect();
                VariantFields::Record(named)
            }
        };
        errors.extend(payload_errors);
        max_words = max_words.max(offset);
        variants.push(Variant {
            name: declaration.name.text.clone(),
            fields,
        });
    }

    if max_words >= MAX_STRUCT_LEAVES {
        errors.push(Diagnostic::new(
            Code::TooDeep,
            name.span,
            format!("{} exceeds {MAX_STRUCT_LEAVES} words", name.text),
        ));
        layout.bad_types.insert(name.text.clone());
        return;
    }
    let fields = std::iter::once(("tag".to_string(), ScalarType::U32, false))
        .chain(
            (0..max_words).map(|i| (format!("p{i}"), ScalarType::Word, secret_words.contains(&i))),
        )
        .map(|(text, ty, secret)| FieldDecl::Scalar {
            name: Name {
                text,
                span: name.span,
            },
            ty,
            secret,
        })
        .collect::<Vec<_>>();
    define_struct(name, &fields, layout, arrays, errors);
    if let Some(def) = layout.types.get_mut(&name.text) {
        def.variants = Some(variants);
    }
}

pub(crate) fn tag_indices(layout: &StructLayout, words: &[Name]) -> Vec<(usize, u32)> {
    let mut tags = HashMap::new();
    for (key, instance) in &layout.instances {
        if !layout.payloads.contains(key)
            && let Some(variants) = layout.types[&instance.type_name].variants.as_ref()
            && let Some(tag) = instance.scalars.get("tag")
        {
            tags.insert(tag.as_str(), variants.len() as u32);
        }
    }
    words
        .iter()
        .enumerate()
        .filter_map(|(index, word)| tags.get(word.text.as_str()).map(|&count| (index, count)))
        .collect()
}
