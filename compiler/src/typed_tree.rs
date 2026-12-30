//! A program whose names are resolved and whose types are right.

use crate::source::SourceRange;
use crate::values::{ArithmeticOperator, ComparisonOperator, LogicOperator, Value, ValueType};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionIndex(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VariableIndex(pub usize);

#[derive(Debug)]
pub struct Program {
    pub functions: Vec<Function>,
    pub tests: Vec<Test>,
}

#[derive(Debug)]
pub struct Function {
    pub name: String,
    pub parameter_count: usize,
    pub result: Option<ValueType>,
    pub body: Body,
}

#[derive(Debug)]
pub struct Test {
    pub name: String,
    pub name_range: SourceRange,
    pub body: Body,
}

/// The parameters are the first variables.
#[derive(Debug)]
pub struct Body {
    pub variables: Vec<Variable>,
    pub statements: Vec<Statement>,
    pub range: SourceRange,
}

#[derive(Debug)]
pub struct Variable {
    pub name: String,
    pub value_type: ValueType,
}

#[derive(Debug)]
pub struct Statement {
    pub kind: StatementKind,
    pub range: SourceRange,
}

#[derive(Debug)]
pub enum StatementKind {
    /// A declaration is the first assignment of its variable.
    Assignment {
        target: VariableIndex,
        value: Expression,
    },
    Call(Call),
    If {
        branches: Vec<Branch>,
        otherwise: Vec<Statement>,
    },
    /// Without a condition only `break` and `return` leave the loop.
    Loop {
        condition: Option<Expression>,
        body: Vec<Statement>,
        step: Option<Box<Statement>>,
    },
    Break,
    Continue,
    Return(Option<Expression>),
    Assert(Expression),
    Block(Vec<Statement>),
}

#[derive(Debug)]
pub struct Branch {
    pub condition: Expression,
    pub body: Vec<Statement>,
}

#[derive(Debug)]
pub struct Expression {
    pub kind: ExpressionKind,
    pub value_type: ValueType,
    pub range: SourceRange,
}

#[derive(Debug)]
pub enum ExpressionKind {
    Constant(Value),
    Variable(VariableIndex),
    Negate(Box<Expression>),
    Not(Box<Expression>),
    /// All operands have the type of the result.
    Arithmetic {
        first: Box<Expression>,
        rest: Vec<ArithmeticStep>,
    },
    /// Both operands have the same type.
    Comparison {
        operator: ComparisonOperator,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    Logic {
        operator: LogicOperator,
        operands: Vec<Expression>,
    },
    Call(Call),
    /// From the type of the operand to the type of the expression.
    Conversion(Box<Expression>),
}

#[derive(Debug)]
pub struct ArithmeticStep {
    pub operator: ArithmeticOperator,
    pub operand: Expression,
    /// From the start of the first operand to the end of this one.
    pub range: SourceRange,
}

#[derive(Debug)]
pub struct Call {
    pub function: FunctionIndex,
    pub arguments: Vec<Expression>,
    pub range: SourceRange,
}
