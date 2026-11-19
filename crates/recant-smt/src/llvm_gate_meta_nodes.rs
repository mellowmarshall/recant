//! Declarative table-driven schemas for generic metadata tuples and
//! reachable `!DI*` debug-info nodes (`#594`), written apart from
//! `recant_lift::gate_meta_nodes`. Trusted code.

use crate::llvm_gate_define::numbered;
use crate::llvm_gate_flow::DW_WORDS;
use crate::llvm_gate_meta_di::{
    MetaIndex, check_basic_type, check_local_var, check_location, comma_parts, kv_set, outer_di,
    sint_bits, uint_le,
};
use crate::llvm_lex_line::Tok;

const EMISSIONS: &[&str] = &[
    "FullDebug",
    "LineTablesOnly",
    "DebugDirectivesOnly",
    "NoDebug",
];
const NAME_TABLES: &[&str] = &["None", "Default", "GNU", "Apple"];
const CSKS: &[&str] = &["CSK_MD5", "CSK_SHA1", "CSK_SHA256"];
const CCS: &[&str] = &["DW_CC_nocall", "DW_CC_normal"];
const D_TAGS: &[&str] = &[
    "DW_TAG_member",
    "DW_TAG_pointer_type",
    "DW_TAG_reference_type",
    "DW_TAG_rvalue_reference_type",
    "DW_TAG_typedef",
    "DW_TAG_const_type",
    "DW_TAG_volatile_type",
    "DW_TAG_restrict_type",
    "DW_TAG_inheritance",
    "DW_TAG_ptr_to_member_type",
    "DW_TAG_variant",
];
const C_TAGS: &[&str] = &[
    "DW_TAG_array_type",
    "DW_TAG_class_type",
    "DW_TAG_enumeration_type",
    "DW_TAG_structure_type",
    "DW_TAG_union_type",
    "DW_TAG_variant_part",
];
const DI_FLAGS: &[&str] = &[
    "DIFlagPrivate",
    "DIFlagProtected",
    "DIFlagPublic",
    "DIFlagFwdDecl",
    "DIFlagArtificial",
    "DIFlagPrototyped",
    "DIFlagObjectPointer",
    "DIFlagStaticMember",
    "DIFlagBitField",
    "DIFlagNoReturn",
    "DIFlagTypePassByValue",
    "DIFlagTypePassByReference",
    "DIFlagEnumClass",
    "DIFlagNonTrivial",
];
const DISP_FLAGS: &[&str] = &[
    "DISPFlagLocalToUnit",
    "DISPFlagDefinition",
    "DISPFlagOptimized",
    "DISPFlagMainSubprogram",
];

#[derive(Clone, Copy)]
enum ValRule {
    Str,
    StrNonEmpty,
    Bool,
    U16,
    U32,
    U64,
    S64,
    Count,
    Int128,
    TypedOrMeta,
    Meta,
    MetaNull,
    GlobalVar,
    Word(&'static [&'static str]),
    Pipe(&'static [&'static str]),
    Expr,
}

#[derive(Clone, Copy)]
enum DistinctRule {
    Any,
    Must,
    BySpDef,
}

struct HeadSpec {
    head: &'static str,
    distinct: DistinctRule,
    req_mask: u32,
    pair_2_3: bool,
    fields: &'static [(&'static str, ValRule)],
}

const SCHEMAS: &[HeadSpec] = &[
    HeadSpec {
        head: "!DICompileUnit",
        distinct: DistinctRule::Must,
        req_mask: 0b11,
        pair_2_3: false,
        fields: &[
            ("language", ValRule::Word(&["DW_LANG_Rust"])),
            ("file", ValRule::Meta),
            ("producer", ValRule::Str),
            ("isOptimized", ValRule::Bool),
            ("runtimeVersion", ValRule::U32),
            ("emissionKind", ValRule::Word(EMISSIONS)),
            ("enums", ValRule::Meta),
            ("retainedTypes", ValRule::Meta),
            ("globals", ValRule::Meta),
            ("imports", ValRule::Meta),
            ("splitDebugInlining", ValRule::Bool),
            ("nameTableKind", ValRule::Word(NAME_TABLES)),
        ],
    },
    HeadSpec {
        head: "!DIFile",
        distinct: DistinctRule::Any,
        req_mask: 0b11,
        pair_2_3: true,
        fields: &[
            ("filename", ValRule::Str),
            ("directory", ValRule::Str),
            ("checksumkind", ValRule::Word(CSKS)),
            ("checksum", ValRule::Str),
        ],
    },
    HeadSpec {
        head: "!DISubprogram",
        distinct: DistinctRule::BySpDef,
        req_mask: 0b11,
        pair_2_3: false,
        fields: &[
            ("type", ValRule::Meta),
            ("spFlags", ValRule::Pipe(DISP_FLAGS)),
            ("name", ValRule::Str),
            ("linkageName", ValRule::Str),
            ("scope", ValRule::MetaNull),
            ("file", ValRule::Meta),
            ("line", ValRule::U32),
            ("scopeLine", ValRule::U32),
            ("flags", ValRule::Pipe(DI_FLAGS)),
            ("unit", ValRule::Meta),
            ("templateParams", ValRule::Meta),
            ("declaration", ValRule::Meta),
            ("retainedNodes", ValRule::Meta),
        ],
    },
    HeadSpec {
        head: "!DILexicalBlock",
        distinct: DistinctRule::Any,
        req_mask: 0b1,
        pair_2_3: false,
        fields: &[
            ("scope", ValRule::Meta),
            ("file", ValRule::Meta),
            ("line", ValRule::U32),
            ("column", ValRule::U16),
        ],
    },
    HeadSpec {
        head: "!DILexicalBlockFile",
        distinct: DistinctRule::Any,
        req_mask: 0b11,
        pair_2_3: false,
        fields: &[
            ("scope", ValRule::Meta),
            ("discriminator", ValRule::U32),
            ("file", ValRule::Meta),
        ],
    },
    HeadSpec {
        head: "!DISubroutineType",
        distinct: DistinctRule::Any,
        req_mask: 0b1,
        pair_2_3: false,
        fields: &[
            ("types", ValRule::Meta),
            ("flags", ValRule::Pipe(DI_FLAGS)),
            ("cc", ValRule::Word(CCS)),
        ],
    },
    HeadSpec {
        head: "!DIDerivedType",
        distinct: DistinctRule::Any,
        req_mask: 0b11,
        pair_2_3: false,
        fields: &[
            ("tag", ValRule::Word(D_TAGS)),
            ("baseType", ValRule::MetaNull),
            ("name", ValRule::Str),
            ("scope", ValRule::Meta),
            ("file", ValRule::Meta),
            ("line", ValRule::U32),
            ("size", ValRule::U64),
            ("align", ValRule::U32),
            ("offset", ValRule::U64),
            ("flags", ValRule::Pipe(DI_FLAGS)),
            ("extraData", ValRule::TypedOrMeta),
            ("dwarfAddressSpace", ValRule::U32),
        ],
    },
    HeadSpec {
        head: "!DICompositeType",
        distinct: DistinctRule::Any,
        req_mask: 0b1,
        pair_2_3: false,
        fields: &[
            ("tag", ValRule::Word(C_TAGS)),
            ("name", ValRule::Str),
            ("scope", ValRule::Meta),
            ("file", ValRule::Meta),
            ("line", ValRule::U32),
            ("baseType", ValRule::MetaNull),
            ("size", ValRule::U64),
            ("align", ValRule::U32),
            ("offset", ValRule::U64),
            ("flags", ValRule::Pipe(DI_FLAGS)),
            ("elements", ValRule::Meta),
            ("vtableHolder", ValRule::Meta),
            ("templateParams", ValRule::Meta),
            ("identifier", ValRule::Str),
            ("discriminator", ValRule::Meta),
        ],
    },
    HeadSpec {
        head: "!DIEnumerator",
        distinct: DistinctRule::Any,
        req_mask: 0b11,
        pair_2_3: false,
        fields: &[
            ("name", ValRule::Str),
            ("value", ValRule::Int128),
            ("isUnsigned", ValRule::Bool),
        ],
    },
    HeadSpec {
        head: "!DISubrange",
        distinct: DistinctRule::Any,
        req_mask: 0,
        pair_2_3: false,
        fields: &[("count", ValRule::Count), ("lowerBound", ValRule::S64)],
    },
    HeadSpec {
        head: "!DINamespace",
        distinct: DistinctRule::Any,
        req_mask: 0b1,
        pair_2_3: false,
        fields: &[
            ("scope", ValRule::MetaNull),
            ("name", ValRule::Str),
            ("exportSymbols", ValRule::Bool),
        ],
    },
    HeadSpec {
        head: "!DITemplateTypeParameter",
        distinct: DistinctRule::Any,
        req_mask: 0b1,
        pair_2_3: false,
        fields: &[
            ("type", ValRule::MetaNull),
            ("name", ValRule::Str),
            ("defaulted", ValRule::Bool),
        ],
    },
    HeadSpec {
        head: "!DIGlobalVariable",
        distinct: DistinctRule::Any,
        req_mask: 0b1,
        pair_2_3: false,
        fields: &[
            ("name", ValRule::StrNonEmpty),
            ("linkageName", ValRule::Str),
            ("scope", ValRule::MetaNull),
            ("file", ValRule::Meta),
            ("line", ValRule::U32),
            ("type", ValRule::Meta),
            ("isLocal", ValRule::Bool),
            ("isDefinition", ValRule::Bool),
            ("align", ValRule::U32),
        ],
    },
    HeadSpec {
        head: "!DIGlobalVariableExpression",
        distinct: DistinctRule::Any,
        req_mask: 0b11,
        pair_2_3: false,
        fields: &[("var", ValRule::GlobalVar), ("expr", ValRule::Expr)],
    },
];

fn fits_width(s: &str, bits: u32) -> bool {
    match s.strip_prefix('-') {
        Some(d) => {
            !d.is_empty()
                && !d.starts_with('0')
                && d.bytes().all(|b| b.is_ascii_digit())
                && d.parse::<u128>().is_ok_and(|v| v <= (1u128 << (bits - 1)))
        }
        None => {
            !s.is_empty()
                && s.bytes().all(|b| b.is_ascii_digit())
                && (s == "0" || !s.starts_with('0'))
                && s.parse::<u128>()
                    .is_ok_and(|v| bits == 128 || v < (1u128 << bits))
        }
    }
}

fn typed_int_slice(v: &[Tok<'_>]) -> bool {
    let [(b'w', ty), (b'0', n)] = v else {
        return false;
    };
    let bits = match *ty {
        "i8" => 8,
        "i16" => 16,
        "i32" => 32,
        "i64" => 64,
        "i128" => 128,
        _ => return false,
    };
    fits_width(n, bits)
}

fn eval_rule(rule: ValRule, v: &[Tok<'_>], index: &MetaIndex<'_>) -> bool {
    match (rule, v) {
        (ValRule::Str, [(b'"', _)]) => true,
        (ValRule::StrNonEmpty, [(b'"', t)]) => *t != "\"\"",
        (ValRule::Bool, [(b'w', "true" | "false")]) => true,
        (ValRule::U16, [(b'0', n)]) => uint_le(n, u64::from(u16::MAX)),
        (ValRule::U32, [(b'0', n)]) => uint_le(n, u64::from(u32::MAX)),
        (ValRule::U64, [(b'0', n)]) => uint_le(n, u64::MAX),
        (ValRule::S64, [(b'0', n)]) => sint_bits(n, 64),
        (ValRule::Count, [(b'!', m)]) => numbered(m),
        (ValRule::Count, [(b'0', n)]) => *n == "-1" || uint_le(n, i64::MAX as u64),
        (ValRule::Int128, [(b'0', n)]) => fits_width(n, 128),
        (ValRule::TypedOrMeta, [(b'!', m)]) => numbered(m),
        (ValRule::TypedOrMeta, s) => typed_int_slice(s),
        (ValRule::Meta, [(b'!', m)]) => numbered(m),
        (ValRule::MetaNull, [(b'w', "null")]) => true,
        (ValRule::MetaNull, [(b'!', m)]) => numbered(m),
        (ValRule::GlobalVar, [(b'!', m)]) => {
            numbered(m)
                && index
                    .get(m)
                    .is_some_and(|r| outer_di(r, false, &["!DIGlobalVariable"]).is_some())
        }
        (ValRule::Word(set), [(b'w', w)]) => set.contains(w),
        (ValRule::Pipe(set), s) => {
            !s.is_empty()
                && s.len() % 2 == 1
                && s.iter().enumerate().all(|(i, &(c, t))| {
                    if i % 2 == 0 {
                        c == b'w' && set.contains(&t)
                    } else {
                        c == b'p' && t == "|"
                    }
                })
        }
        (ValRule::Expr, [(b'!', "!DIExpression"), (b'p', "("), (b'p', ")")]) => true,
        (
            ValRule::Expr,
            [
                (b'!', "!DIExpression"),
                (b'p', "("),
                inner @ ..,
                (b'p', ")"),
            ],
        ) => comma_parts(inner).is_some_and(|parts| {
            parts.into_iter().all(|seg| match seg {
                [(b'w', w)] => DW_WORDS.contains(w),
                [(b'0', n)] => uint_le(n, u64::MAX),
                _ => false,
            })
        }),
        _ => false,
    }
}

fn check_tuple(toks: &[Tok<'_>]) -> bool {
    let rest = match toks.first() {
        Some(&(b'w', "distinct")) => &toks[1..],
        _ => toks,
    };
    let [(b'p', "!"), (b'p', "{"), inner @ .., (b'p', "}")] = rest else {
        return false;
    };
    if inner.is_empty() {
        return true;
    }
    comma_parts(inner).is_some_and(|parts| {
        parts.into_iter().all(|seg| match seg {
            [(b'!', m)] => numbered(m) || (m.starts_with("!\"") && m.ends_with('"')),
            [(b'w', "null")] => true,
            other => typed_int_slice(other),
        })
    })
}

fn eval_schema(spec: &HeadSpec, toks: &[Tok<'_>], index: &MetaIndex<'_>) -> bool {
    let is_distinct = matches!(toks.first(), Some(&(b'w', "distinct")));
    let must = matches!(spec.distinct, DistinctRule::Must);
    let Some(body) = outer_di(toks, must, &[spec.head]) else {
        return false;
    };
    let keys: Vec<&str> = spec.fields.iter().map(|&(k, _)| k).collect();
    let Some((seen, pairs)) = kv_set(body, &keys) else {
        return false;
    };
    if (seen & spec.req_mask) != spec.req_mask {
        return false;
    }
    if spec.pair_2_3 && ((seen >> 2) & 0b11) != 0 && ((seen >> 2) & 0b11) != 0b11 {
        return false;
    }
    if spec.head == "!DIEnumerator"
        && pairs
            .iter()
            .any(|&(i, v)| keys[i] == "isUnsigned" && v == [(b'w', "true")])
        && pairs
            .iter()
            .any(|&(i, v)| keys[i] == "value" && matches!(v, [(b'0', n)] if n.starts_with('-')))
    {
        return false;
    }
    if matches!(spec.distinct, DistinctRule::BySpDef) {
        let def_flag = pairs
            .iter()
            .any(|&(idx, v)| keys[idx] == "spFlags" && v.contains(&(b'w', "DISPFlagDefinition")));
        if is_distinct != def_flag {
            return false;
        }
    }
    pairs
        .into_iter()
        .all(|(idx, v)| eval_rule(spec.fields[idx].1, v, index))
}

pub(crate) fn check_node<'a>(
    id: &'a str,
    toks: &[Tok<'a>],
    index: &MetaIndex<'a>,
    ok_locs: &mut std::collections::BTreeSet<&'a str>,
) -> Result<(), String> {
    if check_tuple(toks) {
        return Ok(());
    }
    let rest = match toks.first() {
        Some(&(b'w', "distinct")) => &toks[1..],
        _ => toks,
    };
    let Some(&(b'!', head)) = rest.first().filter(|t| !t.1.starts_with("!\"")) else {
        return Err(format!("invalid metadata node `{id}`"));
    };
    let ok = match head {
        "!DILocalVariable" => check_local_var(toks, index),
        "!DILocation" => check_location(id, index, ok_locs),
        "!DIBasicType" => check_basic_type(toks, true),
        other => SCHEMAS
            .iter()
            .find(|s| s.head == other)
            .is_some_and(|spec| eval_schema(spec, toks, index)),
    };
    if ok {
        Ok(())
    } else {
        Err(format!("invalid `{head}` metadata `{id}`"))
    }
}
