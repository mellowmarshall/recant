use crate::cli_fixture::{assert_canonical_ast, assert_idempotent, has};
use recant_fmt::format_str;

#[test]
fn formats_borrow_qualifiers_without_changing_bitwise_and() {
    let source = "u32 x\nsecret u32 key\nu32 out
        procedure p(& u32 a, & mut u32 b, & secret u32 k, secret & u32 q)
          b^=a&7
        procedure main call p(& x,& mut out,& key,& key); uncall p(x, out, key, key)";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "p(&u32 a, &mut u32 b, &secret u32 k, secret &u32 q)",
            "b ^= a & 7",
            "call p(&x, &mut out, &key, &key)",
        ],
    );
}

#[test]
fn composite_locals_canonical_and_idempotent() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nout:u32\nfn main(){with{let p:Point=Point{y:2,x:1};let t:(u32,u64)=(p.x,3);let a:[u32;2]=[t.0;2]}do{out+=a[0]};local p:Point=Point{x:1,y:2}{p.x+=1}delocal p=Point{x:2,y:2}}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &["Point { y: 2, x: 1 }", "delocal p = Point { x: 2, y: 2 }"],
    );
}

#[test]
fn modern_formatting_is_idempotent_and_preserves_comments_and_meaning() {
    let source = r#"//! Preserve module docs.
edition "2027"; const N=2
a:[u32;N]
x:u32
y:u32
fn add(n:&u32,v:&mut u32){v+=n}
fn main(){for i in 0..N{cant add(&y,&mut x);recant add(&y,&mut x)}
if x==0{ // a comment in the block
skip
}else if x==1{}else{a[0]+=1
};}
"#;
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "a: [u32; N]",
            "fn add(n: &u32, v: &mut u32) {",
            "for i in 0..N {\n    cant add(&y, &mut x);\n",
            "} else if x == 1 {} else {",
            "// a comment in the block",
        ],
    );
}

#[test]
fn formats_and_reparses_pebbled_and_extended_expressions() {
    let src = "a b o\nprocedure main\nwith if a then a-=1 fi do o^=(a%$b)<<b+1 end";
    let fmt = assert_idempotent(src);
    assert!(fmt.contains("(a %$ b) << b + 1"), "{fmt}");
    assert_eq!(
        recant_syntax::parse(src).unwrap().unspanned(),
        recant_syntax::parse(&fmt).unwrap().unspanned(),
    );
}

#[test]
fn formats_enum_patterns_and_quoted_bytes_without_changing_value() {
    let src = r#"
enum Mode {
 Idle, Value(u64),
}
enum Mode state
u64 x
const LABEL=b"two  words\""
procedure main
match state{Mode::Idle=>{x+=' '},Mode::Value(value)=>{x+=value;value^=LABEL[0]},}
"#;
    let formatted = assert_canonical_ast(src);
    has(
        &formatted,
        &["Mode::Value(value) => {\n", r#"b"two  words\"""#],
    );
}

#[test]
fn impl_methods_format_is_idempotent() {
    for receiver in [
        "&self",
        "&mut self",
        "self",
        "secret &self",
        "secret &mut self",
        "secret self",
        "&secret self",
        "&mut secret self",
    ] {
        let src = format!(
            "edition \"2027\"\nstruct P{{x:u32}}\nimpl P{{fn bump<const K:u32>({receiver},x:&mut u32){{cant self.bump::<K * 2>(&mut x);recant P::bump::<K>(&self,&mut x)}}}}\n"
        );
        let once = assert_idempotent(&src);
        assert!(
            once.contains(&format!("  fn bump<const K: u32>({receiver}, x: &mut u32)")),
            "{once}"
        );
        assert!(
            once.contains("    cant self.bump::<K * 2>(&mut x)"),
            "{once}"
        );
    }
}

#[test]
fn local_arrays_are_canonical_and_idempotent() {
    let source = "edition \"2027\"\nfn main(){local secret buf:[u32;4]{buf[0]^=1;buf[0]^=1}delocal buf;with{let scratch:secret [u64;2];scratch[0]^=1}do{x^=len(scratch)}}\n";
    let once = assert_idempotent(source);
    has(
        &once,
        &[
            "local secret buf: [u32; 4] {",
            "let scratch: secret [u64; 2]",
            "} delocal buf",
        ],
    );
}

#[test]
fn local_records_and_indexed_calls_format_idempotently() {
    let source = "edition \"2027\"\nstruct Point{x:u32}\nfn main(){local tmp:Point{cant tmp.step()}delocal tmp;with{let tmp:Point}do{cant tmp.step()};cant pts[i].step::<2 * 2>();recant mesh.pts[i].step();cant f(&mut pts[i])}\n";
    let once = assert_idempotent(source);
    has(
        &once,
        &[
            "local tmp: Point {",
            "} delocal tmp",
            "let tmp: Point",
            "cant pts[i].step::<2 * 2>()",
            "recant mesh.pts[i].step()",
            "cant f(&mut pts[i])",
        ],
    );
}

#[test]
fn multi_dim_canonical_and_idempotent() {
    let source = "edition \"2027\"\nconst M:[[u32;2];2]=[[1,2];2]\nmat:[[u32;2];2]\nfn main(){mat[0][1]+=M[1][0]}\n";
    let once = assert_idempotent(source);
    has(
        &once,
        &[
            "const M: [[u32; 2]; 2] = [[1, 2]; 2]",
            "mat[0][1] += M[1][0]",
        ],
    );
}

#[test]
fn proc_call_holes_format_idempotently_and_preserve_ast() {
    let source = concat!(
        "edition \"2027\"\n",
        "a: [[i32; 3]; 2]\n",
        "b: [[i32; 4]; 3]\n",
        "out: [[i32; 4]; 2]\n",
        "bins: [u32; 8]\n",
        "fn mul<const R: u32, const K: u32, const C: u32>(x: &[[i32; K]; R], y: &[[i32; C]; K], z: &mut [[i32; C]; R]) {\n",
        "  for r in 0..R { for c in 0..C { for k in 0..K { z[r][c] += x[r][k] * y[k][c] } } }\n",
        "}\n",
        "fn mix<const N: u32, const Q: u32, const ROOT: u32>(arr: &mut [u32; N]) {\n",
        "  arr[0] ^= Q ^ ROOT\n",
        "}\n",
        "fn main() {\n",
        "  cant mul :: < _ , 3 , _ >( &a , &b , &mut out )\n",
        "  recant mul :: < 2 , _ , 4 >( &a , &b , &mut out )\n",
        "  cant mix :: < _ , 3329 , 749 >( &mut bins )\n",
        "  recant mix :: < _ , 3329 , 749 >( &mut bins )\n",
        "}\n",
    );
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "cant mul::<_, 3, _>(&a, &b, &mut out)",
            "recant mul::<2, _, 4>(&a, &b, &mut out)",
            "cant mix::<_, 3329, 749>(&mut bins)",
            "recant mix::<_, 3329, 749>(&mut bins)",
        ],
    );
}

#[test]
fn self_and_alias_forms_round_trip() {
    for owner in ["Point", "<const N: u32> Ring<N>", "Ring<4>"] {
        let src = format!(
            r#"edition "2027"
struct Point{{x:u32}}
struct Ring<const N:u32>{{x:u32}}
enum State{{Idle,Pair{{a:u32,b:u32}}}}
type PointAlias=Point
impl {owner}{{
const SIZE=1
fn f<const K:u32>(&mut self,other:&Self,items:&[Self;K],secret key:&Self){{
local tmp:Self{{tmp<=>self;tmp<=>self}}delocal tmp
with{{let tmp:Self;}}do{{}}
cant Self::g(&mut self);recant Self::g(&mut self)
cant Self::g::<K>(&mut self);recant Self::g::<K>(&mut self)
cant PointAlias::g(&mut self);recant PointAlias::g(&mut self)
cant modu::Alias::g::<K>(&mut self);recant modu::Alias::g::<K>(&mut self)
}}
}}
impl State{{fn f(&mut self){{match self{{Self::Idle=>{{}},Self::Pair{{a,b}}=>{{a<=>b}}}};assert self.tag==Self::Idle}}}}
"#
        );
        let once = assert_idempotent(&src);
        has(
            &once,
            &[
                "  const SIZE = 1",
                "other: &Self",
                "items: &[Self; K]",
                "local tmp: Self",
                "tmp <=> self",
                "let tmp: Self",
                "Self::g::<K>",
                "recant PointAlias::g",
                "modu::Alias::g::<K>",
                "Self::Pair",
                "a <=> b",
            ],
        );
    }
}

#[test]
fn generic_impl_swaps_and_const_methods_format_canonically() {
    let generic = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nstruct Ring<const N:u32>{buf:[u32;N],head:u32}\nconst M:u32=Point::new(3,4).shifted(1).norm2()\nr:Ring<4>\nx:u32\nimpl Point{\nconst DIMS=2\nconst fn new(x:u32,y:u32)->Self{Self{x:x,y:y}}\nconst fn norm2(self)->u32{self.x*self.x+self.y*self.y}\nconst fn shifted(mut self,dx:u32)->Self{self.x+=dx\nself}\n}\nimpl<const N:u32>Ring<N>{\nconst CAPACITY=N\nfn reverse_ends(&mut self){self.buf[0]<=>self.buf[Self::CAPACITY-1]\nfor i in 0..len(self.buf){self.buf[i]+=1}}\nfn repeat<const K:u32>(&mut self){for j in 0..K{cant self.reverse_ends()}}\n}\nfn main(){x+=M+Point::DIMS+Ring::<4>::CAPACITY\ncant Ring::<4>::repeat::<2>(&mut r)}\n";
    let formatted = assert_canonical_ast(generic);
    has(
        &formatted,
        &[
            "struct Ring<const N: u32>",
            "impl<const N: u32> Ring<N>",
            "Ring<4>",
            "Ring::<4>::repeat::<2>",
            "  const DIMS = 2",
            "Self::CAPACITY",
            "Ring::<4>::CAPACITY",
            "len(self.buf)",
            "  const fn shifted(mut self, dx: u32) -> Self {\n    self.x += dx",
            "Point::new(3, 4).shifted(1).norm2()",
        ],
    );
    let arrays = "edition \"2027\"\nconst N=2\nstruct Point{x:u32,y:u32}\npts:[Point;N]\npt:Point\nindex:u32\nfn main(){pts[index].x+=5\npt<=>pts[index]\npts[1]<=>pts[1]}\n";
    let formatted = assert_canonical_ast(arrays);
    has(
        &formatted,
        &[
            "[Point; N]",
            "pts[index].x += 5",
            "pt <=> pts[index]",
            "pts[1] <=> pts[1]",
        ],
    );
}

#[test]
fn tuples_format_canonically_and_idempotently() {
    let source = "edition \"2027\"\np:((u32,u32),u64)\nfn main(){p . 0 . 1+=2}\n";
    let formatted = assert_idempotent(source);
    has(&formatted, &["p: ((u32, u32), u64)", "p.0.1 += 2"]);
    let showcase = include_str!("../../../../spec/lang/ed2027/tuples.rc");
    assert_eq!(assert_canonical_ast(showcase), showcase);
}

#[test]
fn aliases_and_qualified_paths_format_idempotently() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\ntype Word=u32\ntype Block=[Word;lib::N]\nx:lib::Word\nfn main(){cant lib::step(&mut x)}";
    let formatted = assert_idempotent(source);
    has(
        &formatted,
        &[
            "type Block = [Word; lib::N]",
            "import \"lib.rc\" as lib",
            "cant lib::step(&mut x)",
        ],
    );
    let legacy = "type as\nprocedure main\n  type += as\n";
    assert_eq!(format_str(legacy).unwrap(), legacy);
}
