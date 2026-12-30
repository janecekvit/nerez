//! Checks that the IR is one that the later parts can trust.
//!
//! Every type fits, every index exists, and every local has a value before it is read. A violation
//! is a defect of the compiler, not of the program.

use crate::intermediate::{
    BasicBlock, BlockIndex, Function, Instruction, InstructionKind, Operand, Operation, Place,
    Program, ShownInstruction, ShownTerminator, Terminator, TerminatorKind,
};
use crate::typed_tree::FunctionIndex;
use crate::values::{ArithmeticOperator, ComparisonOperator, ValueType};

/// The error says what is wrong and where in the IR.
pub fn verify(program: &Program) -> Result<(), String> {
    for function in &program.functions {
        FunctionVerifier { program, function }
            .verify()
            .map_err(|violation| format!("in `{}`: {violation}", function.name))?;
    }
    for test in &program.tests {
        let function = program
            .functions
            .get(test.function.0)
            .ok_or_else(|| format!("the test {:?} has no function", test.name))?;
        if function.parameter_count != 0 || function.result.is_some() {
            return Err(format!(
                "the function of the test {:?} takes or returns a value",
                test.name
            ));
        }
    }
    Ok(())
}

struct FunctionVerifier<'program> {
    program: &'program Program,
    function: &'program Function,
}

impl FunctionVerifier<'_> {
    fn verify(&self) -> Result<(), String> {
        let function = self.function;
        if function.parameter_count > function.locals.len() {
            return Err("more parameters than locals".to_string());
        }
        self.expect_block(BlockIndex(0))?;
        for (block_index, block) in function.blocks.iter().enumerate() {
            for instruction in &block.instructions {
                self.verify_instruction(instruction).map_err(|violation| {
                    let shown = ShownInstruction(self.program, function, instruction);
                    format!("block {block_index}: `{shown}`: {violation}")
                })?;
            }
            self.verify_terminator(&block.terminator)
                .map_err(|violation| {
                    let shown = ShownTerminator(function, &block.terminator);
                    format!("block {block_index}: `{shown}`: {violation}")
                })?;
        }
        self.verify_first_values()
    }

    fn expect_block(&self, block: BlockIndex) -> Result<(), String> {
        if block.0 < self.function.blocks.len() {
            Ok(())
        } else {
            Err(format!("there is no block {}", block.0))
        }
    }

    fn type_of_place(&self, place: Place) -> Result<ValueType, String> {
        match self.function.locals.get(place.local.0) {
            Some(local) => Ok(local.value_type),
            None => Err(format!("there is no local {}", place.local.0)),
        }
    }

    fn type_of(&self, operand: &Operand) -> Result<ValueType, String> {
        match operand {
            Operand::Constant(value) => Ok(value.value_type()),
            Operand::Copy(place) => self.type_of_place(*place),
        }
    }

    fn expect_type(&self, operand: &Operand, expected: ValueType) -> Result<(), String> {
        let found = self.type_of(operand)?;
        if found == expected {
            Ok(())
        } else {
            Err(format!("expected the type `{expected}`, found `{found}`"))
        }
    }

    fn verify_instruction(&self, instruction: &Instruction) -> Result<(), String> {
        match &instruction.kind {
            InstructionKind::Assign { target, operation } => {
                let expected = self.type_of_place(*target)?;
                self.verify_operation(operation, expected)
            }
            InstructionKind::Call {
                target,
                function,
                arguments,
            } => self.verify_call(*target, *function, arguments),
            InstructionKind::Assert {
                condition,
                compared,
            } => {
                if let Some((left, right)) = compared {
                    self.expect_type(right, self.type_of(left)?)?;
                }
                self.expect_type(condition, ValueType::Bool)
            }
        }
    }

    fn verify_operation(&self, operation: &Operation, result: ValueType) -> Result<(), String> {
        let is_number = |value_type| matches!(value_type, ValueType::Int | ValueType::Float);
        match operation {
            Operation::Use(operand) => self.expect_type(operand, result),
            Operation::Not(operand) => {
                self.expect_type(operand, ValueType::Bool)?;
                expect_result(result, ValueType::Bool)
            }
            Operation::Negate(operand) => {
                if !is_number(result) {
                    return Err(format!("the type `{result}` cannot be negated"));
                }
                self.expect_type(operand, result)
            }
            Operation::Arithmetic {
                operator,
                left,
                right,
            } => {
                let has_operator = match result {
                    ValueType::Int => true,
                    ValueType::Float => *operator != ArithmeticOperator::Remainder,
                    ValueType::Bool | ValueType::Byte => false,
                };
                if !has_operator {
                    return Err(format!("the type `{result}` has no `{operator}`"));
                }
                self.expect_type(left, result)?;
                self.expect_type(right, result)
            }
            Operation::Comparison {
                operator,
                left,
                right,
            } => {
                let operand_type = self.type_of(left)?;
                let is_equality = matches!(
                    operator,
                    ComparisonOperator::Equal | ComparisonOperator::NotEqual
                );
                let is_comparable =
                    is_number(operand_type) || (operand_type == ValueType::Bool && is_equality);
                if !is_comparable {
                    return Err(format!("the type `{operand_type}` has no `{operator}`"));
                }
                self.expect_type(right, operand_type)?;
                expect_result(result, ValueType::Bool)
            }
            Operation::Convert(operand) => {
                let source = self.type_of(operand)?;
                if source == ValueType::Bool || result == ValueType::Bool {
                    return Err("a conversion from or to the type `bool`".to_string());
                }
                Ok(())
            }
        }
    }

    fn verify_call(
        &self,
        target: Option<Place>,
        function: FunctionIndex,
        arguments: &[Operand],
    ) -> Result<(), String> {
        let callee = self
            .program
            .functions
            .get(function.0)
            .ok_or_else(|| format!("there is no function {}", function.0))?;
        let parameters = callee.locals.iter().take(callee.parameter_count);
        if arguments.len() != parameters.len() {
            return Err("a wrong number of arguments".to_string());
        }
        for (argument, parameter) in arguments.iter().zip(parameters) {
            self.expect_type(argument, parameter.value_type)?;
        }
        let target_type = match target {
            Some(place) => Some(self.type_of_place(place)?),
            None => None,
        };
        if target_type == callee.result {
            Ok(())
        } else {
            Err("the target does not fit the result".to_string())
        }
    }

    fn verify_terminator(&self, terminator: &Terminator) -> Result<(), String> {
        match &terminator.kind {
            TerminatorKind::Jump(target) => self.expect_block(*target),
            TerminatorKind::Branch {
                condition,
                if_true,
                if_false,
            } => {
                self.expect_block(*if_true)?;
                self.expect_block(*if_false)?;
                self.expect_type(condition, ValueType::Bool)
            }
            TerminatorKind::Return(value) => match (value, self.function.result) {
                (Some(value), Some(result)) => self.expect_type(value, result),
                (None, None) => Ok(()),
                _ => Err("the value does not fit the type of the result".to_string()),
            },
        }
    }

    /// Follows every read that its own block does not explain backwards to the writes. When a path
    /// reaches the entry, the local is read without a value.
    fn verify_first_values(&self) -> Result<(), String> {
        let blocks = &self.function.blocks;
        let mut predecessors = vec![Vec::new(); blocks.len()];
        let mut written = Vec::new();
        let mut open_reads = Vec::new();
        for (block_index, block) in blocks.iter().enumerate() {
            for successor in successors(block) {
                predecessors[successor.0].push(block_index);
            }
            let accesses = Accesses::of(block);
            open_reads.extend(
                accesses
                    .open_reads
                    .iter()
                    .map(|local| (*local, block_index)),
            );
            written.push(accesses.written);
        }
        open_reads.retain(|(local, _)| *local >= self.function.parameter_count);
        open_reads.sort_unstable();

        let mut visited_for = vec![usize::MAX; blocks.len()];
        for (local, reading_block) in open_reads {
            let mut pending = vec![reading_block];
            while let Some(block_index) = pending.pop() {
                if block_index == 0 {
                    return Err(format!(
                        "local {local} has no value when block {reading_block} reads it"
                    ));
                }
                for predecessor in &predecessors[block_index] {
                    let has_value = written[*predecessor].binary_search(&local).is_ok();
                    if !has_value && visited_for[*predecessor] != local {
                        visited_for[*predecessor] = local;
                        pending.push(*predecessor);
                    }
                }
            }
        }
        Ok(())
    }
}

fn expect_result(found: ValueType, expected: ValueType) -> Result<(), String> {
    if found == expected {
        Ok(())
    } else {
        Err(format!(
            "the target has the type `{found}`, not `{expected}`"
        ))
    }
}

fn successors(block: &BasicBlock) -> Vec<BlockIndex> {
    match &block.terminator.kind {
        TerminatorKind::Jump(target) => vec![*target],
        TerminatorKind::Branch {
            if_true, if_false, ..
        } => vec![*if_true, *if_false],
        TerminatorKind::Return(_) => Vec::new(),
    }
}

/// The locals that a block writes, sorted, and those that it reads before it writes them.
struct Accesses {
    written: Vec<usize>,
    open_reads: Vec<usize>,
}

impl Accesses {
    fn of(block: &BasicBlock) -> Self {
        let mut written = std::collections::BTreeSet::new();
        let mut open_reads = Vec::new();
        for instruction in &block.instructions {
            let (reads, write): (Vec<&Operand>, Option<Place>) = match &instruction.kind {
                InstructionKind::Assign { target, operation } => {
                    let reads = match operation {
                        Operation::Use(operand)
                        | Operation::Negate(operand)
                        | Operation::Not(operand)
                        | Operation::Convert(operand) => vec![operand],
                        Operation::Arithmetic { left, right, .. }
                        | Operation::Comparison { left, right, .. } => vec![left, right],
                    };
                    (reads, Some(*target))
                }
                InstructionKind::Call {
                    target, arguments, ..
                } => (arguments.iter().collect(), *target),
                InstructionKind::Assert {
                    condition,
                    compared,
                } => {
                    let compared = compared.iter().flat_map(|(left, right)| [left, right]);
                    (std::iter::once(condition).chain(compared).collect(), None)
                }
            };
            let locals = reads.into_iter().filter_map(read_local);
            open_reads.extend(locals.filter(|local| !written.contains(local)));
            written.extend(write.map(|place| place.local.0));
        }
        let read_at_end = match &block.terminator.kind {
            TerminatorKind::Jump(_) | TerminatorKind::Return(None) => None,
            TerminatorKind::Branch {
                condition: operand, ..
            }
            | TerminatorKind::Return(Some(operand)) => read_local(operand),
        };
        open_reads.extend(read_at_end.filter(|local| !written.contains(local)));
        Self {
            written: written.into_iter().collect(),
            open_reads,
        }
    }
}

fn read_local(operand: &Operand) -> Option<usize> {
    match operand {
        Operand::Constant(_) => None,
        Operand::Copy(place) => Some(place.local.0),
    }
}
