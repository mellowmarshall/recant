#![doc = "Const generic source formatting."]

use recant_fmt::format_str;
use recant_syntax::parse_checked;

#[test]
fn const_generics_format_and_round_trip() {
    let source = "edition \"2027\"\na:[u32;4]\nout:u32\nfn sum < const N:u32 >(buf:&[u32;N],dst:&mut u32){dst+=N}\nfn main(){cant sum :: < 4 >(&a,&mut out); recant sum::<4>(&a,&mut out); if out<4{out+=1}fi out<5}\n";
    let formatted = format_str(source).unwrap();
    assert!(formatted.contains("fn sum<const N: u32>("), "{formatted}");
    assert!(formatted.contains("cant sum::<4>("), "{formatted}");
    assert!(formatted.contains("recant sum::<4>("), "{formatted}");
    assert!(formatted.contains("out < 4"), "{formatted}");
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        parse_checked(source).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}
