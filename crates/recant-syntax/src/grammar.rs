// GENERATED from spec/lang/grammar.ebnf by crates/recant-syntax (recant-grammar); do not edit
//! The Recant grammar as data, generated from `spec/lang/grammar.ebnf`: one [`Rule`]
//! per production with its body, the terminals of the syntactic productions
//! ([`TERMINALS`]) and a constant naming each of them.

use crate::engine::{Node, Special};

/// A production of the grammar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// `program`
    Program,
    /// `module header`
    ModuleHeader,
    /// `edition declaration`
    EditionDeclaration,
    /// `import declaration`
    ImportDeclaration,
    /// `qualified name`
    QualifiedName,
    /// `declaration`
    Declaration,
    /// `const declaration`
    ConstDeclaration,
    /// `const word`
    ConstWord,
    /// `const xor`
    ConstXor,
    /// `const and`
    ConstAnd,
    /// `const sum`
    ConstSum,
    /// `const product`
    ConstProduct,
    /// `const cast`
    ConstCast,
    /// `const unary`
    ConstUnary,
    /// `const atom`
    ConstAtom,
    /// `enum definition`
    EnumDefinition,
    /// `enum variant`
    EnumVariant,
    /// `tuple variant`
    TupleVariant,
    /// `record variant`
    RecordVariant,
    /// `variant field`
    VariantField,
    /// `enum declaration`
    EnumDeclaration,
    /// `struct definition`
    StructDefinition,
    /// `field list`
    FieldList,
    /// `field declaration`
    FieldDeclaration,
    /// `struct declaration`
    StructDeclaration,
    /// `array declaration`
    ArrayDeclaration,
    /// `variable declaration`
    VariableDeclaration,
    /// `secret qualifier`
    SecretQualifier,
    /// `scalar type`
    ScalarType,
    /// `type bool`
    TypeBool,
    /// `type i8`
    TypeI8,
    /// `type u8`
    TypeU8,
    /// `type i16`
    TypeI16,
    /// `type u16`
    TypeU16,
    /// `type i32`
    TypeI32,
    /// `type u32`
    TypeU32,
    /// `type i64`
    TypeI64,
    /// `type u64`
    TypeU64,
    /// `type q16`
    TypeQ16,
    /// `type q32`
    TypeQ32,
    /// `left brace`
    LeftBrace,
    /// `right brace`
    RightBrace,
    /// `dot`
    Dot,
    /// `procedure`
    Procedure,
    /// `attribute`
    Attribute,
    /// `attribute args`
    AttributeArgs,
    /// `budget limit`
    BudgetLimit,
    /// `hash`
    Hash,
    /// `parameter list`
    ParameterList,
    /// `parameter`
    Parameter,
    /// `parameter declaration`
    ParameterDeclaration,
    /// `slice declaration`
    SliceDeclaration,
    /// `mutable qualifier`
    MutableQualifier,
    /// `comma`
    Comma,
    /// `contract clause`
    ContractClause,
    /// `requires clause`
    RequiresClause,
    /// `ensures clause`
    EnsuresClause,
    /// `contract condition`
    ContractCondition,
    /// `contract assignment`
    ContractAssignment,
    /// `statements`
    Statements,
    /// `semicolon`
    Semicolon,
    /// `statement`
    Statement,
    /// `skip statement`
    SkipStatement,
    /// `record field read`
    RecordFieldRead,
    /// `place`
    Place,
    /// `update`
    Update,
    /// `update operator`
    UpdateOperator,
    /// `add assign`
    AddAssign,
    /// `subtract assign`
    SubtractAssign,
    /// `xor assign`
    XorAssign,
    /// `rotate left assign`
    RotateLeftAssign,
    /// `rotate right assign`
    RotateRightAssign,
    /// `swap`
    Swap,
    /// `swap operator`
    SwapOperator,
    /// `memory exchange`
    MemoryExchange,
    /// `memory xor`
    MemoryXor,
    /// `memory word`
    MemoryWord,
    /// `memory`
    Memory,
    /// `left bracket`
    LeftBracket,
    /// `right bracket`
    RightBracket,
    /// `array exchange`
    ArrayExchange,
    /// `indexed swap`
    IndexedSwap,
    /// `array xor`
    ArrayXor,
    /// `array update`
    ArrayUpdate,
    /// `array element`
    ArrayElement,
    /// `park statement`
    ParkStatement,
    /// `park operator`
    ParkOperator,
    /// `park`
    Park,
    /// `park zero`
    ParkZero,
    /// `wake statement`
    WakeStatement,
    /// `wake operator`
    WakeOperator,
    /// `wake`
    Wake,
    /// `wake zero`
    WakeZero,
    /// `burn statement`
    BurnStatement,
    /// `in exch statement`
    InExchStatement,
    /// `input exchange`
    InputExchange,
    /// `in end statement`
    InEndStatement,
    /// `input end`
    InputEnd,
    /// `out commit statement`
    OutCommitStatement,
    /// `output commit`
    OutputCommit,
    /// `assert statement`
    AssertStatement,
    /// `if statement`
    IfStatement,
    /// `match statement`
    MatchStatement,
    /// `match arm`
    MatchArm,
    /// `match pattern`
    MatchPattern,
    /// `tuple pattern`
    TuplePattern,
    /// `record pattern`
    RecordPattern,
    /// `variant tag`
    VariantTag,
    /// `namespace separator`
    NamespaceSeparator,
    /// `arrow`
    Arrow,
    /// `call statement`
    CallStatement,
    /// `uncall statement`
    UncallStatement,
    /// `argument list`
    ArgumentList,
    /// `slice argument`
    SliceArgument,
    /// `argument`
    Argument,
    /// `loop statement`
    LoopStatement,
    /// `loop clause`
    LoopClause,
    /// `invariant clause`
    InvariantClause,
    /// `decreases clause`
    DecreasesClause,
    /// `local statement`
    LocalStatement,
    /// `assign`
    Assign,
    /// `for statement`
    ForStatement,
    /// `with statement`
    WithStatement,
    /// `let statement`
    LetStatement,
    /// `colon`
    Colon,
    /// `expression`
    Expression,
    /// `logical or`
    LogicalOr,
    /// `conjunction`
    Conjunction,
    /// `logical and`
    LogicalAnd,
    /// `comparison`
    Comparison,
    /// `comparison operator`
    ComparisonOperator,
    /// `equal`
    Equal,
    /// `not equal`
    NotEqual,
    /// `less`
    Less,
    /// `less equal`
    LessEqual,
    /// `greater`
    Greater,
    /// `greater equal`
    GreaterEqual,
    /// `signed less`
    SignedLess,
    /// `signed less equal`
    SignedLessEqual,
    /// `signed greater`
    SignedGreater,
    /// `signed greater equal`
    SignedGreaterEqual,
    /// `bit or`
    BitOr,
    /// `or`
    Or,
    /// `bit xor`
    BitXor,
    /// `xor`
    Xor,
    /// `bit and`
    BitAnd,
    /// `and`
    And,
    /// `shift`
    Shift,
    /// `shift operator`
    ShiftOperator,
    /// `shift left`
    ShiftLeft,
    /// `shift right`
    ShiftRight,
    /// `arithmetic shift right`
    ArithmeticShiftRight,
    /// `sum`
    Sum,
    /// `sum operator`
    SumOperator,
    /// `plus`
    Plus,
    /// `minus`
    Minus,
    /// `product`
    Product,
    /// `cast`
    Cast,
    /// `cast type`
    CastType,
    /// `product operator`
    ProductOperator,
    /// `times`
    Times,
    /// `high times`
    HighTimes,
    /// `signed high times`
    SignedHighTimes,
    /// `divide`
    Divide,
    /// `remainder`
    Remainder,
    /// `signed divide`
    SignedDivide,
    /// `signed remainder`
    SignedRemainder,
    /// `unary`
    Unary,
    /// `prefix operator`
    PrefixOperator,
    /// `not`
    Not,
    /// `complement`
    Complement,
    /// `primary`
    Primary,
    /// `fixed mul`
    FixedMul,
    /// `simd splat`
    SimdSplat,
    /// `old value`
    OldValue,
    /// `declassify value`
    DeclassifyValue,
    /// `lane operation`
    LaneOperation,
    /// `lane name`
    LaneName,
    /// `lane udiv`
    LaneUdiv,
    /// `lane urem`
    LaneUrem,
    /// `lane sdiv`
    LaneSdiv,
    /// `lane srem`
    LaneSrem,
    /// `lane umulhi`
    LaneUmulhi,
    /// `lane smulhi`
    LaneSmulhi,
    /// `memory read`
    MemoryRead,
    /// `array read`
    ArrayRead,
    /// `byte literal read`
    ByteLiteralRead,
    /// `byte length`
    ByteLength,
    /// `left parenthesis`
    LeftParenthesis,
    /// `right parenthesis`
    RightParenthesis,
    /// `modern program`
    ModernProgram,
    /// `modern item`
    ModernItem,
    /// `region definition`
    RegionDefinition,
    /// `architecture`
    Architecture,
    /// `two phase architecture`
    TwoPhaseArchitecture,
    /// `stream type`
    StreamType,
    /// `region state`
    RegionState,
    /// `channel declaration`
    ChannelDeclaration,
    /// `channel statement`
    ChannelStatement,
    /// `law definition`
    LawDefinition,
    /// `proof definition`
    ProofDefinition,
    /// `impl block`
    ImplBlock,
    /// `impl trait header`
    ImplTraitHeader,
    /// `impl item`
    ImplItem,
    /// `trait definition`
    TraitDefinition,
    /// `trait item`
    TraitItem,
    /// `trait const item`
    TraitConstItem,
    /// `trait const fn item`
    TraitConstFnItem,
    /// `trait method item`
    TraitMethodItem,
    /// `modern module header`
    ModernModuleHeader,
    /// `modern edition`
    ModernEdition,
    /// `modern import`
    ModernImport,
    /// `modern declaration`
    ModernDeclaration,
    /// `modern boundary`
    ModernBoundary,
    /// `modern const declaration`
    ModernConstDeclaration,
    /// `const array literal`
    ConstArrayLiteral,
    /// `const array value`
    ConstArrayValue,
    /// `const value continuation`
    ConstValueContinuation,
    /// `const record literal`
    ConstRecordLiteral,
    /// `const expression record`
    ConstExpressionRecord,
    /// `const record entries`
    ConstRecordEntries,
    /// `const record tail`
    ConstRecordTail,
    /// `const record field`
    ConstRecordField,
    /// `const explicit field`
    ConstExplicitField,
    /// `const shorthand field`
    ConstShorthandField,
    /// `const record update`
    ConstRecordUpdate,
    /// `const tuple literal`
    ConstTupleLiteral,
    /// `const expression array`
    ConstExpressionArray,
    /// `const if expression`
    ConstIfExpression,
    /// `const match expression`
    ConstMatchExpression,
    /// `const match expr arm`
    ConstMatchExprArm,
    /// `match guard`
    MatchGuard,
    /// `const match`
    ConstMatch,
    /// `const match arm`
    ConstMatchArm,
    /// `const function`
    ConstFunction,
    /// `const function parameters`
    ConstFunctionParameters,
    /// `const function parameter`
    ConstFunctionParameter,
    /// `const receiver parameter`
    ConstReceiverParameter,
    /// `const block`
    ConstBlock,
    /// `const statement`
    ConstStatement,
    /// `const let`
    ConstLet,
    /// `const binding pattern`
    ConstBindingPattern,
    /// `const name pattern`
    ConstNamePattern,
    /// `const tuple pattern`
    ConstTuplePattern,
    /// `const array pattern`
    ConstArrayPattern,
    /// `const struct pattern`
    ConstStructPattern,
    /// `const field pattern`
    ConstFieldPattern,
    /// `const assignment`
    ConstAssignment,
    /// `const assignment operator`
    ConstAssignmentOperator,
    /// `multiply assign`
    MultiplyAssign,
    /// `divide assign`
    DivideAssign,
    /// `remainder assign`
    RemainderAssign,
    /// `and assign`
    AndAssign,
    /// `or assign`
    OrAssign,
    /// `shift left assign`
    ShiftLeftAssign,
    /// `shift right assign`
    ShiftRightAssign,
    /// `const if`
    ConstIf,
    /// `const for`
    ConstFor,
    /// `const iterable`
    ConstIterable,
    /// `const while`
    ConstWhile,
    /// `const break`
    ConstBreak,
    /// `const continue`
    ConstContinue,
    /// `const return`
    ConstReturn,
    /// `const assert`
    ConstAssert,
    /// `const assert statement`
    ConstAssertStatement,
    /// `const call`
    ConstCall,
    /// `const field receiver`
    ConstFieldReceiver,
    /// `const index step`
    ConstIndexStep,
    /// `const field step`
    ConstFieldStep,
    /// `const receiver`
    ConstReceiver,
    /// `const method suffix`
    ConstMethodSuffix,
    /// `const postfix suffix`
    ConstPostfixSuffix,
    /// `const comprehension`
    ConstComprehension,
    /// `visibility`
    Visibility,
    /// `effect clause`
    EffectClause,
    /// `needs clause`
    NeedsClause,
    /// `fails clause`
    FailsClause,
    /// `effect list`
    EffectList,
    /// `modern typed declaration`
    ModernTypedDeclaration,
    /// `type alias`
    TypeAlias,
    /// `modern scalar type`
    ModernScalarType,
    /// `tuple index`
    TupleIndex,
    /// `modern tuple type`
    ModernTupleType,
    /// `modern tuple variant`
    ModernTupleVariant,
    /// `modern let`
    ModernLet,
    /// `modern type`
    ModernType,
    /// `modern simd type`
    ModernSimdType,
    /// `modern array type`
    ModernArrayType,
    /// `modern named type`
    ModernNamedType,
    /// `type const arguments`
    TypeConstArguments,
    /// `modern struct definition`
    ModernStructDefinition,
    /// `modern fields`
    ModernFields,
    /// `modern field`
    ModernField,
    /// `modern enum definition`
    ModernEnumDefinition,
    /// `modern enum variant`
    ModernEnumVariant,
    /// `modern record variant`
    ModernRecordVariant,
    /// `modern variant field`
    ModernVariantField,
    /// `modern procedure`
    ModernProcedure,
    /// `modern procedure head`
    ModernProcedureHead,
    /// `modern parameter list`
    ModernParameterList,
    /// `receiver parameter`
    ReceiverParameter,
    /// `modern parameter`
    ModernParameter,
    /// `modern slice type`
    ModernSliceType,
    /// `modern block`
    ModernBlock,
    /// `modern statement`
    ModernStatement,
    /// `swap statement`
    SwapStatement,
    /// `lane rotate statement`
    LaneRotateStatement,
    /// `lane rotate left`
    LaneRotateLeft,
    /// `lane rotate right`
    LaneRotateRight,
    /// `swap lanes statement`
    SwapLanesStatement,
    /// `lane swap op`
    LaneSwapOp,
    /// `retag statement`
    RetagStatement,
    /// `thin arrow`
    ThinArrow,
    /// `method target`
    MethodTarget,
    /// `associated target`
    AssociatedTarget,
    /// `modern call`
    ModernCall,
    /// `modern uncall`
    ModernUncall,
    /// `modern argument list`
    ModernArgumentList,
    /// `modern if`
    ModernIf,
    /// `modern if let`
    ModernIfLet,
    /// `modern conditional`
    ModernConditional,
    /// `modern match`
    ModernMatch,
    /// `modern match arm`
    ModernMatchArm,
    /// `modern match pattern`
    ModernMatchPattern,
    /// `modern pattern alternative`
    ModernPatternAlternative,
    /// `scalar pattern range`
    ScalarPatternRange,
    /// `scalar pattern atom`
    ScalarPatternAtom,
    /// `modern record pattern`
    ModernRecordPattern,
    /// `modern loop`
    ModernLoop,
    /// `modern with`
    ModernWith,
    /// `modern local`
    ModernLocal,
    /// `modern for`
    ModernFor,
    /// `modern for range`
    ModernForRange,
    /// `range modifiers`
    RangeModifiers,
    /// `step by`
    StepBy,
    /// `reverse range`
    ReverseRange,
    /// `exclusive range`
    ExclusiveRange,
    /// `inclusive range`
    InclusiveRange,
    /// `layout`
    Layout,
    /// `white space`
    WhiteSpace,
    /// `comment`
    Comment,
    /// `identifier`
    Identifier,
    /// `name`
    Name,
    /// `string literal`
    StringLiteral,
    /// `string char`
    StringChar,
    /// `character literal`
    CharacterLiteral,
    /// `byte string literal`
    ByteStringLiteral,
    /// `literal escape`
    LiteralEscape,
    /// `character escape`
    CharacterEscape,
    /// `byte string escape`
    ByteStringEscape,
    /// `character byte`
    CharacterByte,
    /// `string byte`
    StringByte,
    /// `number`
    Number,
    /// `hex literal`
    HexLiteral,
    /// `binary literal`
    BinaryLiteral,
    /// `decimal literal`
    DecimalLiteral,
    /// `binary digit`
    BinaryDigit,
    /// `hex digit`
    HexDigit,
    /// `digit`
    Digit,
    /// `letter`
    Letter,
    /// `const parameters`
    ConstParameters,
    /// `const parameter`
    ConstParameter,
    /// `type parameter`
    TypeParameter,
    /// `trait bounds`
    TraitBounds,
    /// `trait bound`
    TraitBound,
    /// `const arguments`
    ConstArguments,
    /// `scalar limit`
    ScalarLimit,
    /// `step keyword`
    StepKeyword,
}

impl Rule {
    /// Every production, in the order of the grammar file.
    pub const ALL: [Rule; 368] = [
        Rule::Program,
        Rule::ModuleHeader,
        Rule::EditionDeclaration,
        Rule::ImportDeclaration,
        Rule::QualifiedName,
        Rule::Declaration,
        Rule::ConstDeclaration,
        Rule::ConstWord,
        Rule::ConstXor,
        Rule::ConstAnd,
        Rule::ConstSum,
        Rule::ConstProduct,
        Rule::ConstCast,
        Rule::ConstUnary,
        Rule::ConstAtom,
        Rule::EnumDefinition,
        Rule::EnumVariant,
        Rule::TupleVariant,
        Rule::RecordVariant,
        Rule::VariantField,
        Rule::EnumDeclaration,
        Rule::StructDefinition,
        Rule::FieldList,
        Rule::FieldDeclaration,
        Rule::StructDeclaration,
        Rule::ArrayDeclaration,
        Rule::VariableDeclaration,
        Rule::SecretQualifier,
        Rule::ScalarType,
        Rule::TypeBool,
        Rule::TypeI8,
        Rule::TypeU8,
        Rule::TypeI16,
        Rule::TypeU16,
        Rule::TypeI32,
        Rule::TypeU32,
        Rule::TypeI64,
        Rule::TypeU64,
        Rule::TypeQ16,
        Rule::TypeQ32,
        Rule::LeftBrace,
        Rule::RightBrace,
        Rule::Dot,
        Rule::Procedure,
        Rule::Attribute,
        Rule::AttributeArgs,
        Rule::BudgetLimit,
        Rule::Hash,
        Rule::ParameterList,
        Rule::Parameter,
        Rule::ParameterDeclaration,
        Rule::SliceDeclaration,
        Rule::MutableQualifier,
        Rule::Comma,
        Rule::ContractClause,
        Rule::RequiresClause,
        Rule::EnsuresClause,
        Rule::ContractCondition,
        Rule::ContractAssignment,
        Rule::Statements,
        Rule::Semicolon,
        Rule::Statement,
        Rule::SkipStatement,
        Rule::RecordFieldRead,
        Rule::Place,
        Rule::Update,
        Rule::UpdateOperator,
        Rule::AddAssign,
        Rule::SubtractAssign,
        Rule::XorAssign,
        Rule::RotateLeftAssign,
        Rule::RotateRightAssign,
        Rule::Swap,
        Rule::SwapOperator,
        Rule::MemoryExchange,
        Rule::MemoryXor,
        Rule::MemoryWord,
        Rule::Memory,
        Rule::LeftBracket,
        Rule::RightBracket,
        Rule::ArrayExchange,
        Rule::IndexedSwap,
        Rule::ArrayXor,
        Rule::ArrayUpdate,
        Rule::ArrayElement,
        Rule::ParkStatement,
        Rule::ParkOperator,
        Rule::Park,
        Rule::ParkZero,
        Rule::WakeStatement,
        Rule::WakeOperator,
        Rule::Wake,
        Rule::WakeZero,
        Rule::BurnStatement,
        Rule::InExchStatement,
        Rule::InputExchange,
        Rule::InEndStatement,
        Rule::InputEnd,
        Rule::OutCommitStatement,
        Rule::OutputCommit,
        Rule::AssertStatement,
        Rule::IfStatement,
        Rule::MatchStatement,
        Rule::MatchArm,
        Rule::MatchPattern,
        Rule::TuplePattern,
        Rule::RecordPattern,
        Rule::VariantTag,
        Rule::NamespaceSeparator,
        Rule::Arrow,
        Rule::CallStatement,
        Rule::UncallStatement,
        Rule::ArgumentList,
        Rule::SliceArgument,
        Rule::Argument,
        Rule::LoopStatement,
        Rule::LoopClause,
        Rule::InvariantClause,
        Rule::DecreasesClause,
        Rule::LocalStatement,
        Rule::Assign,
        Rule::ForStatement,
        Rule::WithStatement,
        Rule::LetStatement,
        Rule::Colon,
        Rule::Expression,
        Rule::LogicalOr,
        Rule::Conjunction,
        Rule::LogicalAnd,
        Rule::Comparison,
        Rule::ComparisonOperator,
        Rule::Equal,
        Rule::NotEqual,
        Rule::Less,
        Rule::LessEqual,
        Rule::Greater,
        Rule::GreaterEqual,
        Rule::SignedLess,
        Rule::SignedLessEqual,
        Rule::SignedGreater,
        Rule::SignedGreaterEqual,
        Rule::BitOr,
        Rule::Or,
        Rule::BitXor,
        Rule::Xor,
        Rule::BitAnd,
        Rule::And,
        Rule::Shift,
        Rule::ShiftOperator,
        Rule::ShiftLeft,
        Rule::ShiftRight,
        Rule::ArithmeticShiftRight,
        Rule::Sum,
        Rule::SumOperator,
        Rule::Plus,
        Rule::Minus,
        Rule::Product,
        Rule::Cast,
        Rule::CastType,
        Rule::ProductOperator,
        Rule::Times,
        Rule::HighTimes,
        Rule::SignedHighTimes,
        Rule::Divide,
        Rule::Remainder,
        Rule::SignedDivide,
        Rule::SignedRemainder,
        Rule::Unary,
        Rule::PrefixOperator,
        Rule::Not,
        Rule::Complement,
        Rule::Primary,
        Rule::FixedMul,
        Rule::SimdSplat,
        Rule::OldValue,
        Rule::DeclassifyValue,
        Rule::LaneOperation,
        Rule::LaneName,
        Rule::LaneUdiv,
        Rule::LaneUrem,
        Rule::LaneSdiv,
        Rule::LaneSrem,
        Rule::LaneUmulhi,
        Rule::LaneSmulhi,
        Rule::MemoryRead,
        Rule::ArrayRead,
        Rule::ByteLiteralRead,
        Rule::ByteLength,
        Rule::LeftParenthesis,
        Rule::RightParenthesis,
        Rule::ModernProgram,
        Rule::ModernItem,
        Rule::RegionDefinition,
        Rule::Architecture,
        Rule::TwoPhaseArchitecture,
        Rule::StreamType,
        Rule::RegionState,
        Rule::ChannelDeclaration,
        Rule::ChannelStatement,
        Rule::LawDefinition,
        Rule::ProofDefinition,
        Rule::ImplBlock,
        Rule::ImplTraitHeader,
        Rule::ImplItem,
        Rule::TraitDefinition,
        Rule::TraitItem,
        Rule::TraitConstItem,
        Rule::TraitConstFnItem,
        Rule::TraitMethodItem,
        Rule::ModernModuleHeader,
        Rule::ModernEdition,
        Rule::ModernImport,
        Rule::ModernDeclaration,
        Rule::ModernBoundary,
        Rule::ModernConstDeclaration,
        Rule::ConstArrayLiteral,
        Rule::ConstArrayValue,
        Rule::ConstValueContinuation,
        Rule::ConstRecordLiteral,
        Rule::ConstExpressionRecord,
        Rule::ConstRecordEntries,
        Rule::ConstRecordTail,
        Rule::ConstRecordField,
        Rule::ConstExplicitField,
        Rule::ConstShorthandField,
        Rule::ConstRecordUpdate,
        Rule::ConstTupleLiteral,
        Rule::ConstExpressionArray,
        Rule::ConstIfExpression,
        Rule::ConstMatchExpression,
        Rule::ConstMatchExprArm,
        Rule::MatchGuard,
        Rule::ConstMatch,
        Rule::ConstMatchArm,
        Rule::ConstFunction,
        Rule::ConstFunctionParameters,
        Rule::ConstFunctionParameter,
        Rule::ConstReceiverParameter,
        Rule::ConstBlock,
        Rule::ConstStatement,
        Rule::ConstLet,
        Rule::ConstBindingPattern,
        Rule::ConstNamePattern,
        Rule::ConstTuplePattern,
        Rule::ConstArrayPattern,
        Rule::ConstStructPattern,
        Rule::ConstFieldPattern,
        Rule::ConstAssignment,
        Rule::ConstAssignmentOperator,
        Rule::MultiplyAssign,
        Rule::DivideAssign,
        Rule::RemainderAssign,
        Rule::AndAssign,
        Rule::OrAssign,
        Rule::ShiftLeftAssign,
        Rule::ShiftRightAssign,
        Rule::ConstIf,
        Rule::ConstFor,
        Rule::ConstIterable,
        Rule::ConstWhile,
        Rule::ConstBreak,
        Rule::ConstContinue,
        Rule::ConstReturn,
        Rule::ConstAssert,
        Rule::ConstAssertStatement,
        Rule::ConstCall,
        Rule::ConstFieldReceiver,
        Rule::ConstIndexStep,
        Rule::ConstFieldStep,
        Rule::ConstReceiver,
        Rule::ConstMethodSuffix,
        Rule::ConstPostfixSuffix,
        Rule::ConstComprehension,
        Rule::Visibility,
        Rule::EffectClause,
        Rule::NeedsClause,
        Rule::FailsClause,
        Rule::EffectList,
        Rule::ModernTypedDeclaration,
        Rule::TypeAlias,
        Rule::ModernScalarType,
        Rule::TupleIndex,
        Rule::ModernTupleType,
        Rule::ModernTupleVariant,
        Rule::ModernLet,
        Rule::ModernType,
        Rule::ModernSimdType,
        Rule::ModernArrayType,
        Rule::ModernNamedType,
        Rule::TypeConstArguments,
        Rule::ModernStructDefinition,
        Rule::ModernFields,
        Rule::ModernField,
        Rule::ModernEnumDefinition,
        Rule::ModernEnumVariant,
        Rule::ModernRecordVariant,
        Rule::ModernVariantField,
        Rule::ModernProcedure,
        Rule::ModernProcedureHead,
        Rule::ModernParameterList,
        Rule::ReceiverParameter,
        Rule::ModernParameter,
        Rule::ModernSliceType,
        Rule::ModernBlock,
        Rule::ModernStatement,
        Rule::SwapStatement,
        Rule::LaneRotateStatement,
        Rule::LaneRotateLeft,
        Rule::LaneRotateRight,
        Rule::SwapLanesStatement,
        Rule::LaneSwapOp,
        Rule::RetagStatement,
        Rule::ThinArrow,
        Rule::MethodTarget,
        Rule::AssociatedTarget,
        Rule::ModernCall,
        Rule::ModernUncall,
        Rule::ModernArgumentList,
        Rule::ModernIf,
        Rule::ModernIfLet,
        Rule::ModernConditional,
        Rule::ModernMatch,
        Rule::ModernMatchArm,
        Rule::ModernMatchPattern,
        Rule::ModernPatternAlternative,
        Rule::ScalarPatternRange,
        Rule::ScalarPatternAtom,
        Rule::ModernRecordPattern,
        Rule::ModernLoop,
        Rule::ModernWith,
        Rule::ModernLocal,
        Rule::ModernFor,
        Rule::ModernForRange,
        Rule::RangeModifiers,
        Rule::StepBy,
        Rule::ReverseRange,
        Rule::ExclusiveRange,
        Rule::InclusiveRange,
        Rule::Layout,
        Rule::WhiteSpace,
        Rule::Comment,
        Rule::Identifier,
        Rule::Name,
        Rule::StringLiteral,
        Rule::StringChar,
        Rule::CharacterLiteral,
        Rule::ByteStringLiteral,
        Rule::LiteralEscape,
        Rule::CharacterEscape,
        Rule::ByteStringEscape,
        Rule::CharacterByte,
        Rule::StringByte,
        Rule::Number,
        Rule::HexLiteral,
        Rule::BinaryLiteral,
        Rule::DecimalLiteral,
        Rule::BinaryDigit,
        Rule::HexDigit,
        Rule::Digit,
        Rule::Letter,
        Rule::ConstParameters,
        Rule::ConstParameter,
        Rule::TypeParameter,
        Rule::TraitBounds,
        Rule::TraitBound,
        Rule::ConstArguments,
        Rule::ScalarLimit,
        Rule::StepKeyword,
    ];

    /// The production's name in the grammar file.
    pub const fn name(self) -> &'static str {
        match self {
            Rule::Program => "program",
            Rule::ModuleHeader => "module header",
            Rule::EditionDeclaration => "edition declaration",
            Rule::ImportDeclaration => "import declaration",
            Rule::QualifiedName => "qualified name",
            Rule::Declaration => "declaration",
            Rule::ConstDeclaration => "const declaration",
            Rule::ConstWord => "const word",
            Rule::ConstXor => "const xor",
            Rule::ConstAnd => "const and",
            Rule::ConstSum => "const sum",
            Rule::ConstProduct => "const product",
            Rule::ConstCast => "const cast",
            Rule::ConstUnary => "const unary",
            Rule::ConstAtom => "const atom",
            Rule::EnumDefinition => "enum definition",
            Rule::EnumVariant => "enum variant",
            Rule::TupleVariant => "tuple variant",
            Rule::RecordVariant => "record variant",
            Rule::VariantField => "variant field",
            Rule::EnumDeclaration => "enum declaration",
            Rule::StructDefinition => "struct definition",
            Rule::FieldList => "field list",
            Rule::FieldDeclaration => "field declaration",
            Rule::StructDeclaration => "struct declaration",
            Rule::ArrayDeclaration => "array declaration",
            Rule::VariableDeclaration => "variable declaration",
            Rule::SecretQualifier => "secret qualifier",
            Rule::ScalarType => "scalar type",
            Rule::TypeBool => "type bool",
            Rule::TypeI8 => "type i8",
            Rule::TypeU8 => "type u8",
            Rule::TypeI16 => "type i16",
            Rule::TypeU16 => "type u16",
            Rule::TypeI32 => "type i32",
            Rule::TypeU32 => "type u32",
            Rule::TypeI64 => "type i64",
            Rule::TypeU64 => "type u64",
            Rule::TypeQ16 => "type q16",
            Rule::TypeQ32 => "type q32",
            Rule::LeftBrace => "left brace",
            Rule::RightBrace => "right brace",
            Rule::Dot => "dot",
            Rule::Procedure => "procedure",
            Rule::Attribute => "attribute",
            Rule::AttributeArgs => "attribute args",
            Rule::BudgetLimit => "budget limit",
            Rule::Hash => "hash",
            Rule::ParameterList => "parameter list",
            Rule::Parameter => "parameter",
            Rule::ParameterDeclaration => "parameter declaration",
            Rule::SliceDeclaration => "slice declaration",
            Rule::MutableQualifier => "mutable qualifier",
            Rule::Comma => "comma",
            Rule::ContractClause => "contract clause",
            Rule::RequiresClause => "requires clause",
            Rule::EnsuresClause => "ensures clause",
            Rule::ContractCondition => "contract condition",
            Rule::ContractAssignment => "contract assignment",
            Rule::Statements => "statements",
            Rule::Semicolon => "semicolon",
            Rule::Statement => "statement",
            Rule::SkipStatement => "skip statement",
            Rule::RecordFieldRead => "record field read",
            Rule::Place => "place",
            Rule::Update => "update",
            Rule::UpdateOperator => "update operator",
            Rule::AddAssign => "add assign",
            Rule::SubtractAssign => "subtract assign",
            Rule::XorAssign => "xor assign",
            Rule::RotateLeftAssign => "rotate left assign",
            Rule::RotateRightAssign => "rotate right assign",
            Rule::Swap => "swap",
            Rule::SwapOperator => "swap operator",
            Rule::MemoryExchange => "memory exchange",
            Rule::MemoryXor => "memory xor",
            Rule::MemoryWord => "memory word",
            Rule::Memory => "memory",
            Rule::LeftBracket => "left bracket",
            Rule::RightBracket => "right bracket",
            Rule::ArrayExchange => "array exchange",
            Rule::IndexedSwap => "indexed swap",
            Rule::ArrayXor => "array xor",
            Rule::ArrayUpdate => "array update",
            Rule::ArrayElement => "array element",
            Rule::ParkStatement => "park statement",
            Rule::ParkOperator => "park operator",
            Rule::Park => "park",
            Rule::ParkZero => "park zero",
            Rule::WakeStatement => "wake statement",
            Rule::WakeOperator => "wake operator",
            Rule::Wake => "wake",
            Rule::WakeZero => "wake zero",
            Rule::BurnStatement => "burn statement",
            Rule::InExchStatement => "in exch statement",
            Rule::InputExchange => "input exchange",
            Rule::InEndStatement => "in end statement",
            Rule::InputEnd => "input end",
            Rule::OutCommitStatement => "out commit statement",
            Rule::OutputCommit => "output commit",
            Rule::AssertStatement => "assert statement",
            Rule::IfStatement => "if statement",
            Rule::MatchStatement => "match statement",
            Rule::MatchArm => "match arm",
            Rule::MatchPattern => "match pattern",
            Rule::TuplePattern => "tuple pattern",
            Rule::RecordPattern => "record pattern",
            Rule::VariantTag => "variant tag",
            Rule::NamespaceSeparator => "namespace separator",
            Rule::Arrow => "arrow",
            Rule::CallStatement => "call statement",
            Rule::UncallStatement => "uncall statement",
            Rule::ArgumentList => "argument list",
            Rule::SliceArgument => "slice argument",
            Rule::Argument => "argument",
            Rule::LoopStatement => "loop statement",
            Rule::LoopClause => "loop clause",
            Rule::InvariantClause => "invariant clause",
            Rule::DecreasesClause => "decreases clause",
            Rule::LocalStatement => "local statement",
            Rule::Assign => "assign",
            Rule::ForStatement => "for statement",
            Rule::WithStatement => "with statement",
            Rule::LetStatement => "let statement",
            Rule::Colon => "colon",
            Rule::Expression => "expression",
            Rule::LogicalOr => "logical or",
            Rule::Conjunction => "conjunction",
            Rule::LogicalAnd => "logical and",
            Rule::Comparison => "comparison",
            Rule::ComparisonOperator => "comparison operator",
            Rule::Equal => "equal",
            Rule::NotEqual => "not equal",
            Rule::Less => "less",
            Rule::LessEqual => "less equal",
            Rule::Greater => "greater",
            Rule::GreaterEqual => "greater equal",
            Rule::SignedLess => "signed less",
            Rule::SignedLessEqual => "signed less equal",
            Rule::SignedGreater => "signed greater",
            Rule::SignedGreaterEqual => "signed greater equal",
            Rule::BitOr => "bit or",
            Rule::Or => "or",
            Rule::BitXor => "bit xor",
            Rule::Xor => "xor",
            Rule::BitAnd => "bit and",
            Rule::And => "and",
            Rule::Shift => "shift",
            Rule::ShiftOperator => "shift operator",
            Rule::ShiftLeft => "shift left",
            Rule::ShiftRight => "shift right",
            Rule::ArithmeticShiftRight => "arithmetic shift right",
            Rule::Sum => "sum",
            Rule::SumOperator => "sum operator",
            Rule::Plus => "plus",
            Rule::Minus => "minus",
            Rule::Product => "product",
            Rule::Cast => "cast",
            Rule::CastType => "cast type",
            Rule::ProductOperator => "product operator",
            Rule::Times => "times",
            Rule::HighTimes => "high times",
            Rule::SignedHighTimes => "signed high times",
            Rule::Divide => "divide",
            Rule::Remainder => "remainder",
            Rule::SignedDivide => "signed divide",
            Rule::SignedRemainder => "signed remainder",
            Rule::Unary => "unary",
            Rule::PrefixOperator => "prefix operator",
            Rule::Not => "not",
            Rule::Complement => "complement",
            Rule::Primary => "primary",
            Rule::FixedMul => "fixed mul",
            Rule::SimdSplat => "simd splat",
            Rule::OldValue => "old value",
            Rule::DeclassifyValue => "declassify value",
            Rule::LaneOperation => "lane operation",
            Rule::LaneName => "lane name",
            Rule::LaneUdiv => "lane udiv",
            Rule::LaneUrem => "lane urem",
            Rule::LaneSdiv => "lane sdiv",
            Rule::LaneSrem => "lane srem",
            Rule::LaneUmulhi => "lane umulhi",
            Rule::LaneSmulhi => "lane smulhi",
            Rule::MemoryRead => "memory read",
            Rule::ArrayRead => "array read",
            Rule::ByteLiteralRead => "byte literal read",
            Rule::ByteLength => "byte length",
            Rule::LeftParenthesis => "left parenthesis",
            Rule::RightParenthesis => "right parenthesis",
            Rule::ModernProgram => "modern program",
            Rule::ModernItem => "modern item",
            Rule::RegionDefinition => "region definition",
            Rule::Architecture => "architecture",
            Rule::TwoPhaseArchitecture => "two phase architecture",
            Rule::StreamType => "stream type",
            Rule::RegionState => "region state",
            Rule::ChannelDeclaration => "channel declaration",
            Rule::ChannelStatement => "channel statement",
            Rule::LawDefinition => "law definition",
            Rule::ProofDefinition => "proof definition",
            Rule::ImplBlock => "impl block",
            Rule::ImplTraitHeader => "impl trait header",
            Rule::ImplItem => "impl item",
            Rule::TraitDefinition => "trait definition",
            Rule::TraitItem => "trait item",
            Rule::TraitConstItem => "trait const item",
            Rule::TraitConstFnItem => "trait const fn item",
            Rule::TraitMethodItem => "trait method item",
            Rule::ModernModuleHeader => "modern module header",
            Rule::ModernEdition => "modern edition",
            Rule::ModernImport => "modern import",
            Rule::ModernDeclaration => "modern declaration",
            Rule::ModernBoundary => "modern boundary",
            Rule::ModernConstDeclaration => "modern const declaration",
            Rule::ConstArrayLiteral => "const array literal",
            Rule::ConstArrayValue => "const array value",
            Rule::ConstValueContinuation => "const value continuation",
            Rule::ConstRecordLiteral => "const record literal",
            Rule::ConstExpressionRecord => "const expression record",
            Rule::ConstRecordEntries => "const record entries",
            Rule::ConstRecordTail => "const record tail",
            Rule::ConstRecordField => "const record field",
            Rule::ConstExplicitField => "const explicit field",
            Rule::ConstShorthandField => "const shorthand field",
            Rule::ConstRecordUpdate => "const record update",
            Rule::ConstTupleLiteral => "const tuple literal",
            Rule::ConstExpressionArray => "const expression array",
            Rule::ConstIfExpression => "const if expression",
            Rule::ConstMatchExpression => "const match expression",
            Rule::ConstMatchExprArm => "const match expr arm",
            Rule::MatchGuard => "match guard",
            Rule::ConstMatch => "const match",
            Rule::ConstMatchArm => "const match arm",
            Rule::ConstFunction => "const function",
            Rule::ConstFunctionParameters => "const function parameters",
            Rule::ConstFunctionParameter => "const function parameter",
            Rule::ConstReceiverParameter => "const receiver parameter",
            Rule::ConstBlock => "const block",
            Rule::ConstStatement => "const statement",
            Rule::ConstLet => "const let",
            Rule::ConstBindingPattern => "const binding pattern",
            Rule::ConstNamePattern => "const name pattern",
            Rule::ConstTuplePattern => "const tuple pattern",
            Rule::ConstArrayPattern => "const array pattern",
            Rule::ConstStructPattern => "const struct pattern",
            Rule::ConstFieldPattern => "const field pattern",
            Rule::ConstAssignment => "const assignment",
            Rule::ConstAssignmentOperator => "const assignment operator",
            Rule::MultiplyAssign => "multiply assign",
            Rule::DivideAssign => "divide assign",
            Rule::RemainderAssign => "remainder assign",
            Rule::AndAssign => "and assign",
            Rule::OrAssign => "or assign",
            Rule::ShiftLeftAssign => "shift left assign",
            Rule::ShiftRightAssign => "shift right assign",
            Rule::ConstIf => "const if",
            Rule::ConstFor => "const for",
            Rule::ConstIterable => "const iterable",
            Rule::ConstWhile => "const while",
            Rule::ConstBreak => "const break",
            Rule::ConstContinue => "const continue",
            Rule::ConstReturn => "const return",
            Rule::ConstAssert => "const assert",
            Rule::ConstAssertStatement => "const assert statement",
            Rule::ConstCall => "const call",
            Rule::ConstFieldReceiver => "const field receiver",
            Rule::ConstIndexStep => "const index step",
            Rule::ConstFieldStep => "const field step",
            Rule::ConstReceiver => "const receiver",
            Rule::ConstMethodSuffix => "const method suffix",
            Rule::ConstPostfixSuffix => "const postfix suffix",
            Rule::ConstComprehension => "const comprehension",
            Rule::Visibility => "visibility",
            Rule::EffectClause => "effect clause",
            Rule::NeedsClause => "needs clause",
            Rule::FailsClause => "fails clause",
            Rule::EffectList => "effect list",
            Rule::ModernTypedDeclaration => "modern typed declaration",
            Rule::TypeAlias => "type alias",
            Rule::ModernScalarType => "modern scalar type",
            Rule::TupleIndex => "tuple index",
            Rule::ModernTupleType => "modern tuple type",
            Rule::ModernTupleVariant => "modern tuple variant",
            Rule::ModernLet => "modern let",
            Rule::ModernType => "modern type",
            Rule::ModernSimdType => "modern simd type",
            Rule::ModernArrayType => "modern array type",
            Rule::ModernNamedType => "modern named type",
            Rule::TypeConstArguments => "type const arguments",
            Rule::ModernStructDefinition => "modern struct definition",
            Rule::ModernFields => "modern fields",
            Rule::ModernField => "modern field",
            Rule::ModernEnumDefinition => "modern enum definition",
            Rule::ModernEnumVariant => "modern enum variant",
            Rule::ModernRecordVariant => "modern record variant",
            Rule::ModernVariantField => "modern variant field",
            Rule::ModernProcedure => "modern procedure",
            Rule::ModernProcedureHead => "modern procedure head",
            Rule::ModernParameterList => "modern parameter list",
            Rule::ReceiverParameter => "receiver parameter",
            Rule::ModernParameter => "modern parameter",
            Rule::ModernSliceType => "modern slice type",
            Rule::ModernBlock => "modern block",
            Rule::ModernStatement => "modern statement",
            Rule::SwapStatement => "swap statement",
            Rule::LaneRotateStatement => "lane rotate statement",
            Rule::LaneRotateLeft => "lane rotate left",
            Rule::LaneRotateRight => "lane rotate right",
            Rule::SwapLanesStatement => "swap lanes statement",
            Rule::LaneSwapOp => "lane swap op",
            Rule::RetagStatement => "retag statement",
            Rule::ThinArrow => "thin arrow",
            Rule::MethodTarget => "method target",
            Rule::AssociatedTarget => "associated target",
            Rule::ModernCall => "modern call",
            Rule::ModernUncall => "modern uncall",
            Rule::ModernArgumentList => "modern argument list",
            Rule::ModernIf => "modern if",
            Rule::ModernIfLet => "modern if let",
            Rule::ModernConditional => "modern conditional",
            Rule::ModernMatch => "modern match",
            Rule::ModernMatchArm => "modern match arm",
            Rule::ModernMatchPattern => "modern match pattern",
            Rule::ModernPatternAlternative => "modern pattern alternative",
            Rule::ScalarPatternRange => "scalar pattern range",
            Rule::ScalarPatternAtom => "scalar pattern atom",
            Rule::ModernRecordPattern => "modern record pattern",
            Rule::ModernLoop => "modern loop",
            Rule::ModernWith => "modern with",
            Rule::ModernLocal => "modern local",
            Rule::ModernFor => "modern for",
            Rule::ModernForRange => "modern for range",
            Rule::RangeModifiers => "range modifiers",
            Rule::StepBy => "step by",
            Rule::ReverseRange => "reverse range",
            Rule::ExclusiveRange => "exclusive range",
            Rule::InclusiveRange => "inclusive range",
            Rule::Layout => "layout",
            Rule::WhiteSpace => "white space",
            Rule::Comment => "comment",
            Rule::Identifier => "identifier",
            Rule::Name => "name",
            Rule::StringLiteral => "string literal",
            Rule::StringChar => "string char",
            Rule::CharacterLiteral => "character literal",
            Rule::ByteStringLiteral => "byte string literal",
            Rule::LiteralEscape => "literal escape",
            Rule::CharacterEscape => "character escape",
            Rule::ByteStringEscape => "byte string escape",
            Rule::CharacterByte => "character byte",
            Rule::StringByte => "string byte",
            Rule::Number => "number",
            Rule::HexLiteral => "hex literal",
            Rule::BinaryLiteral => "binary literal",
            Rule::DecimalLiteral => "decimal literal",
            Rule::BinaryDigit => "binary digit",
            Rule::HexDigit => "hex digit",
            Rule::Digit => "digit",
            Rule::Letter => "letter",
            Rule::ConstParameters => "const parameters",
            Rule::ConstParameter => "const parameter",
            Rule::TypeParameter => "type parameter",
            Rule::TraitBounds => "trait bounds",
            Rule::TraitBound => "trait bound",
            Rule::ConstArguments => "const arguments",
            Rule::ScalarLimit => "scalar limit",
            Rule::StepKeyword => "step keyword",
        }
    }

    /// The production's body.
    pub fn body(self) -> &'static Node {
        match self {
            Rule::Program => &BODY_PROGRAM,
            Rule::ModuleHeader => &BODY_MODULE_HEADER,
            Rule::EditionDeclaration => &BODY_EDITION_DECLARATION,
            Rule::ImportDeclaration => &BODY_IMPORT_DECLARATION,
            Rule::QualifiedName => &BODY_QUALIFIED_NAME,
            Rule::Declaration => &BODY_DECLARATION,
            Rule::ConstDeclaration => &BODY_CONST_DECLARATION,
            Rule::ConstWord => &BODY_CONST_WORD,
            Rule::ConstXor => &BODY_CONST_XOR,
            Rule::ConstAnd => &BODY_CONST_AND,
            Rule::ConstSum => &BODY_CONST_SUM,
            Rule::ConstProduct => &BODY_CONST_PRODUCT,
            Rule::ConstCast => &BODY_CONST_CAST,
            Rule::ConstUnary => &BODY_CONST_UNARY,
            Rule::ConstAtom => &BODY_CONST_ATOM,
            Rule::EnumDefinition => &BODY_ENUM_DEFINITION,
            Rule::EnumVariant => &BODY_ENUM_VARIANT,
            Rule::TupleVariant => &BODY_TUPLE_VARIANT,
            Rule::RecordVariant => &BODY_RECORD_VARIANT,
            Rule::VariantField => &BODY_VARIANT_FIELD,
            Rule::EnumDeclaration => &BODY_ENUM_DECLARATION,
            Rule::StructDefinition => &BODY_STRUCT_DEFINITION,
            Rule::FieldList => &BODY_FIELD_LIST,
            Rule::FieldDeclaration => &BODY_FIELD_DECLARATION,
            Rule::StructDeclaration => &BODY_STRUCT_DECLARATION,
            Rule::ArrayDeclaration => &BODY_ARRAY_DECLARATION,
            Rule::VariableDeclaration => &BODY_VARIABLE_DECLARATION,
            Rule::SecretQualifier => &BODY_SECRET_QUALIFIER,
            Rule::ScalarType => &BODY_SCALAR_TYPE,
            Rule::TypeBool => &BODY_TYPE_BOOL,
            Rule::TypeI8 => &BODY_TYPE_I8,
            Rule::TypeU8 => &BODY_TYPE_U8,
            Rule::TypeI16 => &BODY_TYPE_I16,
            Rule::TypeU16 => &BODY_TYPE_U16,
            Rule::TypeI32 => &BODY_TYPE_I32,
            Rule::TypeU32 => &BODY_TYPE_U32,
            Rule::TypeI64 => &BODY_TYPE_I64,
            Rule::TypeU64 => &BODY_TYPE_U64,
            Rule::TypeQ16 => &BODY_TYPE_Q16,
            Rule::TypeQ32 => &BODY_TYPE_Q32,
            Rule::LeftBrace => &BODY_LEFT_BRACE,
            Rule::RightBrace => &BODY_RIGHT_BRACE,
            Rule::Dot => &BODY_DOT,
            Rule::Procedure => &BODY_PROCEDURE,
            Rule::Attribute => &BODY_ATTRIBUTE,
            Rule::AttributeArgs => &BODY_ATTRIBUTE_ARGS,
            Rule::BudgetLimit => &BODY_BUDGET_LIMIT,
            Rule::Hash => &BODY_HASH,
            Rule::ParameterList => &BODY_PARAMETER_LIST,
            Rule::Parameter => &BODY_PARAMETER,
            Rule::ParameterDeclaration => &BODY_PARAMETER_DECLARATION,
            Rule::SliceDeclaration => &BODY_SLICE_DECLARATION,
            Rule::MutableQualifier => &BODY_MUTABLE_QUALIFIER,
            Rule::Comma => &BODY_COMMA,
            Rule::ContractClause => &BODY_CONTRACT_CLAUSE,
            Rule::RequiresClause => &BODY_REQUIRES_CLAUSE,
            Rule::EnsuresClause => &BODY_ENSURES_CLAUSE,
            Rule::ContractCondition => &BODY_CONTRACT_CONDITION,
            Rule::ContractAssignment => &BODY_CONTRACT_ASSIGNMENT,
            Rule::Statements => &BODY_STATEMENTS,
            Rule::Semicolon => &BODY_SEMICOLON,
            Rule::Statement => &BODY_STATEMENT,
            Rule::SkipStatement => &BODY_SKIP_STATEMENT,
            Rule::RecordFieldRead => &BODY_RECORD_FIELD_READ,
            Rule::Place => &BODY_PLACE,
            Rule::Update => &BODY_UPDATE,
            Rule::UpdateOperator => &BODY_UPDATE_OPERATOR,
            Rule::AddAssign => &BODY_ADD_ASSIGN,
            Rule::SubtractAssign => &BODY_SUBTRACT_ASSIGN,
            Rule::XorAssign => &BODY_XOR_ASSIGN,
            Rule::RotateLeftAssign => &BODY_ROTATE_LEFT_ASSIGN,
            Rule::RotateRightAssign => &BODY_ROTATE_RIGHT_ASSIGN,
            Rule::Swap => &BODY_SWAP,
            Rule::SwapOperator => &BODY_SWAP_OPERATOR,
            Rule::MemoryExchange => &BODY_MEMORY_EXCHANGE,
            Rule::MemoryXor => &BODY_MEMORY_XOR,
            Rule::MemoryWord => &BODY_MEMORY_WORD,
            Rule::Memory => &BODY_MEMORY,
            Rule::LeftBracket => &BODY_LEFT_BRACKET,
            Rule::RightBracket => &BODY_RIGHT_BRACKET,
            Rule::ArrayExchange => &BODY_ARRAY_EXCHANGE,
            Rule::IndexedSwap => &BODY_INDEXED_SWAP,
            Rule::ArrayXor => &BODY_ARRAY_XOR,
            Rule::ArrayUpdate => &BODY_ARRAY_UPDATE,
            Rule::ArrayElement => &BODY_ARRAY_ELEMENT,
            Rule::ParkStatement => &BODY_PARK_STATEMENT,
            Rule::ParkOperator => &BODY_PARK_OPERATOR,
            Rule::Park => &BODY_PARK,
            Rule::ParkZero => &BODY_PARK_ZERO,
            Rule::WakeStatement => &BODY_WAKE_STATEMENT,
            Rule::WakeOperator => &BODY_WAKE_OPERATOR,
            Rule::Wake => &BODY_WAKE,
            Rule::WakeZero => &BODY_WAKE_ZERO,
            Rule::BurnStatement => &BODY_BURN_STATEMENT,
            Rule::InExchStatement => &BODY_IN_EXCH_STATEMENT,
            Rule::InputExchange => &BODY_INPUT_EXCHANGE,
            Rule::InEndStatement => &BODY_IN_END_STATEMENT,
            Rule::InputEnd => &BODY_INPUT_END,
            Rule::OutCommitStatement => &BODY_OUT_COMMIT_STATEMENT,
            Rule::OutputCommit => &BODY_OUTPUT_COMMIT,
            Rule::AssertStatement => &BODY_ASSERT_STATEMENT,
            Rule::IfStatement => &BODY_IF_STATEMENT,
            Rule::MatchStatement => &BODY_MATCH_STATEMENT,
            Rule::MatchArm => &BODY_MATCH_ARM,
            Rule::MatchPattern => &BODY_MATCH_PATTERN,
            Rule::TuplePattern => &BODY_TUPLE_PATTERN,
            Rule::RecordPattern => &BODY_RECORD_PATTERN,
            Rule::VariantTag => &BODY_VARIANT_TAG,
            Rule::NamespaceSeparator => &BODY_NAMESPACE_SEPARATOR,
            Rule::Arrow => &BODY_ARROW,
            Rule::CallStatement => &BODY_CALL_STATEMENT,
            Rule::UncallStatement => &BODY_UNCALL_STATEMENT,
            Rule::ArgumentList => &BODY_ARGUMENT_LIST,
            Rule::SliceArgument => &BODY_SLICE_ARGUMENT,
            Rule::Argument => &BODY_ARGUMENT,
            Rule::LoopStatement => &BODY_LOOP_STATEMENT,
            Rule::LoopClause => &BODY_LOOP_CLAUSE,
            Rule::InvariantClause => &BODY_INVARIANT_CLAUSE,
            Rule::DecreasesClause => &BODY_DECREASES_CLAUSE,
            Rule::LocalStatement => &BODY_LOCAL_STATEMENT,
            Rule::Assign => &BODY_ASSIGN,
            Rule::ForStatement => &BODY_FOR_STATEMENT,
            Rule::WithStatement => &BODY_WITH_STATEMENT,
            Rule::LetStatement => &BODY_LET_STATEMENT,
            Rule::Colon => &BODY_COLON,
            Rule::Expression => &BODY_EXPRESSION,
            Rule::LogicalOr => &BODY_LOGICAL_OR,
            Rule::Conjunction => &BODY_CONJUNCTION,
            Rule::LogicalAnd => &BODY_LOGICAL_AND,
            Rule::Comparison => &BODY_COMPARISON,
            Rule::ComparisonOperator => &BODY_COMPARISON_OPERATOR,
            Rule::Equal => &BODY_EQUAL,
            Rule::NotEqual => &BODY_NOT_EQUAL,
            Rule::Less => &BODY_LESS,
            Rule::LessEqual => &BODY_LESS_EQUAL,
            Rule::Greater => &BODY_GREATER,
            Rule::GreaterEqual => &BODY_GREATER_EQUAL,
            Rule::SignedLess => &BODY_SIGNED_LESS,
            Rule::SignedLessEqual => &BODY_SIGNED_LESS_EQUAL,
            Rule::SignedGreater => &BODY_SIGNED_GREATER,
            Rule::SignedGreaterEqual => &BODY_SIGNED_GREATER_EQUAL,
            Rule::BitOr => &BODY_BIT_OR,
            Rule::Or => &BODY_OR,
            Rule::BitXor => &BODY_BIT_XOR,
            Rule::Xor => &BODY_XOR,
            Rule::BitAnd => &BODY_BIT_AND,
            Rule::And => &BODY_AND,
            Rule::Shift => &BODY_SHIFT,
            Rule::ShiftOperator => &BODY_SHIFT_OPERATOR,
            Rule::ShiftLeft => &BODY_SHIFT_LEFT,
            Rule::ShiftRight => &BODY_SHIFT_RIGHT,
            Rule::ArithmeticShiftRight => &BODY_ARITHMETIC_SHIFT_RIGHT,
            Rule::Sum => &BODY_SUM,
            Rule::SumOperator => &BODY_SUM_OPERATOR,
            Rule::Plus => &BODY_PLUS,
            Rule::Minus => &BODY_MINUS,
            Rule::Product => &BODY_PRODUCT,
            Rule::Cast => &BODY_CAST,
            Rule::CastType => &BODY_CAST_TYPE,
            Rule::ProductOperator => &BODY_PRODUCT_OPERATOR,
            Rule::Times => &BODY_TIMES,
            Rule::HighTimes => &BODY_HIGH_TIMES,
            Rule::SignedHighTimes => &BODY_SIGNED_HIGH_TIMES,
            Rule::Divide => &BODY_DIVIDE,
            Rule::Remainder => &BODY_REMAINDER,
            Rule::SignedDivide => &BODY_SIGNED_DIVIDE,
            Rule::SignedRemainder => &BODY_SIGNED_REMAINDER,
            Rule::Unary => &BODY_UNARY,
            Rule::PrefixOperator => &BODY_PREFIX_OPERATOR,
            Rule::Not => &BODY_NOT,
            Rule::Complement => &BODY_COMPLEMENT,
            Rule::Primary => &BODY_PRIMARY,
            Rule::FixedMul => &BODY_FIXED_MUL,
            Rule::SimdSplat => &BODY_SIMD_SPLAT,
            Rule::OldValue => &BODY_OLD_VALUE,
            Rule::DeclassifyValue => &BODY_DECLASSIFY_VALUE,
            Rule::LaneOperation => &BODY_LANE_OPERATION,
            Rule::LaneName => &BODY_LANE_NAME,
            Rule::LaneUdiv => &BODY_LANE_UDIV,
            Rule::LaneUrem => &BODY_LANE_UREM,
            Rule::LaneSdiv => &BODY_LANE_SDIV,
            Rule::LaneSrem => &BODY_LANE_SREM,
            Rule::LaneUmulhi => &BODY_LANE_UMULHI,
            Rule::LaneSmulhi => &BODY_LANE_SMULHI,
            Rule::MemoryRead => &BODY_MEMORY_READ,
            Rule::ArrayRead => &BODY_ARRAY_READ,
            Rule::ByteLiteralRead => &BODY_BYTE_LITERAL_READ,
            Rule::ByteLength => &BODY_BYTE_LENGTH,
            Rule::LeftParenthesis => &BODY_LEFT_PARENTHESIS,
            Rule::RightParenthesis => &BODY_RIGHT_PARENTHESIS,
            Rule::ModernProgram => &BODY_MODERN_PROGRAM,
            Rule::ModernItem => &BODY_MODERN_ITEM,
            Rule::RegionDefinition => &BODY_REGION_DEFINITION,
            Rule::Architecture => &BODY_ARCHITECTURE,
            Rule::TwoPhaseArchitecture => &BODY_TWO_PHASE_ARCHITECTURE,
            Rule::StreamType => &BODY_STREAM_TYPE,
            Rule::RegionState => &BODY_REGION_STATE,
            Rule::ChannelDeclaration => &BODY_CHANNEL_DECLARATION,
            Rule::ChannelStatement => &BODY_CHANNEL_STATEMENT,
            Rule::LawDefinition => &BODY_LAW_DEFINITION,
            Rule::ProofDefinition => &BODY_PROOF_DEFINITION,
            Rule::ImplBlock => &BODY_IMPL_BLOCK,
            Rule::ImplTraitHeader => &BODY_IMPL_TRAIT_HEADER,
            Rule::ImplItem => &BODY_IMPL_ITEM,
            Rule::TraitDefinition => &BODY_TRAIT_DEFINITION,
            Rule::TraitItem => &BODY_TRAIT_ITEM,
            Rule::TraitConstItem => &BODY_TRAIT_CONST_ITEM,
            Rule::TraitConstFnItem => &BODY_TRAIT_CONST_FN_ITEM,
            Rule::TraitMethodItem => &BODY_TRAIT_METHOD_ITEM,
            Rule::ModernModuleHeader => &BODY_MODERN_MODULE_HEADER,
            Rule::ModernEdition => &BODY_MODERN_EDITION,
            Rule::ModernImport => &BODY_MODERN_IMPORT,
            Rule::ModernDeclaration => &BODY_MODERN_DECLARATION,
            Rule::ModernBoundary => &BODY_MODERN_BOUNDARY,
            Rule::ModernConstDeclaration => &BODY_MODERN_CONST_DECLARATION,
            Rule::ConstArrayLiteral => &BODY_CONST_ARRAY_LITERAL,
            Rule::ConstArrayValue => &BODY_CONST_ARRAY_VALUE,
            Rule::ConstValueContinuation => &BODY_CONST_VALUE_CONTINUATION,
            Rule::ConstRecordLiteral => &BODY_CONST_RECORD_LITERAL,
            Rule::ConstExpressionRecord => &BODY_CONST_EXPRESSION_RECORD,
            Rule::ConstRecordEntries => &BODY_CONST_RECORD_ENTRIES,
            Rule::ConstRecordTail => &BODY_CONST_RECORD_TAIL,
            Rule::ConstRecordField => &BODY_CONST_RECORD_FIELD,
            Rule::ConstExplicitField => &BODY_CONST_EXPLICIT_FIELD,
            Rule::ConstShorthandField => &BODY_CONST_SHORTHAND_FIELD,
            Rule::ConstRecordUpdate => &BODY_CONST_RECORD_UPDATE,
            Rule::ConstTupleLiteral => &BODY_CONST_TUPLE_LITERAL,
            Rule::ConstExpressionArray => &BODY_CONST_EXPRESSION_ARRAY,
            Rule::ConstIfExpression => &BODY_CONST_IF_EXPRESSION,
            Rule::ConstMatchExpression => &BODY_CONST_MATCH_EXPRESSION,
            Rule::ConstMatchExprArm => &BODY_CONST_MATCH_EXPR_ARM,
            Rule::MatchGuard => &BODY_MATCH_GUARD,
            Rule::ConstMatch => &BODY_CONST_MATCH,
            Rule::ConstMatchArm => &BODY_CONST_MATCH_ARM,
            Rule::ConstFunction => &BODY_CONST_FUNCTION,
            Rule::ConstFunctionParameters => &BODY_CONST_FUNCTION_PARAMETERS,
            Rule::ConstFunctionParameter => &BODY_CONST_FUNCTION_PARAMETER,
            Rule::ConstReceiverParameter => &BODY_CONST_RECEIVER_PARAMETER,
            Rule::ConstBlock => &BODY_CONST_BLOCK,
            Rule::ConstStatement => &BODY_CONST_STATEMENT,
            Rule::ConstLet => &BODY_CONST_LET,
            Rule::ConstBindingPattern => &BODY_CONST_BINDING_PATTERN,
            Rule::ConstNamePattern => &BODY_CONST_NAME_PATTERN,
            Rule::ConstTuplePattern => &BODY_CONST_TUPLE_PATTERN,
            Rule::ConstArrayPattern => &BODY_CONST_ARRAY_PATTERN,
            Rule::ConstStructPattern => &BODY_CONST_STRUCT_PATTERN,
            Rule::ConstFieldPattern => &BODY_CONST_FIELD_PATTERN,
            Rule::ConstAssignment => &BODY_CONST_ASSIGNMENT,
            Rule::ConstAssignmentOperator => &BODY_CONST_ASSIGNMENT_OPERATOR,
            Rule::MultiplyAssign => &BODY_MULTIPLY_ASSIGN,
            Rule::DivideAssign => &BODY_DIVIDE_ASSIGN,
            Rule::RemainderAssign => &BODY_REMAINDER_ASSIGN,
            Rule::AndAssign => &BODY_AND_ASSIGN,
            Rule::OrAssign => &BODY_OR_ASSIGN,
            Rule::ShiftLeftAssign => &BODY_SHIFT_LEFT_ASSIGN,
            Rule::ShiftRightAssign => &BODY_SHIFT_RIGHT_ASSIGN,
            Rule::ConstIf => &BODY_CONST_IF,
            Rule::ConstFor => &BODY_CONST_FOR,
            Rule::ConstIterable => &BODY_CONST_ITERABLE,
            Rule::ConstWhile => &BODY_CONST_WHILE,
            Rule::ConstBreak => &BODY_CONST_BREAK,
            Rule::ConstContinue => &BODY_CONST_CONTINUE,
            Rule::ConstReturn => &BODY_CONST_RETURN,
            Rule::ConstAssert => &BODY_CONST_ASSERT,
            Rule::ConstAssertStatement => &BODY_CONST_ASSERT_STATEMENT,
            Rule::ConstCall => &BODY_CONST_CALL,
            Rule::ConstFieldReceiver => &BODY_CONST_FIELD_RECEIVER,
            Rule::ConstIndexStep => &BODY_CONST_INDEX_STEP,
            Rule::ConstFieldStep => &BODY_CONST_FIELD_STEP,
            Rule::ConstReceiver => &BODY_CONST_RECEIVER,
            Rule::ConstMethodSuffix => &BODY_CONST_METHOD_SUFFIX,
            Rule::ConstPostfixSuffix => &BODY_CONST_POSTFIX_SUFFIX,
            Rule::ConstComprehension => &BODY_CONST_COMPREHENSION,
            Rule::Visibility => &BODY_VISIBILITY,
            Rule::EffectClause => &BODY_EFFECT_CLAUSE,
            Rule::NeedsClause => &BODY_NEEDS_CLAUSE,
            Rule::FailsClause => &BODY_FAILS_CLAUSE,
            Rule::EffectList => &BODY_EFFECT_LIST,
            Rule::ModernTypedDeclaration => &BODY_MODERN_TYPED_DECLARATION,
            Rule::TypeAlias => &BODY_TYPE_ALIAS,
            Rule::ModernScalarType => &BODY_MODERN_SCALAR_TYPE,
            Rule::TupleIndex => &BODY_TUPLE_INDEX,
            Rule::ModernTupleType => &BODY_MODERN_TUPLE_TYPE,
            Rule::ModernTupleVariant => &BODY_MODERN_TUPLE_VARIANT,
            Rule::ModernLet => &BODY_MODERN_LET,
            Rule::ModernType => &BODY_MODERN_TYPE,
            Rule::ModernSimdType => &BODY_MODERN_SIMD_TYPE,
            Rule::ModernArrayType => &BODY_MODERN_ARRAY_TYPE,
            Rule::ModernNamedType => &BODY_MODERN_NAMED_TYPE,
            Rule::TypeConstArguments => &BODY_TYPE_CONST_ARGUMENTS,
            Rule::ModernStructDefinition => &BODY_MODERN_STRUCT_DEFINITION,
            Rule::ModernFields => &BODY_MODERN_FIELDS,
            Rule::ModernField => &BODY_MODERN_FIELD,
            Rule::ModernEnumDefinition => &BODY_MODERN_ENUM_DEFINITION,
            Rule::ModernEnumVariant => &BODY_MODERN_ENUM_VARIANT,
            Rule::ModernRecordVariant => &BODY_MODERN_RECORD_VARIANT,
            Rule::ModernVariantField => &BODY_MODERN_VARIANT_FIELD,
            Rule::ModernProcedure => &BODY_MODERN_PROCEDURE,
            Rule::ModernProcedureHead => &BODY_MODERN_PROCEDURE_HEAD,
            Rule::ModernParameterList => &BODY_MODERN_PARAMETER_LIST,
            Rule::ReceiverParameter => &BODY_RECEIVER_PARAMETER,
            Rule::ModernParameter => &BODY_MODERN_PARAMETER,
            Rule::ModernSliceType => &BODY_MODERN_SLICE_TYPE,
            Rule::ModernBlock => &BODY_MODERN_BLOCK,
            Rule::ModernStatement => &BODY_MODERN_STATEMENT,
            Rule::SwapStatement => &BODY_SWAP_STATEMENT,
            Rule::LaneRotateStatement => &BODY_LANE_ROTATE_STATEMENT,
            Rule::LaneRotateLeft => &BODY_LANE_ROTATE_LEFT,
            Rule::LaneRotateRight => &BODY_LANE_ROTATE_RIGHT,
            Rule::SwapLanesStatement => &BODY_SWAP_LANES_STATEMENT,
            Rule::LaneSwapOp => &BODY_LANE_SWAP_OP,
            Rule::RetagStatement => &BODY_RETAG_STATEMENT,
            Rule::ThinArrow => &BODY_THIN_ARROW,
            Rule::MethodTarget => &BODY_METHOD_TARGET,
            Rule::AssociatedTarget => &BODY_ASSOCIATED_TARGET,
            Rule::ModernCall => &BODY_MODERN_CALL,
            Rule::ModernUncall => &BODY_MODERN_UNCALL,
            Rule::ModernArgumentList => &BODY_MODERN_ARGUMENT_LIST,
            Rule::ModernIf => &BODY_MODERN_IF,
            Rule::ModernIfLet => &BODY_MODERN_IF_LET,
            Rule::ModernConditional => &BODY_MODERN_CONDITIONAL,
            Rule::ModernMatch => &BODY_MODERN_MATCH,
            Rule::ModernMatchArm => &BODY_MODERN_MATCH_ARM,
            Rule::ModernMatchPattern => &BODY_MODERN_MATCH_PATTERN,
            Rule::ModernPatternAlternative => &BODY_MODERN_PATTERN_ALTERNATIVE,
            Rule::ScalarPatternRange => &BODY_SCALAR_PATTERN_RANGE,
            Rule::ScalarPatternAtom => &BODY_SCALAR_PATTERN_ATOM,
            Rule::ModernRecordPattern => &BODY_MODERN_RECORD_PATTERN,
            Rule::ModernLoop => &BODY_MODERN_LOOP,
            Rule::ModernWith => &BODY_MODERN_WITH,
            Rule::ModernLocal => &BODY_MODERN_LOCAL,
            Rule::ModernFor => &BODY_MODERN_FOR,
            Rule::ModernForRange => &BODY_MODERN_FOR_RANGE,
            Rule::RangeModifiers => &BODY_RANGE_MODIFIERS,
            Rule::StepBy => &BODY_STEP_BY,
            Rule::ReverseRange => &BODY_REVERSE_RANGE,
            Rule::ExclusiveRange => &BODY_EXCLUSIVE_RANGE,
            Rule::InclusiveRange => &BODY_INCLUSIVE_RANGE,
            Rule::Layout => &BODY_LAYOUT,
            Rule::WhiteSpace => &BODY_WHITE_SPACE,
            Rule::Comment => &BODY_COMMENT,
            Rule::Identifier => &BODY_IDENTIFIER,
            Rule::Name => &BODY_NAME,
            Rule::StringLiteral => &BODY_STRING_LITERAL,
            Rule::StringChar => &BODY_STRING_CHAR,
            Rule::CharacterLiteral => &BODY_CHARACTER_LITERAL,
            Rule::ByteStringLiteral => &BODY_BYTE_STRING_LITERAL,
            Rule::LiteralEscape => &BODY_LITERAL_ESCAPE,
            Rule::CharacterEscape => &BODY_CHARACTER_ESCAPE,
            Rule::ByteStringEscape => &BODY_BYTE_STRING_ESCAPE,
            Rule::CharacterByte => &BODY_CHARACTER_BYTE,
            Rule::StringByte => &BODY_STRING_BYTE,
            Rule::Number => &BODY_NUMBER,
            Rule::HexLiteral => &BODY_HEX_LITERAL,
            Rule::BinaryLiteral => &BODY_BINARY_LITERAL,
            Rule::DecimalLiteral => &BODY_DECIMAL_LITERAL,
            Rule::BinaryDigit => &BODY_BINARY_DIGIT,
            Rule::HexDigit => &BODY_HEX_DIGIT,
            Rule::Digit => &BODY_DIGIT,
            Rule::Letter => &BODY_LETTER,
            Rule::ConstParameters => &BODY_CONST_PARAMETERS,
            Rule::ConstParameter => &BODY_CONST_PARAMETER,
            Rule::TypeParameter => &BODY_TYPE_PARAMETER,
            Rule::TraitBounds => &BODY_TRAIT_BOUNDS,
            Rule::TraitBound => &BODY_TRAIT_BOUND,
            Rule::ConstArguments => &BODY_CONST_ARGUMENTS,
            Rule::ScalarLimit => &BODY_SCALAR_LIMIT,
            Rule::StepKeyword => &BODY_STEP_KEYWORD,
        }
    }

    /// The terminal that is the whole body of the production, if one is.
    pub const fn terminal(self) -> Option<&'static str> {
        match self {
            Rule::SecretQualifier => Some("secret"),
            Rule::TypeBool => Some("bool"),
            Rule::TypeI8 => Some("i8"),
            Rule::TypeU8 => Some("u8"),
            Rule::TypeI16 => Some("i16"),
            Rule::TypeU16 => Some("u16"),
            Rule::TypeI32 => Some("i32"),
            Rule::TypeU32 => Some("u32"),
            Rule::TypeI64 => Some("i64"),
            Rule::TypeU64 => Some("u64"),
            Rule::TypeQ16 => Some("q16"),
            Rule::TypeQ32 => Some("q32"),
            Rule::LeftBrace => Some("{"),
            Rule::RightBrace => Some("}"),
            Rule::Dot => Some("."),
            Rule::Hash => Some("#"),
            Rule::MutableQualifier => Some("mut"),
            Rule::Comma => Some(","),
            Rule::Semicolon => Some(";"),
            Rule::SkipStatement => Some("skip"),
            Rule::AddAssign => Some("+="),
            Rule::SubtractAssign => Some("-="),
            Rule::XorAssign => Some("^="),
            Rule::RotateLeftAssign => Some("rotl="),
            Rule::RotateRightAssign => Some("rotr="),
            Rule::SwapOperator => Some("<=>"),
            Rule::Memory => Some("m"),
            Rule::LeftBracket => Some("["),
            Rule::RightBracket => Some("]"),
            Rule::Park => Some("park"),
            Rule::ParkZero => Some("parkz"),
            Rule::Wake => Some("wake"),
            Rule::WakeZero => Some("wakez"),
            Rule::InputExchange => Some("in_exch"),
            Rule::InputEnd => Some("in_end"),
            Rule::OutputCommit => Some("out_commit"),
            Rule::NamespaceSeparator => Some("::"),
            Rule::Arrow => Some("=>"),
            Rule::Assign => Some("="),
            Rule::Colon => Some(":"),
            Rule::LogicalOr => Some("||"),
            Rule::LogicalAnd => Some("&&"),
            Rule::Equal => Some("=="),
            Rule::NotEqual => Some("!="),
            Rule::Less => Some("<"),
            Rule::LessEqual => Some("<="),
            Rule::Greater => Some(">"),
            Rule::GreaterEqual => Some(">="),
            Rule::SignedLess => Some("<$"),
            Rule::SignedLessEqual => Some("<=$"),
            Rule::SignedGreater => Some(">$"),
            Rule::SignedGreaterEqual => Some(">=$"),
            Rule::Or => Some("|"),
            Rule::Xor => Some("^"),
            Rule::And => Some("&"),
            Rule::ShiftLeft => Some("<<"),
            Rule::ShiftRight => Some(">>"),
            Rule::ArithmeticShiftRight => Some(">>$"),
            Rule::Plus => Some("+"),
            Rule::Minus => Some("-"),
            Rule::Times => Some("*"),
            Rule::HighTimes => Some("*^"),
            Rule::SignedHighTimes => Some("*^$"),
            Rule::Divide => Some("/"),
            Rule::Remainder => Some("%"),
            Rule::SignedDivide => Some("/$"),
            Rule::SignedRemainder => Some("%$"),
            Rule::Not => Some("!"),
            Rule::Complement => Some("~"),
            Rule::LaneUdiv => Some("udiv64"),
            Rule::LaneUrem => Some("urem64"),
            Rule::LaneSdiv => Some("sdiv64"),
            Rule::LaneSrem => Some("srem64"),
            Rule::LaneUmulhi => Some("umulhi64"),
            Rule::LaneSmulhi => Some("smulhi64"),
            Rule::LeftParenthesis => Some("("),
            Rule::RightParenthesis => Some(")"),
            Rule::TwoPhaseArchitecture => Some("2lal"),
            Rule::StreamType => Some("Stream"),
            Rule::MultiplyAssign => Some("*="),
            Rule::DivideAssign => Some("/="),
            Rule::RemainderAssign => Some("%="),
            Rule::AndAssign => Some("&="),
            Rule::OrAssign => Some("|="),
            Rule::ShiftLeftAssign => Some("<<="),
            Rule::ShiftRightAssign => Some(">>="),
            Rule::ConstBreak => Some("break"),
            Rule::ConstContinue => Some("continue"),
            Rule::Visibility => Some("pub"),
            Rule::LaneRotateLeft => Some("rotl_lanes"),
            Rule::LaneRotateRight => Some("rotr_lanes"),
            Rule::LaneSwapOp => Some("swap_lanes"),
            Rule::ThinArrow => Some("->"),
            Rule::ExclusiveRange => Some(".."),
            Rule::InclusiveRange => Some("..="),
            Rule::StepKeyword => Some("step_by"),
            _ => None,
        }
    }
}

static BODY_PROGRAM: Node = Node::Seq(&[Node::Ref(Rule::ModuleHeader), Node::Ref(Rule::Procedure), Node::Rep(&Node::Ref(Rule::Procedure))]);
static BODY_MODULE_HEADER: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::EditionDeclaration)), Node::Rep(&Node::Ref(Rule::ImportDeclaration)), Node::Rep(&Node::Ref(Rule::Declaration))]);
static BODY_EDITION_DECLARATION: Node = Node::Seq(&[Node::Term("edition"), Node::Ref(Rule::StringLiteral)]);
static BODY_IMPORT_DECLARATION: Node = Node::Seq(&[Node::Term("import"), Node::Ref(Rule::StringLiteral), Node::Opt(&Node::Seq(&[Node::Term("as"), Node::Ref(Rule::Identifier)]))]);
static BODY_QUALIFIED_NAME: Node = Node::Seq(&[Node::Ref(Rule::Identifier), Node::Rep(&Node::Seq(&[Node::Ref(Rule::NamespaceSeparator), Node::Ref(Rule::Identifier)]))]);
static BODY_DECLARATION: Node = Node::Alt(&[Node::Ref(Rule::ConstAssert), Node::Ref(Rule::ConstDeclaration), Node::Ref(Rule::EnumDefinition), Node::Ref(Rule::StructDefinition), Node::Ref(Rule::EnumDeclaration), Node::Ref(Rule::StructDeclaration), Node::Ref(Rule::ArrayDeclaration), Node::Ref(Rule::VariableDeclaration)]);
static BODY_CONST_DECLARATION: Node = Node::Seq(&[Node::Term("const"), Node::Ref(Rule::Identifier), Node::Ref(Rule::Assign), Node::Ref(Rule::Expression)]);
static BODY_CONST_WORD: Node = Node::Seq(&[Node::Ref(Rule::ConstXor), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Or), Node::Ref(Rule::ConstXor)]))]);
static BODY_CONST_XOR: Node = Node::Seq(&[Node::Ref(Rule::ConstAnd), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Xor), Node::Ref(Rule::ConstAnd)]))]);
static BODY_CONST_AND: Node = Node::Seq(&[Node::Ref(Rule::ConstSum), Node::Rep(&Node::Seq(&[Node::Ref(Rule::And), Node::Ref(Rule::ConstSum)]))]);
static BODY_CONST_SUM: Node = Node::Seq(&[Node::Ref(Rule::ConstProduct), Node::Rep(&Node::Seq(&[Node::Alt(&[Node::Ref(Rule::Plus), Node::Ref(Rule::Minus)]), Node::Ref(Rule::ConstProduct)]))]);
static BODY_CONST_PRODUCT: Node = Node::Seq(&[Node::Ref(Rule::ConstCast), Node::Rep(&Node::Seq(&[Node::Alt(&[Node::Ref(Rule::Times), Node::Ref(Rule::Divide), Node::Ref(Rule::Remainder)]), Node::Ref(Rule::ConstCast)]))]);
static BODY_CONST_CAST: Node = Node::Seq(&[Node::Ref(Rule::ConstUnary), Node::Rep(&Node::Seq(&[Node::Term("as"), Node::Ref(Rule::CastType)]))]);
static BODY_CONST_UNARY: Node = Node::Alt(&[Node::Seq(&[Node::Alt(&[Node::Ref(Rule::Minus), Node::Ref(Rule::Complement)]), Node::Ref(Rule::ConstUnary)]), Node::Ref(Rule::ConstAtom)]);
static BODY_CONST_ATOM: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::Number), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Ref(Rule::CharacterLiteral), Node::Ref(Rule::ByteLength), Node::Ref(Rule::FixedMul), Node::Ref(Rule::ConstCall), Node::Seq(&[Node::Ref(Rule::ScalarLimit), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Ref(Rule::AssociatedTarget), Node::Ref(Rule::QualifiedName), Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Expression), Node::Ref(Rule::RightParenthesis), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))])]);
static BODY_ENUM_DEFINITION: Node = Node::Seq(&[Node::Term("enum"), Node::Ref(Rule::Identifier), Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Seq(&[Node::Ref(Rule::EnumVariant), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::EnumVariant)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightBrace)]);
static BODY_ENUM_VARIANT: Node = Node::Seq(&[Node::Ref(Rule::Identifier), Node::Opt(&Node::Alt(&[Node::Ref(Rule::TupleVariant), Node::Ref(Rule::RecordVariant)]))]);
static BODY_TUPLE_VARIANT: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::ScalarType), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ScalarType)])), Node::Ref(Rule::RightParenthesis)]);
static BODY_RECORD_VARIANT: Node = Node::Seq(&[Node::Ref(Rule::LeftBrace), Node::Ref(Rule::VariantField), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::VariantField)])), Node::Ref(Rule::RightBrace)]);
static BODY_VARIANT_FIELD: Node = Node::Seq(&[Node::Ref(Rule::ScalarType), Node::Ref(Rule::Identifier)]);
static BODY_ENUM_DECLARATION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Term("enum"), Node::Ref(Rule::QualifiedName), Node::Ref(Rule::Identifier)]);
static BODY_STRUCT_DEFINITION: Node = Node::Seq(&[Node::Term("struct"), Node::Ref(Rule::Identifier), Node::Ref(Rule::LeftBrace), Node::Ref(Rule::FieldList), Node::Ref(Rule::RightBrace)]);
static BODY_FIELD_LIST: Node = Node::Seq(&[Node::Ref(Rule::FieldDeclaration), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::FieldDeclaration)]))]);
static BODY_FIELD_DECLARATION: Node = Node::Alt(&[Node::Ref(Rule::ArrayDeclaration), Node::Ref(Rule::EnumDeclaration), Node::Ref(Rule::StructDeclaration), Node::Ref(Rule::VariableDeclaration)]);
static BODY_STRUCT_DECLARATION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Term("struct"), Node::Ref(Rule::QualifiedName), Node::Ref(Rule::Identifier)]);
static BODY_ARRAY_DECLARATION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Term("array"), Node::Opt(&Node::Ref(Rule::ScalarType)), Node::Ref(Rule::Identifier), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::ConstWord), Node::Ref(Rule::RightBracket)]);
static BODY_VARIABLE_DECLARATION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Opt(&Node::Ref(Rule::ScalarType)), Node::Ref(Rule::Identifier)]);
static BODY_SECRET_QUALIFIER: Node = Node::Term("secret");
static BODY_SCALAR_TYPE: Node = Node::Alt(&[Node::Ref(Rule::TypeBool), Node::Ref(Rule::TypeI8), Node::Ref(Rule::TypeU8), Node::Ref(Rule::TypeI16), Node::Ref(Rule::TypeU16), Node::Ref(Rule::TypeI32), Node::Ref(Rule::TypeU32), Node::Ref(Rule::TypeI64), Node::Ref(Rule::TypeU64), Node::Seq(&[Node::Special(Special::ModernEdition), Node::Alt(&[Node::Ref(Rule::TypeQ16), Node::Ref(Rule::TypeQ32)])])]);
static BODY_TYPE_BOOL: Node = Node::Term("bool");
static BODY_TYPE_I8: Node = Node::Term("i8");
static BODY_TYPE_U8: Node = Node::Term("u8");
static BODY_TYPE_I16: Node = Node::Term("i16");
static BODY_TYPE_U16: Node = Node::Term("u16");
static BODY_TYPE_I32: Node = Node::Term("i32");
static BODY_TYPE_U32: Node = Node::Term("u32");
static BODY_TYPE_I64: Node = Node::Term("i64");
static BODY_TYPE_U64: Node = Node::Term("u64");
static BODY_TYPE_Q16: Node = Node::Term("q16");
static BODY_TYPE_Q32: Node = Node::Term("q32");
static BODY_LEFT_BRACE: Node = Node::Term("{");
static BODY_RIGHT_BRACE: Node = Node::Term("}");
static BODY_DOT: Node = Node::Term(".");
static BODY_PROCEDURE: Node = Node::Seq(&[Node::Rep(&Node::Ref(Rule::Attribute)), Node::Term("procedure"), Node::Ref(Rule::QualifiedName), Node::Opt(&Node::Ref(Rule::ParameterList)), Node::Rep(&Node::Ref(Rule::ContractClause)), Node::Ref(Rule::Statements)]);
static BODY_ATTRIBUTE: Node = Node::Seq(&[Node::Ref(Rule::Hash), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Identifier), Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::AttributeArgs), Node::Ref(Rule::RightParenthesis), Node::Ref(Rule::RightBracket)]);
static BODY_ATTRIBUTE_ARGS: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::BudgetLimit), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::BudgetLimit)]))]), Node::Ref(Rule::Identifier)]);
static BODY_BUDGET_LIMIT: Node = Node::Seq(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::LessEqual), Node::Ref(Rule::ConstWord)]);
static BODY_HASH: Node = Node::Term("#");
static BODY_PARAMETER_LIST: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Parameter), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Parameter)])), Node::Ref(Rule::RightParenthesis)]);
static BODY_PARAMETER: Node = Node::Alt(&[Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Ref(Rule::And), Node::Ref(Rule::MutableQualifier), Node::Ref(Rule::ParameterDeclaration)]), Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Ref(Rule::And), Node::Ref(Rule::ParameterDeclaration)]), Node::Ref(Rule::ParameterDeclaration)]);
static BODY_PARAMETER_DECLARATION: Node = Node::Alt(&[Node::Ref(Rule::SliceDeclaration), Node::Ref(Rule::ArrayDeclaration), Node::Ref(Rule::EnumDeclaration), Node::Ref(Rule::StructDeclaration), Node::Ref(Rule::VariableDeclaration)]);
static BODY_SLICE_DECLARATION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Term("array"), Node::Opt(&Node::Ref(Rule::ScalarType)), Node::Ref(Rule::Identifier), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::RightBracket)]);
static BODY_MUTABLE_QUALIFIER: Node = Node::Term("mut");
static BODY_COMMA: Node = Node::Term(",");
static BODY_CONTRACT_CLAUSE: Node = Node::Alt(&[Node::Ref(Rule::RequiresClause), Node::Ref(Rule::EnsuresClause)]);
static BODY_REQUIRES_CLAUSE: Node = Node::Seq(&[Node::Term("requires"), Node::Ref(Rule::ContractCondition)]);
static BODY_ENSURES_CLAUSE: Node = Node::Seq(&[Node::Term("ensures"), Node::Ref(Rule::ContractCondition)]);
static BODY_CONTRACT_CONDITION: Node = Node::Alt(&[Node::Ref(Rule::Update), Node::Ref(Rule::Swap), Node::Ref(Rule::ContractAssignment), Node::Ref(Rule::Expression)]);
static BODY_CONTRACT_ASSIGNMENT: Node = Node::Seq(&[Node::Ref(Rule::Place), Node::Ref(Rule::Assign), Node::Ref(Rule::Expression)]);
static BODY_STATEMENTS: Node = Node::Seq(&[Node::Ref(Rule::Statement), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Semicolon), Node::Ref(Rule::Statement)]))]);
static BODY_SEMICOLON: Node = Node::Term(";");
static BODY_STATEMENT: Node = Node::Alt(&[Node::Ref(Rule::SkipStatement), Node::Ref(Rule::MemoryExchange), Node::Ref(Rule::MemoryXor), Node::Ref(Rule::ArrayExchange), Node::Ref(Rule::ArrayXor), Node::Ref(Rule::ArrayUpdate), Node::Ref(Rule::Update), Node::Ref(Rule::Swap), Node::Ref(Rule::ParkStatement), Node::Ref(Rule::WakeStatement), Node::Ref(Rule::BurnStatement), Node::Ref(Rule::InExchStatement), Node::Ref(Rule::InEndStatement), Node::Ref(Rule::OutCommitStatement), Node::Ref(Rule::AssertStatement), Node::Ref(Rule::IfStatement), Node::Ref(Rule::MatchStatement), Node::Ref(Rule::CallStatement), Node::Ref(Rule::UncallStatement), Node::Ref(Rule::LoopStatement), Node::Ref(Rule::LocalStatement), Node::Ref(Rule::ForStatement), Node::Ref(Rule::WithStatement), Node::Ref(Rule::LetStatement)]);
static BODY_SKIP_STATEMENT: Node = Node::Term("skip");
static BODY_RECORD_FIELD_READ: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::QualifiedName), Node::Ref(Rule::Dot), Node::Alt(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::TupleIndex)]), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Dot), Node::Alt(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::TupleIndex)])]))]);
static BODY_PLACE: Node = Node::Seq(&[Node::Ref(Rule::QualifiedName), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Dot), Node::Alt(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::TupleIndex)])]))]);
static BODY_UPDATE: Node = Node::Seq(&[Node::Ref(Rule::Place), Node::Ref(Rule::UpdateOperator), Node::Ref(Rule::Expression)]);
static BODY_UPDATE_OPERATOR: Node = Node::Alt(&[Node::Ref(Rule::AddAssign), Node::Ref(Rule::SubtractAssign), Node::Ref(Rule::XorAssign), Node::Ref(Rule::RotateLeftAssign), Node::Ref(Rule::RotateRightAssign)]);
static BODY_ADD_ASSIGN: Node = Node::Term("+=");
static BODY_SUBTRACT_ASSIGN: Node = Node::Term("-=");
static BODY_XOR_ASSIGN: Node = Node::Term("^=");
static BODY_ROTATE_LEFT_ASSIGN: Node = Node::Term("rotl=");
static BODY_ROTATE_RIGHT_ASSIGN: Node = Node::Term("rotr=");
static BODY_SWAP: Node = Node::Seq(&[Node::Ref(Rule::Place), Node::Ref(Rule::SwapOperator), Node::Ref(Rule::Place)]);
static BODY_SWAP_OPERATOR: Node = Node::Term("<=>");
static BODY_MEMORY_EXCHANGE: Node = Node::Seq(&[Node::Ref(Rule::Place), Node::Ref(Rule::SwapOperator), Node::Ref(Rule::MemoryWord)]);
static BODY_MEMORY_XOR: Node = Node::Seq(&[Node::Ref(Rule::Place), Node::Ref(Rule::XorAssign), Node::Ref(Rule::MemoryWord)]);
static BODY_MEMORY_WORD: Node = Node::Seq(&[Node::Ref(Rule::Memory), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket)]);
static BODY_MEMORY: Node = Node::Term("m");
static BODY_LEFT_BRACKET: Node = Node::Term("[");
static BODY_RIGHT_BRACKET: Node = Node::Term("]");
static BODY_ARRAY_EXCHANGE: Node = Node::Seq(&[Node::Ref(Rule::Place), Node::Ref(Rule::SwapOperator), Node::Ref(Rule::ArrayElement)]);
static BODY_INDEXED_SWAP: Node = Node::Seq(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::SwapOperator), Node::Alt(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::Place)])]);
static BODY_ARRAY_XOR: Node = Node::Seq(&[Node::Ref(Rule::Place), Node::Ref(Rule::XorAssign), Node::Ref(Rule::ArrayElement), Node::Except(&Node::Opt(&Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::ConstValueContinuation)])), &Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::ConstValueContinuation)]))]);
static BODY_ARRAY_UPDATE: Node = Node::Seq(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::UpdateOperator), Node::Ref(Rule::Expression)]);
static BODY_ARRAY_ELEMENT: Node = Node::Seq(&[Node::Alt(&[Node::Ref(Rule::AssociatedTarget), Node::Ref(Rule::Place)]), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket), Node::Rep(&Node::Seq(&[Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket)])), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Dot), Node::Alt(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::TupleIndex)])]))]);
static BODY_PARK_STATEMENT: Node = Node::Seq(&[Node::Ref(Rule::ParkOperator), Node::Ref(Rule::Place)]);
static BODY_PARK_OPERATOR: Node = Node::Alt(&[Node::Ref(Rule::Park), Node::Ref(Rule::ParkZero)]);
static BODY_PARK: Node = Node::Term("park");
static BODY_PARK_ZERO: Node = Node::Term("parkz");
static BODY_WAKE_STATEMENT: Node = Node::Seq(&[Node::Ref(Rule::WakeOperator), Node::Ref(Rule::Place)]);
static BODY_WAKE_OPERATOR: Node = Node::Alt(&[Node::Ref(Rule::Wake), Node::Ref(Rule::WakeZero)]);
static BODY_WAKE: Node = Node::Term("wake");
static BODY_WAKE_ZERO: Node = Node::Term("wakez");
static BODY_BURN_STATEMENT: Node = Node::Seq(&[Node::Term("burn"), Node::Ref(Rule::Place)]);
static BODY_IN_EXCH_STATEMENT: Node = Node::Seq(&[Node::Ref(Rule::InputExchange), Node::Ref(Rule::Place)]);
static BODY_INPUT_EXCHANGE: Node = Node::Term("in_exch");
static BODY_IN_END_STATEMENT: Node = Node::Seq(&[Node::Ref(Rule::InputEnd), Node::Ref(Rule::Place)]);
static BODY_INPUT_END: Node = Node::Term("in_end");
static BODY_OUT_COMMIT_STATEMENT: Node = Node::Seq(&[Node::Ref(Rule::OutputCommit), Node::Ref(Rule::Place)]);
static BODY_OUTPUT_COMMIT: Node = Node::Term("out_commit");
static BODY_ASSERT_STATEMENT: Node = Node::Seq(&[Node::Term("assert"), Node::Ref(Rule::Expression)]);
static BODY_IF_STATEMENT: Node = Node::Seq(&[Node::Term("if"), Node::Ref(Rule::Expression), Node::Term("then"), Node::Ref(Rule::Statements), Node::Opt(&Node::Seq(&[Node::Term("else"), Node::Ref(Rule::Statements)])), Node::Term("fi"), Node::Opt(&Node::Ref(Rule::Expression))]);
static BODY_MATCH_STATEMENT: Node = Node::Seq(&[Node::Term("match"), Node::Ref(Rule::Place), Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Seq(&[Node::Ref(Rule::MatchArm), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::MatchArm)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightBrace)]);
static BODY_MATCH_ARM: Node = Node::Seq(&[Node::Ref(Rule::MatchPattern), Node::Ref(Rule::Arrow), Node::Ref(Rule::LeftBrace), Node::Ref(Rule::Statements), Node::Ref(Rule::RightBrace)]);
static BODY_MATCH_PATTERN: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::VariantTag), Node::Opt(&Node::Alt(&[Node::Ref(Rule::TuplePattern), Node::Ref(Rule::RecordPattern)]))]), Node::Ref(Rule::Identifier)]);
static BODY_TUPLE_PATTERN: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Identifier), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Identifier)])), Node::Ref(Rule::RightParenthesis)]);
static BODY_RECORD_PATTERN: Node = Node::Seq(&[Node::Ref(Rule::LeftBrace), Node::Ref(Rule::Identifier), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Identifier)])), Node::Ref(Rule::RightBrace)]);
static BODY_VARIANT_TAG: Node = Node::Seq(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::NamespaceSeparator), Node::Ref(Rule::Identifier), Node::Rep(&Node::Seq(&[Node::Ref(Rule::NamespaceSeparator), Node::Ref(Rule::Identifier)]))]);
static BODY_NAMESPACE_SEPARATOR: Node = Node::Term("::");
static BODY_ARROW: Node = Node::Term("=>");
static BODY_CALL_STATEMENT: Node = Node::Seq(&[Node::Term("call"), Node::Ref(Rule::QualifiedName), Node::Opt(&Node::Ref(Rule::ArgumentList))]);
static BODY_UNCALL_STATEMENT: Node = Node::Seq(&[Node::Term("uncall"), Node::Ref(Rule::QualifiedName), Node::Opt(&Node::Ref(Rule::ArgumentList))]);
static BODY_ARGUMENT_LIST: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Argument), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Argument)])), Node::Ref(Rule::RightParenthesis)]);
static BODY_SLICE_ARGUMENT: Node = Node::Seq(&[Node::Ref(Rule::Place), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::ExclusiveRange), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket)]);
static BODY_ARGUMENT: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::And), Node::Ref(Rule::MutableQualifier), Node::Ref(Rule::SliceArgument)]), Node::Seq(&[Node::Ref(Rule::And), Node::Ref(Rule::SliceArgument)]), Node::Ref(Rule::SliceArgument), Node::Seq(&[Node::Ref(Rule::And), Node::Ref(Rule::MutableQualifier), Node::Ref(Rule::ArrayElement)]), Node::Seq(&[Node::Ref(Rule::And), Node::Ref(Rule::ArrayElement)]), Node::Ref(Rule::ArrayElement), Node::Seq(&[Node::Ref(Rule::And), Node::Ref(Rule::MutableQualifier), Node::Ref(Rule::Place)]), Node::Seq(&[Node::Ref(Rule::And), Node::Ref(Rule::Place)]), Node::Ref(Rule::Place)]);
static BODY_LOOP_STATEMENT: Node = Node::Seq(&[Node::Term("from"), Node::Ref(Rule::Expression), Node::Rep(&Node::Ref(Rule::LoopClause)), Node::Term("do"), Node::Ref(Rule::Statements), Node::Opt(&Node::Seq(&[Node::Term("loop"), Node::Ref(Rule::Statements)])), Node::Term("until"), Node::Ref(Rule::Expression)]);
static BODY_LOOP_CLAUSE: Node = Node::Alt(&[Node::Ref(Rule::InvariantClause), Node::Ref(Rule::DecreasesClause)]);
static BODY_INVARIANT_CLAUSE: Node = Node::Seq(&[Node::Term("invariant"), Node::Ref(Rule::ContractCondition)]);
static BODY_DECREASES_CLAUSE: Node = Node::Seq(&[Node::Term("decreases"), Node::Ref(Rule::ContractCondition)]);
static BODY_LOCAL_STATEMENT: Node = Node::Seq(&[Node::Term("local"), Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Opt(&Node::Ref(Rule::ScalarType)), Node::Ref(Rule::Identifier), Node::Ref(Rule::Assign), Node::Ref(Rule::Expression), Node::Term("do"), Node::Ref(Rule::Statements), Node::Term("delocal"), Node::Ref(Rule::Identifier), Node::Ref(Rule::Assign), Node::Ref(Rule::Expression)]);
static BODY_ASSIGN: Node = Node::Term("=");
static BODY_FOR_STATEMENT: Node = Node::Seq(&[Node::Term("for"), Node::Ref(Rule::Identifier), Node::Ref(Rule::Assign), Node::Ref(Rule::ConstWord), Node::Term("to"), Node::Ref(Rule::ConstWord), Node::Term("do"), Node::Ref(Rule::Statements), Node::Term("rof")]);
static BODY_WITH_STATEMENT: Node = Node::Seq(&[Node::Term("with"), Node::Ref(Rule::Statements), Node::Term("do"), Node::Ref(Rule::Statements), Node::Term("end")]);
static BODY_LET_STATEMENT: Node = Node::Seq(&[Node::Term("let"), Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ScalarType), Node::Ref(Rule::Identifier)]), Node::Seq(&[Node::Ref(Rule::Identifier), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Colon), Node::Ref(Rule::ScalarType)]))])]), Node::Ref(Rule::Assign), Node::Ref(Rule::Expression)]);
static BODY_COLON: Node = Node::Term(":");
static BODY_EXPRESSION: Node = Node::Seq(&[Node::Ref(Rule::Conjunction), Node::Rep(&Node::Seq(&[Node::Ref(Rule::LogicalOr), Node::Ref(Rule::Conjunction)]))]);
static BODY_LOGICAL_OR: Node = Node::Term("||");
static BODY_CONJUNCTION: Node = Node::Seq(&[Node::Ref(Rule::Comparison), Node::Rep(&Node::Seq(&[Node::Ref(Rule::LogicalAnd), Node::Ref(Rule::Comparison)]))]);
static BODY_LOGICAL_AND: Node = Node::Term("&&");
static BODY_COMPARISON: Node = Node::Seq(&[Node::Ref(Rule::BitOr), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ComparisonOperator), Node::Ref(Rule::BitOr)]))]);
static BODY_COMPARISON_OPERATOR: Node = Node::Alt(&[Node::Ref(Rule::Equal), Node::Ref(Rule::NotEqual), Node::Ref(Rule::Less), Node::Ref(Rule::LessEqual), Node::Ref(Rule::Greater), Node::Ref(Rule::GreaterEqual), Node::Ref(Rule::SignedLess), Node::Ref(Rule::SignedLessEqual), Node::Ref(Rule::SignedGreater), Node::Ref(Rule::SignedGreaterEqual)]);
static BODY_EQUAL: Node = Node::Term("==");
static BODY_NOT_EQUAL: Node = Node::Term("!=");
static BODY_LESS: Node = Node::Term("<");
static BODY_LESS_EQUAL: Node = Node::Term("<=");
static BODY_GREATER: Node = Node::Term(">");
static BODY_GREATER_EQUAL: Node = Node::Term(">=");
static BODY_SIGNED_LESS: Node = Node::Term("<$");
static BODY_SIGNED_LESS_EQUAL: Node = Node::Term("<=$");
static BODY_SIGNED_GREATER: Node = Node::Term(">$");
static BODY_SIGNED_GREATER_EQUAL: Node = Node::Term(">=$");
static BODY_BIT_OR: Node = Node::Seq(&[Node::Ref(Rule::BitXor), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Or), Node::Ref(Rule::BitXor)]))]);
static BODY_OR: Node = Node::Term("|");
static BODY_BIT_XOR: Node = Node::Seq(&[Node::Ref(Rule::BitAnd), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Xor), Node::Ref(Rule::BitAnd)]))]);
static BODY_XOR: Node = Node::Term("^");
static BODY_BIT_AND: Node = Node::Seq(&[Node::Ref(Rule::Shift), Node::Rep(&Node::Seq(&[Node::Ref(Rule::And), Node::Ref(Rule::Shift)]))]);
static BODY_AND: Node = Node::Term("&");
static BODY_SHIFT: Node = Node::Seq(&[Node::Ref(Rule::Sum), Node::Rep(&Node::Seq(&[Node::Ref(Rule::ShiftOperator), Node::Ref(Rule::Sum)]))]);
static BODY_SHIFT_OPERATOR: Node = Node::Alt(&[Node::Ref(Rule::ShiftLeft), Node::Ref(Rule::ShiftRight), Node::Ref(Rule::ArithmeticShiftRight)]);
static BODY_SHIFT_LEFT: Node = Node::Term("<<");
static BODY_SHIFT_RIGHT: Node = Node::Term(">>");
static BODY_ARITHMETIC_SHIFT_RIGHT: Node = Node::Term(">>$");
static BODY_SUM: Node = Node::Seq(&[Node::Ref(Rule::Product), Node::Rep(&Node::Seq(&[Node::Ref(Rule::SumOperator), Node::Ref(Rule::Product)]))]);
static BODY_SUM_OPERATOR: Node = Node::Alt(&[Node::Ref(Rule::Plus), Node::Ref(Rule::Minus)]);
static BODY_PLUS: Node = Node::Term("+");
static BODY_MINUS: Node = Node::Term("-");
static BODY_PRODUCT: Node = Node::Seq(&[Node::Ref(Rule::Cast), Node::Rep(&Node::Seq(&[Node::Ref(Rule::ProductOperator), Node::Ref(Rule::Cast)]))]);
static BODY_CAST: Node = Node::Seq(&[Node::Ref(Rule::Unary), Node::Rep(&Node::Seq(&[Node::Term("as"), Node::Ref(Rule::CastType)]))]);
static BODY_CAST_TYPE: Node = Node::Ref(Rule::ModernScalarType);
static BODY_PRODUCT_OPERATOR: Node = Node::Alt(&[Node::Ref(Rule::Times), Node::Seq(&[Node::Special(Special::ModernEdition), Node::Alt(&[Node::Ref(Rule::SignedHighTimes), Node::Ref(Rule::HighTimes)])]), Node::Ref(Rule::Divide), Node::Ref(Rule::Remainder), Node::Ref(Rule::SignedDivide), Node::Ref(Rule::SignedRemainder)]);
static BODY_TIMES: Node = Node::Term("*");
static BODY_HIGH_TIMES: Node = Node::Term("*^");
static BODY_SIGNED_HIGH_TIMES: Node = Node::Term("*^$");
static BODY_DIVIDE: Node = Node::Term("/");
static BODY_REMAINDER: Node = Node::Term("%");
static BODY_SIGNED_DIVIDE: Node = Node::Term("/$");
static BODY_SIGNED_REMAINDER: Node = Node::Term("%$");
static BODY_UNARY: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::PrefixOperator), Node::Ref(Rule::Unary)]), Node::Ref(Rule::Primary)]);
static BODY_PREFIX_OPERATOR: Node = Node::Alt(&[Node::Ref(Rule::Not), Node::Ref(Rule::Complement), Node::Ref(Rule::Minus)]);
static BODY_NOT: Node = Node::Term("!");
static BODY_COMPLEMENT: Node = Node::Term("~");
static BODY_PRIMARY: Node = Node::Alt(&[Node::Ref(Rule::ConstIfExpression), Node::Ref(Rule::ConstMatchExpression), Node::Seq(&[Node::Ref(Rule::Number), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Ref(Rule::CharacterLiteral), Node::Seq(&[Node::Ref(Rule::ByteLiteralRead), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Ref(Rule::ByteLength), Node::Seq(&[Node::Ref(Rule::ByteStringLiteral), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Ref(Rule::OldValue), Node::Ref(Rule::DeclassifyValue), Node::Ref(Rule::LaneOperation), Node::Ref(Rule::MemoryRead), Node::Ref(Rule::FixedMul), Node::Ref(Rule::SimdSplat), Node::Ref(Rule::ConstCall), Node::Seq(&[Node::Ref(Rule::ScalarLimit), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Ref(Rule::ArrayRead), Node::Seq(&[Node::Ref(Rule::ConstExpressionArray), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Seq(&[Node::Ref(Rule::ConstExpressionRecord), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Seq(&[Node::Ref(Rule::ConstTupleLiteral), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Ref(Rule::AssociatedTarget), Node::Ref(Rule::RecordFieldRead), Node::Ref(Rule::VariantTag), Node::Ref(Rule::Place), Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Expression), Node::Ref(Rule::RightParenthesis), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))])]);
static BODY_FIXED_MUL: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Term("qmul"), Node::Ref(Rule::LeftParenthesis), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Expression), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Expression)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightParenthesis)]);
static BODY_SIMD_SPLAT: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Term("splat"), Node::Ref(Rule::LeftParenthesis), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Expression), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Expression)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightParenthesis)]);
static BODY_OLD_VALUE: Node = Node::Seq(&[Node::Term("old"), Node::Ref(Rule::LeftParenthesis), Node::Alt(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::Place)]), Node::Ref(Rule::RightParenthesis)]);
static BODY_DECLASSIFY_VALUE: Node = Node::Seq(&[Node::Term("declassify"), Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Expression), Node::Ref(Rule::RightParenthesis)]);
static BODY_LANE_OPERATION: Node = Node::Seq(&[Node::Ref(Rule::LaneName), Node::Ref(Rule::Dot), Node::Ref(Rule::Identifier), Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Expression), Node::Ref(Rule::Comma), Node::Ref(Rule::Expression), Node::Ref(Rule::Comma), Node::Ref(Rule::Expression), Node::Ref(Rule::Comma), Node::Ref(Rule::Expression), Node::Ref(Rule::RightParenthesis)]);
static BODY_LANE_NAME: Node = Node::Alt(&[Node::Ref(Rule::LaneUdiv), Node::Ref(Rule::LaneUrem), Node::Ref(Rule::LaneSdiv), Node::Ref(Rule::LaneSrem), Node::Ref(Rule::LaneUmulhi), Node::Ref(Rule::LaneSmulhi)]);
static BODY_LANE_UDIV: Node = Node::Term("udiv64");
static BODY_LANE_UREM: Node = Node::Term("urem64");
static BODY_LANE_SDIV: Node = Node::Term("sdiv64");
static BODY_LANE_SREM: Node = Node::Term("srem64");
static BODY_LANE_UMULHI: Node = Node::Term("umulhi64");
static BODY_LANE_SMULHI: Node = Node::Term("smulhi64");
static BODY_MEMORY_READ: Node = Node::Ref(Rule::MemoryWord);
static BODY_ARRAY_READ: Node = Node::Ref(Rule::ArrayElement);
static BODY_BYTE_LITERAL_READ: Node = Node::Seq(&[Node::Ref(Rule::ByteStringLiteral), Node::Except(&Node::Opt(&Node::Seq(&[Node::Special(Special::ModernEdition), Node::Special(Special::LineBoundary)])), &Node::Seq(&[Node::Special(Special::ModernEdition), Node::Special(Special::LineBoundary)])), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket)]);
static BODY_BYTE_LENGTH: Node = Node::Seq(&[Node::Term("len"), Node::Ref(Rule::LeftParenthesis), Node::Alt(&[Node::Ref(Rule::ByteStringLiteral), Node::Ref(Rule::ConstCall), Node::Ref(Rule::ArrayElement), Node::Ref(Rule::AssociatedTarget), Node::Ref(Rule::Place)]), Node::Ref(Rule::RightParenthesis)]);
static BODY_LEFT_PARENTHESIS: Node = Node::Term("(");
static BODY_RIGHT_PARENTHESIS: Node = Node::Term(")");
static BODY_MODERN_PROGRAM: Node = Node::Seq(&[Node::Ref(Rule::ModernModuleHeader), Node::Ref(Rule::ModernItem), Node::Rep(&Node::Ref(Rule::ModernItem))]);
static BODY_MODERN_ITEM: Node = Node::Alt(&[Node::Ref(Rule::RegionDefinition), Node::Ref(Rule::ChannelDeclaration), Node::Ref(Rule::TraitDefinition), Node::Ref(Rule::ImplBlock), Node::Ref(Rule::LawDefinition), Node::Ref(Rule::ProofDefinition), Node::Ref(Rule::ModernProcedure)]);
static BODY_REGION_DEFINITION: Node = Node::Seq(&[Node::Special(Special::SpatialEdition), Node::Term("region"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Seq(&[Node::Term("at"), Node::Ref(Rule::Architecture)])), Node::Ref(Rule::LeftBrace), Node::Rep(&Node::Alt(&[Node::Ref(Rule::RegionState), Node::Ref(Rule::ModernProcedure)])), Node::Ref(Rule::RightBrace), Node::Rep(&Node::Ref(Rule::Semicolon))]);
static BODY_ARCHITECTURE: Node = Node::Alt(&[Node::Ref(Rule::TwoPhaseArchitecture), Node::Ref(Rule::Identifier)]);
static BODY_TWO_PHASE_ARCHITECTURE: Node = Node::Term("2lal");
static BODY_STREAM_TYPE: Node = Node::Term("Stream");
static BODY_REGION_STATE: Node = Node::Seq(&[Node::Alt(&[Node::Ref(Rule::ModernTypedDeclaration), Node::Ref(Rule::ArrayDeclaration), Node::Ref(Rule::VariableDeclaration)]), Node::Rep(&Node::Ref(Rule::Semicolon))]);
static BODY_CHANNEL_DECLARATION: Node = Node::Seq(&[Node::Special(Special::SpatialEdition), Node::Term("channel"), Node::Ref(Rule::Identifier), Node::Ref(Rule::Colon), Node::Ref(Rule::StreamType), Node::Ref(Rule::Less), Node::Ref(Rule::ScalarType), Node::Ref(Rule::Comma), Node::Ref(Rule::ConstWord), Node::Ref(Rule::Greater), Node::Term("from"), Node::Ref(Rule::Identifier), Node::Term("to"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Seq(&[Node::Term("via"), Node::Ref(Rule::Identifier)])), Node::Rep(&Node::Ref(Rule::Semicolon))]);
static BODY_CHANNEL_STATEMENT: Node = Node::Seq(&[Node::Special(Special::SpatialEdition), Node::Alt(&[Node::Seq(&[Node::Alt(&[Node::Term("send"), Node::Term("recv")]), Node::Ref(Rule::Identifier), Node::Ref(Rule::Comma), Node::Alt(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::Place)])]), Node::Seq(&[Node::Term("commit"), Node::Ref(Rule::Identifier)])])]);
static BODY_LAW_DEFINITION: Node = Node::Seq(&[Node::Rep(&Node::Ref(Rule::Attribute)), Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("law"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Ref(Rule::ModernParameterList), Node::Rep(&Node::Alt(&[Node::Ref(Rule::EffectClause), Node::Ref(Rule::ContractClause)])), Node::Ref(Rule::ModernBlock)]);
static BODY_PROOF_DEFINITION: Node = Node::Seq(&[Node::Rep(&Node::Ref(Rule::Attribute)), Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("proof"), Node::Ref(Rule::Identifier), Node::Term("for"), Node::Ref(Rule::QualifiedName), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Ref(Rule::ModernParameterList), Node::Rep(&Node::Alt(&[Node::Ref(Rule::EffectClause), Node::Ref(Rule::ContractClause)])), Node::Ref(Rule::ModernBlock)]);
static BODY_IMPL_BLOCK: Node = Node::Seq(&[Node::Term("impl"), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ImplTraitHeader), Node::Ref(Rule::ModernType)]), Node::Seq(&[Node::Ref(Rule::QualifiedName), Node::Opt(&Node::Ref(Rule::TypeConstArguments))])]), Node::Ref(Rule::LeftBrace), Node::Rep(&Node::Seq(&[Node::Ref(Rule::ImplItem), Node::Rep(&Node::Ref(Rule::Semicolon))])), Node::Ref(Rule::RightBrace)]);
static BODY_IMPL_TRAIT_HEADER: Node = Node::Seq(&[Node::Ref(Rule::QualifiedName), Node::Opt(&Node::Ref(Rule::TypeConstArguments)), Node::Term("for")]);
static BODY_IMPL_ITEM: Node = Node::Alt(&[Node::Ref(Rule::ModernConstDeclaration), Node::Ref(Rule::ConstFunction), Node::Ref(Rule::ModernProcedure)]);
static BODY_TRAIT_DEFINITION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("trait"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Ref(Rule::LeftBrace), Node::Rep(&Node::Seq(&[Node::Ref(Rule::TraitItem), Node::Rep(&Node::Ref(Rule::Semicolon))])), Node::Ref(Rule::RightBrace)]);
static BODY_TRAIT_ITEM: Node = Node::Alt(&[Node::Ref(Rule::TraitConstFnItem), Node::Ref(Rule::TraitConstItem), Node::Ref(Rule::TraitMethodItem)]);
static BODY_TRAIT_CONST_ITEM: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("const"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Colon), Node::Ref(Rule::ModernType)])), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Assign), Node::Ref(Rule::ConstArrayValue)]))]);
static BODY_TRAIT_CONST_FN_ITEM: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("const"), Node::Term("fn"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Ref(Rule::ConstFunctionParameters), Node::Ref(Rule::ThinArrow), Node::Ref(Rule::ModernType), Node::Opt(&Node::Ref(Rule::ConstBlock))]);
static BODY_TRAIT_METHOD_ITEM: Node = Node::Seq(&[Node::Rep(&Node::Ref(Rule::Attribute)), Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("fn"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Ref(Rule::ModernParameterList), Node::Rep(&Node::Alt(&[Node::Ref(Rule::EffectClause), Node::Ref(Rule::ContractClause)])), Node::Opt(&Node::Ref(Rule::ModernBlock))]);
static BODY_MODERN_MODULE_HEADER: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::ModernEdition)), Node::Rep(&Node::Ref(Rule::ModernImport)), Node::Rep(&Node::Ref(Rule::ModernDeclaration))]);
static BODY_MODERN_EDITION: Node = Node::Seq(&[Node::Ref(Rule::EditionDeclaration), Node::Ref(Rule::ModernBoundary)]);
static BODY_MODERN_IMPORT: Node = Node::Seq(&[Node::Ref(Rule::ImportDeclaration), Node::Ref(Rule::ModernBoundary)]);
static BODY_MODERN_DECLARATION: Node = Node::Seq(&[Node::Alt(&[Node::Ref(Rule::ConstAssert), Node::Ref(Rule::ConstFunction), Node::Ref(Rule::TypeAlias), Node::Ref(Rule::TraitDefinition), Node::Ref(Rule::ModernStructDefinition), Node::Ref(Rule::ModernEnumDefinition), Node::Ref(Rule::ModernTypedDeclaration), Node::Ref(Rule::ModernConstDeclaration), Node::Ref(Rule::EnumDeclaration), Node::Ref(Rule::StructDeclaration), Node::Ref(Rule::ArrayDeclaration), Node::Ref(Rule::VariableDeclaration)]), Node::Ref(Rule::ModernBoundary)]);
static BODY_MODERN_BOUNDARY: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::Semicolon), Node::Rep(&Node::Ref(Rule::Semicolon))]), Node::Special(Special::LineBoundary)]);
static BODY_MODERN_CONST_DECLARATION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("const"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Colon), Node::Ref(Rule::ModernType)])), Node::Ref(Rule::Assign), Node::Ref(Rule::ConstArrayValue)]);
static BODY_CONST_ARRAY_LITERAL: Node = Node::Seq(&[Node::Ref(Rule::LeftBracket), Node::Alt(&[Node::Ref(Rule::ConstComprehension), Node::Seq(&[Node::Ref(Rule::ConstArrayValue), Node::Ref(Rule::Semicolon), Node::Ref(Rule::Expression)]), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ConstArrayValue), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ConstArrayValue)])), Node::Opt(&Node::Ref(Rule::Comma))]))]), Node::Ref(Rule::RightBracket)]);
static BODY_CONST_ARRAY_VALUE: Node = Node::Alt(&[Node::Seq(&[Node::Alt(&[Node::Ref(Rule::ConstArrayLiteral), Node::Ref(Rule::ConstRecordLiteral), Node::Ref(Rule::ConstTupleLiteral)]), Node::Except(&Node::Opt(&Node::Ref(Rule::ConstValueContinuation)), &Node::Ref(Rule::ConstValueContinuation))]), Node::Ref(Rule::Expression)]);
static BODY_CONST_VALUE_CONTINUATION: Node = Node::Alt(&[Node::Ref(Rule::Dot), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::ComparisonOperator), Node::Ref(Rule::LogicalOr), Node::Ref(Rule::LogicalAnd), Node::Ref(Rule::Or), Node::Ref(Rule::Xor), Node::Ref(Rule::And), Node::Ref(Rule::ShiftOperator), Node::Ref(Rule::SumOperator), Node::Ref(Rule::ProductOperator), Node::Term("as")]);
static BODY_CONST_RECORD_LITERAL: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::QualifiedName), Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Ref(Rule::ConstRecordEntries)), Node::Ref(Rule::RightBrace)]);
static BODY_CONST_EXPRESSION_RECORD: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::QualifiedName), Node::Ref(Rule::LeftBrace), Node::Alt(&[Node::Ref(Rule::ConstRecordUpdate), Node::Seq(&[Node::Ref(Rule::ConstExplicitField), Node::Ref(Rule::ConstRecordTail)]), Node::Seq(&[Node::Ref(Rule::ConstShorthandField), Node::Ref(Rule::Comma), Node::Opt(&Node::Ref(Rule::ConstRecordEntries))])]), Node::Ref(Rule::RightBrace)]);
static BODY_CONST_RECORD_ENTRIES: Node = Node::Alt(&[Node::Ref(Rule::ConstRecordUpdate), Node::Seq(&[Node::Ref(Rule::ConstRecordField), Node::Ref(Rule::ConstRecordTail)])]);
static BODY_CONST_RECORD_TAIL: Node = Node::Seq(&[Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ConstRecordField)])), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Opt(&Node::Ref(Rule::ConstRecordUpdate))]))]);
static BODY_CONST_RECORD_FIELD: Node = Node::Alt(&[Node::Ref(Rule::ConstExplicitField), Node::Ref(Rule::ConstShorthandField)]);
static BODY_CONST_EXPLICIT_FIELD: Node = Node::Seq(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::Colon), Node::Ref(Rule::ConstArrayValue)]);
static BODY_CONST_SHORTHAND_FIELD: Node = Node::Ref(Rule::Identifier);
static BODY_CONST_RECORD_UPDATE: Node = Node::Seq(&[Node::Term(".."), Node::Ref(Rule::Expression)]);
static BODY_CONST_TUPLE_LITERAL: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::ConstArrayValue), Node::Ref(Rule::Comma), Node::Ref(Rule::ConstArrayValue), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ConstArrayValue)])), Node::Opt(&Node::Ref(Rule::Comma)), Node::Ref(Rule::RightParenthesis)]);
static BODY_CONST_EXPRESSION_ARRAY: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::ConstArrayLiteral)]);
static BODY_CONST_IF_EXPRESSION: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Term("if"), Node::Alt(&[Node::Seq(&[Node::Term("let"), Node::Ref(Rule::ModernMatchPattern), Node::Ref(Rule::Assign), Node::Ref(Rule::Expression)]), Node::Ref(Rule::Expression)]), Node::Ref(Rule::ConstBlock), Node::Term("else"), Node::Alt(&[Node::Ref(Rule::ConstIfExpression), Node::Ref(Rule::ConstBlock)])]);
static BODY_CONST_MATCH_EXPRESSION: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Term("match"), Node::Ref(Rule::Expression), Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ConstMatchExprArm), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ConstMatchExprArm)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightBrace)]);
static BODY_CONST_MATCH_EXPR_ARM: Node = Node::Seq(&[Node::Ref(Rule::ModernMatchPattern), Node::Opt(&Node::Ref(Rule::MatchGuard)), Node::Ref(Rule::Arrow), Node::Alt(&[Node::Ref(Rule::ConstBlock), Node::Ref(Rule::Expression)])]);
static BODY_MATCH_GUARD: Node = Node::Seq(&[Node::Term("if"), Node::Ref(Rule::Expression)]);
static BODY_CONST_MATCH: Node = Node::Seq(&[Node::Term("match"), Node::Ref(Rule::Expression), Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ConstMatchArm), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ConstMatchArm)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightBrace)]);
static BODY_CONST_MATCH_ARM: Node = Node::Seq(&[Node::Ref(Rule::ModernMatchPattern), Node::Opt(&Node::Ref(Rule::MatchGuard)), Node::Ref(Rule::Arrow), Node::Ref(Rule::ConstBlock)]);
static BODY_CONST_FUNCTION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("const"), Node::Term("fn"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Ref(Rule::ConstFunctionParameters), Node::Ref(Rule::ThinArrow), Node::Ref(Rule::ModernType), Node::Ref(Rule::ConstBlock)]);
static BODY_CONST_FUNCTION_PARAMETERS: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ConstFunctionParameter), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ConstFunctionParameter)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightParenthesis)]);
static BODY_CONST_FUNCTION_PARAMETER: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ConstBindingPattern), Node::Ref(Rule::Colon), Node::Ref(Rule::ModernType)]), Node::Ref(Rule::ConstReceiverParameter)]);
static BODY_CONST_RECEIVER_PARAMETER: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::MutableQualifier)), Node::Term("self")]);
static BODY_CONST_BLOCK: Node = Node::Seq(&[Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ConstStatement), Node::Rep(&Node::Seq(&[Node::Ref(Rule::ModernBoundary), Node::Ref(Rule::ConstStatement)])), Node::Rep(&Node::Ref(Rule::Semicolon))])), Node::Ref(Rule::RightBrace)]);
static BODY_CONST_STATEMENT: Node = Node::Alt(&[Node::Ref(Rule::ConstAssertStatement), Node::Ref(Rule::ConstLet), Node::Ref(Rule::ConstAssignment), Node::Ref(Rule::ConstIf), Node::Ref(Rule::ConstFor), Node::Ref(Rule::ConstWhile), Node::Ref(Rule::ConstMatch), Node::Ref(Rule::ConstReturn), Node::Ref(Rule::ConstBreak), Node::Ref(Rule::ConstContinue), Node::Ref(Rule::Expression)]);
static BODY_CONST_LET: Node = Node::Seq(&[Node::Term("let"), Node::Ref(Rule::ConstBindingPattern), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Colon), Node::Ref(Rule::ModernType)])), Node::Ref(Rule::Assign), Node::Ref(Rule::Expression)]);
static BODY_CONST_BINDING_PATTERN: Node = Node::Alt(&[Node::Ref(Rule::ConstStructPattern), Node::Ref(Rule::ConstTuplePattern), Node::Ref(Rule::ConstArrayPattern), Node::Ref(Rule::ConstNamePattern)]);
static BODY_CONST_NAME_PATTERN: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::MutableQualifier)), Node::Ref(Rule::Identifier)]);
static BODY_CONST_TUPLE_PATTERN: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::ConstBindingPattern), Node::Ref(Rule::Comma), Node::Ref(Rule::ConstBindingPattern), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ConstBindingPattern)])), Node::Opt(&Node::Ref(Rule::Comma)), Node::Ref(Rule::RightParenthesis)]);
static BODY_CONST_ARRAY_PATTERN: Node = Node::Seq(&[Node::Ref(Rule::LeftBracket), Node::Ref(Rule::ConstBindingPattern), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ConstBindingPattern)])), Node::Opt(&Node::Ref(Rule::Comma)), Node::Ref(Rule::RightBracket)]);
static BODY_CONST_STRUCT_PATTERN: Node = Node::Seq(&[Node::Ref(Rule::QualifiedName), Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Alt(&[Node::Ref(Rule::ExclusiveRange), Node::Seq(&[Node::Ref(Rule::ConstFieldPattern), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ConstFieldPattern)])), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ExclusiveRange)]))])])), Node::Opt(&Node::Ref(Rule::Comma)), Node::Ref(Rule::RightBrace)]);
static BODY_CONST_FIELD_PATTERN: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::Colon), Node::Ref(Rule::ConstBindingPattern)]), Node::Ref(Rule::ConstNamePattern)]);
static BODY_CONST_ASSIGNMENT: Node = Node::Alt(&[Node::Seq(&[Node::Alt(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::Place)]), Node::Ref(Rule::ConstAssignmentOperator), Node::Ref(Rule::Expression)]), Node::Seq(&[Node::Ref(Rule::ConstReceiver), Node::Ref(Rule::ConstAssignmentOperator), Node::Ref(Rule::Expression)])]);
static BODY_CONST_ASSIGNMENT_OPERATOR: Node = Node::Alt(&[Node::Ref(Rule::Assign), Node::Ref(Rule::AddAssign), Node::Ref(Rule::SubtractAssign), Node::Ref(Rule::XorAssign), Node::Ref(Rule::MultiplyAssign), Node::Ref(Rule::DivideAssign), Node::Ref(Rule::RemainderAssign), Node::Ref(Rule::AndAssign), Node::Ref(Rule::OrAssign), Node::Ref(Rule::ShiftLeftAssign), Node::Ref(Rule::ShiftRightAssign), Node::Ref(Rule::RotateLeftAssign), Node::Ref(Rule::RotateRightAssign)]);
static BODY_MULTIPLY_ASSIGN: Node = Node::Term("*=");
static BODY_DIVIDE_ASSIGN: Node = Node::Term("/=");
static BODY_REMAINDER_ASSIGN: Node = Node::Term("%=");
static BODY_AND_ASSIGN: Node = Node::Term("&=");
static BODY_OR_ASSIGN: Node = Node::Term("|=");
static BODY_SHIFT_LEFT_ASSIGN: Node = Node::Term("<<=");
static BODY_SHIFT_RIGHT_ASSIGN: Node = Node::Term(">>=");
static BODY_CONST_IF: Node = Node::Seq(&[Node::Term("if"), Node::Alt(&[Node::Seq(&[Node::Term("let"), Node::Ref(Rule::ModernMatchPattern), Node::Ref(Rule::Assign), Node::Ref(Rule::Expression)]), Node::Ref(Rule::Expression)]), Node::Ref(Rule::ConstBlock), Node::Opt(&Node::Seq(&[Node::Term("else"), Node::Alt(&[Node::Ref(Rule::ConstIf), Node::Ref(Rule::ConstBlock)])]))]);
static BODY_CONST_FOR: Node = Node::Seq(&[Node::Term("for"), Node::Ref(Rule::ConstBindingPattern), Node::Term("in"), Node::Ref(Rule::ConstIterable), Node::Ref(Rule::ConstBlock)]);
static BODY_CONST_ITERABLE: Node = Node::Alt(&[Node::Ref(Rule::ModernForRange), Node::Seq(&[Node::Ref(Rule::Expression), Node::Opt(&Node::Ref(Rule::RangeModifiers))])]);
static BODY_CONST_WHILE: Node = Node::Seq(&[Node::Term("while"), Node::Alt(&[Node::Seq(&[Node::Term("let"), Node::Ref(Rule::ModernMatchPattern), Node::Ref(Rule::Assign), Node::Ref(Rule::Expression)]), Node::Ref(Rule::Expression)]), Node::Ref(Rule::ConstBlock)]);
static BODY_CONST_BREAK: Node = Node::Term("break");
static BODY_CONST_CONTINUE: Node = Node::Term("continue");
static BODY_CONST_RETURN: Node = Node::Seq(&[Node::Term("return"), Node::Ref(Rule::Expression)]);
static BODY_CONST_ASSERT: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Term("const"), Node::Term("assert"), Node::Ref(Rule::Expression), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::StringLiteral)]))]);
static BODY_CONST_ASSERT_STATEMENT: Node = Node::Seq(&[Node::Term("assert"), Node::Ref(Rule::Expression), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::StringLiteral)]))]);
static BODY_CONST_CALL: Node = Node::Alt(&[Node::Seq(&[Node::Special(Special::ModernEdition), Node::Alt(&[Node::Ref(Rule::MethodTarget), Node::Ref(Rule::AssociatedTarget), Node::Ref(Rule::ScalarLimit), Node::Ref(Rule::QualifiedName)]), Node::Opt(&Node::Ref(Rule::ConstArguments)), Node::Ref(Rule::LeftParenthesis), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Expression), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Expression)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightParenthesis), Node::Rep(&Node::Alt(&[Node::Ref(Rule::ConstMethodSuffix), Node::Seq(&[Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket)]), Node::Seq(&[Node::Ref(Rule::Dot), Node::Alt(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::TupleIndex)])])]))]), Node::Seq(&[Node::Ref(Rule::ConstReceiver), Node::Ref(Rule::ConstPostfixSuffix), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))]), Node::Seq(&[Node::Ref(Rule::ConstFieldReceiver), Node::Ref(Rule::ConstPostfixSuffix), Node::Rep(&Node::Ref(Rule::ConstPostfixSuffix))])]);
static BODY_CONST_FIELD_RECEIVER: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::QualifiedName), Node::Rep(&Node::Ref(Rule::ConstFieldStep)), Node::Ref(Rule::ConstIndexStep), Node::Rep(&Node::Ref(Rule::ConstIndexStep)), Node::Ref(Rule::ConstFieldStep), Node::Rep(&Node::Ref(Rule::ConstFieldStep))]);
static BODY_CONST_INDEX_STEP: Node = Node::Seq(&[Node::Except(&Node::Opt(&Node::Special(Special::LineBoundary)), &Node::Special(Special::LineBoundary)), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket)]);
static BODY_CONST_FIELD_STEP: Node = Node::Seq(&[Node::Ref(Rule::Dot), Node::Alt(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::TupleIndex)]), Node::Except(&Node::Opt(&Node::Alt(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::NamespaceSeparator)])), &Node::Alt(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::NamespaceSeparator)]))]);
static BODY_CONST_RECEIVER: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::QualifiedName), Node::Rep(&Node::Alt(&[Node::Seq(&[Node::Except(&Node::Opt(&Node::Special(Special::LineBoundary)), &Node::Special(Special::LineBoundary)), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket)]), Node::Seq(&[Node::Ref(Rule::Dot), Node::Alt(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::TupleIndex)]), Node::Except(&Node::Opt(&Node::Alt(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::NamespaceSeparator)])), &Node::Alt(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::NamespaceSeparator)]))])]))]);
static BODY_CONST_METHOD_SUFFIX: Node = Node::Seq(&[Node::Ref(Rule::Dot), Node::Ref(Rule::Identifier), Node::Opt(&Node::Ref(Rule::ConstArguments)), Node::Ref(Rule::LeftParenthesis), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Expression), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Expression)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightParenthesis)]);
static BODY_CONST_POSTFIX_SUFFIX: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Alt(&[Node::Ref(Rule::ConstMethodSuffix), Node::Seq(&[Node::Except(&Node::Opt(&Node::Special(Special::LineBoundary)), &Node::Special(Special::LineBoundary)), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket)]), Node::Seq(&[Node::Ref(Rule::Dot), Node::Alt(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::TupleIndex)])])])]);
static BODY_CONST_COMPREHENSION: Node = Node::Seq(&[Node::Ref(Rule::ConstArrayValue), Node::Term("for"), Node::Ref(Rule::ConstBindingPattern), Node::Term("in"), Node::Ref(Rule::ConstIterable)]);
static BODY_VISIBILITY: Node = Node::Term("pub");
static BODY_EFFECT_CLAUSE: Node = Node::Alt(&[Node::Ref(Rule::NeedsClause), Node::Ref(Rule::FailsClause)]);
static BODY_NEEDS_CLAUSE: Node = Node::Seq(&[Node::Term("needs"), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::LeftBracket), Node::Opt(&Node::Ref(Rule::EffectList)), Node::Ref(Rule::RightBracket)]), Node::Seq(&[Node::Special(Special::SpatialEdition), Node::Ref(Rule::LeftParenthesis), Node::Opt(&Node::Ref(Rule::EffectList)), Node::Ref(Rule::RightParenthesis)])])]);
static BODY_FAILS_CLAUSE: Node = Node::Seq(&[Node::Term("fails"), Node::Ref(Rule::LeftBracket), Node::Opt(&Node::Ref(Rule::EffectList)), Node::Ref(Rule::RightBracket)]);
static BODY_EFFECT_LIST: Node = Node::Seq(&[Node::Ref(Rule::Identifier), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Identifier)])), Node::Opt(&Node::Ref(Rule::Comma))]);
static BODY_MODERN_TYPED_DECLARATION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Ref(Rule::Identifier), Node::Ref(Rule::Colon), Node::Ref(Rule::ModernType)]);
static BODY_TYPE_ALIAS: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("type"), Node::Ref(Rule::Identifier), Node::Ref(Rule::Assign), Node::Ref(Rule::ModernType)]);
static BODY_MODERN_SCALAR_TYPE: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ScalarType), Node::Except(&Node::Opt(&Node::Ref(Rule::NamespaceSeparator)), &Node::Ref(Rule::NamespaceSeparator))]), Node::Ref(Rule::ModernNamedType)]);
static BODY_TUPLE_INDEX: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::Number)]);
static BODY_MODERN_TUPLE_TYPE: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::ModernType), Node::Ref(Rule::Comma), Node::Ref(Rule::ModernType), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ModernType)])), Node::Opt(&Node::Ref(Rule::Comma)), Node::Ref(Rule::RightParenthesis)]);
static BODY_MODERN_TUPLE_VARIANT: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::ModernScalarType), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ModernScalarType)])), Node::Ref(Rule::RightParenthesis)]);
static BODY_MODERN_LET: Node = Node::Seq(&[Node::Term("let"), Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ScalarType), Node::Ref(Rule::Identifier)]), Node::Seq(&[Node::Ref(Rule::Identifier), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Colon), Node::Ref(Rule::ModernType)]))])]), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Assign), Node::Ref(Rule::ConstArrayValue)]))]);
static BODY_MODERN_TYPE: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Alt(&[Node::Ref(Rule::ModernSimdType), Node::Ref(Rule::ModernTupleType), Node::Ref(Rule::ModernArrayType), Node::Seq(&[Node::Ref(Rule::ScalarType), Node::Except(&Node::Opt(&Node::Ref(Rule::NamespaceSeparator)), &Node::Ref(Rule::NamespaceSeparator))]), Node::Ref(Rule::ModernNamedType)])]);
static BODY_MODERN_SIMD_TYPE: Node = Node::Seq(&[Node::Term("simd"), Node::Ref(Rule::Less), Node::Ref(Rule::ModernType), Node::Ref(Rule::Comma), Node::Ref(Rule::ConstWord), Node::Ref(Rule::Greater)]);
static BODY_MODERN_ARRAY_TYPE: Node = Node::Seq(&[Node::Ref(Rule::LeftBracket), Node::Alt(&[Node::Ref(Rule::ModernSimdType), Node::Ref(Rule::ModernTupleType), Node::Ref(Rule::ModernArrayType), Node::Ref(Rule::ModernScalarType)]), Node::Ref(Rule::Semicolon), Node::Ref(Rule::ConstWord), Node::Ref(Rule::RightBracket)]);
static BODY_MODERN_NAMED_TYPE: Node = Node::Seq(&[Node::Opt(&Node::Alt(&[Node::Term("struct"), Node::Term("enum")])), Node::Ref(Rule::QualifiedName), Node::Opt(&Node::Ref(Rule::TypeConstArguments))]);
static BODY_TYPE_CONST_ARGUMENTS: Node = Node::Seq(&[Node::Ref(Rule::Less), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ConstWord), Node::Except(&Node::Opt(&Node::Ref(Rule::Less)), &Node::Ref(Rule::Less))]), Node::Ref(Rule::ModernType)]), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ConstWord), Node::Except(&Node::Opt(&Node::Ref(Rule::Less)), &Node::Ref(Rule::Less))]), Node::Ref(Rule::ModernType)])])), Node::Ref(Rule::Greater)]);
static BODY_MODERN_STRUCT_DEFINITION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("struct"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Ref(Rule::LeftBrace), Node::Ref(Rule::ModernFields), Node::Ref(Rule::RightBrace)]);
static BODY_MODERN_FIELDS: Node = Node::Seq(&[Node::Ref(Rule::ModernField), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ModernField)])), Node::Opt(&Node::Ref(Rule::Comma))]);
static BODY_MODERN_FIELD: Node = Node::Alt(&[Node::Ref(Rule::ModernTypedDeclaration), Node::Ref(Rule::FieldDeclaration)]);
static BODY_MODERN_ENUM_DEFINITION: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("enum"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ModernEnumVariant), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ModernEnumVariant)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightBrace)]);
static BODY_MODERN_ENUM_VARIANT: Node = Node::Seq(&[Node::Ref(Rule::Identifier), Node::Opt(&Node::Alt(&[Node::Ref(Rule::ModernTupleVariant), Node::Ref(Rule::ModernRecordVariant)]))]);
static BODY_MODERN_RECORD_VARIANT: Node = Node::Seq(&[Node::Ref(Rule::LeftBrace), Node::Ref(Rule::ModernVariantField), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ModernVariantField)])), Node::Opt(&Node::Ref(Rule::Comma)), Node::Ref(Rule::RightBrace)]);
static BODY_MODERN_VARIANT_FIELD: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::Identifier), Node::Ref(Rule::Colon), Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Ref(Rule::ModernScalarType)]), Node::Ref(Rule::VariantField)]);
static BODY_MODERN_PROCEDURE: Node = Node::Seq(&[Node::Ref(Rule::ModernProcedureHead), Node::Ref(Rule::ModernBlock)]);
static BODY_MODERN_PROCEDURE_HEAD: Node = Node::Seq(&[Node::Rep(&Node::Ref(Rule::Attribute)), Node::Opt(&Node::Ref(Rule::Visibility)), Node::Term("fn"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Ref(Rule::ConstParameters)), Node::Ref(Rule::ModernParameterList), Node::Rep(&Node::Alt(&[Node::Ref(Rule::EffectClause), Node::Ref(Rule::ContractClause)]))]);
static BODY_MODERN_PARAMETER_LIST: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ModernParameter), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ModernParameter)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightParenthesis)]);
static BODY_RECEIVER_PARAMETER: Node = Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Opt(&Node::Seq(&[Node::Ref(Rule::And), Node::Opt(&Node::Ref(Rule::MutableQualifier))])), Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Term("self")]);
static BODY_MODERN_PARAMETER: Node = Node::Alt(&[Node::Ref(Rule::ReceiverParameter), Node::Seq(&[Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Ref(Rule::Identifier), Node::Ref(Rule::Colon), Node::Opt(&Node::Seq(&[Node::Ref(Rule::And), Node::Opt(&Node::Ref(Rule::MutableQualifier))])), Node::Alt(&[Node::Ref(Rule::ModernSliceType), Node::Ref(Rule::ModernType)])]), Node::Ref(Rule::Parameter)]);
static BODY_MODERN_SLICE_TYPE: Node = Node::Seq(&[Node::Ref(Rule::LeftBracket), Node::Ref(Rule::ModernScalarType), Node::Ref(Rule::RightBracket)]);
static BODY_MODERN_BLOCK: Node = Node::Seq(&[Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ModernStatement), Node::Rep(&Node::Seq(&[Node::Ref(Rule::ModernBoundary), Node::Ref(Rule::ModernStatement)])), Node::Rep(&Node::Ref(Rule::Semicolon))])), Node::Ref(Rule::RightBrace)]);
static BODY_MODERN_STATEMENT: Node = Node::Alt(&[Node::Ref(Rule::ChannelStatement), Node::Ref(Rule::RetagStatement), Node::Ref(Rule::SwapStatement), Node::Ref(Rule::LaneRotateStatement), Node::Ref(Rule::SwapLanesStatement), Node::Ref(Rule::IndexedSwap), Node::Ref(Rule::SkipStatement), Node::Ref(Rule::MemoryExchange), Node::Ref(Rule::MemoryXor), Node::Ref(Rule::ArrayExchange), Node::Ref(Rule::ArrayXor), Node::Ref(Rule::ArrayUpdate), Node::Ref(Rule::Update), Node::Ref(Rule::Swap), Node::Ref(Rule::ParkStatement), Node::Ref(Rule::WakeStatement), Node::Ref(Rule::BurnStatement), Node::Ref(Rule::InExchStatement), Node::Ref(Rule::InEndStatement), Node::Ref(Rule::OutCommitStatement), Node::Ref(Rule::AssertStatement), Node::Ref(Rule::ModernIf), Node::Ref(Rule::ModernMatch), Node::Ref(Rule::ModernCall), Node::Ref(Rule::ModernUncall), Node::Ref(Rule::ModernLoop), Node::Ref(Rule::ModernLocal), Node::Ref(Rule::ModernFor), Node::Ref(Rule::ModernWith), Node::Ref(Rule::ModernLet)]);
static BODY_SWAP_STATEMENT: Node = Node::Seq(&[Node::Term("swap"), Node::Ref(Rule::LeftParenthesis), Node::Alt(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::Place)]), Node::Ref(Rule::Comma), Node::Alt(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::Place)]), Node::Ref(Rule::RightParenthesis)]);
static BODY_LANE_ROTATE_STATEMENT: Node = Node::Seq(&[Node::Alt(&[Node::Ref(Rule::LaneRotateLeft), Node::Ref(Rule::LaneRotateRight)]), Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Place), Node::Ref(Rule::Comma), Node::Ref(Rule::Expression), Node::Ref(Rule::RightParenthesis)]);
static BODY_LANE_ROTATE_LEFT: Node = Node::Term("rotl_lanes");
static BODY_LANE_ROTATE_RIGHT: Node = Node::Term("rotr_lanes");
static BODY_SWAP_LANES_STATEMENT: Node = Node::Seq(&[Node::Ref(Rule::LaneSwapOp), Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Place), Node::Ref(Rule::Comma), Node::Ref(Rule::Expression), Node::Ref(Rule::Comma), Node::Ref(Rule::Expression), Node::Ref(Rule::RightParenthesis)]);
static BODY_LANE_SWAP_OP: Node = Node::Term("swap_lanes");
static BODY_RETAG_STATEMENT: Node = Node::Seq(&[Node::Term("retag"), Node::Alt(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::Place)]), Node::Ref(Rule::Colon), Node::Ref(Rule::VariantTag), Node::Ref(Rule::ThinArrow), Node::Ref(Rule::VariantTag)]);
static BODY_THIN_ARROW: Node = Node::Term("->");
static BODY_METHOD_TARGET: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::Place), Node::Ref(Rule::LeftBracket), Node::Ref(Rule::Expression), Node::Ref(Rule::RightBracket), Node::Ref(Rule::Dot), Node::Ref(Rule::Identifier), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Dot), Node::Ref(Rule::Identifier)]))]), Node::Seq(&[Node::Ref(Rule::QualifiedName), Node::Ref(Rule::Dot), Node::Ref(Rule::Identifier), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Dot), Node::Ref(Rule::Identifier)]))])]);
static BODY_ASSOCIATED_TARGET: Node = Node::Seq(&[Node::Ref(Rule::QualifiedName), Node::Ref(Rule::ConstArguments), Node::Ref(Rule::NamespaceSeparator), Node::Ref(Rule::Identifier)]);
static BODY_MODERN_CALL: Node = Node::Seq(&[Node::Alt(&[Node::Term("cant"), Node::Term("call")]), Node::Alt(&[Node::Ref(Rule::MethodTarget), Node::Ref(Rule::AssociatedTarget), Node::Ref(Rule::QualifiedName)]), Node::Opt(&Node::Ref(Rule::ConstArguments)), Node::Ref(Rule::ModernArgumentList)]);
static BODY_MODERN_UNCALL: Node = Node::Seq(&[Node::Alt(&[Node::Term("recant"), Node::Term("uncall")]), Node::Alt(&[Node::Ref(Rule::MethodTarget), Node::Ref(Rule::AssociatedTarget), Node::Ref(Rule::QualifiedName)]), Node::Opt(&Node::Ref(Rule::ConstArguments)), Node::Ref(Rule::ModernArgumentList)]);
static BODY_MODERN_ARGUMENT_LIST: Node = Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Argument), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Argument)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightParenthesis)]);
static BODY_MODERN_IF: Node = Node::Alt(&[Node::Ref(Rule::ModernIfLet), Node::Seq(&[Node::Ref(Rule::ModernConditional), Node::Opt(&Node::Seq(&[Node::Term("fi"), Node::Ref(Rule::Expression)]))])]);
static BODY_MODERN_IF_LET: Node = Node::Seq(&[Node::Term("if"), Node::Term("let"), Node::Ref(Rule::ModernMatchPattern), Node::Ref(Rule::Assign), Node::Alt(&[Node::Ref(Rule::ArrayElement), Node::Ref(Rule::Place)]), Node::Ref(Rule::ModernBlock), Node::Opt(&Node::Seq(&[Node::Term("else"), Node::Alt(&[Node::Ref(Rule::ModernIfLet), Node::Ref(Rule::ModernConditional), Node::Ref(Rule::ModernBlock)])]))]);
static BODY_MODERN_CONDITIONAL: Node = Node::Seq(&[Node::Term("if"), Node::Ref(Rule::Expression), Node::Ref(Rule::ModernBlock), Node::Opt(&Node::Seq(&[Node::Term("else"), Node::Alt(&[Node::Ref(Rule::ModernIfLet), Node::Ref(Rule::ModernConditional), Node::Ref(Rule::ModernBlock)])]))]);
static BODY_MODERN_MATCH: Node = Node::Seq(&[Node::Term("match"), Node::Ref(Rule::Expression), Node::Ref(Rule::LeftBrace), Node::Opt(&Node::Seq(&[Node::Ref(Rule::ModernMatchArm), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ModernMatchArm)])), Node::Opt(&Node::Ref(Rule::Comma))])), Node::Ref(Rule::RightBrace)]);
static BODY_MODERN_MATCH_ARM: Node = Node::Seq(&[Node::Ref(Rule::ModernMatchPattern), Node::Opt(&Node::Ref(Rule::MatchGuard)), Node::Ref(Rule::Arrow), Node::Ref(Rule::ModernBlock)]);
static BODY_MODERN_MATCH_PATTERN: Node = Node::Seq(&[Node::Ref(Rule::ModernPatternAlternative), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Or), Node::Ref(Rule::ModernPatternAlternative)]))]);
static BODY_MODERN_PATTERN_ALTERNATIVE: Node = Node::Alt(&[Node::Ref(Rule::ScalarPatternRange), Node::Seq(&[Node::Ref(Rule::VariantTag), Node::Opt(&Node::Alt(&[Node::Ref(Rule::TuplePattern), Node::Ref(Rule::ModernRecordPattern)]))]), Node::Ref(Rule::ScalarPatternAtom)]);
static BODY_SCALAR_PATTERN_RANGE: Node = Node::Seq(&[Node::Ref(Rule::ScalarPatternAtom), Node::Alt(&[Node::Ref(Rule::InclusiveRange), Node::Ref(Rule::ExclusiveRange)]), Node::Ref(Rule::ScalarPatternAtom)]);
static BODY_SCALAR_PATTERN_ATOM: Node = Node::Alt(&[Node::Ref(Rule::ConstCall), Node::Ref(Rule::ScalarLimit), Node::Ref(Rule::VariantTag), Node::Seq(&[Node::Ref(Rule::Minus), Node::Ref(Rule::Number)]), Node::Ref(Rule::Number), Node::Ref(Rule::CharacterLiteral), Node::Ref(Rule::Identifier)]);
static BODY_MODERN_RECORD_PATTERN: Node = Node::Seq(&[Node::Ref(Rule::LeftBrace), Node::Alt(&[Node::Ref(Rule::ExclusiveRange), Node::Seq(&[Node::Ref(Rule::Identifier), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::Identifier)])), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Ref(Rule::ExclusiveRange)]))])]), Node::Ref(Rule::RightBrace)]);
static BODY_MODERN_LOOP: Node = Node::Seq(&[Node::Term("from"), Node::Ref(Rule::Expression), Node::Rep(&Node::Ref(Rule::LoopClause)), Node::Ref(Rule::ModernBlock), Node::Opt(&Node::Seq(&[Node::Term("loop"), Node::Ref(Rule::ModernBlock)])), Node::Term("until"), Node::Ref(Rule::Expression)]);
static BODY_MODERN_WITH: Node = Node::Seq(&[Node::Term("with"), Node::Ref(Rule::ModernBlock), Node::Opt(&Node::Term("do")), Node::Ref(Rule::ModernBlock)]);
static BODY_MODERN_LOCAL: Node = Node::Seq(&[Node::Term("local"), Node::Opt(&Node::Ref(Rule::SecretQualifier)), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ScalarType), Node::Ref(Rule::Identifier)]), Node::Seq(&[Node::Ref(Rule::Identifier), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Colon), Node::Ref(Rule::ModernType)]))])]), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::Assign), Node::Ref(Rule::ConstArrayValue), Node::Ref(Rule::ModernBlock)]), Node::Seq(&[Node::Ref(Rule::Assign), Node::Ref(Rule::Expression), Node::Ref(Rule::ModernBlock)]), Node::Ref(Rule::ModernBlock)]), Node::Term("delocal"), Node::Ref(Rule::Identifier), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Assign), Node::Ref(Rule::ConstArrayValue)]))]);
static BODY_MODERN_FOR: Node = Node::Seq(&[Node::Term("for"), Node::Ref(Rule::Identifier), Node::Term("in"), Node::Ref(Rule::ModernForRange), Node::Ref(Rule::ModernBlock)]);
static BODY_MODERN_FOR_RANGE: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Expression), Node::Alt(&[Node::Ref(Rule::InclusiveRange), Node::Ref(Rule::ExclusiveRange)]), Node::Ref(Rule::Expression), Node::Ref(Rule::RightParenthesis), Node::Ref(Rule::RangeModifiers)]), Node::Seq(&[Node::Ref(Rule::Expression), Node::Alt(&[Node::Ref(Rule::InclusiveRange), Node::Ref(Rule::ExclusiveRange)]), Node::Ref(Rule::Expression)])]);
static BODY_RANGE_MODIFIERS: Node = Node::Alt(&[Node::Seq(&[Node::Ref(Rule::StepBy), Node::Opt(&Node::Ref(Rule::ReverseRange))]), Node::Seq(&[Node::Ref(Rule::ReverseRange), Node::Opt(&Node::Ref(Rule::StepBy))])]);
static BODY_STEP_BY: Node = Node::Seq(&[Node::Ref(Rule::Dot), Node::Ref(Rule::StepKeyword), Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::Expression), Node::Ref(Rule::RightParenthesis)]);
static BODY_REVERSE_RANGE: Node = Node::Seq(&[Node::Ref(Rule::Dot), Node::Term("rev"), Node::Ref(Rule::LeftParenthesis), Node::Ref(Rule::RightParenthesis)]);
static BODY_EXCLUSIVE_RANGE: Node = Node::Term("..");
static BODY_INCLUSIVE_RANGE: Node = Node::Term("..=");
static BODY_LAYOUT: Node = Node::Rep(&Node::Alt(&[Node::Ref(Rule::WhiteSpace), Node::Ref(Rule::Comment)]));
static BODY_WHITE_SPACE: Node = Node::Alt(&[Node::Term(" "), Node::Special(Special::Tab), Node::Special(Special::LineFeed), Node::Special(Special::CarriageReturn)]);
static BODY_COMMENT: Node = Node::Seq(&[Node::Term("//"), Node::Rep(&Node::Special(Special::AnyExceptLineEnd))]);
static BODY_IDENTIFIER: Node = Node::Except(&Node::Ref(Rule::Name), &Node::Special(Special::Keyword));
static BODY_NAME: Node = Node::Seq(&[Node::Alt(&[Node::Ref(Rule::Letter), Node::Term("_")]), Node::Rep(&Node::Alt(&[Node::Ref(Rule::Letter), Node::Ref(Rule::Digit), Node::Term("_")]))]);
static BODY_STRING_LITERAL: Node = Node::Seq(&[Node::Term("\""), Node::Rep(&Node::Ref(Rule::StringChar)), Node::Term("\"")]);
static BODY_STRING_CHAR: Node = Node::Except(&Node::Special(Special::AnyExceptLineEnd), &Node::Term("\""));
static BODY_CHARACTER_LITERAL: Node = Node::Seq(&[Node::Term("'"), Node::Alt(&[Node::Ref(Rule::CharacterEscape), Node::Ref(Rule::CharacterByte)]), Node::Term("'")]);
static BODY_BYTE_STRING_LITERAL: Node = Node::Seq(&[Node::Term("b\""), Node::Rep(&Node::Alt(&[Node::Ref(Rule::ByteStringEscape), Node::Ref(Rule::StringByte)])), Node::Term("\"")]);
static BODY_LITERAL_ESCAPE: Node = Node::Alt(&[Node::Term("n"), Node::Term("r"), Node::Term("t"), Node::Term("0"), Node::Term("\\"), Node::Seq(&[Node::Term("x"), Node::Ref(Rule::HexDigit), Node::Ref(Rule::HexDigit)])]);
static BODY_CHARACTER_ESCAPE: Node = Node::Seq(&[Node::Term("\\"), Node::Alt(&[Node::Ref(Rule::LiteralEscape), Node::Term("'")])]);
static BODY_BYTE_STRING_ESCAPE: Node = Node::Seq(&[Node::Term("\\"), Node::Alt(&[Node::Ref(Rule::LiteralEscape), Node::Term("\"")])]);
static BODY_CHARACTER_BYTE: Node = Node::Except(&Node::Special(Special::AnyExceptLineEnd), &Node::Alt(&[Node::Term("'"), Node::Term("\\")]));
static BODY_STRING_BYTE: Node = Node::Except(&Node::Special(Special::AnyExceptLineEnd), &Node::Alt(&[Node::Term("\""), Node::Term("\\")]));
static BODY_NUMBER: Node = Node::Alt(&[Node::Ref(Rule::HexLiteral), Node::Ref(Rule::BinaryLiteral), Node::Ref(Rule::DecimalLiteral)]);
static BODY_HEX_LITERAL: Node = Node::Seq(&[Node::Term("0"), Node::Alt(&[Node::Term("x"), Node::Term("X")]), Node::Ref(Rule::HexDigit), Node::Rep(&Node::Seq(&[Node::Opt(&Node::Term("_")), Node::Ref(Rule::HexDigit)]))]);
static BODY_BINARY_LITERAL: Node = Node::Seq(&[Node::Term("0"), Node::Alt(&[Node::Term("b"), Node::Term("B")]), Node::Ref(Rule::BinaryDigit), Node::Rep(&Node::Seq(&[Node::Opt(&Node::Term("_")), Node::Ref(Rule::BinaryDigit)]))]);
static BODY_DECIMAL_LITERAL: Node = Node::Seq(&[Node::Ref(Rule::Digit), Node::Rep(&Node::Seq(&[Node::Opt(&Node::Term("_")), Node::Ref(Rule::Digit)]))]);
static BODY_BINARY_DIGIT: Node = Node::Alt(&[Node::Term("0"), Node::Term("1")]);
static BODY_HEX_DIGIT: Node = Node::Alt(&[Node::Ref(Rule::Digit), Node::Term("a"), Node::Term("b"), Node::Term("c"), Node::Term("d"), Node::Term("e"), Node::Term("f"), Node::Term("A"), Node::Term("B"), Node::Term("C"), Node::Term("D"), Node::Term("E"), Node::Term("F")]);
static BODY_DIGIT: Node = Node::Alt(&[Node::Term("0"), Node::Term("1"), Node::Term("2"), Node::Term("3"), Node::Term("4"), Node::Term("5"), Node::Term("6"), Node::Term("7"), Node::Term("8"), Node::Term("9")]);
static BODY_LETTER: Node = Node::Alt(&[Node::Term("a"), Node::Term("b"), Node::Term("c"), Node::Term("d"), Node::Term("e"), Node::Term("f"), Node::Term("g"), Node::Term("h"), Node::Term("i"), Node::Term("j"), Node::Term("k"), Node::Term("l"), Node::Term("m"), Node::Term("n"), Node::Term("o"), Node::Term("p"), Node::Term("q"), Node::Term("r"), Node::Term("s"), Node::Term("t"), Node::Term("u"), Node::Term("v"), Node::Term("w"), Node::Term("x"), Node::Term("y"), Node::Term("z"), Node::Term("A"), Node::Term("B"), Node::Term("C"), Node::Term("D"), Node::Term("E"), Node::Term("F"), Node::Term("G"), Node::Term("H"), Node::Term("I"), Node::Term("J"), Node::Term("K"), Node::Term("L"), Node::Term("M"), Node::Term("N"), Node::Term("O"), Node::Term("P"), Node::Term("Q"), Node::Term("R"), Node::Term("S"), Node::Term("T"), Node::Term("U"), Node::Term("V"), Node::Term("W"), Node::Term("X"), Node::Term("Y"), Node::Term("Z")]);
static BODY_CONST_PARAMETERS: Node = Node::Seq(&[Node::Ref(Rule::Less), Node::Alt(&[Node::Ref(Rule::ConstParameter), Node::Ref(Rule::TypeParameter)]), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Alt(&[Node::Ref(Rule::ConstParameter), Node::Ref(Rule::TypeParameter)])])), Node::Ref(Rule::Greater)]);
static BODY_CONST_PARAMETER: Node = Node::Seq(&[Node::Term("const"), Node::Ref(Rule::Identifier), Node::Ref(Rule::Colon), Node::Alt(&[Node::Ref(Rule::TypeU32), Node::Ref(Rule::Identifier)])]);
static BODY_TYPE_PARAMETER: Node = Node::Seq(&[Node::Ref(Rule::Identifier), Node::Opt(&Node::Seq(&[Node::Ref(Rule::Colon), Node::Ref(Rule::TraitBounds)]))]);
static BODY_TRAIT_BOUNDS: Node = Node::Seq(&[Node::Ref(Rule::TraitBound), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Plus), Node::Ref(Rule::TraitBound)]))]);
static BODY_TRAIT_BOUND: Node = Node::Seq(&[Node::Ref(Rule::QualifiedName), Node::Opt(&Node::Ref(Rule::TypeConstArguments))]);
static BODY_CONST_ARGUMENTS: Node = Node::Seq(&[Node::Ref(Rule::NamespaceSeparator), Node::Ref(Rule::Less), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ConstWord), Node::Except(&Node::Opt(&Node::Ref(Rule::Less)), &Node::Ref(Rule::Less))]), Node::Ref(Rule::ModernType)]), Node::Rep(&Node::Seq(&[Node::Ref(Rule::Comma), Node::Alt(&[Node::Seq(&[Node::Ref(Rule::ConstWord), Node::Except(&Node::Opt(&Node::Ref(Rule::Less)), &Node::Ref(Rule::Less))]), Node::Ref(Rule::ModernType)])])), Node::Ref(Rule::Greater)]);
static BODY_SCALAR_LIMIT: Node = Node::Seq(&[Node::Special(Special::ModernEdition), Node::Ref(Rule::ScalarType), Node::Term("::"), Node::Ref(Rule::Identifier)]);
static BODY_STEP_KEYWORD: Node = Node::Term("step_by");

/// The terminals of the syntactic productions, longest first.
pub static TERMINALS: [&str; 159] = [
    "declassify",
    "out_commit",
    "rotl_lanes",
    "rotr_lanes",
    "swap_lanes",
    "decreases",
    "invariant",
    "procedure",
    "continue",
    "requires",
    "smulhi64",
    "umulhi64",
    "channel",
    "delocal",
    "edition",
    "ensures",
    "in_exch",
    "step_by",
    "Stream",
    "assert",
    "commit",
    "import",
    "in_end",
    "recant",
    "region",
    "return",
    "sdiv64",
    "secret",
    "srem64",
    "struct",
    "udiv64",
    "uncall",
    "urem64",
    "array",
    "break",
    "const",
    "fails",
    "local",
    "match",
    "needs",
    "parkz",
    "proof",
    "retag",
    "rotl=",
    "rotr=",
    "splat",
    "trait",
    "until",
    "wakez",
    "while",
    "2lal",
    "bool",
    "burn",
    "call",
    "cant",
    "else",
    "enum",
    "from",
    "impl",
    "loop",
    "park",
    "qmul",
    "recv",
    "self",
    "send",
    "simd",
    "skip",
    "swap",
    "then",
    "type",
    "wake",
    "with",
    "*^$",
    "..=",
    "<<=",
    "<=$",
    "<=>",
    ">=$",
    ">>$",
    ">>=",
    "end",
    "for",
    "i16",
    "i32",
    "i64",
    "law",
    "len",
    "let",
    "mut",
    "old",
    "pub",
    "q16",
    "q32",
    "rev",
    "rof",
    "u16",
    "u32",
    "u64",
    "via",
    "!=",
    "%$",
    "%=",
    "&&",
    "&=",
    "*=",
    "*^",
    "+=",
    "-=",
    "->",
    "..",
    "/$",
    "/=",
    "::",
    "<$",
    "<<",
    "<=",
    "==",
    "=>",
    ">$",
    ">=",
    ">>",
    "^=",
    "as",
    "at",
    "do",
    "fi",
    "fn",
    "i8",
    "if",
    "in",
    "to",
    "u8",
    "|=",
    "||",
    "!",
    "#",
    "%",
    "&",
    "(",
    ")",
    "*",
    "+",
    ",",
    "-",
    ".",
    "/",
    ":",
    ";",
    "<",
    "=",
    ">",
    "[",
    "]",
    "^",
    "m",
    "{",
    "|",
    "}",
    "~",
];

/// The terminal `!`.
pub const NOT: &str = "!";

/// The terminal `!=`.
pub const NOT_EQUAL: &str = "!=";

/// The terminal `#`.
pub const HASH: &str = "#";

/// The terminal `%`.
pub const REMAINDER: &str = "%";

/// The terminal `%$`.
pub const SIGNED_REMAINDER: &str = "%$";

/// The terminal `%=`.
pub const REMAINDER_ASSIGN: &str = "%=";

/// The terminal `&`.
pub const AND: &str = "&";

/// The terminal `&&`.
pub const LOGICAL_AND: &str = "&&";

/// The terminal `&=`.
pub const AND_ASSIGN: &str = "&=";

/// The terminal `(`.
pub const LEFT_PARENTHESIS: &str = "(";

/// The terminal `)`.
pub const RIGHT_PARENTHESIS: &str = ")";

/// The terminal `*`.
pub const TIMES: &str = "*";

/// The terminal `*=`.
pub const MULTIPLY_ASSIGN: &str = "*=";

/// The terminal `*^`.
pub const HIGH_TIMES: &str = "*^";

/// The terminal `*^$`.
pub const SIGNED_HIGH_TIMES: &str = "*^$";

/// The terminal `+`.
pub const PLUS: &str = "+";

/// The terminal `+=`.
pub const ADD_ASSIGN: &str = "+=";

/// The terminal `,`.
pub const COMMA: &str = ",";

/// The terminal `-`.
pub const MINUS: &str = "-";

/// The terminal `-=`.
pub const SUBTRACT_ASSIGN: &str = "-=";

/// The terminal `->`.
pub const THIN_ARROW: &str = "->";

/// The terminal `.`.
pub const DOT: &str = ".";

/// The terminal `..`.
pub const EXCLUSIVE_RANGE: &str = "..";

/// The terminal `..=`.
pub const INCLUSIVE_RANGE: &str = "..=";

/// The terminal `/`.
pub const DIVIDE: &str = "/";

/// The terminal `/$`.
pub const SIGNED_DIVIDE: &str = "/$";

/// The terminal `/=`.
pub const DIVIDE_ASSIGN: &str = "/=";

/// The terminal `2lal`.
pub const TWO_PHASE_ARCHITECTURE: &str = "2lal";

/// The terminal `:`.
pub const COLON: &str = ":";

/// The terminal `::`.
pub const NAMESPACE_SEPARATOR: &str = "::";

/// The terminal `;`.
pub const SEMICOLON: &str = ";";

/// The terminal `<`.
pub const LESS: &str = "<";

/// The terminal `<$`.
pub const SIGNED_LESS: &str = "<$";

/// The terminal `<<`.
pub const SHIFT_LEFT: &str = "<<";

/// The terminal `<<=`.
pub const SHIFT_LEFT_ASSIGN: &str = "<<=";

/// The terminal `<=`.
pub const LESS_EQUAL: &str = "<=";

/// The terminal `<=$`.
pub const SIGNED_LESS_EQUAL: &str = "<=$";

/// The terminal `<=>`.
pub const SWAP_OPERATOR: &str = "<=>";

/// The terminal `=`.
pub const ASSIGN: &str = "=";

/// The terminal `==`.
pub const EQUAL: &str = "==";

/// The terminal `=>`.
pub const ARROW: &str = "=>";

/// The terminal `>`.
pub const GREATER: &str = ">";

/// The terminal `>$`.
pub const SIGNED_GREATER: &str = ">$";

/// The terminal `>=`.
pub const GREATER_EQUAL: &str = ">=";

/// The terminal `>=$`.
pub const SIGNED_GREATER_EQUAL: &str = ">=$";

/// The terminal `>>`.
pub const SHIFT_RIGHT: &str = ">>";

/// The terminal `>>$`.
pub const ARITHMETIC_SHIFT_RIGHT: &str = ">>$";

/// The terminal `>>=`.
pub const SHIFT_RIGHT_ASSIGN: &str = ">>=";

/// The terminal `Stream`.
pub const STREAM_TYPE: &str = "Stream";

/// The terminal `[`.
pub const LEFT_BRACKET: &str = "[";

/// The terminal `]`.
pub const RIGHT_BRACKET: &str = "]";

/// The terminal `^`.
pub const XOR: &str = "^";

/// The terminal `^=`.
pub const XOR_ASSIGN: &str = "^=";

/// The terminal `array`.
pub const KW_ARRAY: &str = "array";

/// The terminal `as`.
pub const KW_AS: &str = "as";

/// The terminal `assert`.
pub const KW_ASSERT: &str = "assert";

/// The terminal `at`.
pub const KW_AT: &str = "at";

/// The terminal `bool`.
pub const TYPE_BOOL: &str = "bool";

/// The terminal `break`.
pub const CONST_BREAK: &str = "break";

/// The terminal `burn`.
pub const KW_BURN: &str = "burn";

/// The terminal `call`.
pub const KW_CALL: &str = "call";

/// The terminal `cant`.
pub const KW_CANT: &str = "cant";

/// The terminal `channel`.
pub const KW_CHANNEL: &str = "channel";

/// The terminal `commit`.
pub const KW_COMMIT: &str = "commit";

/// The terminal `const`.
pub const KW_CONST: &str = "const";

/// The terminal `continue`.
pub const CONST_CONTINUE: &str = "continue";

/// The terminal `declassify`.
pub const KW_DECLASSIFY: &str = "declassify";

/// The terminal `decreases`.
pub const KW_DECREASES: &str = "decreases";

/// The terminal `delocal`.
pub const KW_DELOCAL: &str = "delocal";

/// The terminal `do`.
pub const KW_DO: &str = "do";

/// The terminal `edition`.
pub const KW_EDITION: &str = "edition";

/// The terminal `else`.
pub const KW_ELSE: &str = "else";

/// The terminal `end`.
pub const KW_END: &str = "end";

/// The terminal `ensures`.
pub const KW_ENSURES: &str = "ensures";

/// The terminal `enum`.
pub const KW_ENUM: &str = "enum";

/// The terminal `fails`.
pub const KW_FAILS: &str = "fails";

/// The terminal `fi`.
pub const KW_FI: &str = "fi";

/// The terminal `fn`.
pub const KW_FN: &str = "fn";

/// The terminal `for`.
pub const KW_FOR: &str = "for";

/// The terminal `from`.
pub const KW_FROM: &str = "from";

/// The terminal `i16`.
pub const TYPE_I16: &str = "i16";

/// The terminal `i32`.
pub const TYPE_I32: &str = "i32";

/// The terminal `i64`.
pub const TYPE_I64: &str = "i64";

/// The terminal `i8`.
pub const TYPE_I8: &str = "i8";

/// The terminal `if`.
pub const KW_IF: &str = "if";

/// The terminal `impl`.
pub const KW_IMPL: &str = "impl";

/// The terminal `import`.
pub const KW_IMPORT: &str = "import";

/// The terminal `in`.
pub const KW_IN: &str = "in";

/// The terminal `in_end`.
pub const INPUT_END: &str = "in_end";

/// The terminal `in_exch`.
pub const INPUT_EXCHANGE: &str = "in_exch";

/// The terminal `invariant`.
pub const KW_INVARIANT: &str = "invariant";

/// The terminal `law`.
pub const KW_LAW: &str = "law";

/// The terminal `len`.
pub const KW_LEN: &str = "len";

/// The terminal `let`.
pub const KW_LET: &str = "let";

/// The terminal `local`.
pub const KW_LOCAL: &str = "local";

/// The terminal `loop`.
pub const KW_LOOP: &str = "loop";

/// The terminal `m`.
pub const MEMORY: &str = "m";

/// The terminal `match`.
pub const KW_MATCH: &str = "match";

/// The terminal `mut`.
pub const MUTABLE_QUALIFIER: &str = "mut";

/// The terminal `needs`.
pub const KW_NEEDS: &str = "needs";

/// The terminal `old`.
pub const KW_OLD: &str = "old";

/// The terminal `out_commit`.
pub const OUTPUT_COMMIT: &str = "out_commit";

/// The terminal `park`.
pub const PARK: &str = "park";

/// The terminal `parkz`.
pub const PARK_ZERO: &str = "parkz";

/// The terminal `procedure`.
pub const KW_PROCEDURE: &str = "procedure";

/// The terminal `proof`.
pub const KW_PROOF: &str = "proof";

/// The terminal `pub`.
pub const VISIBILITY: &str = "pub";

/// The terminal `q16`.
pub const TYPE_Q16: &str = "q16";

/// The terminal `q32`.
pub const TYPE_Q32: &str = "q32";

/// The terminal `qmul`.
pub const KW_QMUL: &str = "qmul";

/// The terminal `recant`.
pub const KW_RECANT: &str = "recant";

/// The terminal `recv`.
pub const KW_RECV: &str = "recv";

/// The terminal `region`.
pub const KW_REGION: &str = "region";

/// The terminal `requires`.
pub const KW_REQUIRES: &str = "requires";

/// The terminal `retag`.
pub const KW_RETAG: &str = "retag";

/// The terminal `return`.
pub const KW_RETURN: &str = "return";

/// The terminal `rev`.
pub const KW_REV: &str = "rev";

/// The terminal `rof`.
pub const KW_ROF: &str = "rof";

/// The terminal `rotl=`.
pub const ROTATE_LEFT_ASSIGN: &str = "rotl=";

/// The terminal `rotl_lanes`.
pub const LANE_ROTATE_LEFT: &str = "rotl_lanes";

/// The terminal `rotr=`.
pub const ROTATE_RIGHT_ASSIGN: &str = "rotr=";

/// The terminal `rotr_lanes`.
pub const LANE_ROTATE_RIGHT: &str = "rotr_lanes";

/// The terminal `sdiv64`.
pub const LANE_SDIV: &str = "sdiv64";

/// The terminal `secret`.
pub const SECRET_QUALIFIER: &str = "secret";

/// The terminal `self`.
pub const KW_SELF: &str = "self";

/// The terminal `send`.
pub const KW_SEND: &str = "send";

/// The terminal `simd`.
pub const KW_SIMD: &str = "simd";

/// The terminal `skip`.
pub const SKIP_STATEMENT: &str = "skip";

/// The terminal `smulhi64`.
pub const LANE_SMULHI: &str = "smulhi64";

/// The terminal `splat`.
pub const KW_SPLAT: &str = "splat";

/// The terminal `srem64`.
pub const LANE_SREM: &str = "srem64";

/// The terminal `step_by`.
pub const STEP_KEYWORD: &str = "step_by";

/// The terminal `struct`.
pub const KW_STRUCT: &str = "struct";

/// The terminal `swap`.
pub const KW_SWAP: &str = "swap";

/// The terminal `swap_lanes`.
pub const LANE_SWAP_OP: &str = "swap_lanes";

/// The terminal `then`.
pub const KW_THEN: &str = "then";

/// The terminal `to`.
pub const KW_TO: &str = "to";

/// The terminal `trait`.
pub const KW_TRAIT: &str = "trait";

/// The terminal `type`.
pub const KW_TYPE: &str = "type";

/// The terminal `u16`.
pub const TYPE_U16: &str = "u16";

/// The terminal `u32`.
pub const TYPE_U32: &str = "u32";

/// The terminal `u64`.
pub const TYPE_U64: &str = "u64";

/// The terminal `u8`.
pub const TYPE_U8: &str = "u8";

/// The terminal `udiv64`.
pub const LANE_UDIV: &str = "udiv64";

/// The terminal `umulhi64`.
pub const LANE_UMULHI: &str = "umulhi64";

/// The terminal `uncall`.
pub const KW_UNCALL: &str = "uncall";

/// The terminal `until`.
pub const KW_UNTIL: &str = "until";

/// The terminal `urem64`.
pub const LANE_UREM: &str = "urem64";

/// The terminal `via`.
pub const KW_VIA: &str = "via";

/// The terminal `wake`.
pub const WAKE: &str = "wake";

/// The terminal `wakez`.
pub const WAKE_ZERO: &str = "wakez";

/// The terminal `while`.
pub const KW_WHILE: &str = "while";

/// The terminal `with`.
pub const KW_WITH: &str = "with";

/// The terminal `{`.
pub const LEFT_BRACE: &str = "{";

/// The terminal `|`.
pub const OR: &str = "|";

/// The terminal `|=`.
pub const OR_ASSIGN: &str = "|=";

/// The terminal `||`.
pub const LOGICAL_OR: &str = "||";

/// The terminal `}`.
pub const RIGHT_BRACE: &str = "}";

/// The terminal `~`.
pub const COMPLEMENT: &str = "~";
