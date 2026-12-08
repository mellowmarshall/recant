#![doc = "Const array value iteration source checks."]
use recant_fmt::format_str;

#[test]
fn value_iteration_formats_and_round_trips() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst XS:[u32;4]=[1,2,3,4]\nconst PTS:[Point;2]=[Point{x:1,y:2},Point{x:3,y:4}]\nconst fn f(pairs:[(u32,u32);2])->u32{let mut s:u32=0;for(a,mut b)in pairs . rev( ) . step_by( 2 ){b+=1;s+=a*b};for Point{x,..}in PTS.step_by(2).rev(){s+=x};for mut x in XS{x+=1;s+=x};for _ in[1,2].rev(){s+=1};for b in b\"ab\".rev(){s+=b};for i in(0..4).rev(){s+=i};s}\nconst T:[u32;2]=[x+y for Point{x,y}in PTS.rev()]\nconst U:[u32;2]=[v*2 for v in XS.step_by(2)]\nconst V:[(u32,u32);2]=[(b,a)for(a,b)in[(1,2),(3,4)]]\nconst RESULT=f([(1,2),(3,4)])+T[0]+U[0]+V[0].0\nfn main(){}\n";
    let formatted = format_str(source).unwrap();
    for expected in [
        "  for (a, mut b) in pairs.rev().step_by(2) {\n",
        "  for Point { x, .. } in PTS.step_by(2).rev() {\n",
        "  for mut x in XS {\n",
        "  for _ in [1, 2].rev() {\n",
        "  for b in b\"ab\".rev() {\n",
        "  for i in (0..4).rev() {\n",
        "const T: [u32; 2] = [x + y for Point { x, y } in PTS.rev()]\n",
        "const U: [u32; 2] = [v * 2 for v in XS.step_by(2)]\n",
        "const V: [(u32, u32); 2] = [(b, a) for (a, b) in [(1, 2), (3, 4)]]\n",
    ] {
        assert!(formatted.contains(expected), "{expected}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
