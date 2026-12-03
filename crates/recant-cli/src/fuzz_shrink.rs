pub(super) fn shrink(mut input: Vec<u32>, fails: impl Fn(&[u32]) -> bool) -> Vec<u32> {
    loop {
        let mut changed = false;
        for i in 0..input.len() {
            let original = input[i];
            if original == 0 {
                continue;
            }
            for candidate in [0, 1] {
                if candidate >= input[i] {
                    continue;
                }
                let prior = input[i];
                input[i] = candidate;
                if !fails(&input) {
                    input[i] = prior;
                }
            }
            let mut high = input[i];
            let mut low = 1;
            while low + 1 < high {
                let candidate = low + (high - low) / 2;
                let prior = input[i];
                input[i] = candidate;
                if fails(&input) {
                    high = candidate;
                } else {
                    input[i] = prior;
                    low = candidate;
                }
            }
            changed |= input[i] < original;
        }
        if !changed {
            return input;
        }
    }
}
