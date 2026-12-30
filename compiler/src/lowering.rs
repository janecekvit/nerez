//! The typed tree to the IR.

use crate::intermediate::{
    BasicBlock, BlockIndex, Function, Instruction, InstructionKind, Local, LocalIndex, Operand,
    Operation, Place, Program, Terminator, TerminatorKind, Test,
};
use crate::source::SourceRange;
use crate::typed_tree::{
    self, Body, Call, Expression, ExpressionKind, FunctionIndex, Statement, StatementKind,
    VariableIndex,
};
use crate::values::{LogicOperator, Value, ValueType};

/// An error is a defect of the compiler.
pub fn lower(program: typed_tree::Program) -> Result<Program, String> {
    let mut functions = Vec::new();
    for function in program.functions {
        functions.push(lower_body(
            function.name,
            function.parameter_count,
            function.result,
            function.body,
        )?);
    }
    let mut tests = Vec::new();
    for test in program.tests {
        tests.push(Test {
            name: test.name.clone(),
            name_range: test.name_range,
            function: FunctionIndex(functions.len()),
        });
        functions.push(lower_body(test.name, 0, None, test.body)?);
    }
    Ok(Program { functions, tests })
}

fn lower_body(
    name: String,
    parameter_count: usize,
    result: Option<ValueType>,
    body: Body,
) -> Result<Function, String> {
    let locals = body
        .variables
        .into_iter()
        .map(|variable| Local {
            name: Some(variable.name),
            value_type: variable.value_type,
        })
        .collect();
    let mut builder = FunctionBuilder {
        locals,
        blocks: Vec::new(),
        current: None,
        loops: Vec::new(),
    };
    builder.current = Some(builder.new_block());
    builder.lower_statements(&body.statements);
    if builder.current.is_some() && result.is_none() {
        let closing_brace = SourceRange {
            start: body.range.end - 1,
            ..body.range
        };
        builder.end_block(TerminatorKind::Return(None), closing_brace);
    }
    let blocks = builder
        .reachable_blocks()
        .map_err(|block| format!("in `{name}`: block {block} has no end"))?;
    Ok(Function {
        name,
        parameter_count,
        locals: builder.locals,
        result,
        blocks,
    })
}

#[derive(Default)]
struct OpenBlock {
    instructions: Vec<Instruction>,
    terminator: Option<Terminator>,
}

struct OpenLoop {
    next_round: BlockIndex,
    exit: BlockIndex,
    has_break: bool,
}

struct FunctionBuilder {
    locals: Vec<Local>,
    blocks: Vec<OpenBlock>,
    /// The block that grows, or `None` where the source cannot be reached.
    current: Option<BlockIndex>,
    loops: Vec<OpenLoop>,
}

impl FunctionBuilder {
    fn new_block(&mut self) -> BlockIndex {
        self.blocks.push(OpenBlock::default());
        BlockIndex(self.blocks.len() - 1)
    }

    fn new_place(&mut self, value_type: ValueType) -> Place {
        self.locals.push(Local {
            name: None,
            value_type,
        });
        Place {
            local: LocalIndex(self.locals.len() - 1),
        }
    }

    fn emit(&mut self, kind: InstructionKind, range: SourceRange) {
        if let Some(current) = self.current {
            self.blocks[current.0]
                .instructions
                .push(Instruction { kind, range });
        }
    }

    fn assign(&mut self, target: Place, operation: Operation, range: SourceRange) {
        self.emit(InstructionKind::Assign { target, operation }, range);
    }

    fn end_block(&mut self, kind: TerminatorKind, range: SourceRange) {
        if let Some(current) = self.current.take() {
            self.blocks[current.0].terminator = Some(Terminator { kind, range });
        }
    }

    /// The blocks that control can reach, numbered again. The error is a block without an end.
    fn reachable_blocks(&mut self) -> Result<Vec<BasicBlock>, usize> {
        let mut is_reachable = vec![false; self.blocks.len()];
        let mut pending = vec![0];
        while let Some(index) = pending.pop() {
            if std::mem::replace(&mut is_reachable[index], true) {
                continue;
            }
            match self.blocks[index].terminator.as_ref().ok_or(index)?.kind {
                TerminatorKind::Jump(target) => pending.push(target.0),
                TerminatorKind::Branch {
                    if_true, if_false, ..
                } => pending.extend([if_true.0, if_false.0]),
                TerminatorKind::Return(_) => {}
            }
        }
        let mut next_index = 0;
        let new_indexes: Vec<BlockIndex> = is_reachable
            .iter()
            .map(|is_reachable| {
                let index = BlockIndex(next_index);
                next_index += usize::from(*is_reachable);
                index
            })
            .collect();
        let mut reachable = Vec::new();
        for (index, block) in std::mem::take(&mut self.blocks).into_iter().enumerate() {
            if !is_reachable[index] {
                continue;
            }
            let mut terminator = block.terminator.ok_or(index)?;
            match &mut terminator.kind {
                TerminatorKind::Jump(target) => *target = new_indexes[target.0],
                TerminatorKind::Branch {
                    if_true, if_false, ..
                } => {
                    *if_true = new_indexes[if_true.0];
                    *if_false = new_indexes[if_false.0];
                }
                TerminatorKind::Return(_) => {}
            }
            reachable.push(BasicBlock {
                instructions: block.instructions,
                terminator,
            });
        }
        Ok(reachable)
    }

    fn lower_statements(&mut self, statements: &[Statement]) {
        for statement in statements {
            if self.current.is_none() {
                return;
            }
            self.lower_statement(statement);
        }
    }

    fn lower_statement(&mut self, statement: &Statement) {
        let range = statement.range;
        match &statement.kind {
            StatementKind::Assignment { target, value } => {
                self.lower_into(place_of(*target), value);
            }
            StatementKind::Call(call) => self.lower_call(None, call),
            StatementKind::Block(statements) => self.lower_statements(statements),
            StatementKind::If {
                branches,
                otherwise,
            } => {
                let mut open_ends = Vec::new();
                for branch in branches {
                    let body = self.new_block();
                    let next = self.new_block();
                    self.lower_condition(&branch.condition, body, next);
                    self.current = Some(body);
                    self.lower_statements(&branch.body);
                    open_ends.extend(self.current);
                    self.current = Some(next);
                }
                if !otherwise.is_empty() {
                    self.lower_statements(otherwise);
                    open_ends.extend(self.current);
                    self.current = (!open_ends.is_empty()).then(|| self.new_block());
                }
                if let Some(end) = self.current {
                    for open_end in open_ends {
                        self.current = Some(open_end);
                        self.end_block(TerminatorKind::Jump(end), range);
                    }
                    self.current = Some(end);
                }
            }
            StatementKind::Loop {
                condition,
                body,
                step,
            } => self.lower_loop(condition.as_ref(), body, step.as_deref(), range),
            StatementKind::Break => {
                if let Some(open_loop) = self.loops.last_mut() {
                    open_loop.has_break = true;
                    let exit = open_loop.exit;
                    self.end_block(TerminatorKind::Jump(exit), range);
                }
            }
            StatementKind::Continue => {
                if let Some(open_loop) = self.loops.last() {
                    let next_round = open_loop.next_round;
                    self.end_block(TerminatorKind::Jump(next_round), range);
                }
            }
            StatementKind::Return(value) => {
                let value = value.as_ref().map(|value| self.lower_operand(value));
                self.end_block(TerminatorKind::Return(value), range);
            }
            StatementKind::Assert(condition) => self.lower_assertion(condition, range),
        }
    }

    fn lower_loop(
        &mut self,
        condition: Option<&Expression>,
        body: &[Statement],
        step: Option<&Statement>,
        range: SourceRange,
    ) {
        let start = self.new_block();
        self.end_block(TerminatorKind::Jump(start), range);
        self.current = Some(start);
        let (body_block, exit) = match condition {
            Some(condition) => {
                let body_block = self.new_block();
                let exit = self.new_block();
                self.lower_condition(condition, body_block, exit);
                (body_block, exit)
            }
            None => (start, self.new_block()),
        };
        let next_round = match step {
            Some(_) => self.new_block(),
            None => start,
        };
        self.loops.push(OpenLoop {
            next_round,
            exit,
            has_break: false,
        });
        self.current = Some(body_block);
        self.lower_statements(body);
        self.end_block(TerminatorKind::Jump(next_round), range);
        if let Some(step) = step {
            self.current = Some(next_round);
            self.lower_statement(step);
            self.end_block(TerminatorKind::Jump(start), range);
        }
        let has_break = self.loops.pop().is_some_and(|closed| closed.has_break);
        self.current = (condition.is_some() || has_break).then_some(exit);
    }

    /// Ends the current block with a jump to one of the two blocks.
    fn lower_condition(
        &mut self,
        condition: &Expression,
        if_true: BlockIndex,
        if_false: BlockIndex,
    ) {
        match &condition.kind {
            ExpressionKind::Not(operand) => self.lower_condition(operand, if_false, if_true),
            ExpressionKind::Logic { operator, operands } => {
                for (index, operand) in operands.iter().enumerate() {
                    if index + 1 == operands.len() {
                        self.lower_condition(operand, if_true, if_false);
                        break;
                    }
                    let next = self.new_block();
                    match operator {
                        LogicOperator::And => self.lower_condition(operand, next, if_false),
                        LogicOperator::Or => self.lower_condition(operand, if_true, next),
                    }
                    self.current = Some(next);
                }
            }
            _ => {
                let operand = self.lower_operand(condition);
                let branch = TerminatorKind::Branch {
                    condition: operand,
                    if_true,
                    if_false,
                };
                self.end_block(branch, condition.range);
            }
        }
    }

    fn lower_assertion(&mut self, condition: &Expression, range: SourceRange) {
        let (condition, compared) = if let ExpressionKind::Comparison {
            operator,
            left,
            right,
        } = &condition.kind
        {
            let left = self.lower_operand(left);
            let right = self.lower_operand(right);
            let target = self.new_place(ValueType::Bool);
            let comparison = Operation::Comparison {
                operator: *operator,
                left,
                right,
            };
            self.assign(target, comparison, condition.range);
            (Operand::Copy(target), Some((left, right)))
        } else {
            (self.lower_operand(condition), None)
        };
        let assertion = InstructionKind::Assert {
            condition,
            compared,
        };
        self.emit(assertion, range);
    }

    fn lower_operand(&mut self, expression: &Expression) -> Operand {
        match &expression.kind {
            ExpressionKind::Constant(value) => Operand::Constant(*value),
            ExpressionKind::Variable(variable) => Operand::Copy(place_of(*variable)),
            _ => {
                let target = self.new_place(expression.value_type);
                self.lower_into(target, expression);
                Operand::Copy(target)
            }
        }
    }

    /// Writes to the target only when all operands have been read.
    fn lower_into(&mut self, target: Place, expression: &Expression) {
        let range = expression.range;
        match &expression.kind {
            ExpressionKind::Constant(_) | ExpressionKind::Variable(_) => {
                let operand = self.lower_operand(expression);
                self.assign(target, Operation::Use(operand), range);
            }
            ExpressionKind::Negate(operand) => {
                let operand = self.lower_operand(operand);
                self.assign(target, Operation::Negate(operand), range);
            }
            ExpressionKind::Not(operand) => {
                let operand = self.lower_operand(operand);
                self.assign(target, Operation::Not(operand), range);
            }
            ExpressionKind::Conversion(operand) => {
                let operand = self.lower_operand(operand);
                self.assign(target, Operation::Convert(operand), range);
            }
            ExpressionKind::Arithmetic { first, rest } => {
                let mut left = self.lower_operand(first);
                for (index, step) in rest.iter().enumerate() {
                    let right = self.lower_operand(&step.operand);
                    let step_target = if index + 1 == rest.len() {
                        target
                    } else {
                        self.new_place(expression.value_type)
                    };
                    let operation = Operation::Arithmetic {
                        operator: step.operator,
                        left,
                        right,
                    };
                    self.assign(step_target, operation, step.range);
                    left = Operand::Copy(step_target);
                }
            }
            ExpressionKind::Comparison {
                operator,
                left,
                right,
            } => {
                let left = self.lower_operand(left);
                let right = self.lower_operand(right);
                let operation = Operation::Comparison {
                    operator: *operator,
                    left,
                    right,
                };
                self.assign(target, operation, range);
            }
            ExpressionKind::Logic { .. } => {
                let if_true = self.new_block();
                let if_false = self.new_block();
                let end = self.new_block();
                self.lower_condition(expression, if_true, if_false);
                for (block, value) in [(if_true, true), (if_false, false)] {
                    self.current = Some(block);
                    let constant = Operand::Constant(Value::Bool(value));
                    self.assign(target, Operation::Use(constant), range);
                    self.end_block(TerminatorKind::Jump(end), range);
                }
                self.current = Some(end);
            }
            ExpressionKind::Call(call) => self.lower_call(Some(target), call),
        }
    }

    fn lower_call(&mut self, target: Option<Place>, call: &Call) {
        let arguments = call
            .arguments
            .iter()
            .map(|argument| self.lower_operand(argument))
            .collect();
        let kind = InstructionKind::Call {
            target,
            function: call.function,
            arguments,
        };
        self.emit(kind, call.range);
    }
}

fn place_of(variable: VariableIndex) -> Place {
    Place {
        local: LocalIndex(variable.0),
    }
}
