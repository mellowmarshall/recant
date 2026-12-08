use super::Rule;

impl Rule {
    pub(crate) fn fields(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::ManualUncompute => ("LINT-001", "manual-uncompute", "L6"),
            Self::AvoidableBurn => ("LINT-002", "avoidable-burn", "L2/L4"),
            Self::IdlePark => ("LINT-003", "idle-park", "L7"),
            Self::RedundantFi => ("LINT-004", "redundant-fi", "L1"),
            Self::RedundantSkip => ("LINT-005", "redundant-skip", "L1"),
            Self::IdentityCast => ("LINT-006", "identity-cast", "L1"),
            Self::ZeroUpdate => ("LINT-007", "zero-update", "L1"),
            Self::InversePair => ("LINT-008", "inverse-pair", "L1"),
            Self::UnusedConstMut => ("LINT-009", "unused-const-mut", "L11"),
            Self::RedundantRotate => ("LINT-010", "redundant-rotate", "L1"),
            Self::UnusedLocal => ("LINT-011", "unused-local", "L7"),
        }
    }
}

impl Rule {
    pub(crate) const ALL: [Self; 11] = [
        Self::ManualUncompute,
        Self::AvoidableBurn,
        Self::IdlePark,
        Self::RedundantFi,
        Self::RedundantSkip,
        Self::IdentityCast,
        Self::ZeroUpdate,
        Self::InversePair,
        Self::UnusedConstMut,
        Self::RedundantRotate,
        Self::UnusedLocal,
    ];

    pub(crate) fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|rule| {
            let (code, name, _) = rule.fields();
            text == code || text == name
        })
    }
}
