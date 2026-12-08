#![doc = "Edition 2027 constant array and byte-string combinators: canonical layout."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

const MESSY: &str = "edition \"2027\"\nconst A:[u32;4]=[1,2,3,4]\nconst C0 = A . slice :: < 1 , 2 > ( )\nconst C1 = A.chunks::<2>( ) . flatten ( )\nconst C2 = A . zip ( A )\nconst C3 = A . enumerate ( )\nconst C4 = [ 1,2 ] . concat ( [ 3,4 ] ) . take::<3>()\nconst C5 = b\"ab\" . concat ( b\"cd\" ) . slice::<1,2>()\nconst C6 = A.windows::< 3 >()[ 1 ]\nconst C7 = [x+i for (i,x) in A . enumerate ( )]\nconst C8 = [a^b for (a,b) in A.zip( [4,3,2,1] )]\nconst C9 = A.slice::<1+1,A.len()-2>()\nconst fn dot<const N:u32>(a:[u32;N],b:[u32;N])->u32{let mut t=0\nfor (x,y) in a . zip ( b ){t+=x*y}\nfor (i,x) in a.enumerate(){t+=i*x}\nt}\nout:u32\nfn main(){out+=A.take::<2>().sum()+A.chunks::<2>()[1][0]}\n";

#[test]
fn turbofish_combinator_calls_format_tightly_and_idempotently() {
    let formatted = format_str(MESSY).unwrap();
    for line in [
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
    ] {
        assert!(formatted.contains(line), "{line}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        parse_checked(MESSY).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}
