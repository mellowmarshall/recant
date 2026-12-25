use crate::cli_fixture::{assert_canonical_ast, assert_idempotent, has};

#[test]
fn expression_match_formatting_and_idempotency() {
    for (decls, expression, expected) in [
        ("x:u32", "x&3", "x & 3"),
        ("x:u32", "(x>>2)&3", "(x >> 2) & 3"),
        ("x:u8", "x as u32", "x as u32"),
        ("a:[u32;2]\ni:u32", "a [ i ]&1", "a[i] & 1"),
        (
            "const fn f(x:u32)->u32{return x+1}\nx:u32",
            "f ( 2 )+x",
            "f(2) + x",
        ),
    ] {
        let source = format!(
            "edition \"2027\"\n{decls}\nfn main(){{match {expression}{{0=>{{}},_=>{{}}}}}}"
        );
        let formatted = assert_canonical_ast(&source);
        assert!(
            formatted.contains(&format!("match {expected} {{")),
            "{formatted}"
        );
    }
}

#[test]
fn pattern_matching_formatting() {
    let source = r#"edition "2027"
enum S { A, B(u32), C { x:u32,y:u32 } }
s:S
states:[S;2]
out:u32
fn main(){if let S::B(v)=states[0]{out+=v}else if let S::C{x,..}=s{out+=x}else if out==0{}else{}
match states[1]{S::A|S::B(_)=>{},S::C{..}=>{}}}
"#;
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "if let S::B(v) = states[0] {\n",
            "} else if let S::C { x, .. } = s {",
            "S::A | S::B(_) => {}",
            "S::C { .. } => {}",
        ],
    );
}

#[test]
fn retag_formatting_is_canonical_and_idempotent() {
    let source = "edition \"2027\"\nenum State{Idle,Active(u32)}\ns:State\na:[State;2]\ni:u32\nimpl State{fn start(&mut self){retag self:Self::Idle->Self::Active}}\nfn main(){retag s : State :: Idle->State::Active;retag a [i]:State::Idle -> State::Active}";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "retag s: State::Idle -> State::Active",
            "retag a[i]: State::Idle -> State::Active",
            "retag self: Self::Idle -> Self::Active",
        ],
    );
}

#[test]
fn runtime_for_round_trip() {
    for range in [
        "lo..hi",
        "lo..=hi",
        "(lo..hi).rev()",
        "(lo..=hi).rev()",
        "(lo + 1)..(hi - 1)",
    ] {
        let src = format!(
            "edition \"2027\"\nlo: u32\nhi: u32\nx: u32\nfn main(){{for i in {range}{{x+=i}}}}"
        );
        let out = assert_canonical_ast(&src);
        assert!(out.contains(&format!("for i in {range} {{")), "{out}");
    }
}

#[test]
fn runtime_match_guards_format_and_idempotency() {
    let source = "edition \"2027\"\nenum Mode{Idle,Add(u32),Rect{w:u32,h:u32}}\nmode:Mode\nmodes:[Mode;2]\ntab:[u32;4]\ni:u32\nx:u32\nflag:bool\nk:u32\nout:u32\nfn main(){match mode{Mode::Add(v)if v>10=>{out+=1},// first\nMode::Rect{w,h}if(w==h)=>{out+=2},Mode::Idle|Mode::Add(_)if flag=>{},_ if tab[i]>0=>{out+=3},_=>{}}\nmatch modes[i]{Mode::Add(v)if v>k&&!flag=>{out+=v},_=>{}}\nmatch x+k{0..=15 if flag=>{out+=4},1|3 if k>0 // why\n=>{out+=5},0..8 if\nk!=0=>{},_ if flag=>{},_=>{}}}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "  match mode {\n    Mode::Add(v) if v > 10 => {\n      out += 1\n    }, // first\n",
            "    Mode::Rect { w, h } if (w == h) => {\n      out += 2\n    },\n",
            "    Mode::Idle | Mode::Add(_) if flag => {},\n    _ if tab[i] > 0 => {\n      out += 3\n    },\n    _ => {}\n",
            "  match modes[i] {\n    Mode::Add(v) if v > k && !flag => {\n      out += v\n    },\n",
            "  match x + k {\n    0..=15 if flag => {\n      out += 4\n    },\n    1 | 3 if k > 0 // why\n    => {\n      out += 5\n    },\n",
            "    0..8 if k != 0 => {},\n    _ if flag => {},\n    _ => {}\n",
        ],
    );
}

#[test]
fn casts_are_canonical_and_idempotent() {
    let source =
        "edition \"2027\";type Byte=u8;out:u32;fn main(){out^=(255 as Byte)as u32;out+=-1 as u32}";
    let formatted = assert_idempotent(source);
    has(
        &formatted,
        &["out ^= (255 as Byte) as u32", "out += -1 as u32"],
    );
}

#[test]
fn scalar_match_formatting_is_canonical_and_idempotent() {
    let source = "edition \"2027\"\nconst K=3\nx:i64\nfn main(){match x{-10 ..= -1=>{},0|K=>{},'a' .. 'z'=>{},_=>{}}}";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &["-10..=-1 =>", "0 | K =>", "'a'..'z' =>", "_ =>"],
    );
}

#[test]
fn strided_loops_formatting() {
    for modifiers in [".step_by(3)", ".step_by(3).rev()", ".rev().step_by(3)"] {
        let source = format!(
            "edition \"2027\"\nconst fn f()->u32{{let mut a:u32=0;for i in (0..11){modifiers}{{a+=i}};a}}\nconst T:[u32;4]=[i for i in (0..11){modifiers}]\nx:u32\nfn main(){{for i in (0..11){modifiers}{{x+=i}}}}"
        );
        let formatted = assert_canonical_ast(&source);
        assert!(
            formatted.contains(&format!("(0..11){modifiers}")),
            "{formatted}"
        );
    }
}
