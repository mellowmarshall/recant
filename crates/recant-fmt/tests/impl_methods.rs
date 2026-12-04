#![doc = "Inherent method language tests."]

use recant_fmt::format_str;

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
        let once = format_str(&src).unwrap();
        assert_eq!(format_str(&once).unwrap(), once);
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
