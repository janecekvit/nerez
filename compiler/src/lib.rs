//! The compiler of Nerez, an experimental memory-safe language with C++ syntax.

pub mod diagnostics;
pub mod json;
pub mod lexer;
pub mod parser;
pub mod source;
pub mod syntax_tree;
pub mod values;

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
