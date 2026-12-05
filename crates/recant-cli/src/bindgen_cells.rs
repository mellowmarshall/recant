#[derive(Clone)]
pub(super) enum Cell {
    Zero,
    Word(String),
    Low(String),
    High { path: String, signed: bool },
}

impl Cell {
    pub(super) fn word(path: String) -> Self {
        Self::Word(path)
    }

    pub(super) fn pair(path: &str, signed: bool) -> [Self; 2] {
        [
            Self::Low(path.into()),
            Self::High {
                path: path.into(),
                signed,
            },
        ]
    }

    pub(super) fn load_rust(&self) -> String {
        match self {
            Self::Zero => "0u32".into(),
            Self::Word(path) => format!("s.{path}"),
            Self::Low(path) => format!("s.{path} as u32"),
            Self::High { path, .. } => format!("((s.{path} as u64) >> 32) as u32"),
        }
    }

    pub(super) fn load_c(&self) -> String {
        match self {
            Self::Zero => "0".into(),
            Self::Word(path) => format!("s->{path}"),
            Self::Low(path) => format!("(uint32_t)s->{path}"),
            Self::High { path, .. } => format!("(uint32_t)((uint64_t)s->{path} >> 32)"),
        }
    }

    pub(super) fn store_rust(&self, bank: &str, i: usize) -> String {
        match self {
            Self::Zero => String::new(),
            Self::Word(path) => format!("s.{path} = {bank}[{i}];\n"),
            Self::Low(_) => String::new(),
            Self::High { path, signed } => {
                let bits = format!(
                    "u64::from({bank}[{}]) | (u64::from({bank}[{i}]) << 32)",
                    i - 1
                );
                let value = if *signed {
                    format!("({bits}) as i64")
                } else {
                    bits
                };
                format!("s.{path} = {value};\n")
            }
        }
    }

    pub(super) fn store_c(&self, bank: &str, i: usize) -> String {
        match self {
            Self::Zero => String::new(),
            Self::Word(path) => format!("s->{path} = {bank}[{i}];\n"),
            Self::Low(_) => String::new(),
            Self::High { path, signed } => {
                let bits = format!(
                    "((uint64_t){bank}[{}] | ((uint64_t){bank}[{i}] << 32))",
                    i - 1
                );
                if *signed {
                    format!(
                        "s->{path} = {bits} > INT64_MAX ? INT64_MIN + (int64_t)({bits} & INT64_MAX) : (int64_t){bits};\n"
                    )
                } else {
                    format!("s->{path} = {bits};\n")
                }
            }
        }
    }
}
