//! Byte-cursor validators for generic metadata tuples and reachable `!DI*`
//! debug-info nodes (`#594`), written apart from
//! `recant_smt::llvm_gate_meta_nodes`.

use crate::gate_flow::DW_WORDS;
use crate::gate_meta::{int_width, tuple_rhs, typed_int};
use crate::gate_meta_di::{Sc, di_basic_type, di_fields, di_local_var, di_location, di_outer};
use std::collections::HashMap;

fn is_di_flag(w: &str) -> bool {
    matches!(
        w,
        "DIFlagPrivate"
            | "DIFlagProtected"
            | "DIFlagPublic"
            | "DIFlagFwdDecl"
            | "DIFlagArtificial"
            | "DIFlagPrototyped"
            | "DIFlagObjectPointer"
            | "DIFlagStaticMember"
            | "DIFlagBitField"
            | "DIFlagNoReturn"
            | "DIFlagTypePassByValue"
            | "DIFlagTypePassByReference"
            | "DIFlagEnumClass"
            | "DIFlagNonTrivial"
    )
}

fn is_disp_flag(w: &str) -> bool {
    matches!(
        w,
        "DISPFlagLocalToUnit"
            | "DISPFlagDefinition"
            | "DISPFlagOptimized"
            | "DISPFlagMainSubprogram"
    )
}

fn is_derived_tag(w: &str) -> bool {
    matches!(
        w,
        "DW_TAG_member"
            | "DW_TAG_pointer_type"
            | "DW_TAG_reference_type"
            | "DW_TAG_rvalue_reference_type"
            | "DW_TAG_typedef"
            | "DW_TAG_const_type"
            | "DW_TAG_volatile_type"
            | "DW_TAG_restrict_type"
            | "DW_TAG_inheritance"
            | "DW_TAG_ptr_to_member_type"
            | "DW_TAG_variant"
    )
}

fn is_composite_tag(w: &str) -> bool {
    matches!(
        w,
        "DW_TAG_array_type"
            | "DW_TAG_class_type"
            | "DW_TAG_enumeration_type"
            | "DW_TAG_structure_type"
            | "DW_TAG_union_type"
            | "DW_TAG_variant_part"
    )
}

fn val_str(v: &str) -> bool {
    let mut c = Sc::new(v);
    c.quoted() && c.done()
}

fn val_str_nonempty(v: &str) -> bool {
    val_str(v) && v.trim_matches([' ', '\t']) != "\"\""
}

fn val_bool(v: &str) -> bool {
    let mut c = Sc::new(v);
    matches!(c.word(), Some("true" | "false")) && c.done()
}

fn val_uint(v: &str, max: u64) -> bool {
    let mut c = Sc::new(v);
    c.uint_max(max) && c.done()
}

fn val_meta(v: &str) -> bool {
    let mut c = Sc::new(v);
    c.meta_num().is_some() && c.done()
}

fn val_meta_or_null(v: &str) -> bool {
    let mut c = Sc::new(v);
    (c.meta_num().is_some() || c.word_is("null")) && c.done()
}

fn val_word(v: &str, ok: impl FnOnce(&str) -> bool) -> bool {
    let mut c = Sc::new(v);
    c.word().is_some_and(ok) && c.done()
}

fn pipe_flags(v: &str, ok: fn(&str) -> bool) -> Option<Vec<&str>> {
    let mut c = Sc::new(v);
    let mut out = Vec::new();
    loop {
        out.push(c.word().filter(|w| ok(w))?);
        if !c.ch(b'|') {
            break;
        }
    }
    c.done().then_some(out)
}

fn val_di_expr(v: &str) -> bool {
    let mut c = Sc::new(v);
    if !(c.bang_ident() == Some("DIExpression") && c.ch(b'(')) {
        return false;
    }
    if c.ch(b')') {
        return c.done();
    }
    loop {
        if !(c.uint_max(u64::MAX) || c.word().is_some_and(|w| DW_WORDS.contains(&w))) {
            return false;
        }
        if !c.ch(b',') {
            break;
        }
    }
    c.ch(b')') && c.done()
}

fn unique_fields<'a>(
    rhs: &'a str,
    req_distinct: bool,
    head: &str,
    keys: &[&str],
) -> Option<(u32, Vec<(&'a str, &'a str)>)> {
    let inner = di_outer(rhs, req_distinct, &[head])?;
    let fields = di_fields(inner)?;
    let mut seen = 0u32;
    for &(k, _) in &fields {
        let bit = 1u32 << keys.iter().position(|s| *s == k)?;
        if (seen & bit) != 0 {
            return None;
        }
        seen |= bit;
    }
    Some((seen, fields))
}

fn di_compile_unit(rhs: &str) -> bool {
    let keys = [
        "language",
        "file",
        "producer",
        "isOptimized",
        "runtimeVersion",
        "emissionKind",
        "enums",
        "retainedTypes",
        "globals",
        "imports",
        "splitDebugInlining",
        "nameTableKind",
    ];
    unique_fields(rhs, true, "!DICompileUnit", &keys).is_some_and(|(seen, fs)| {
        (seen & 0b11) == 0b11
            && fs.into_iter().all(|(k, v)| match k {
                "language" => val_word(v, |w| w == "DW_LANG_Rust"),
                "file" | "enums" | "retainedTypes" | "globals" | "imports" => val_meta(v),
                "producer" => val_str(v),
                "isOptimized" | "splitDebugInlining" => val_bool(v),
                "runtimeVersion" => val_uint(v, u64::from(u32::MAX)),
                "emissionKind" => val_word(v, |w| {
                    matches!(
                        w,
                        "FullDebug" | "LineTablesOnly" | "DebugDirectivesOnly" | "NoDebug"
                    )
                }),
                "nameTableKind" => {
                    val_word(v, |w| matches!(w, "None" | "Default" | "GNU" | "Apple"))
                }
                _ => false,
            })
    })
}

fn di_subprogram(rhs: &str) -> bool {
    let keys = [
        "type",
        "spFlags",
        "name",
        "linkageName",
        "scope",
        "file",
        "line",
        "scopeLine",
        "flags",
        "unit",
        "templateParams",
        "declaration",
        "retainedNodes",
    ];
    let Some((seen, fields)) = unique_fields(rhs, false, "!DISubprogram", &keys) else {
        return false;
    };
    if (seen & 0b11) != 0b11 {
        return false;
    }
    let has_distinct = Sc::new(rhs).word_is("distinct");
    let mut is_def = false;
    fields.into_iter().all(|(k, v)| match k {
        "name" | "linkageName" => val_str(v),
        "scope" => val_meta_or_null(v),
        "file" | "type" | "unit" | "templateParams" | "declaration" | "retainedNodes" => {
            val_meta(v)
        }
        "line" | "scopeLine" => val_uint(v, u64::from(u32::MAX)),
        "flags" => pipe_flags(v, is_di_flag).is_some(),
        "spFlags" => pipe_flags(v, is_disp_flag).is_some_and(|fs| {
            is_def = fs.contains(&"DISPFlagDefinition");
            true
        }),
        _ => false,
    }) && has_distinct == is_def
}

fn di_derived_or_composite(rhs: &str, composite: bool) -> bool {
    let d_keys = [
        "tag",
        "baseType",
        "name",
        "scope",
        "file",
        "line",
        "size",
        "align",
        "offset",
        "flags",
        "extraData",
        "dwarfAddressSpace",
    ];
    let c_keys = [
        "tag",
        "name",
        "scope",
        "file",
        "line",
        "baseType",
        "size",
        "align",
        "offset",
        "flags",
        "elements",
        "vtableHolder",
        "templateParams",
        "identifier",
        "discriminator",
    ];
    let (head, keys, req): (&str, &[&str], u32) = if composite {
        ("!DICompositeType", &c_keys, 0b1)
    } else {
        ("!DIDerivedType", &d_keys, 0b11)
    };
    unique_fields(rhs, false, head, keys).is_some_and(|(seen, fs)| {
        (seen & req) == req
            && fs.into_iter().all(|(k, v)| match k {
                "tag" => val_word(
                    v,
                    if composite {
                        is_composite_tag
                    } else {
                        is_derived_tag
                    },
                ),
                "name" | "identifier" => val_str(v),
                "scope" | "file" | "elements" | "vtableHolder" | "templateParams"
                | "discriminator" => val_meta(v),
                "baseType" => val_meta_or_null(v),
                "line" | "align" | "dwarfAddressSpace" => val_uint(v, u64::from(u32::MAX)),
                "size" | "offset" => val_uint(v, u64::MAX),
                "flags" => pipe_flags(v, is_di_flag).is_some(),
                "extraData" => {
                    val_meta(v) || {
                        let mut c = Sc::new(v);
                        typed_int(&mut c) && c.done()
                    }
                }
                _ => false,
            })
    })
}

fn di_misc(head: &str, rhs: &str, metas: &HashMap<&str, &str>) -> bool {
    match head {
        "DIFile" => unique_fields(
            rhs,
            false,
            "!DIFile",
            &["filename", "directory", "checksumkind", "checksum"],
        )
        .is_some_and(|(s, fs)| {
            (s & 0b11) == 0b11
                && ((s >> 2) == 0 || (s >> 2) == 0b11)
                && fs.into_iter().all(|(k, v)| match k {
                    "filename" | "directory" | "checksum" => val_str(v),
                    "checksumkind" => {
                        val_word(v, |w| matches!(w, "CSK_MD5" | "CSK_SHA1" | "CSK_SHA256"))
                    }
                    _ => false,
                })
        }),
        "DILexicalBlock" => unique_fields(
            rhs,
            false,
            "!DILexicalBlock",
            &["scope", "file", "line", "column"],
        )
        .is_some_and(|(s, fs)| {
            (s & 1) == 1
                && fs.into_iter().all(|(k, v)| match k {
                    "scope" | "file" => val_meta(v),
                    "line" => val_uint(v, u64::from(u32::MAX)),
                    "column" => val_uint(v, u64::from(u16::MAX)),
                    _ => false,
                })
        }),
        "DILexicalBlockFile" => unique_fields(
            rhs,
            false,
            "!DILexicalBlockFile",
            &["scope", "discriminator", "file"],
        )
        .is_some_and(|(s, fs)| {
            (s & 0b11) == 0b11
                && fs.into_iter().all(|(k, v)| match k {
                    "scope" | "file" => val_meta(v),
                    "discriminator" => val_uint(v, u64::from(u32::MAX)),
                    _ => false,
                })
        }),
        "DISubroutineType" => {
            unique_fields(rhs, false, "!DISubroutineType", &["types", "flags", "cc"]).is_some_and(
                |(s, fs)| {
                    (s & 1) == 1
                        && fs.into_iter().all(|(k, v)| match k {
                            "types" => val_meta(v),
                            "flags" => pipe_flags(v, is_di_flag).is_some(),
                            "cc" => val_word(v, |w| matches!(w, "DW_CC_nocall" | "DW_CC_normal")),
                            _ => false,
                        })
                },
            )
        }
        "DIEnumerator" => unique_fields(
            rhs,
            false,
            "!DIEnumerator",
            &["name", "value", "isUnsigned"],
        )
        .is_some_and(|(s, fs)| {
            let neg = fs
                .iter()
                .any(|&(k, v)| k == "value" && v.trim_start_matches([' ', '\t']).starts_with('-'));
            let uns = fs
                .iter()
                .any(|&(k, v)| k == "isUnsigned" && v.trim_matches([' ', '\t']) == "true");
            (s & 0b11) == 0b11
                && !(uns && neg)
                && fs.into_iter().all(|(k, v)| match k {
                    "name" => val_str(v),
                    "value" => {
                        let mut c = Sc::new(v);
                        c.num_tok().is_some_and(|n| int_width(n, 128)) && c.done()
                    }
                    "isUnsigned" => val_bool(v),
                    _ => false,
                })
        }),
        "DISubrange" => unique_fields(rhs, false, "!DISubrange", &["count", "lowerBound"])
            .is_some_and(|(_, fs)| {
                fs.into_iter().all(|(k, v)| match k {
                    "count" => v == "-1" || val_meta(v) || val_uint(v, i64::MAX as u64),
                    "lowerBound" => {
                        let mut c = Sc::new(v);
                        c.sint_bits(64) && c.done()
                    }
                    _ => false,
                })
            }),
        "DINamespace" => unique_fields(
            rhs,
            false,
            "!DINamespace",
            &["scope", "name", "exportSymbols"],
        )
        .is_some_and(|(s, fs)| {
            (s & 1) == 1
                && fs.into_iter().all(|(k, v)| match k {
                    "scope" => val_meta_or_null(v),
                    "name" => val_str(v),
                    "exportSymbols" => val_bool(v),
                    _ => false,
                })
        }),
        "DITemplateTypeParameter" => unique_fields(
            rhs,
            false,
            "!DITemplateTypeParameter",
            &["type", "name", "defaulted"],
        )
        .is_some_and(|(s, fs)| {
            (s & 1) == 1
                && fs.into_iter().all(|(k, v)| match k {
                    "type" => val_meta_or_null(v),
                    "name" => val_str(v),
                    "defaulted" => val_bool(v),
                    _ => false,
                })
        }),
        "DIGlobalVariable" => unique_fields(
            rhs,
            false,
            "!DIGlobalVariable",
            &[
                "name",
                "linkageName",
                "scope",
                "file",
                "line",
                "type",
                "isLocal",
                "isDefinition",
                "align",
            ],
        )
        .is_some_and(|(s, fs)| {
            (s & 1) == 1
                && fs.into_iter().all(|(k, v)| match k {
                    "name" => val_str_nonempty(v),
                    "linkageName" => val_str(v),
                    "scope" => val_meta_or_null(v),
                    "file" | "type" => val_meta(v),
                    "line" | "align" => val_uint(v, u64::from(u32::MAX)),
                    "isLocal" | "isDefinition" => val_bool(v),
                    _ => false,
                })
        }),
        "DIGlobalVariableExpression" => {
            unique_fields(rhs, false, "!DIGlobalVariableExpression", &["var", "expr"]).is_some_and(
                |(s, fs)| {
                    (s & 0b11) == 0b11
                        && fs.into_iter().all(|(k, v)| match k {
                            "var" => {
                                let mut c = Sc::new(v);
                                c.meta_num()
                                    .filter(|_| c.done())
                                    .and_then(|m| metas.get(m))
                                    .is_some_and(|r| {
                                        di_outer(r, false, &["!DIGlobalVariable"]).is_some()
                                    })
                            }
                            "expr" => val_di_expr(v),
                            _ => false,
                        })
                },
            )
        }
        _ => false,
    }
}

pub(crate) fn check_node<'a>(
    id: &'a str,
    rhs: &'a str,
    metas: &HashMap<&'a str, &'a str>,
    ok_locs: &mut std::collections::HashSet<&'a str>,
) -> Result<(), String> {
    if tuple_rhs(rhs) {
        return Ok(());
    }
    let mut hc = Sc::new(rhs);
    let _ = hc.word_is("distinct");
    let Some(head) = hc.bang_ident() else {
        return Err(format!("invalid metadata node `!{id}`"));
    };
    let ok = match head {
        "DILocalVariable" => di_local_var(rhs, metas),
        "DILocation" => di_location(id, metas, ok_locs),
        "DIBasicType" => di_basic_type(rhs, true),
        "DICompileUnit" => di_compile_unit(rhs),
        "DISubprogram" => di_subprogram(rhs),
        "DIDerivedType" => di_derived_or_composite(rhs, false),
        "DICompositeType" => di_derived_or_composite(rhs, true),
        other => di_misc(other, rhs, metas),
    };
    if ok {
        Ok(())
    } else {
        Err(format!("invalid `!{head}` metadata `!{id}`"))
    }
}
