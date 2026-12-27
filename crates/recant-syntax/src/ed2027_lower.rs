use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::lexer::Token;

pub(crate) fn normalize(mut node: Cst, tokens: &[Token]) -> Cst {
    if node.rule == RegionState {
        node.rule = Declaration;
        node.kids.truncate(1);
    }
    if node.rule == ConstShorthandField {
        let name = node.kids[0].clone();
        node.rule = ConstRecordField;
        node.kids.push(Cst {
            rule: ConstArrayValue,
            start: node.start,
            end: node.end,
            kids: vec![Cst {
                rule: Expression,
                start: node.start,
                end: node.end,
                kids: vec![Cst {
                    rule: Place,
                    start: node.start,
                    end: node.end,
                    kids: vec![name],
                }],
            }],
        });
        return node;
    }
    if node.rule == TupleIndex {
        node.rule = Identifier;
        node.kids.clear();
        return node;
    }
    if node.rule == QualifiedName {
        node.rule = Identifier;
        node.kids.clear();
        return node;
    }
    if node.rule == VariantTag && node.kids.len() > 3 {
        let last = node.kids.pop().expect("variant");
        node.kids.pop();
        let first = Cst {
            rule: Identifier,
            start: node.start,
            end: node.kids.last().expect("type").end,
            kids: Vec::new(),
        };
        node.kids = vec![first, last];
        return node;
    }
    if matches!(
        node.rule,
        ModernEdition | ModernImport | ModernItem | ImplItem | TraitItem | ConstRecordField
    ) || (node.rule == ModernParameter
        && matches!(node.kids[0].rule, Parameter | ReceiverParameter))
        || (node.rule == ModernField && node.kids[0].rule == FieldDeclaration)
        || (node.rule == ModernVariantField && node.kids[0].rule == VariantField)
    {
        return normalize(node.kids.remove(0), tokens);
    }
    if matches!(node.rule, ModernTypedDeclaration | ModernParameter) {
        return typed(node, tokens);
    }
    if matches!(node.rule, ModernIf | ModernProcedure) {
        let mut head = node.kids.remove(0);
        if head.rule == ModernIfLet {
            return normalize(head, tokens);
        }
        head.kids.append(&mut node.kids);
        node.kids = head.kids;
    }
    if matches!(node.rule, ModernFor | ConstFor | ConstComprehension) {
        fn spread(child: Cst, out: &mut Vec<Cst>) {
            if matches!(child.rule, ModernForRange | ConstIterable) {
                for part in child.kids {
                    spread(part, out);
                }
            } else {
                out.push(child);
            }
        }
        let mut out = Vec::new();
        for child in node.kids {
            spread(child, &mut out);
        }
        node.kids = out;
    }
    if matches!(node.rule, ModernLocal | ModernLet) {
        node.kids = node
            .kids
            .into_iter()
            .flat_map(|child| {
                if child.rule == ConstArrayValue && child.kids[0].rule == Expression {
                    return child.kids;
                }
                if child.rule != ModernType {
                    return vec![child];
                }
                child
                    .kids
                    .into_iter()
                    .map(|form| {
                        if form.rule == ModernNamedType {
                            Cst {
                                rule: ModernScalarType,
                                start: form.start,
                                end: form.end,
                                kids: vec![form],
                            }
                        } else {
                            form
                        }
                    })
                    .collect()
            })
            .collect();
    }
    if matches!(node.rule, ConstRecordLiteral | ConstExpressionRecord) {
        fn entries(node: Cst, out: &mut Vec<Cst>) {
            if matches!(node.rule, ConstRecordEntries | ConstRecordTail) {
                for child in node.kids {
                    entries(child, out);
                }
            } else {
                out.push(node);
            }
        }
        let mut out = Vec::new();
        for child in node.kids {
            entries(child, &mut out);
        }
        node.kids = out;
    }
    let modern_if = matches!(node.rule, ModernIf | ModernConditional | ModernIfLet);
    node.rule = core_rule(node.rule);
    node.kids = node
        .kids
        .into_iter()
        .filter(|k| k.rule != ModernBoundary)
        .map(|k| {
            if modern_if && matches!(k.rule, ModernConditional | ModernIfLet) {
                let body = normalize(k, tokens);
                let stmt = Cst {
                    rule: Statement,
                    start: body.start,
                    end: body.end,
                    kids: vec![body],
                };
                Cst {
                    rule: Statements,
                    start: stmt.start,
                    end: stmt.end,
                    kids: vec![stmt],
                }
            } else {
                normalize(k, tokens)
            }
        })
        .collect();
    node
}

fn core_rule(rule: Rule) -> Rule {
    match rule {
        ConstExpressionRecord => ConstRecordLiteral,
        ConstExplicitField | ConstShorthandField => ConstRecordField,
        RecordFieldRead => Place,
        ModernConstDeclaration => ConstDeclaration,
        ModernProgram => Program,
        ModernModuleHeader => ModuleHeader,
        ModernDeclaration => Declaration,
        ModernStructDefinition => StructDefinition,
        ModernFields => FieldList,
        ModernField => FieldDeclaration,
        ModernEnumDefinition => EnumDefinition,
        ModernEnumVariant => EnumVariant,
        ModernRecordVariant => RecordVariant,
        ModernVariantField => VariantField,
        ModernProcedure | ModernProcedureHead => Procedure,
        ModernParameterList => ParameterList,
        ModernArgumentList => ArgumentList,
        ModernBlock => Statements,
        ModernStatement => Statement,
        ModernIf | ModernConditional => IfStatement,
        ModernLoop => LoopStatement,
        ModernFor => ForStatement,
        ModernWith => WithStatement,
        ModernLocal => LocalStatement,
        ModernLet => LetStatement,
        ModernTupleVariant => TupleVariant,
        ModernMatch => MatchStatement,
        ModernMatchArm => MatchArm,
        ModernMatchPattern => MatchPattern,
        ModernRecordPattern => RecordPattern,
        ModernCall => CallStatement,
        ModernUncall => UncallStatement,
        other => other,
    }
}

fn typed(mut node: Cst, tokens: &[Token]) -> Cst {
    let mut ty = node.kids.pop().expect("modern type");
    let name_index = node
        .kids
        .iter()
        .position(|k| k.rule == Identifier)
        .expect("declaration name");
    let name = node.kids.remove(name_index);
    let param = node.rule == ModernParameter;
    if ty.rule == ModernSliceType {
        let mut kids = vec![name];
        for k in ty.kids.drain(..) {
            if k.rule == ScalarType {
                kids.push(k);
            } else if k.rule == ModernScalarType {
                let mut inner = normalize(k, tokens);
                if inner.kids.len() == 1 && inner.kids[0].rule == ScalarType {
                    kids.push(inner.kids.remove(0));
                } else {
                    kids.push(inner);
                }
            }
        }
        let decl = Cst {
            rule: SliceDeclaration,
            start: node.start,
            end: node.end,
            kids,
        };
        return parameter(node, decl);
    }
    let form = normalize(ty.kids.pop().expect("type form"), tokens);
    let (rule, parts) = match form.rule {
        ModernSimdType => (
            ArrayDeclaration,
            crate::ed2027_simd::normalize_simd_form(form, name, &mut ty.kids),
        ),
        ModernArrayType => {
            let mut parts = vec![name];
            parts.extend(form.kids.into_iter().filter(|k| {
                matches!(
                    k.rule,
                    ScalarType
                        | ModernScalarType
                        | ModernArrayType
                        | ModernSimdType
                        | ModernTupleType
                        | ConstWord
                )
            }));
            (ArrayDeclaration, parts)
        }
        ModernNamedType => {
            let spelling = tokens[form.start].text.as_str();
            let rule = if spelling == "enum" {
                EnumDeclaration
            } else {
                StructDeclaration
            };
            let mut forms = form.kids.into_iter();
            let type_name = forms.next().expect("type name");
            let mut parts = vec![type_name, name];
            parts.extend(forms);
            if !matches!(spelling, "enum" | "struct") {
                parts.push(Cst {
                    rule: ModernNamedType,
                    start: form.start,
                    end: form.end,
                    kids: Vec::new(),
                });
            }
            (rule, parts)
        }
        _ => (VariableDeclaration, vec![name, form]),
    };
    let mut kids = ty.kids;
    kids.extend(parts);
    if !param {
        kids.extend(node.kids.into_iter().filter(|k| k.rule == SecretQualifier));
        return Cst {
            rule,
            start: node.start,
            end: node.end,
            kids,
        };
    }
    let decl = Cst {
        rule,
        start: node.start,
        end: node.end,
        kids,
    };
    parameter(node, decl)
}

fn parameter(mut node: Cst, decl: Cst) -> Cst {
    node.rule = Parameter;
    node.kids.push(Cst {
        rule: ParameterDeclaration,
        start: decl.start,
        end: decl.end,
        kids: vec![decl],
    });
    node
}
