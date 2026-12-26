use crate::cli_fixture::{assert_canonical_ast, assert_idempotent, has};

#[test]
fn const_fn_formatting() {
    let source = "edition \"2027\"\nconst fn f(n:u32,)->u32{let mut a:u32=0;for i in 0..=n{a+=i};if a==0{return 7}else if a==1{a^=1}else{a-=1};a}\nconst T:[[u32;2];2]=[[f(r+c) for c in 0..2] for r in 0..2]\nx:u32\nfn main(){x^=T[1][1]}";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const fn f(n: u32,) -> u32 {",
            "for i in 0..=n {\n    a += i",
            "[f(r + c) for c in 0..2]",
        ],
    );
}

#[test]
fn array_signatures_indexing_and_match_roundtrip() {
    let source = "edition \"2027\"\nconst fn f(a:[u32;2])->[u32;2]{let mut b=a;b[0]+=1;match b[1]{0=>{b[1]=2},_=>{b[1]^=3}};b}\nx:u32\nfn main(){x+=f([1,2])[0]}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "f(a: [u32; 2]) -> [u32; 2]",
            "b[0] += 1",
            "b[1] = 2",
            "f([1, 2])[0]",
            "match b[1] {",
        ],
    );
}

#[test]
fn patterns_format_and_round_trip() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst fn f(p:Point)->u32{let _=p;let(a,mut b):(u32,u32)=(1,2);let Point{x,y:mut py,..}=p;let(_,Point{x:n,..})=(0,p);b+=1;py+=1;a+b+x+py+n}\nconst RESULT=f(Point{x:3,y:4})\nfn main(){}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "let _ = p",
            "let (a, mut b): (u32, u32) = (1, 2)",
            "let Point { x, y: mut py, .. } = p",
            "let (_, Point { x: n, .. }) = (0, p)",
        ],
    );
}

#[test]
fn compact_source_gets_canonical_layout() {
    let source = "edition \"2027\"\nenum Option{None,Some(u32)}\nenum Op{Nop,Add{a:u32,b:u32},Both(u32,u32)}\nconst X:Option=Option::Some( 42 )\nconst OP:Op=Op::Add{a:3,b:4}\nconst N:u32=Op::add(1,2).run()+Option::some(5).unwrap_or(0)\nconst assert X!=Option::None&&OP==Op::Add{a:3,b:4}\nx:u32\nimpl Option{const fn some(v:u32)->Self{Self::Some(v)}const fn unwrap_or(self,d:u32)->u32{match self{Self::Some(v)=>v,Self::None=>d}}}\nimpl Op{const fn add(a:u32,b:u32)->Self{Self::Add{a,b}}const fn run(self)->u32{match self{Self::Nop=>{return 0},Self::Add{a,..}=>{return a},Self::Both(a,_)=>{return a}}}}\nfn main(){local o:Option=Option::Some(1){x+=N}delocal o=Option::Some(1)}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const X: Option = Option::Some(42)",
            "const OP: Op = Op::Add { a: 3, b: 4 }",
            "Op::add(1, 2).run() + Option::some(5).unwrap_or(0)",
            "const assert X != Option::None && OP == Op::Add { a: 3, b: 4 }",
            "    Self::Add { a, b }",
            "      Self::Some(v) => v,",
            "      Self::Add { a, .. } => {",
            "      Self::Both(a, _) => {",
            "  local o: Option = Option::Some(1) {",
            "  } delocal o = Option::Some(1)",
        ],
    );
}

#[test]
fn const_fn_generics_format_and_roundtrip() {
    let source = "edition \"2027\"\nconst fn iota<const N:u32>()->[u32;N]{[i for i in 0..N]}\nconst fn f<const N:u32>(a:[u32;N])->u32{a[0]}\nconst A:[u32;4]=iota::<4>()\nout:u32\nfn main(){out+=f::<4>(A)}";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const fn f<const N: u32>(a: [u32; N]) -> u32",
            "iota::<4>()",
            "f::<4>(A)",
        ],
    );
}

#[test]
fn qualified_const_fn_turbofish() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst fn f<const N:u32>()->[u32;N]{lib::iota::<N>()}\nout:u32\nfn main(){out+=lib::sum::<2>([1,2])}";
    let formatted = assert_idempotent(source);
    has(&formatted, &["lib::iota::<N>()", "lib::sum::<2>([1, 2])"]);
}

#[test]
fn composite_signatures_literals_mutation_and_projection() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst fn point(x:u32,y:u32)->Point{let mut p=Point{y:y,x:x,};p.x+=1;p.y^=2;p}\nconst fn pair(p:Point)->(u32,u32){let mut t:(u32,u32)=(p.x,p.y,);t.0=9;t.1-=1;t}\nconst P:Point=point(1,2)\nx:u32\nfn main(){x^=pair(P).1+point(2,3).x}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "point(x: u32, y: u32) -> Point",
            "pair(p: Point) -> (u32, u32)",
            "p.x += 1",
            "t.0 = 9",
            "pair(P).1",
            "point(2, 3).x",
        ],
    );
}

#[test]
fn while_control_format_and_idempotency() {
    let source = "edition \"2027\"\nconst fn f()->u32{let mut n:u32=0;while n<5{n+=1;if n==2{continue};match n{4=>{break},_=>{}}};for i in 0..2{if i==1{break};continue};n}\nout:u32\nfn main(){out+=f()}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "while n < 5 {",
            "      continue",
            "        break",
            "  for i in 0..2 {",
        ],
    );
}

#[test]
fn const_generics_format_and_round_trip() {
    let source = "edition \"2027\"\na:[u32;4]\nout:u32\nfn sum < const N:u32 >(buf:&[u32;N],dst:&mut u32){dst+=N}\nfn main(){cant sum :: < 4 >(&a,&mut out); recant sum::<4>(&a,&mut out); if out<4{out+=1}fi out<5}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "fn sum<const N: u32>(",
            "cant sum::<4>(",
            "recant sum::<4>(",
            "out < 4",
        ],
    );
}

#[test]
fn if_let_and_while_let_format_and_idempotency() {
    let source = "edition \"2027\"\nenum Step{Done,Next(u32)}\nenum Packet{Empty,Data{len:u32,tag:u32},Pair(u32,u32)}\nconst K:u32=if let Step::Next(v)=step(5){v*10}else{0}\nconst L:u32=if let Packet::Data{len,..}=Packet::Pair(1,2){len}else if let Packet::Pair(a,b)=Packet::Pair(1,2){a+b}else{0}\nconst assert if let 1..=3=K{false}else{true}\nconst fn step(n:u32)->Step{if n==0{Step::Done}else{Step::Next(n-1)}}\nconst fn sum(start:u32)->u32{let mut cur=start\nlet mut acc:u32=0\nwhile let Step::Next(next)=step(cur){acc+=next\ncur=next}\nwhile let 1|2=acc{acc+=7}\nif let Step::Done=step(acc){acc+=1}else if acc>9{acc+=2}else if let 3..=5=acc{acc+=3}\nacc}\nout:u32\nimpl Step{const fn get(self)->u32{if let Self::Next(v)=self{v}else{0}}}\nfn main(){out+=K+L+sum(4)}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const K: u32 = if let Step::Next(v) = step(5) {\n  v * 10\n} else {\n  0\n}\n",
            "const L: u32 = if let Packet::Data { len, .. } = Packet::Pair(1, 2) {\n  len\n} else if let Packet::Pair(a, b) = Packet::Pair(1, 2) {\n  a + b\n} else {\n  0\n}\n",
            "const assert if let 1..=3 = K {\n  false\n} else {\n  true\n}\n",
            "  while let Step::Next(next) = step(cur) {\n    acc += next\n    cur = next\n  }\n",
            "  while let 1 | 2 = acc {\n    acc += 7\n  }\n",
            "  if let Step::Done = step(acc) {\n    acc += 1\n  } else if acc > 9 {\n    acc += 2\n  } else if let 3..=5 = acc {\n    acc += 3\n  }\n",
            "    if let Self::Next(v) = self {\n      v\n    } else {\n      0\n    }\n",
        ],
    );
}

#[test]
fn value_iteration_formats_and_round_trips() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst XS:[u32;4]=[1,2,3,4]\nconst PTS:[Point;2]=[Point{x:1,y:2},Point{x:3,y:4}]\nconst fn f(pairs:[(u32,u32);2])->u32{let mut s:u32=0;for(a,mut b)in pairs . rev( ) . step_by( 2 ){b+=1;s+=a*b};for Point{x,..}in PTS.step_by(2).rev(){s+=x};for mut x in XS{x+=1;s+=x};for _ in[1,2].rev(){s+=1};for b in b\"ab\".rev(){s+=b};for i in(0..4).rev(){s+=i};s}\nconst T:[u32;2]=[x+y for Point{x,y}in PTS.rev()]\nconst U:[u32;2]=[v*2 for v in XS.step_by(2)]\nconst V:[(u32,u32);2]=[(b,a)for(a,b)in[(1,2),(3,4)]]\nconst RESULT=f([(1,2),(3,4)])+T[0]+U[0]+V[0].0\nfn main(){}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "  for (a, mut b) in pairs.rev().step_by(2) {\n",
            "  for Point { x, .. } in PTS.step_by(2).rev() {\n",
            "  for mut x in XS {\n",
            "  for _ in [1, 2].rev() {\n",
            "  for b in b\"ab\".rev() {\n",
            "  for i in (0..4).rev() {\n",
            "const T: [u32; 2] = [x + y for Point { x, y } in PTS.rev()]\n",
            "const U: [u32; 2] = [v * 2 for v in XS.step_by(2)]\n",
            "const V: [(u32, u32); 2] = [(b, a) for (a, b) in [(1, 2), (3, 4)]]\n",
        ],
    );
}

#[test]
fn match_guards_format_and_idempotency() {
    let source = "edition \"2027\"\nenum Option{None,Some(u32)}\nenum Op{Nop,Add{a:u32,b:u32}}\nconst FLAG:bool=true\nconst K:u32=match Option::Some(12){Option::Some(v)if v>10=>v+1,Option::Some(_)=>0,Option::None=>9}\nconst L:u32=match K{0..=255 if K%2==0=>{1},1|2 if FLAG=>2,_ if FLAG=>3,_=>4}\nconst fn op(o:Op,x:u32)->u32{match o{Op::Add{a,b}if a+b>5=>{return a},Op::Add{a,..}if(a==x)=>{return x},_ if x>9=>{return 9},_=>{return 0}}}\nconst fn nest(o:Option,k:u32)->u32{match o{Option::Some(v)if match k{2 if v>4=>true,_=>false}=>v+k,_=>0}}\nout:u32\nimpl Option{const fn big(self)->bool{match self{Self::Some(v)if v>4=>true,_=>false}}}\nfn main(){out+=K+L+op(Op::Nop,1)}\n";
    let formatted = assert_canonical_ast(source);
    has(
        &formatted,
        &[
            "const K: u32 = match Option::Some(12) {\n  Option::Some(v) if v > 10 => v + 1,\n  Option::Some(_) => 0,\n  Option::None => 9\n}\n",
            "  0..=255 if K % 2 == 0 => {\n    1\n  },\n  1 | 2 if FLAG => 2,\n  _ if FLAG => 3,\n  _ => 4\n",
            "    Op::Add { a, b } if a + b > 5 => {\n      return a\n    },\n    Op::Add { a, .. } if (a == x) => {\n      return x\n    },\n    _ if x > 9 => {\n      return 9\n    },\n",
            "    Option::Some(v) if match k {\n      2 if v > 4 => true,\n      _ => false\n    } => v + k,\n",
            "      Self::Some(v) if v > 4 => true,\n",
        ],
    );
}
