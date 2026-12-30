//! What the parser has read, before names and types are known.
//!
//! Operators of the same precedence and `else if` form flat lists, so the depth of the tree is
//! bounded by the nesting that the parser allows, not by the length of the source.

use crate::source::SourceRange;
use crate::values::{ArithmeticOperator, ComparisonOperator, LogicOperator, ValueType};
use std::collections::HashSet;

#[derive(Debug, Default)]
pub struct Program {
    pub functions: Vec<Function>,
    pub tests: Vec<Test>,
    /// Names from the top level whose declarations were refused. Their uses are no new mistakes.
    pub refused_names: HashSet<String>,
}

#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub range: SourceRange,
}

#[derive(Debug)]
pub struct Function {
    pub result: TypeName,
    pub name: Name,
    pub parameters: Vec<Parameter>,
    /// `false` when a mistake in the list hides how many parameters there are.
    pub knows_parameters: bool,
    pub body: Body,
}

#[derive(Debug)]
pub struct Parameter {
    /// `mut` in front of it is already reported.
    pub is_mutable: bool,
    pub type_name: TypeName,
    pub name: Name,
}

#[derive(Debug)]
pub struct Test {
    pub name: String,
    pub name_range: SourceRange,
    pub body: Body,
}

#[derive(Debug)]
pub struct Body {
    pub block: Block,
    /// Names from the text that the parser skipped after a mistake.
    pub skipped_names: HashSet<String>,
    /// The skipped text could hold the `return` that the body misses.
    pub may_have_skipped_return: bool,
}

#[derive(Debug)]
pub struct TypeName {
    pub kind: TypeNameKind,
    pub range: SourceRange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeNameKind {
    Value(ValueType),
    Void,
    Auto,
    Unknown(String),
    /// Already reported.
    Invalid,
}

/// The range includes both braces.
#[derive(Debug)]
pub struct Block {
    pub statements: Vec<Statement>,
    pub range: SourceRange,
}

#[derive(Debug)]
pub struct Statement {
    pub kind: StatementKind,
    pub range: SourceRange,
}

#[derive(Debug)]
pub enum StatementKind {
    Declaration {
        is_mutable: bool,
        type_name: TypeName,
        name: Name,
        value: Expression,
    },
    Assignment {
        target: Name,
        value: Expression,
    },
    CompoundAssignment {
        target: Name,
        operator: ArithmeticOperator,
        operator_range: SourceRange,
        value: Expression,
    },
    /// `++` adds one and `--` subtracts one.
    Step {
        target: Name,
        operator: ArithmeticOperator,
        range: SourceRange,
    },
    Expression(Expression),
    If {
        branches: Vec<Branch>,
        otherwise: Option<Block>,
    },
    While {
        condition: Expression,
        body: Block,
    },
    For {
        initializer: Option<Box<Statement>>,
        condition: Option<Expression>,
        step: Option<Box<Statement>>,
        body: Block,
    },
    Break,
    Continue,
    Return(Option<Expression>),
    Assert(Expression),
    Block(Block),
}

#[derive(Debug)]
pub struct Branch {
    pub condition: Expression,
    pub body: Block,
}

#[derive(Debug)]
pub struct Expression {
    pub kind: ExpressionKind,
    pub range: SourceRange,
}

#[derive(Debug)]
pub enum ExpressionKind {
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Name(String),
    Negate(Box<Expression>),
    Not(Box<Expression>),
    Arithmetic {
        first: Box<Expression>,
        rest: Vec<ArithmeticStep>,
    },
    Comparison {
        operator: ComparisonOperator,
        operator_range: SourceRange,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    Logic {
        operator: LogicOperator,
        operands: Vec<Expression>,
    },
    Call {
        function: Name,
        arguments: Vec<Expression>,
    },
    Conversion {
        target: ValueType,
        arguments: Vec<Expression>,
    },
    /// Already reported.
    Invalid,
}

#[derive(Debug)]
pub struct ArithmeticStep {
    pub operator: ArithmeticOperator,
    pub operator_range: SourceRange,
    pub operand: Expression,
}
