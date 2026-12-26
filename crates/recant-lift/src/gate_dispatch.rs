use crate::gate::CONSTANT_EXPRESSIONS;
use crate::lex::Tok;

pub(crate) fn is_glued(toks: &[Tok], k: usize, spaced: bool) -> bool {
    let before = k.checked_sub(1).map(|j| &toks[j]);
    match (before, &toks[k]) {
        (None, _) => true,
        (Some(Tok::Word(w)), Tok::Punct('(')) => !CONSTANT_EXPRESSIONS.contains(&w.as_str()),
        (Some(Tok::Punct(',')), Tok::Punct('(')) => false,
        (_, Tok::Punct('(' | ')' | ',' | ':')) => true,
        (_, Tok::Punct(']')) => !spaced,
        (Some(Tok::Punct('(')), _) => true,
        (Some(Tok::Punct('[')), _) => !spaced,
        (Some(Tok::Punct('<')), Tok::Punct('{')) | (Some(Tok::Punct('}')), Tok::Punct('>')) => true,
        (Some(Tok::Word(w)), Tok::Str(_)) => w == "c",
        (Some(Tok::Str(_)), Tok::Punct('=')) => true,
        (Some(Tok::Punct('=')), Tok::Str(_)) => k >= 2 && matches!(toks[k - 2], Tok::Str(_)),
        _ => false,
    }
}

pub(crate) fn indent(indented: bool, p: &str) -> &'static str {
    match (indented, p) {
        (false, _) => "",
        (true, "debug" | "switch_case") => "    ",
        (true, _) => "  ",
    }
}

pub(crate) fn matches_printed(text: &str, indent: &str, toks: &[Tok], spaced: bool) -> bool {
    let Some(mut rest) = text.as_bytes().strip_prefix(indent.as_bytes()) else {
        return false;
    };
    let mut eat = |b: &[u8]| -> bool {
        let Some(after) = rest.strip_prefix(b) else {
            return false;
        };
        rest = after;
        true
    };
    for (k, t) in toks.iter().enumerate() {
        if !is_glued(toks, k, spaced) && !eat(b" ") {
            return false;
        }
        let ok = match t {
            Tok::Local(n) => eat(b"%") && eat(n.as_bytes()),
            Tok::Global(n) => eat(b"@") && eat(n.as_bytes()),
            Tok::Label(n) => eat(n.as_bytes()) && eat(b":"),
            Tok::Meta(n) => eat(b"!") && eat(n.as_bytes()),
            Tok::Group(n) => eat(b"#") && eat(n.as_bytes()),
            Tok::Int(n) | Tok::Word(n) => eat(n.as_bytes()),
            Tok::Str(s) => eat(b"\"") && eat(s.as_bytes()) && eat(b"\""),
            Tok::Punct(c) => {
                let mut buf = [0u8; 4];
                eat(c.encode_utf8(&mut buf).as_bytes())
            }
        };
        if !ok {
            return false;
        }
    }
    rest.is_empty()
}

pub(crate) fn candidates(indented: bool, toks: &[Tok]) -> &'static [usize] {
    if !indented {
        return match toks.first() {
            None => &[3],
            Some(Tok::Word(w)) if w == "define" => &[0],
            Some(Tok::Label(_)) => &[1],
            Some(Tok::Punct('}')) => &[2],
            _ => &[],
        };
    }
    if matches!(toks.first(), Some(Tok::Local(_))) && toks.get(1) == Some(&Tok::Punct('=')) {
        let Some(Tok::Word(op)) = toks.get(2) else {
            return &[];
        };
        return match op.as_str() {
            "add" => &[4, 22],
            "sub" => &[4, 27],
            "mul" => &[4, 23],
            "shl" => &[4, 20],
            "lshr" => &[4, 17],
            "ashr" => &[4, 18],
            "udiv" | "urem" | "srem" | "xor" => &[4],
            "sdiv" => &[4, 28],
            "and" => &[4, 15],
            "or" => &[4, 21],
            "icmp" => &[5, 24],
            "select" => &[6, 31],
            "zext" => &[7, 25],
            "sext" => &[7, 26],
            "trunc" => &[7, 19],
            "freeze" => &[8, 29],
            "tail" => &[9, 30, 43, 51],
            "call" => &[43, 51],
            "extractvalue" => &[10],
            "phi" => &[11, 32],
            "load" => &[12, 14],
            "getelementptr" => &[33],
            "alloca" => &[34],
            "insertvalue" => &[35],
            _ => &[],
        };
    }
    match toks.first() {
        Some(Tok::Word(op)) => match op.as_str() {
            "store" => &[13, 16],
            "call" => &[36, 37, 38, 41, 42],
            "tail" => &[37, 38, 39, 40, 41, 42],
            "br" => &[44],
            "switch" => &[45],
            "i8" | "i16" | "i32" => &[46],
            "ret" => &[48],
            "unreachable" => &[49],
            "#dbg_value" | "#dbg_declare" => &[50],
            _ => &[],
        },
        Some(Tok::Punct(']')) => &[47],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::{indent, matches_printed};
    use crate::gate::{PRODUCTIONS, gate, matched, printed};
    use crate::lex::lex;
    use crate::target::Target;

    #[test]
    fn dispatch_matches_linear_scan_and_matches_printed() {
        assert_eq!(PRODUCTIONS.len(), 52);
        let base = "define void @f(i32 noundef %a) unnamed_addr #0 {\nstart:\n}\n\n\
            \x20 %r = tail call noundef i32 @llvm.fshl.i32(i32 %a, i32 %a, i32 16)\n\
            \x20 %wb = tail call i128 @llvm.abs.i128(i128 %w, i1 false)\n\
            \x20 %e = extractvalue { i32, i1 } %agg, 0\n\
            \x20 %g = getelementptr inbounds nuw i8, ptr %p, i64 8\n\
            \x20 %al = alloca [16 x i8], align 4\n\
            \x20 %iv = insertvalue { i32, i32 } poison, i32 %a, 0\n\
            \x20 call void @llvm.lifetime.end.p0(ptr nonnull %al)\n\
            \x20 tail call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(8) %a, ptr noundef nonnull align 4 dereferenceable(8) %b, i64 8, i1 false)\n\
            \x20 call void @llvm.memset.p0.i64(ptr noundef nonnull align 4 dereferenceable(8) %a, i8 0, i64 8, i1 false)\n\
            \x20 tail call void @llvm.assume(i1 %c)\n\
            \x20 tail call void @llvm.experimental.noalias.scope.decl(metadata !3)\n\
            \x20 tail call void @panic_fn() #1\n\
            \x20 call void @helper(i32 noundef %a) #2\n\
            \x20 %sc = call noundef i8 @sbox(i8 noundef zeroext %a) #2\n\
            \x20 br i1 %c, label %t, label %f\n\
            \x20 switch i16 %a, label %def [\n    i16 2, label %bb4\n  ]\n  ret void\n  unreachable\n\
            \x20   #dbg_value(i32 %a, !4, !DIExpression(), !5)\n\
            \x20 %z = zext nneg i8 %a to i64\n  %wz = zext i64 %a to i128\n\
            \x20 %wx = sext i64 %a to i128\n  %wt = trunc i128 %w to i64\n\
            \x20 %p=getelementptr inbounds nuw i8, ptr %_0, i64 48\n\tret void\n\
            \x20 %bad = sitofp i32 %a to double";
        let mut lines: Vec<String> = base.split('\n').map(String::from).collect();
        for ty in ["i32", "i128"] {
            lines.push(format!("  %c = icmp ult {ty} %a, %b"));
            lines.push(format!("  %s = select i1 %c, {ty} %a, {ty} %b"));
            lines.push(format!("  %f = freeze {ty} %a"));
            lines.push(format!("  %p = phi {ty} [ 0, %start ], [ %x, %bb1 ]"));
            lines.push(format!("  %v = load {ty}, ptr %p, align 16"));
            lines.push(format!("  store {ty} %v, ptr %p, align 16"));
        }
        for op in "add sub mul shl lshr ashr udiv sdiv urem srem and or xor".split(' ') {
            lines.push(format!("  %x = {op} i32 %a, %b"));
            lines.push(format!("  %x = {op} i128 %a, %b"));
            lines.push(format!("  %x = {op} i128 %a, 4"));
        }
        for target in Target::ALL {
            for line in &lines {
                let got = gate(line, target);
                assert_eq!(got, matched(line, &PRODUCTIONS, target), "{line}");
                if let Ok((indented, toks)) = lex(line) {
                    let sp = line.contains(" = phi ");
                    let p = got.as_ref().map_or("binary", |(p, _)| *p);
                    let ind = indent(indented, p);
                    assert_eq!(
                        matches_printed(line, ind, &toks, sp),
                        *line == printed(ind, &toks, sp)
                    );
                }
            }
        }
    }
}
