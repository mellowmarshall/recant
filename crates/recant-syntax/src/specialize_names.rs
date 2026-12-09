use crate::params::Arg;
use crate::specialize::Specializer;
use std::collections::HashMap;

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

    pub(crate) fn call_args(
        &self,
        args: &[Arg],
        env: &HashMap<String, String>,
    ) -> (Vec<String>, HashMap<String, String>) {
        let mut mapped: Vec<String> = (args.iter())
            .map(|a| {
                env.get(&a.name.text)
                    .cloned()
                    .unwrap_or_else(|| a.name.text.clone())
            })
            .collect();
        let mut words = HashMap::new();
        let mut extra = Vec::new();
        for (arg, actual) in args.iter().zip(&mapped) {
            if !self.structs.payloads.contains(actual) {
                continue;
            }
            let Some(inst) = self.structs.instances.get(actual) else {
                continue;
            };
            let mut found: HashMap<&str, &String> = HashMap::new();
            for (rel, slot) in &inst.scalars {
                let via = env.get(&format!("{}.{rel}", arg.name.text));
                if let Some(word) = via.or_else(|| env.get(slot)) {
                    found.insert(slot.as_str(), word);
                }
            }
            for slot in &inst.ordered_slots {
                if let Some(word) = found.get(slot.as_str()) {
                    words.insert(slot.clone(), (*word).clone());
                    extra.push((*word).clone());
                }
            }
        }
        mapped.extend(extra);
        (mapped, words)
    }
}
