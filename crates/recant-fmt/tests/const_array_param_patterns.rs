#![doc = "Const array patterns and pattern parameters source checks."]
use recant_fmt::format_str;

#[test]
fn array_patterns_and_pattern_parameters_format_and_round_trip() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst R:[[u32;2];2]=[[1,2],[3,4]]\nconst S:[u32;2]=[x+y for[x,y]in R]\nconst fn f(mut k:u32,_:u32,(a,b):(u32,u32),Point{x,y:mut z,..}:Point,[c,[mut d,_],]:[[u32;2];2])->u32{let[a0,b0,c0]=[1,2,3];let[mut p,_]=R[0];let[(e,g),(h,i)]=[(1,2),(3,4)];let[[j,l],_]=R;for[mut t,u]in R{t+=u;k+=t};p+=1;d+=1;z+=1;k+a+b+x+z+c[0]+d+p+a0+b0+c0+e+g+h+i+j+l}\nconst RESULT=f(1,2,(3,4),Point{x:5,y:6},R)\nimpl Point{const fn g(mut self,[a,b]:[u32;2])->u32{self.x+=a;self.x+b}}\nfn main(){}\n";
    let formatted = format_str(source).unwrap();
    for expected in [
        "const S: [u32; 2] = [x + y for [x, y] in R]",
        "const fn f(mut k: u32, _: u32, (a, b): (u32, u32), Point { x, y: mut z, .. }: Point, [c, [mut d, _],]: [[u32; 2]; 2]) -> u32 {",
        "  let [a0, b0, c0] = [1, 2, 3]",
        "  let [mut p, _] = R[0]",
        "  let [(e, g), (h, i)] = [(1, 2), (3, 4)]",
        "  let [[j, l], _] = R",
        "  for [mut t, u] in R {",
        "  const fn g(mut self, [a, b]: [u32; 2]) -> u32 {",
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
