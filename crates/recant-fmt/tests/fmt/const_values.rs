use crate::cli_fixture::{assert_canonical_ast, assert_idempotent, has};
use recant_fmt::format_str;
use recant_syntax::parse_checked;

#[test]
fn const_arrays_canonical_and_idempotent() {
    let source =
        "edition \"2027\"\nconst K:[u32;4]=[1,2,3,4]\nconst PAD:[u8;8]=[0;8]\nfn main(){}\n";
    let once = assert_idempotent(source);
    has(
        &once,
        &[
            "const K: [u32; 4] = [1, 2, 3, 4]",
            "const PAD: [u8; 8] = [0; 8]",
        ],
    );
}

#[test]
fn turbofish_combinator_calls_format_tightly_and_idempotently() {
    let source = "edition \"2027\"\nconst A:[u32;4]=[1,2,3,4]\nconst C0 = A . slice :: < 1 , 2 > ( )\nconst C1 = A.chunks::<2>( ) . flatten ( )\nconst C2 = A . zip ( A )\nconst C3 = A . enumerate ( )\nconst C4 = [ 1,2 ] . concat ( [ 3,4 ] ) . take::<3>()\nconst C5 = b\"ab\" . concat ( b\"cd\" ) . slice::<1,2>()\nconst C6 = A.windows::< 3 >()[ 1 ]\nconst C7 = [x+i for (i,x) in A . enumerate ( )]\nconst C8 = [a^b for (a,b) in A.zip( [4,3,2,1] )]\nconst C9 = A.slice::<1+1,A.len()-2>()\nconst fn dot<const N:u32>(a:[u32;N],b:[u32;N])->u32{let mut t=0\nfor (x,y) in a . zip ( b ){t+=x*y}\nfor (i,x) in a.enumerate(){t+=i*x}\nt}\nout:u32\nfn main(){out+=A.take::<2>().sum()+A.chunks::<2>()[1][0]}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const C0 = A.slice::<1, 2>()",
            "const C1 = A.chunks::<2>().flatten()",
            "const C2 = A.zip(A)",
            "const C3 = A.enumerate()",
            "const C4 = [1, 2].concat([3, 4]).take::<3>()",
            "const C5 = b\"ab\".concat(b\"cd\").slice::<1, 2>()",
            "const C6 = A.windows::<3>()[1]",
            "const C7 = [x + i for (i, x) in A.enumerate()]",
            "const C8 = [a ^ b for (a, b) in A.zip([4, 3, 2, 1])]",
            "const C9 = A.slice::<1 + 1, A.len() - 2>()",
            "  for (x, y) in a.zip(b) {\n    t += x * y\n  }",
            "  for (i, x) in a.enumerate() {\n    t += i * x\n  }",
            "  out += A.take::<2>().sum() + A.chunks::<2>()[1][0]",
        ],
    );
}

#[test]
fn array_patterns_and_pattern_parameters_format_and_round_trip() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst R:[[u32;2];2]=[[1,2],[3,4]]\nconst S:[u32;2]=[x+y for[x,y]in R]\nconst fn f(mut k:u32,_:u32,(a,b):(u32,u32),Point{x,y:mut z,..}:Point,[c,[mut d,_],]:[[u32;2];2])->u32{let[a0,b0,c0]=[1,2,3];let[mut p,_]=R[0];let[(e,g),(h,i)]=[(1,2),(3,4)];let[[j,l],_]=R;for[mut t,u]in R{t+=u;k+=t};p+=1;d+=1;z+=1;k+a+b+x+z+c[0]+d+p+a0+b0+c0+e+g+h+i+j+l}\nconst RESULT=f(1,2,(3,4),Point{x:5,y:6},R)\nimpl Point{const fn g(mut self,[a,b]:[u32;2])->u32{self.x+=a;self.x+b}}\nfn main(){}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const S: [u32; 2] = [x + y for [x, y] in R]",
            "const fn f(mut k: u32, _: u32, (a, b): (u32, u32), Point { x, y: mut z, .. }: Point, [c, [mut d, _],]: [[u32; 2]; 2]) -> u32 {",
            "  let [a0, b0, c0] = [1, 2, 3]",
            "  let [mut p, _] = R[0]",
            "  let [(e, g), (h, i)] = [(1, 2), (3, 4)]",
            "  let [[j, l], _] = R",
            "  for [mut t, u] in R {",
            "  const fn g(mut self, [a, b]: [u32; 2]) -> u32 {",
        ],
    );
}

#[test]
fn const_assert_format_and_idempotency() {
    let source = "edition \"2027\"\nconst assert f(N)==2,\"table\";const assert true\nconst N=2\nconst fn f(n:u32)->u32{assert n>0,\"positive\";assert true;if false{assert false};n}\nfn main(){}";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const assert f(N) == 2, \"table\"",
            "const assert true",
            "  assert n > 0, \"positive\"",
            "  assert true",
        ],
    );
}

#[test]
fn const_builtins_v9_format_tightly_and_idempotently() {
    let source = "edition \"2027\"\nstruct Holder{items:[[i8;2];2],pair:([u8;2],u32)}\nconst GRID:[[u8;2];2]=[[1,2],[3,4]]\nconst PAIR:([u8;3],u32)=([1,2,3],7)\nconst ROWS:[([u8;2],u32);2]=[([1,2],3),([4,5],6)]\nconst HELD:Holder=Holder{items:[[1,-2],[3,4]],pair:([5,6],7)}\nconst C0 = GRID [ 0 ] [ 1 ] . count_ones ( )\nconst C1 = PAIR . 0 . len ( )+PAIR . 1 . count_ones ( )\nconst C2 = ROWS [0] . 0 . len ( )\nconst C3 = HELD . items [ 0 ] . len ( )\nconst C4 = HELD.items[0] [1] . abs ( )\nconst C5 = ROWS[ 1 ].0[ 1 ] . count_ones ( )   as  u8\nconst C6 = u64 :: BYTES*8+u64 :: BYTES . count_ones ( )\nconst C7:[u8;u16 :: BYTES]=[0;2]\nconst C8 = ( 250 as u8 ) . overflowing_add ( 10 )\nconst C9 = i8 :: MIN . overflowing_neg ( ) . 0\nconst C10 = u64 :: MAX . carrying_add ( u64 :: MAX,true ) . 1\nconst C11 = ( 0 as u8 ).borrowing_sub( 1,false ).0 . count_ones ( )\nconst C12 = 7 . overflowing_sub ( 9 ).0+3 . overflowing_mul ( 5 ) . 0\nconst fn pick(a:u8,b:u8,grid:[[u8;2];2],pair:([u8;2],u32))->(u8,bool){let (low,carry)=a . overflowing_add ( b )\nlet wide=grid [ 0 ] [ 1 ] . carrying_add ( low,carry )\nlet size=pair . 0 . len ( )\nmatch size{u8 :: BYTES=>wide,u16 :: BYTES..=u64 :: BYTES=>a . overflowing_mul ( b ),_=>( low,carry )}}\nconst assert match 1{GRID [0] [1] . count_ones ( )=>true,_=>false}\nout:u32\nfn main(){out+=GRID [1] [1] . count_ones ( )+PAIR . 0 . len ( )+u32 :: BYTES}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const C0 = GRID[0][1].count_ones()",
            "const C1 = PAIR.0.len() + PAIR.1.count_ones()",
            "const C2 = ROWS[0].0.len()",
            "const C3 = HELD.items[0].len()",
            "const C4 = HELD.items[0][1].abs()",
            "const C5 = ROWS[1].0[1].count_ones() as u8",
            "const C6 = u64::BYTES * 8 + u64::BYTES.count_ones()",
            "const C7: [u8; u16::BYTES] = [0; 2]",
            "const C8 = (250 as u8).overflowing_add(10)",
            "const C9 = i8::MIN.overflowing_neg().0",
            "const C10 = u64::MAX.carrying_add(u64::MAX, true).1",
            "const C11 = (0 as u8).borrowing_sub(1, false).0.count_ones()",
            "const C12 = 7.overflowing_sub(9).0 + 3.overflowing_mul(5).0",
            "  let (low, carry) = a.overflowing_add(b)\n",
            "  let wide = grid[0][1].carrying_add(low, carry)\n",
            "  let size = pair.0.len()\n",
            "    u8::BYTES => wide,\n",
            "    u16::BYTES..=u64::BYTES => a.overflowing_mul(b),\n",
            "    _ => (low, carry)\n",
            "const assert match 1 {\n  GRID[0][1].count_ones() => true,\n",
            "  out += GRID[1][1].count_ones() + PAIR.0.len() + u32::BYTES\n",
        ],
    );
}

#[test]
fn a_literal_after_an_indexed_receiver_call_stays_on_its_line() {
    let source = "edition \"2027\"\n\nconst fn tail(grid: [[u8; 2]; 2], pair: ([u8; 2], u32)) -> [u32; 2] {\n  let cell = grid[0][1].count_ones()\n  let size = pair.0.len()\n  [cell, size]\n}\nfn main() {}\n";
    assert_eq!(format_str(source).unwrap(), source);
    parse_checked(source).unwrap();
}

#[test]
fn chained_reads_and_byte_string_tuples_format_tightly_and_idempotently() {
    let source = "edition \"2027\"\nstruct Arr{arr:[u32;2],n:u8}\nconst ROWS:[([u32;2],u8);2]=[([1,2],3),([4,5],6)]\nconst PS:[Arr;2]=[Arr{arr:[1,2],n:3},Arr{arr:[4,5],n:6}]\nconst DEEP:[([[u32;3];2],u8);1]=[([[1,2,3],[4,5,6]],7)]\nconst C0 = ROWS [ 0 ] . 0 [ 1 ]\nconst C1:u32=PS[ 0 ].arr [1]+ROWS[1] . 0[0]\nconst C2 = DEEP[0].0 [1] [ 2 ]\nconst C3:[u32;ROWS[0] . 0[1]]=[ 7;2 ]\nconst C4 = ROWS[0].0[1] . count_ones ( )\nconst C5 = ( b\"hi\",42  as u32 )\nconst C6 = ( ( b\"a\",b\"b\" ),2 )\nconst assert b\"abc\" . split_first ( )==( 'a',b\"bc\" )&&( b\"hi\",1 )!=( b\"ho\",1 )\nconst assert ( b\"hi\",1 ) . 0 . len ( )==2&&C5 . 0==b\"hi\"\nconst fn pick(i:u32)->u32{let rows=ROWS\nlet ( ( x,y ),n )=( ( b\"a\",b\"b\" ),2 )\nlet row=rows[i].0\n[1,2][0]+match rows[i] . 0[1]{2=>x.len(),_=>y.len()+n}+row[0]}\nout:u32\nfn main(){out+=ROWS[0] . 0[1]+PS[1].arr [0]+pick( 0 )}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const C0 = ROWS[0].0[1]\n",
            "const C1: u32 = PS[0].arr[1] + ROWS[1].0[0]\n",
            "const C2 = DEEP[0].0[1][2]\n",
            "const C3: [u32; ROWS[0].0[1]] = [7; 2]\n",
            "const C4 = ROWS[0].0[1].count_ones()\n",
            "const C5 = (b\"hi\", 42 as u32)\n",
            "const C6 = ((b\"a\", b\"b\"), 2)\n",
            "const assert b\"abc\".split_first() == ('a', b\"bc\") && (b\"hi\", 1) != (b\"ho\", 1)\n",
            "const assert (b\"hi\", 1).0.len() == 2 && C5.0 == b\"hi\"\n",
            "  let ((x, y), n) = ((b\"a\", b\"b\"), 2)\n",
            "  let row = rows[i].0\n  [1, 2][0] + match rows[i].0[1] {",
            "  out += ROWS[0].0[1] + PS[1].arr[0] + pick(0)\n",
        ],
    );
}

#[test]
fn a_bracket_on_the_next_line_stays_a_new_construct() {
    let source = "edition \"2027\"\n\nconst ROWS: [([u32; 2], u8); 1] = [([1, 2], 3)]\nconst fn tail() -> [u32; 1] {\n  let rows = ROWS\n  let head = rows[0].0[1]\n  [head]\n}\nconst fn first() -> u32 {\n  let rows = ROWS\n  let row = rows[0].0\n  [row[0]][0]\n}\nfn main() {}\n";
    parse_checked(source).unwrap();
    assert_eq!(format_str(source).unwrap(), source);
}

#[test]
fn chained_writes_format_tightly_and_idempotently() {
    let source = "edition \"2027\"\nstruct P{arr:[[u32;3];2]}\nstruct In{vals:[u32;2]}\nstruct Bx{inner:In}\nconst fn table(v:u32)->u32{let mut rows=[([1,2],3),([4,5],6)]\nlet mut ps=[P{arr:[[1,2,3],[4,5,6]]}]\nlet mut boxes=[Bx{inner:In{vals:[1,2]}}]\nrows[0] .0 [ 1 ]+=2\nps[ 0 ].arr [1] [ 2 ]^=3\n     boxes [0] . inner . vals[ 1 ]   =   11\nrows[1].0[0]   rotl=   v\nrows[1].0[1]<<=1\nrows[0].0[1]+ps[0].arr[1][2]+boxes[0].inner.vals[1]}\nconst fn pairs()->u32{let mut rows=[(1,2),(3,4)]\nrows [ 0 ] . 0=5\nrows[0].0}\nconst T:u32=table(1)+pairs()\nfn main(){}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "  rows[0].0 = 5\n",
            "  rows[0].0[1] += 2\n",
            "  ps[0].arr[1][2] ^= 3\n",
            "  boxes[0].inner.vals[1] = 11\n",
            "  rows[1].0[0] rotl= v\n",
            "  rows[1].0[1] <<= 1\n",
            "  rows[0].0[1] + ps[0].arr[1][2] + boxes[0].inner.vals[1]\n",
        ],
    );
}

#[test]
fn canonical_chained_writes_are_a_fixed_point() {
    let source = "edition \"2027\"\n\nconst fn f() -> u32 {\n  let mut rows = [([1, 2], 3)]\n  rows[0].0 = [4, 5]\n  rows[0].0[1] += 2\n  rows[0].0[1]\n}\nconst assert f() == 7\nfn main() {}\n";
    assert_eq!(format_str(source).unwrap(), source);
}

#[test]
fn const_exprs_format_idempotently() {
    let source = "edition \"2027\"\nconst K=4\na:[u32;K*2]\nfn f<const N:u32>(){for i in 0..N-1{}; for j in 0..(N-1){}}\n#[budget(data<=K*4)]\nfn main(){cant f::<K/2>(); cant f::<(1<<K)>(); recant f::<~0&7>()}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "[u32; K * 2]",
            "0..N - 1",
            "0..(N - 1)",
            "f::<K / 2>()",
            "f::<(1 << K)>()",
            "f::<~0 & 7>()",
            "data <= K * 4",
        ],
    );
}

#[test]
fn const_exprs_budget_unary_and_byte_length_format() {
    let source = concat!(
        "edition \"2027\"\n",
        "const N = 8\n",
        "#[budget(data <= ~0 & 7)]\n",
        "fn f1() {}\n",
        "#[budget(data <= -1 & 7)]\n",
        "fn f2() {}\n",
        "#[budget(data <= -(N - 4))]\n",
        "fn f3() {}\n",
        "#[budget(data <= (len(b\"abc\") + 1))]\n",
        "fn main() {}\n",
    );
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "#[budget(data <= ~0 & 7)]",
            "#[budget(data <= -1 & 7)]",
            "#[budget(data <= -(N - 4))]",
            "#[budget(data <= (len(b\"abc\") + 1))]",
        ],
    );
}

#[test]
fn scalar_constructor_calls_format_tightly_and_idempotently() {
    let source = "edition \"2027\"\nconst B4:[u8;4]=[0x78,0x56,0x34,0x12]\nconst C0 = u32 :: from_le_bytes ( B4 )\nconst C1 = u32::from_be_bytes( b\"ABCD\" ) . swap_bytes ( )\nconst C2:i64 = i64 ::from_le_bytes( ( -42 as i64 ) . to_le_bytes ( ) )\nconst C3 = u32::from_le_bytes( b\"expa\" ).to_be_bytes( )[ 0 ]\nconst C4:[u32;4] = [u32 :: from_le_bytes( w ) for w in b\"expand 32-byte k\" . chunks :: < 4 > ( )]\nconst C5:[u32;u32::from_le_bytes( [4,0,0,0] )] = [7;4]\nconst C6 = u16::from_be_bytes([ 1,2 ])+u16 :: MAX\nconst C7 = i8::from_le_bytes([0xFF,])\nconst assert u8 ::from_le_bytes( [ 7 ] )==7\nconst fn load<const N:u32>(b:[u8;N])->u32{u32::from_be_bytes( b )}\nout:u32\nfn main(){out^=u32::from_le_bytes( b\"expa\" )\nout+=u32 :: from_be_bytes(B4) . swap_bytes( )}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const C0 = u32::from_le_bytes(B4)",
            "const C1 = u32::from_be_bytes(b\"ABCD\").swap_bytes()",
            "const C2: i64 = i64::from_le_bytes((-42 as i64).to_le_bytes())",
            "const C3 = u32::from_le_bytes(b\"expa\").to_be_bytes()[0]",
            "const C4: [u32; 4] = [u32::from_le_bytes(w) for w in b\"expand 32-byte k\".chunks::<4>()]",
            "const C5: [u32; u32::from_le_bytes([4, 0, 0, 0])] = [7; 4]",
            "const C6 = u16::from_be_bytes([1, 2]) + u16::MAX",
            "const assert u8::from_le_bytes([7]) == 7",
            "  u32::from_be_bytes(b)",
            "  out ^= u32::from_le_bytes(b\"expa\")",
            "  out += u32::from_be_bytes(B4).swap_bytes()",
        ],
    );
}

#[test]
fn canonical_constructor_source_is_a_fixed_point() {
    let canonical = "edition \"2027\"\n\nconst MAGIC: u32 = u32::from_be_bytes(b\"\\xde\\xad\\xbe\\xef\")\nconst LOW: i16 = i16::from_le_bytes([0xFE, 0xFF])\n\nout: u32\n\nfn main() {\n  out ^= MAGIC\n}\n";
    let formatted = assert_idempotent(canonical);
    has(
        &formatted,
        &[
            "const MAGIC: u32 = u32::from_be_bytes(b\"\\xde\\xad\\xbe\\xef\")",
            "const LOW: i16 = i16::from_le_bytes([0xFE, 0xFF])",
        ],
    );
}

#[test]
fn composite_comparisons_format_canonically_and_idempotently() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nstruct One{x:u32}\nstruct Wrapper{ok:bool}\nconst x:u32=4\nconst EQ:bool=[1,2]==[1,2]\nconst T :bool = ( 1,2 )!=( 1,3 )\nconst S: bool = Point{x:1,y:2}==Point { x: 1, y: 2 }\nconst C:bool=Point{x:1,y:2}==Point{x:1,y:2}&&[1]==[1]||( 1,2 )==( 1,2 )\nconst A=[[1,2]==[1,2],( 1,2 )!=( 1,3 )]\nconst R=Wrapper{ok:[1,2]==[1,2]}\nconst U=([1,2]==[1,2],( 3,4 )==( 3,4 ))\nconst P=One{x}\nconst Q:bool=One{x,}==One{x,}\nconst W:bool=([1,2])==[1,2]\nconst H=b\"hi\" [ 0 ]\nconst fn same(a:u32)->bool{let bytes=b\"hi\"\n[a,2]==[1,2]&&bytes[0]==104}\nconst assert [1,2]==[1,2],\"same\"\nout:u32\nfn main(){out+=b\"hi\" [0]}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const EQ: bool = [1, 2] == [1, 2]\n",
            "const T: bool = (1, 2) != (1, 3)\n",
            "const S: bool = Point { x: 1, y: 2 } == Point { x: 1, y: 2 }\n",
            "const C: bool = Point { x: 1, y: 2 } == Point { x: 1, y: 2 } && [1] == [1] || (1, 2) == (1, 2)\n",
            "const A = [[1, 2] == [1, 2], (1, 2) != (1, 3)]\n",
            "const R = Wrapper { ok: [1, 2] == [1, 2] }\n",
            "const U = ([1, 2] == [1, 2], (3, 4) == (3, 4))\n",
            "const P = One { x }\n",
            "const Q: bool = One { x, } == One { x, }\n",
            "const W: bool = ([1, 2]) == [1, 2]\n",
            "const H = b\"hi\"[0]\n",
            "  let bytes = b\"hi\"\n  [a, 2] == [1, 2] && bytes[0] == 104\n",
            "const assert [1, 2] == [1, 2], \"same\"\n",
            "  out += b\"hi\"[0]\n",
        ],
    );
}

#[test]
fn a_byte_string_and_a_bracket_on_the_next_line_stay_two_statements() {
    let source = "edition \"2027\"\n\nconst fn pair() -> [u32; 2] {\n  let bytes = b\"hi\"\n  [bytes[0], 2]\n}\nconst fn one() -> [u32; 1] {\n  let bytes = b\"hi\"\n  [bytes.len()]\n}\nfn main() {}\n";
    assert_eq!(format_str(source).unwrap(), source);
}

#[test]
fn const_length_comprehensions_format_idempotently_and_preserve_ast() {
    let source = r#"edition "2027"
const fn fir<const K:u32>(window:[i32;K],taps:[i32;K])->i32{let mut acc:i32=0;for j in 0..K{acc+=window[j]*taps[K-1-j]};(acc+16384)>>$15}
const fn ch_len<const N:u32,const K:u32,const P:u32,const S:u32>(x:[i32;N],h:[i32;K])->[i32;(N-K+S-P)/S]{let frames=x.windows::<K>();[fir::<_>(frames[i],h)for i in(P..len(frames)).step_by(S)]}
const fn ch_method<const N:u32,const K:u32,const P:u32,const S:u32>(x:[i32;N],h:[i32;K])->[i32;(N-K+S-P)/S]{let frames=x.windows::<K>();[fir::<_>(frames[i],h)for i in(P..frames . len ( )).step_by(S)]}
const fn ch_inc<const N:u32,const K:u32,const P:u32,const S:u32>(x:[i32;N],h:[i32;K])->[i32;(N-K+S-P)/S]{let frames=x.windows::<K>();[fir::<_>(frames[i],h)for i in(P..=(len(frames)-1)).rev().step_by(S)]}
const fn ch_arith<const N:u32,const K:u32,const P:u32,const S:u32>(x:[i32;N],h:[i32;K])->[i32;(N-K+S-P)/S]{let frames=x.windows::<K>();[fir::<_>(frames[i],h)for i in(P..(len(x)-K+1)).step_by(S).rev()]}
const fn phase_bank<const N:u32,const P:u32,const S:u32>(bank:[i32;N])->[i32;(N-P+S-1)/S]{[bank[i]for i in(P..len(bank)).step_by(S)]}
const fn grid_method<const R:u32,const C:u32>(g:[[i32;C];R])->[[i32;C];R]{[[g[r][c]for c in 0..g[0].len()]for r in 0..g.len()]}
const X:[i32;8]=[1000,2000,3000,4000,5000,6000,7000,8000]
const H:[i32;4]=[4096,8192,8192,4096]
const G:[[i32;3];2]=[[1,2,3],[4,5,6]]
const A=ch_len::<_,4,0,2>(X,H)
const B=ch_method::<8,4,1,2>(X,H)
const C=ch_inc::<_,_,0,2>(X,H)
const D=ch_arith::<_,_,0,2>(X,H)
const P=phase_bank::<_,0,2>(H)
const M=grid_method(G)
out:i32
fn main(){out+=A[0]+B[0]+C[0]+D[0]+P[0]+M[0][0]}
"#;
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "  [fir::<_>(frames[i], h) for i in (P..len(frames)).step_by(S)]\n",
            "  [fir::<_>(frames[i], h) for i in (P..frames.len()).step_by(S)]\n",
            "  [fir::<_>(frames[i], h) for i in (P..=(len(frames) - 1)).rev().step_by(S)]\n",
            "  [fir::<_>(frames[i], h) for i in (P..(len(x) - K + 1)).step_by(S).rev()]\n",
            "  [bank[i] for i in (P..len(bank)).step_by(S)]\n",
            "  [[g[r][c] for c in 0..g[0].len()] for r in 0..g.len()]\n",
        ],
    );
}

#[test]
fn postfix_receivers_format_tightly_and_idempotently() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst A:u32=5\nconst B:u32=3\nconst C0 = ( A+B ) . count_ones ( )\nconst C1 = [ 1,2,3 ] . reverse ( ) . first ( )\nconst C2 = b\"abc\" . starts_with ( b\"a\" )\nconst C3 = 16 . ilog2 ( )\nconst C4 = Point{x:1,y:2} . norm ( )\nconst C5 = ( 1,2 ) . 0\nconst C6 = [1,2,3] [ 1 ]\nconst C7 = [[1,2],[3,4]] [1] . sum ( )\nconst C8 = (A+B).abs_diff ( B ).count_ones()   as  u8\nconst C9 = Point{x:1,y:2}.x+( 10,20 ).1\nconst C10: [u32; 2 . pow ( 2 )] = [ 9;4 ]\nconst C11 = b\"abc\" . reverse ( ) [ 0 ]\nconst C12 = -  3 . max ( 2 )\nconst fn tail(a:u32)->[u32;1]{let pair=[a,6]\n[pair[1]]}\nout:u32\nimpl Point{const fn norm(self)->u32{self.x*self.x+self.y*self.y}}\nfn main(){out+=[ 1,2,3 ] . sum ( )+16 . ilog2 ( )+( 10+6 ) . ilog2 ( )+( 1,2 ) . 1}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const C0 = (A + B).count_ones()",
            "const C1 = [1, 2, 3].reverse().first()",
            "const C2 = b\"abc\".starts_with(b\"a\")",
            "const C3 = 16.ilog2()",
            "const C4 = Point { x: 1, y: 2 }.norm()",
            "const C5 = (1, 2).0",
            "const C6 = [1, 2, 3][1]",
            "const C7 = [[1, 2], [3, 4]][1].sum()",
            "const C8 = (A + B).abs_diff(B).count_ones() as u8",
            "const C9 = Point { x: 1, y: 2 }.x + (10, 20).1",
            "const C10: [u32; 2.pow(2)] = [9; 4]",
            "const C11 = b\"abc\".reverse()[0]",
            "const C12 = -3.max(2)",
            "  let pair = [a, 6]\n  [pair[1]]\n",
            "  out += [1, 2, 3].sum() + 16.ilog2() + (10 + 6).ilog2() + (1, 2).1",
        ],
    );
}

#[test]
fn ranges_and_range_modifiers_keep_their_layout() {
    let source = "edition \"2027\"\n\nconst fn f() -> u32 {\n  let mut t = 0\n  for i in 0..10 {\n    t += i\n  }\n  for i in 0..=10 {\n    t += i\n  }\n  for v in [1, 2].rev() {\n    t += v\n  }\n  for v in [1, 2, 3, 4].step_by(2) {\n    t += v\n  }\n  t\n}\nfn main() {}\n";
    assert_eq!(format_str(source).unwrap(), source);
}

#[test]
fn const_records_canonical_and_idempotent() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst P:Point=Point{x:1,y:2}\nconst T:(u32,u32)=(1,2)\nconst A:[Point;4]=[Point{x:i,y:i+1} for i in 0..4]\nx:u32\nfn main(){x+=A[2].y+T.0}\n";
    let formatted = assert_canonical_ast(source);
    has(&formatted, &["Point { x: 1, y: 2 }", "(1, 2)"]);
}

#[test]
fn canonical_round_trip() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst fn point(x:u32,y:u32)->Point{let base=Point{x,y};let mut p=Point{x:9,..base};p.x*=6;p.x/=3;p.x%=7;p.x&=15;p.x|=8;p.x<<=2;p.x>>=1;p.x rotl=5;p.x rotr=5;Point{y,..p}}\nconst P=point(1,2)\nfn main(){}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "Point { x, y }",
            "Point { x: 9, ..base }",
            "Point { y, ..p }",
        ],
    );
    for (op, value) in [
        ("*=", 6),
        ("/=", 3),
        ("%=", 7),
        ("&=", 15),
        ("|=", 8),
        ("<<=", 2),
        (">>=", 1),
        ("rotl=", 5),
        ("rotr=", 5),
    ] {
        assert!(
            formatted.contains(&format!("p.x {op} {value}")),
            "{formatted}"
        );
    }
}

#[test]
fn branch_values_format_and_round_trip() {
    let source = "edition \"2027\"\nconst X:u32=if true{let n=1;n}else if false{2}else{3}\nconst A:[u32;2]=[if i==0{i}else{0} for i in 0..2]\nconst fn f(c:bool)->u32{let n=match c{true=>{let x=2;x},false=>3};return 1+if c{n}else{0}}\nfn main(){}";
    let formatted = assert_canonical_ast(source);
    has(&formatted, &["if ", " => ", "else {\n"]);
}
