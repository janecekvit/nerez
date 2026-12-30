//! The program `nerez`: arguments and exit codes.

use nerez::command_line::{Answer, answer};
use nerez::on_compiler_stack;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let exit_code = on_compiler_stack(|| answer(&arguments)).and_then(|answer| write(&answer));
    // Without a thread or an open output there is nobody to tell more than the exit code.
    ExitCode::from(exit_code.unwrap_or(nerez::command_line::CANNOT_RUN))
}

fn write(answer: &Answer) -> io::Result<u8> {
    io::stderr().write_all(answer.standard_error.as_bytes())?;
    let mut standard_output = io::stdout().lock();
    standard_output.write_all(answer.standard_output.as_bytes())?;
    standard_output.flush()?;
    Ok(answer.exit_code)
}
