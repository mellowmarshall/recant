//! The fix hint of every code of [`crate::diag::CODES`]: one line that says
//! what to change so the diagnostic goes away. The match is exhaustive, so a
//! new code does not compile without its hint; the JSON rendering
//! ([`crate::render::json`]) and spec/lang/DIAGNOSTICS.md carry it.

use crate::diag::Code;

impl Code {
    /// What to change so the diagnostic goes away, in one line.
    pub const fn hint(self) -> &'static str {
        match self {
            Code::BadCharacter => {
                "remove the character, or write it inside a `//` comment; names are letters, digits and `_`"
            }
            Code::BadLiteral => {
                "write the number below 2^64 (decimal or 0x hex), and put a space or an operator after it"
            }
            Code::Syntax => {
                "write one of the expected tokens here; an `if` ends with `fi` (or `fi COND`), a `from` loop with `until COND`"
            }
            Code::TooDeep => {
                "split the expression or the nesting into a `local` word or a helper procedure"
            }
            Code::Duplicate => "rename one of the two declarations, or remove one",
            Code::NoMain => "add `procedure main`: the entry point every program runs",
            Code::Undeclared => {
                "declare the variable on the program's first line, or fix the spelling of its name"
            }
            Code::SelfUpdate => {
                "use a `local` copy of the variable in the expression, or swap its value into another word first"
            }
            Code::SelfSwap => "remove the swap: `x <=> x` changes nothing and is refused",
            Code::UnknownProcedure => {
                "define the procedure, or fix the spelling of its name in the `call` or `uncall`"
            }
            Code::Shadow => "give the `local`, `for` or parameter name a new name in its scope",
            Code::UnmatchedDelocal => {
                "name the same word in `delocal` as in its `local`, with the expression that uncomputes it"
            }
            Code::IndexWrite => {
                "copy the index into a `local` word and change the copy; the loop alone writes its index"
            }
            Code::ForBounds => "swap the bounds: `for i = lo to hi` needs `lo <= hi`",
            Code::WrongArity => {
                "pass one argument per parameter of the procedure; `main` takes no parameters"
            }
            Code::AliasedArgument => {
                "pass distinct words and disjoint slices; to use a global the callee reads, pass it as a parameter instead"
            }
            Code::ParamRecursion => {
                "declare the array parameter a slice (`array a[]`, `a: &mut [u32]`), pass a record's array field as a slice, or remove the recursive call"
            }
            Code::ArraySize => {
                "give the array a length of 1 or more, keep the total below 2^32 words, pass an array of the parameter's length, or declare the parameter a slice"
            }
            Code::RawMemoryMix => "read and write the data memory through the declared arrays only",
            Code::ArrayKind => {
                "index an array as `a[e]` and pass it whole where an array parameter is expected"
            }
            Code::InvalidConst => {
                "use a `const` word where a constant is required, and a variable where a word is written"
            }
            Code::UnknownStruct => "define `struct T { ... }` before its use, or fix the type name",
            Code::UnknownField => {
                "use a field the struct type defines, or add the field to the type"
            }
            Code::StructKind => {
                "access a struct's words as `s.f`, and pass a struct of the parameter's type"
            }
            Code::ContractScope => {
                "name only the procedure's parameters, or declared words in a procedure with no parameters"
            }
            Code::ContractEffect => {
                "write a pure condition: `x == e` in place of `x = e`, and no update or swap"
            }
            Code::MisplacedOld => "use `old(x)` only in an `ensures` clause, and not of a `const`",
            Code::MemoryRead => {
                "move the memory word into a zero `local` with `x ^= m[e]` or `x <=> a[e]`, then read the local"
            }
            Code::Import => {
                "use a relative path to a readable `.rc` file with no import cycle (at most 256 modules), and parse via a file path"
            }
            Code::IfConditionWrite => {
                "write an explicit `fi COND` exit assertion, leave the entry condition's operands unchanged, or place the branch in a `with ... do ... end` setup that can uncompute its branch token"
            }
            Code::TypeMismatch => {
                "match scalar and array element types, use `<$`/`>>$` for signed types (`i8`/`i16`/`i32`/`i64`) and `<`/`>>` for unsigned types (`u8`/`u16`/`u32`/`u64`), and keep literals and shifts within the type's width"
            }
            Code::WithUncompute => {
                "keep the setup to reversible computation (no `burn`, `park`, `wake` or I/O horizon), and have the body write only words the setup neither reads nor writes: copy a `let` temporary out with `out ^= t` instead of changing it"
            }
            Code::EnumDefinition => "declare at least one variant with a unique name",
            Code::MatchPattern => {
                "match an enum variable and cover each variant once or finish with a wildcard"
            }
            Code::SecretControl => {
                "compute both outcomes and select with a mask (`r ^= (a ^ b) & mask`), or `declassify(...)` a value that may be public"
            }
            Code::SecretAddress => {
                "index with a public word (a `for` index), or touch every element and select with a mask"
            }
            Code::SecretOperation => {
                "uncompute the secret instead of burning it, and rotate or shift by a constant or public amount"
            }
            Code::SecretFlow => {
                "declare the target `secret`, give the parameter the argument's secrecy, or release the value with `declassify(...)`"
            }
            Code::ParkedAccess => "`wake` (or `wakez`) the variable before the statement uses it",
            Code::WakeLive => "remove the `wake`, or `park` the variable before it",
            Code::WakeMode => {
                "use `wakez` for a word parked with `parkz`, and `wake` for one parked with `park`"
            }
            Code::ParkParked => "remove the second `park`, or `wake` the variable between the two",
            Code::JoinFlags => "park and wake the same variables in both arms of the `if`",
            Code::LoopFlags => "make the loop body leave each variable's park flag as it found it",
            Code::CallFlags => {
                "park or wake the variables before the call so their flags match the procedure's start"
            }
            Code::BorrowMutation => {
                "keep shared borrows read-only and match each argument's borrow mode to its parameter"
            }
            Code::BorrowConflict => {
                "use disjoint places for exclusive borrows, or use shared borrows for overlapping reads"
            }
            Code::EndParked => "`wake` every parked variable before `main` ends",
            Code::StatementEvents => {
                "a note: to lower the cost, rewrite the statements with the most events first"
            }
            Code::Unbounded => {
                "bound the loop with `for i = lo to hi` or an exit the cost inference proves, or remove the cycle of calls"
            }
            Code::OverBudget => {
                "lower the events of the statement named here, or raise the budget (config/energy.budgets or the `#[budget(...)]`)"
            }
            Code::ThermodynamicLoss => {
                "remove the `burn`s and the costly control named here (uncompute the word with `local ... delocal` or `uncall`), or run the procedure on CMOS; a Tier B procedure never pays"
            }
            Code::TooMany => "fix the first diagnostics and check again",
            Code::UnknownEdition => {
                "use an edition listed by `recant editions`, or omit the declaration to use the default"
            }
            Code::PrivateItem => {
                "mark the item `pub` in its defining module, or remove the cross-module reference"
            }
            Code::UndeclaredCapability => {
                "add the missing capability to the procedure's `needs [...]` clause, or remove the operation or call that requires it"
            }
            Code::UndeclaredTrap => {
                "add the missing trap domain to the procedure's `fails [...]` clause, or remove the operation or call that can trigger it"
            }
            Code::UnknownEffect => {
                "use valid `needs` capabilities (`Burn`, `Horizon`, `Memory`, `Park`) and `fails` trap domains (`Bounds`, `DivZero`, `Assert`, `Horizon`, `Frame`) without duplicates"
            }
            Code::GenericArity => {
                "pass explicit matching type and const arguments in `<...>` or `::<...>` so every generic parameter resolves uniquely"
            }
            Code::GenericRecursion => {
                "break cyclic generic type definitions and polymorphic recursion so monomorphization stays within the static bound"
            }
            Code::GenericBound => {
                "implement the required trait for the concrete type argument with `impl Trait for Type`, or relax the bound"
            }
            Code::UnknownTrait => {
                "declare `trait Name { ... }` in scope (or mark it `pub trait` in its module) and spell the trait and item names accurately"
            }
            Code::MissingTraitItem => {
                "implement every required method and associated constant of the trait, and remove items not declared by the trait"
            }
            Code::TraitMismatch => {
                "match the trait item's parameter count, borrow modes, secrecy, types, return type, and `needs`/`fails` effects"
            }
            Code::SpatialEditionRequired => "declare edition \"2028\" at the start of the module",
            Code::UnknownRegion => "declare both endpoint regions and check their spelling",
            Code::InvalidChannelSpec => {
                "choose distinct regions, a supported architecture and link, and a positive capacity that fits in memory"
            }
            Code::ChannelEndpointAliasing => {
                "send from one procedure in the source region and receive or commit from one procedure in the destination"
            }
            Code::CrossRegionAccess => {
                "move the operation into the owning region and transfer data through a channel"
            }
            Code::ChannelOwnershipViolation => {
                "transfer a live, public, exclusively owned place outside a with setup and receive into zero"
            }
            Code::ChannelImbalance => {
                "order sends before receives and drain every channel without exceeding its capacity"
            }
            Code::ChannelHorizonRequired => {
                "declare needs(Horizon) on the procedure that commits the channel"
            }
            Code::DuplicateTraitImpl => {
                "keep at most one `impl Trait for Type` for each concrete type and remove overlapping generic trait implementations"
            }
        }
    }
}
