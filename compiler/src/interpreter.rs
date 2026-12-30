//! Runs the IR.
//!
//! The interpreter trusts the verifier: types fit, indexes exist and every read has a value. Its
//! frames live on the heap, so recursion in a program never uses the stack of the compiler.

use crate::intermediate::{
    BlockIndex, Function, InstructionKind, Operand, Operation, Place, Program, TerminatorKind,
};
use crate::source::SourceRange;
use crate::typed_tree::FunctionIndex;
use crate::values::{ArithmeticOperator, ComparisonOperator, Value, ValueType};
use std::fmt;

pub const CALL_DEPTH_LIMIT: usize = 10_000;
pub const DEFAULT_STEP_LIMIT: u64 = 100_000_000;

/// The end of a run that must not go on.
#[derive(Debug)]
pub struct Stop {
    pub reason: StopReason,
    pub range: SourceRange,
    /// The active calls, the innermost first.
    pub calls: Vec<ActiveCall>,
}

#[derive(Clone, Copy, Debug)]
pub struct ActiveCall {
    pub function: FunctionIndex,
    pub range: SourceRange,
}

#[derive(Debug)]
pub enum StopReason {
    AssertionFailed {
        compared: Option<(Value, Value)>,
    },
    ArithmeticOverflow {
        operator: ArithmeticOperator,
        left: i64,
        right: i64,
    },
    NegationOverflow {
        operand: i64,
    },
    DivisionByZero {
        operator: ArithmeticOperator,
        left: i64,
    },
    DoesNotFit {
        value: Value,
        target: ValueType,
    },
    TooManyCalls,
    StepLimit {
        limit: u64,
    },
}

impl fmt::Display for StopReason {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::AssertionFailed { .. } => write!(formatter, "the assertion does not hold"),
            Self::ArithmeticOverflow {
                operator,
                left,
                right,
            } => write!(formatter, "integer overflow: {left} {operator} {right}"),
            Self::NegationOverflow { operand } => {
                write!(formatter, "integer overflow: -({operand})")
            }
            Self::DivisionByZero { operator, left } => {
                write!(formatter, "division by zero: {left} {operator} 0")
            }
            Self::DoesNotFit { value, target } => {
                write!(formatter, "{value} does not fit into `{target}`")
            }
            Self::TooManyCalls => {
                write!(formatter, "more than {CALL_DEPTH_LIMIT} nested calls")
            }
            Self::StepLimit { limit } => {
                write!(formatter, "the test needs more than {limit} steps")
            }
        }
    }
}

/// Runs a function of a verified program. One instruction or one end of a block is one step.
pub fn run(
    program: &Program,
    function: FunctionIndex,
    arguments: &[Value],
    step_limit: u64,
) -> Result<Option<Value>, Stop> {
    let first_function = &program.functions[function.0];
    let mut locals = arguments.to_vec();
    locals.resize(first_function.locals.len(), Value::Bool(false));
    let mut interpreter = Interpreter {
        program,
        locals,
        callers: Vec::new(),
        frame: Frame {
            function: first_function,
            block: BlockIndex(0),
            next_instruction: 0,
            first_local: 0,
        },
    };
    interpreter.run(step_limit).map_err(|(reason, range)| Stop {
        reason,
        range,
        calls: interpreter
            .callers
            .iter()
            .rev()
            .map(|caller| caller.call)
            .collect(),
    })
}

#[derive(Clone, Copy)]
struct Frame<'program> {
    function: &'program Function,
    block: BlockIndex,
    next_instruction: usize,
    first_local: usize,
}

/// A frame that waits for the result of its call.
struct Caller<'program> {
    frame: Frame<'program>,
    target: Option<Place>,
    call: ActiveCall,
}

struct Interpreter<'program> {
    program: &'program Program,
    /// The locals of all active calls, one frame behind the other.
    locals: Vec<Value>,
    callers: Vec<Caller<'program>>,
    frame: Frame<'program>,
}

impl Interpreter<'_> {
    fn run(&mut self, step_limit: u64) -> Result<Option<Value>, (StopReason, SourceRange)> {
        let mut steps = 0;
        loop {
            let block = &self.frame.function.blocks[self.frame.block.0];
            let instruction = block.instructions.get(self.frame.next_instruction);
            let range = instruction.map_or(block.terminator.range, |next| next.range);
            if steps == step_limit {
                return Err((StopReason::StepLimit { limit: step_limit }, range));
            }
            steps += 1;
            if let Some(instruction) = instruction {
                self.frame.next_instruction += 1;
                self.execute(&instruction.kind, range)
                    .map_err(|reason| (reason, range))?;
                continue;
            }
            match &block.terminator.kind {
                TerminatorKind::Jump(target) => self.enter_block(*target),
                TerminatorKind::Branch {
                    condition,
                    if_true,
                    if_false,
                } => {
                    let is_true = self.read(condition) == Value::Bool(true);
                    self.enter_block(if is_true { *if_true } else { *if_false });
                }
                TerminatorKind::Return(value) => {
                    let value = value.as_ref().map(|value| self.read(value));
                    self.locals.truncate(self.frame.first_local);
                    let Some(caller) = self.callers.pop() else {
                        return Ok(value);
                    };
                    self.frame = caller.frame;
                    if let (Some(target), Some(value)) = (caller.target, value) {
                        self.write(target, value);
                    }
                }
            }
        }
    }

    fn enter_block(&mut self, block: BlockIndex) {
        self.frame.block = block;
        self.frame.next_instruction = 0;
    }

    fn read(&self, operand: &Operand) -> Value {
        match operand {
            Operand::Constant(value) => *value,
            Operand::Copy(place) => self.locals[self.frame.first_local + place.local.0],
        }
    }

    fn write(&mut self, target: Place, value: Value) {
        self.locals[self.frame.first_local + target.local.0] = value;
    }

    fn execute(
        &mut self,
        instruction: &InstructionKind,
        range: SourceRange,
    ) -> Result<(), StopReason> {
        match instruction {
            InstructionKind::Assign { target, operation } => {
                let value = match operation {
                    Operation::Use(operand) => self.read(operand),
                    Operation::Negate(operand) => negate(self.read(operand))?,
                    Operation::Not(operand) => {
                        Value::Bool(self.read(operand) == Value::Bool(false))
                    }
                    Operation::Arithmetic {
                        operator,
                        left,
                        right,
                    } => calculate(*operator, self.read(left), self.read(right))?,
                    Operation::Comparison {
                        operator,
                        left,
                        right,
                    } => Value::Bool(compare(*operator, self.read(left), self.read(right))),
                    Operation::Convert(operand) => {
                        let target = self.frame.function.locals[target.local.0].value_type;
                        convert(self.read(operand), target)?
                    }
                };
                self.write(*target, value);
                Ok(())
            }
            InstructionKind::Call {
                target,
                function,
                arguments,
            } => self.call(*target, *function, arguments, range),
            InstructionKind::Assert {
                condition,
                compared,
            } => {
                if self.read(condition) == Value::Bool(true) {
                    return Ok(());
                }
                Err(StopReason::AssertionFailed {
                    compared: compared
                        .as_ref()
                        .map(|(left, right)| (self.read(left), self.read(right))),
                })
            }
        }
    }

    fn call(
        &mut self,
        target: Option<Place>,
        function: FunctionIndex,
        arguments: &[Operand],
        range: SourceRange,
    ) -> Result<(), StopReason> {
        if self.callers.len() == CALL_DEPTH_LIMIT {
            return Err(StopReason::TooManyCalls);
        }
        let callee = &self.program.functions[function.0];
        let first_local = self.locals.len();
        for argument in arguments {
            let value = self.read(argument);
            self.locals.push(value);
        }
        self.locals
            .resize(first_local + callee.locals.len(), Value::Bool(false));
        self.callers.push(Caller {
            frame: self.frame,
            target,
            call: ActiveCall { function, range },
        });
        self.frame = Frame {
            function: callee,
            block: BlockIndex(0),
            next_instruction: 0,
            first_local,
        };
        Ok(())
    }
}

fn negate(operand: Value) -> Result<Value, StopReason> {
    match operand {
        Value::Int(operand) => operand
            .checked_neg()
            .map(Value::Int)
            .ok_or(StopReason::NegationOverflow { operand }),
        Value::Float(operand) => Ok(Value::Float(-operand)),
        Value::Bool(_) | Value::Byte(_) => unreachable!("refused by the verifier"),
    }
}

fn calculate(operator: ArithmeticOperator, left: Value, right: Value) -> Result<Value, StopReason> {
    match (left, right) {
        (Value::Int(left), Value::Int(right)) => {
            let result = match operator {
                ArithmeticOperator::Add => left.checked_add(right),
                ArithmeticOperator::Subtract => left.checked_sub(right),
                ArithmeticOperator::Multiply => left.checked_mul(right),
                ArithmeticOperator::Divide | ArithmeticOperator::Remainder if right == 0 => {
                    return Err(StopReason::DivisionByZero { operator, left });
                }
                ArithmeticOperator::Divide => left.checked_div(right),
                ArithmeticOperator::Remainder => left.checked_rem(right),
            };
            result
                .map(Value::Int)
                .ok_or(StopReason::ArithmeticOverflow {
                    operator,
                    left,
                    right,
                })
        }
        (Value::Float(left), Value::Float(right)) => Ok(Value::Float(match operator {
            ArithmeticOperator::Add => left + right,
            ArithmeticOperator::Subtract => left - right,
            ArithmeticOperator::Multiply => left * right,
            ArithmeticOperator::Divide => left / right,
            ArithmeticOperator::Remainder => unreachable!("refused by the verifier"),
        })),
        _ => unreachable!("refused by the verifier"),
    }
}

fn compare(operator: ComparisonOperator, left: Value, right: Value) -> bool {
    match (left, right) {
        (Value::Int(left), Value::Int(right)) => is_ordered(operator, &left, &right),
        (Value::Float(left), Value::Float(right)) => is_ordered(operator, &left, &right),
        (Value::Bool(left), Value::Bool(right)) => is_ordered(operator, &left, &right),
        _ => unreachable!("refused by the verifier"),
    }
}

fn is_ordered<Operand: PartialOrd>(
    operator: ComparisonOperator,
    left: &Operand,
    right: &Operand,
) -> bool {
    match operator {
        ComparisonOperator::Equal => left == right,
        ComparisonOperator::NotEqual => left != right,
        ComparisonOperator::Less => left < right,
        ComparisonOperator::LessOrEqual => left <= right,
        ComparisonOperator::Greater => left > right,
        ComparisonOperator::GreaterOrEqual => left >= right,
    }
}

fn convert(value: Value, target: ValueType) -> Result<Value, StopReason> {
    /// The first `float` above the largest `int`; the smallest `int` is its negative.
    const INT_END: f64 = 9_223_372_036_854_775_808.0;
    let converted = match (value, target) {
        (Value::Int(value), ValueType::Int) => Some(Value::Int(value)),
        (Value::Int(value), ValueType::Byte) => u8::try_from(value).ok().map(Value::Byte),
        (Value::Int(value), ValueType::Float) => Some(Value::Float(value as f64)),
        (Value::Byte(value), ValueType::Int) => Some(Value::Int(value.into())),
        (Value::Byte(value), ValueType::Byte) => Some(Value::Byte(value)),
        (Value::Byte(value), ValueType::Float) => Some(Value::Float(value.into())),
        (Value::Float(value), ValueType::Int) => (-INT_END..INT_END)
            .contains(&value)
            .then_some(Value::Int(value as i64)),
        (Value::Float(value), ValueType::Byte) => {
            (value > -1.0 && value < 256.0).then_some(Value::Byte(value as u8))
        }
        (Value::Float(value), ValueType::Float) => Some(Value::Float(value)),
        (Value::Bool(_), _) | (_, ValueType::Bool) => unreachable!("refused by the verifier"),
    };
    converted.ok_or(StopReason::DoesNotFit { value, target })
}
