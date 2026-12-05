use crate::specialize::Specializer;

impl Specializer<'_> {
    pub(crate) fn fresh_name(&mut self, base: &str, args: &[String]) -> String {
        let stem = format!("{base}__{}", args.join("_"));
        let mut name = stem.clone();
        let mut k = 0usize;
        while self.taken.contains(&name) {
            k += 1;
            name = format!("{stem}_{k}");
        }
        self.taken.insert(name.clone());
        name
    }
}
