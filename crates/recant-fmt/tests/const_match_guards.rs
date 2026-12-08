#![doc = "Canonical constant match arm guard formatting."]
use recant_fmt::format_str;

const SOURCE: &str = "edition \"2027\"\nenum Option{None,Some(u32)}\nenum Op{Nop,Add{a:u32,b:u32}}\nconst FLAG:bool=true\nconst K:u32=match Option::Some(12){Option::Some(v)if v>10=>v+1,Option::Some(_)=>0,Option::None=>9}\nconst L:u32=match K{0..=255 if K%2==0=>{1},1|2 if FLAG=>2,_ if FLAG=>3,_=>4}\nconst fn op(o:Op,x:u32)->u32{match o{Op::Add{a,b}if a+b>5=>{return a},Op::Add{a,..}if(a==x)=>{return x},_ if x>9=>{return 9},_=>{return 0}}}\nconst fn nest(o:Option,k:u32)->u32{match o{Option::Some(v)if match k{2 if v>4=>true,_=>false}=>v+k,_=>0}}\nout:u32\nimpl Option{const fn big(self)->bool{match self{Self::Some(v)if v>4=>true,_=>false}}}\nfn main(){out+=K+L+op(Op::Nop,1)}\n";

#[test]
fn match_guards_format_and_idempotency() {
    let formatted = format_str(SOURCE).unwrap();
    for text in [
        "const K: u32 = match Option::Some(12) {\n  Option::Some(v) if v > 10 => v + 1,\n  Option::Some(_) => 0,\n  Option::None => 9\n}\n",
        "  0..=255 if K % 2 == 0 => {\n    1\n  },\n  1 | 2 if FLAG => 2,\n  _ if FLAG => 3,\n  _ => 4\n",
        "    Op::Add { a, b } if a + b > 5 => {\n      return a\n    },\n    Op::Add { a, .. } if (a == x) => {\n      return x\n    },\n    _ if x > 9 => {\n      return 9\n    },\n",
        "    Option::Some(v) if match k {\n      2 if v > 4 => true,\n      _ => false\n    } => v + k,\n",
        "      Self::Some(v) if v > 4 => true,\n",
    ] {
        assert!(formatted.contains(text), "{text}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(SOURCE).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
