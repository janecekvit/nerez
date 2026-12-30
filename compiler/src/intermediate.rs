//! The Nerez IR: a control flow graph of basic blocks over typed places.

use crate::source::SourceRange;
use crate::typed_tree::FunctionIndex;
use crate::values::{ArithmeticOperator, ComparisonOperator, Value, ValueType};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockIndex(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalIndex(pub usize);

/// The bodies of tests are functions behind the functions of the source.
#[derive(Debug)]
pub struct Program {
    pub functions: Vec<Function>,
    pub tests: Vec<Test>,
}

#[derive(Debug)]
pub struct Test {
    pub name: String,
    pub name_range: SourceRange,
    pub function: FunctionIndex,
}

/// The parameters are the first locals and the first block is the entry.
#[derive(Debug)]
pub struct Function {
    pub name: String,
    pub parameter_count: usize,
    pub locals: Vec<Local>,
    pub result: Option<ValueType>,
    pub blocks: Vec<BasicBlock>,
}

/// A variable of the source, or an intermediate value without a name.
#[derive(Debug)]
pub struct Local {
    pub name: Option<String>,
    pub value_type: ValueType,
}

#[derive(Debug)]
pub struct BasicBlock {
    pub instructions: Vec<Instruction>,
    pub terminator: Terminator,
}

/// What an instruction reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub local: LocalIndex,
}

#[derive(Clone, Copy, Debug)]
pub enum Operand {
    Constant(Value),
    Copy(Place),
}

#[derive(Debug)]
pub struct Instruction {
    pub kind: InstructionKind,
    pub range: SourceRange,
}

#[derive(Debug)]
pub enum InstructionKind {
    Assign {
        target: Place,
        operation: Operation,
    },
    Call {
        target: Option<Place>,
        function: FunctionIndex,
        arguments: Vec<Operand>,
    },
    /// Stops when the condition is false, and shows the two values that it compares.
    Assert {
        condition: Operand,
        compared: Option<(Operand, Operand)>,
    },
}

/// Operations on `int` and conversions stop when the result does not fit.
#[derive(Debug)]
pub enum Operation {
    Use(Operand),
    Negate(Operand),
    Not(Operand),
    Arithmetic {
        operator: ArithmeticOperator,
        left: Operand,
        right: Operand,
    },
    Comparison {
        operator: ComparisonOperator,
        left: Operand,
        right: Operand,
    },
    /// To the type of the target.
    Convert(Operand),
}

#[derive(Debug)]
pub struct Terminator {
    pub kind: TerminatorKind,
    pub range: SourceRange,
}

#[derive(Debug)]
pub enum TerminatorKind {
    Jump(BlockIndex),
    Branch {
        condition: Operand,
        if_true: BlockIndex,
        if_false: BlockIndex,
    },
    Return(Option<Operand>),
}

impl fmt::Display for Program {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        for (index, function) in self.functions.iter().enumerate() {
            if index > 0 {
                writeln!(formatter)?;
            }
            let is_test = self.tests.iter().any(|test| test.function.0 == index);
            if is_test {
                writeln!(formatter, "test {:?}", function.name)?;
            } else {
                write_signature(formatter, function)?;
            }
            for local in function.parameter_count..function.locals.len() {
                writeln!(formatter, "  {}", DeclaredLocal(function, local))?;
            }
            for (block_index, block) in function.blocks.iter().enumerate() {
                writeln!(formatter, "block {block_index}:")?;
                for instruction in &block.instructions {
                    let shown = ShownInstruction(self, function, instruction);
                    writeln!(formatter, "  {shown}")?;
                }
                let shown = ShownTerminator(function, &block.terminator);
                writeln!(formatter, "  {shown}")?;
            }
        }
        Ok(())
    }
}

fn write_signature(formatter: &mut fmt::Formatter, function: &Function) -> fmt::Result {
    write!(formatter, "function {}(", function.name)?;
    for local in 0..function.parameter_count {
        if local > 0 {
            write!(formatter, ", ")?;
        }
        write!(formatter, "{}", DeclaredLocal(function, local))?;
    }
    match function.result {
        Some(result) => writeln!(formatter, ") -> {result}"),
        None => writeln!(formatter, ")"),
    }
}

struct DeclaredLocal<'program>(&'program Function, usize);

impl fmt::Display for DeclaredLocal<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self(function, local) = self;
        let place = Place {
            local: LocalIndex(*local),
        };
        let shown = ShownOperand(function, Operand::Copy(place));
        write!(formatter, "{shown}: {}", function.locals[*local].value_type)
    }
}

struct ShownOperand<'program>(&'program Function, Operand);

impl fmt::Display for ShownOperand<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self(function, operand) = self;
        match operand {
            Operand::Constant(value) => write!(formatter, "{value}"),
            Operand::Copy(place) => {
                let index = place.local.0;
                let local = function.locals.get(index);
                let name = local.and_then(|local| local.name.as_deref());
                write!(formatter, "{}%{index}", name.unwrap_or_default())
            }
        }
    }
}

/// The text of one instruction.
pub struct ShownInstruction<'program>(
    pub &'program Program,
    pub &'program Function,
    pub &'program Instruction,
);

impl fmt::Display for ShownInstruction<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self(program, function, instruction) = self;
        let show = |operand: &Operand| ShownOperand(function, *operand);
        match &instruction.kind {
            InstructionKind::Assign { target, operation } => {
                write!(formatter, "{} = ", show(&Operand::Copy(*target)))?;
                match operation {
                    Operation::Use(operand) => write!(formatter, "{}", show(operand)),
                    Operation::Negate(operand) => write!(formatter, "-{}", show(operand)),
                    Operation::Not(operand) => write!(formatter, "!{}", show(operand)),
                    Operation::Arithmetic {
                        operator,
                        left,
                        right,
                    } => write!(formatter, "{} {operator} {}", show(left), show(right)),
                    Operation::Comparison {
                        operator,
                        left,
                        right,
                    } => write!(formatter, "{} {operator} {}", show(left), show(right)),
                    Operation::Convert(operand) => {
                        match function.locals.get(target.local.0) {
                            Some(local) => write!(formatter, "{}", local.value_type)?,
                            None => write!(formatter, "unknown")?,
                        }
                        write!(formatter, "({})", show(operand))
                    }
                }
            }
            InstructionKind::Call {
                target,
                function: callee,
                arguments,
            } => {
                if let Some(target) = target {
                    write!(formatter, "{} = ", show(&Operand::Copy(*target)))?;
                }
                match program.functions.get(callee.0) {
                    Some(callee) => write!(formatter, "{}(", callee.name)?,
                    None => write!(formatter, "function {}(", callee.0)?,
                }
                for (index, argument) in arguments.iter().enumerate() {
                    if index > 0 {
                        write!(formatter, ", ")?;
                    }
                    write!(formatter, "{}", show(argument))?;
                }
                write!(formatter, ")")
            }
            InstructionKind::Assert {
                condition,
                compared,
            } => {
                write!(formatter, "assert {}", show(condition))?;
                match compared {
                    Some((left, right)) => {
                        write!(formatter, ", {}, {}", show(left), show(right))
                    }
                    None => Ok(()),
                }
            }
        }
    }
}

/// The text of the end of a block.
pub struct ShownTerminator<'program>(pub &'program Function, pub &'program Terminator);

impl fmt::Display for ShownTerminator<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self(function, terminator) = self;
        match &terminator.kind {
            TerminatorKind::Jump(target) => write!(formatter, "jump {}", target.0),
            TerminatorKind::Branch {
                condition,
                if_true,
                if_false,
            } => write!(
                formatter,
                "branch {} {} {}",
                ShownOperand(function, *condition),
                if_true.0,
                if_false.0
            ),
            TerminatorKind::Return(None) => write!(formatter, "return"),
            TerminatorKind::Return(Some(operand)) => {
                write!(formatter, "return {}", ShownOperand(function, *operand))
            }
        }
    }
}
