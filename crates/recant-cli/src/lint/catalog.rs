use super::Rule;

impl Rule {
    pub(crate) const fn fields(self) -> (&'static str, &'static str, &'static str) {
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
            Self::SelfSwap => ("LINT-012", "self-swap", "L1"),
            Self::DoubleSwap => ("LINT-013", "double-swap", "L1"),
            Self::UnusedConstLet => ("LINT-014", "unused-const-let", "L11"),
            Self::EmptyElse => ("LINT-015", "empty-else", "L1"),
            Self::RedundantMatchGuard => ("LINT-016", "redundant-match-guard", "L1"),
            Self::RedundantAssert => ("LINT-017", "redundant-assert", "L1"),
            Self::DoubleNegation => ("LINT-018", "double-negation", "L1"),
            Self::ZeroShift => ("LINT-019", "zero-shift", "L1"),
            Self::EmptyWith => ("LINT-020", "empty-with", "L1"),
            Self::IdentityOp => ("LINT-021", "identity-op", "L1"),
            Self::RedundantBoolCmp => ("LINT-022", "redundant-bool-cmp", "L1"),
            Self::SelfComparison => ("LINT-023", "self-comparison", "L1"),
            Self::IdempotentOp => ("LINT-024", "idempotent-op", "L1"),
            Self::SelfCancel => ("LINT-025", "self-cancel", "L1"),
            Self::RedundantBoolLogic => ("LINT-026", "redundant-bool-logic", "L1"),
            Self::NoopConstAssign => ("LINT-027", "noop-const-assign", "L1"),
        }
    }
}

impl Rule {
    pub(crate) const ALL: [Self; 27] = [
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
        Self::SelfSwap,
        Self::DoubleSwap,
        Self::UnusedConstLet,
        Self::EmptyElse,
        Self::RedundantMatchGuard,
        Self::RedundantAssert,
        Self::DoubleNegation,
        Self::ZeroShift,
        Self::EmptyWith,
        Self::IdentityOp,
        Self::RedundantBoolCmp,
        Self::SelfComparison,
        Self::IdempotentOp,
        Self::SelfCancel,
        Self::RedundantBoolLogic,
        Self::NoopConstAssign,
    ];

    pub(crate) fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|rule| {
            let (code, name, _) = rule.fields();
            text == code || text == name
        })
    }
}

#[doc = "Every lint rule name, then every rule code, in catalog order."]
pub(crate) const RULE_VALUES: [&str; 2 * Rule::ALL.len()] = {
    let mut out = [""; 2 * Rule::ALL.len()];
    let mut i = 0;
    while i < Rule::ALL.len() {
        let (code, name, _) = Rule::ALL[i].fields();
        out[i] = name;
        out[Rule::ALL.len() + i] = code;
        i += 1;
    }
    out
};
