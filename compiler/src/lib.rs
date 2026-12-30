//! The compiler of Nerez, an experimental memory-safe language with C++ syntax.

pub mod command_line;
pub mod diagnostics;
pub mod intermediate;
pub mod interpreter;
pub mod json;
pub mod lexer;
pub mod lowering;
pub mod parser;
pub mod report;
pub mod source;
pub mod syntax_tree;
pub mod type_checker;
pub mod typed_tree;
pub mod values;
pub mod verifier;

use diagnostics::Diagnostic;
use source::{FileIndex, SourceSet};

/// Checks a program and gives its typed tree, or everything that is wrong with it, sorted.
pub fn analyze(sources: &SourceSet) -> Result<typed_tree::Program, Vec<Diagnostic>> {
    let mut program = syntax_tree::Program::default();
    let mut diagnostics = Vec::new();
    for (index, file) in sources.files().iter().enumerate() {
        parser::parse(
            FileIndex(index),
            file.text(),
            &mut program,
            &mut diagnostics,
        );
    }
    let typed = type_checker::check(sources, &program, &mut diagnostics);
    typed.ok_or_else(|| {
        diagnostics::sort(&mut diagnostics);
        diagnostics
    })
}

#[derive(Debug)]
pub enum CompileError {
    /// The program is wrong; everything that is wrong with it, sorted.
    Refused(Vec<Diagnostic>),
    /// The compiler is wrong.
    Internal(String),
}

/// Checks a program and gives its verified IR.
pub fn compile(sources: &SourceSet) -> Result<intermediate::Program, CompileError> {
    let typed = analyze(sources).map_err(CompileError::Refused)?;
    let program = lowering::lower(typed).map_err(CompileError::Internal)?;
    verifier::verify(&program).map_err(CompileError::Internal)?;
    Ok(program)
}

/// Enough for the deepest nesting that the parser allows, also in a debug build.
const STACK_SIZE: usize = 64 * 1024 * 1024;

/// Runs work of the compiler on a thread whose stack fits the nesting limit on every system.
pub fn on_compiler_stack<Outcome: Send>(
    work: impl FnOnce() -> Outcome + Send,
) -> std::io::Result<Outcome> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn_scoped(scope, work)?;
        Ok(thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    })
}
