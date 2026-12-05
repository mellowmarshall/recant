#![doc = "Self type and associated item coverage."]
use recant_fmt::format_str;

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
        let once = format_str(&src).unwrap();
        assert_eq!(format_str(&once).unwrap(), once);
        for form in [
            "other: &Self",
            "items: &[Self; K]",
            "local tmp: Self",
            "let tmp: Self",
            "Self::g::<K>",
            "recant PointAlias::g",
            "modu::Alias::g::<K>",
            "Self::Pair",
        ] {
            assert!(once.contains(form), "{form}: {once}");
        }
    }
}
