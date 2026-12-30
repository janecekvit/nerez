use nerez::intermediate::{
    BasicBlock, BlockIndex, Function, Instruction, InstructionKind, Local, LocalIndex, Operand,
    Operation, Place, Program, Terminator, TerminatorKind, Test,
};
use nerez::source::{FileIndex, SourceRange};
use nerez::typed_tree::FunctionIndex;
use nerez::values::{ArithmeticOperator, ComparisonOperator, Value, ValueType};
use nerez::verifier::verify;

const RANGE: SourceRange = SourceRange {
    file: FileIndex(0),
    start: 0,
    end: 0,
};

fn place(local: usize) -> Place {
    Place {
        local: LocalIndex(local),
    }
}

fn copy(local: usize) -> Operand {
    Operand::Copy(place(local))
}

fn integer(value: i64) -> Operand {
    Operand::Constant(Value::Int(value))
}

fn assign(target: usize, operation: Operation) -> Instruction {
    Instruction {
        kind: InstructionKind::Assign {
            target: place(target),
            operation,
        },
        range: RANGE,
    }
}

fn block(instructions: Vec<Instruction>, terminator: TerminatorKind) -> BasicBlock {
    BasicBlock {
        instructions,
        terminator: Terminator {
            kind: terminator,
            range: RANGE,
        },
    }
}

fn local(value_type: ValueType) -> Local {
    Local {
        name: None,
        value_type,
    }
}

/// `int f(int, bool)` with an `int`, a `bool` and a `float` as further locals. The first block
/// gives a value to the `int` and branches to the second or the third.
fn valid() -> Program {
    let function = Function {
        name: "f".to_string(),
        parameter_count: 2,
        locals: vec![
            local(ValueType::Int),
            local(ValueType::Bool),
            local(ValueType::Int),
            local(ValueType::Bool),
            local(ValueType::Float),
        ],
        result: Some(ValueType::Int),
        blocks: vec![
            block(
                vec![assign(
                    2,
                    Operation::Arithmetic {
                        operator: ArithmeticOperator::Add,
                        left: copy(0),
                        right: integer(1),
                    },
                )],
                TerminatorKind::Branch {
                    condition: copy(1),
                    if_true: BlockIndex(1),
                    if_false: BlockIndex(2),
                },
            ),
            block(Vec::new(), TerminatorKind::Return(Some(copy(2)))),
            block(
                vec![assign(
                    4,
                    Operation::Use(Operand::Constant(Value::Float(1.0))),
                )],
                TerminatorKind::Jump(BlockIndex(1)),
            ),
        ],
    };
    Program {
        functions: vec![function],
        tests: Vec::new(),
    }
}

fn violation(change: impl FnOnce(&mut Program)) -> String {
    let mut program = valid();
    change(&mut program);
    verify(&program).expect_err("the program is wrong")
}

fn violation_of(instruction: Instruction) -> String {
    violation(|program| {
        program.functions[0].blocks[1]
            .instructions
            .push(instruction)
    })
}

#[test]
fn a_right_program_passes() {
    assert_eq!(verify(&valid()), Ok(()));
}

#[test]
fn wrong_types_are_refused() {
    let wrong_operations = [
        assign(2, Operation::Use(Operand::Constant(Value::Bool(true)))),
        assign(2, Operation::Use(copy(1))),
        assign(3, Operation::Negate(copy(1))),
        assign(3, Operation::Not(copy(0))),
        assign(3, Operation::Convert(copy(0))),
        assign(2, Operation::Convert(copy(1))),
        assign(
            2,
            Operation::Arithmetic {
                operator: ArithmeticOperator::Add,
                left: copy(0),
                right: Operand::Constant(Value::Float(1.0)),
            },
        ),
        assign(
            4,
            Operation::Arithmetic {
                operator: ArithmeticOperator::Remainder,
                left: Operand::Constant(Value::Float(1.0)),
                right: Operand::Constant(Value::Float(1.0)),
            },
        ),
        assign(
            3,
            Operation::Comparison {
                operator: ComparisonOperator::Less,
                left: copy(1),
                right: copy(1),
            },
        ),
        assign(
            2,
            Operation::Comparison {
                operator: ComparisonOperator::Less,
                left: copy(0),
                right: copy(0),
            },
        ),
        Instruction {
            kind: InstructionKind::Assert {
                condition: copy(0),
                compared: None,
            },
            range: RANGE,
        },
    ];
    for instruction in wrong_operations {
        let text = format!("{instruction:?}");
        assert!(violation_of(instruction).contains("type"), "{text}");
    }
}

#[test]
fn a_read_before_the_first_value_is_refused() {
    let read = violation_of(assign(4, Operation::Negate(copy(4))));
    assert!(read.contains("no value"), "{read}");

    let on_one_path = violation(|program| {
        program.functions[0].blocks[1]
            .instructions
            .push(assign(4, Operation::Negate(copy(4))));
        program.functions[0].blocks[2].instructions.clear();
    });
    assert!(on_one_path.contains("no value"), "{on_one_path}");

    let around_a_loop = violation(|program| {
        let blocks = &mut program.functions[0].blocks;
        blocks[0].instructions.clear();
        blocks[2].instructions = vec![assign(2, Operation::Use(copy(2)))];
        blocks[2].terminator.kind = TerminatorKind::Jump(BlockIndex(2));
    });
    assert!(around_a_loop.contains("no value"), "{around_a_loop}");
}

#[test]
fn what_does_not_exist_is_refused() {
    let local = violation_of(assign(9, Operation::Use(integer(1))));
    assert!(local.contains("no local"), "{local}");

    let block = violation(|program| {
        program.functions[0].blocks[1].terminator.kind = TerminatorKind::Jump(BlockIndex(3));
    });
    assert!(block.contains("no block"), "{block}");

    let no_blocks = violation(|program| program.functions[0].blocks.clear());
    assert!(no_blocks.contains("no block"), "{no_blocks}");

    let parameters = violation(|program| program.functions[0].parameter_count = 6);
    assert!(parameters.contains("parameters"), "{parameters}");
}

#[test]
fn wrong_calls_are_refused() {
    let call = |target: Option<usize>, function: usize, arguments: Vec<Operand>| {
        violation_of(Instruction {
            kind: InstructionKind::Call {
                target: target.map(place),
                function: FunctionIndex(function),
                arguments,
            },
            range: RANGE,
        })
    };
    let boolean = Operand::Constant(Value::Bool(true));

    assert!(call(Some(2), 1, vec![]).contains("no function"));
    assert!(call(Some(2), 0, vec![integer(1)]).contains("arguments"));
    assert!(call(Some(2), 0, vec![integer(1), integer(1)]).contains("type"));
    assert!(call(Some(3), 0, vec![integer(1), boolean]).contains("result"));
    assert!(call(None, 0, vec![integer(1), boolean]).contains("result"));
}

#[test]
fn wrong_ends_are_refused() {
    let ends = [
        TerminatorKind::Return(None),
        TerminatorKind::Return(Some(copy(1))),
        TerminatorKind::Branch {
            condition: copy(0),
            if_true: BlockIndex(1),
            if_false: BlockIndex(1),
        },
    ];
    for end in ends {
        let text = format!("{end:?}");
        let message = violation(|program| program.functions[0].blocks[1].terminator.kind = end);
        assert!(message.contains("type"), "{text}: {message}");
    }
}

#[test]
fn a_test_takes_and_returns_nothing() {
    let message = violation(|program| {
        program.tests.push(Test {
            name: "test".to_string(),
            name_range: RANGE,
            function: FunctionIndex(0),
        });
    });
    assert!(message.contains("test"), "{message}");

    let missing = violation(|program| {
        program.tests.push(Test {
            name: "test".to_string(),
            name_range: RANGE,
            function: FunctionIndex(1),
        });
    });
    assert!(missing.contains("no function"), "{missing}");
}
