# Nerez

An experimental memory-safe language with C++ syntax for coding agents. The compiler is written in
Rust. [docs/design/first-version.md](docs/design/first-version.md) says what is built and in which
order; [docs/language.md](docs/language.md) says how to write Nerez now.

## Build and test

```
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run -- test examples
```

CI runs the same on Linux and on Windows, and both have to pass. `rust-toolchain.toml` pins Rust.

## Where things are

`compiler/src/`, in the order in which a program passes through:

| File | Does |
|---|---|
| `main.rs`, `command_line.rs`, `report.rs` | Arguments, commands, text and JSON |
| `source.rs`, `diagnostics.rs`, `json.rs`, `values.rs` | Files and places, codes, JSON, types and values shared by all parts |
| `lexer.rs` | Text to tokens |
| `parser.rs`, `parser/`, `syntax_tree.rs` | Tokens to a syntax tree, with recovery after an error |
| `type_checker.rs`, `type_checker/`, `typed_tree.rs` | Names, types and returns |
| `lowering.rs`, `intermediate.rs`, `verifier.rs` | Typed tree to the Nerez IR, its text form and its verifier |
| `interpreter.rs` | Runs the IR for `nerez test` |

`compiler/tests/programs/` holds programs in Nerez: `accepted/` pass all their tests, `refused/` name
every expected diagnostic as `// expect-error N0301 4:9`, and `stops/` name the place and the message
of each stop as `// expect-stop 4:9 division by zero: 1 / 0`. A directory there is one program.

## Rules

- Write the test before the code that it covers.
- One mistake in a program gives one diagnostic, at its exact place, with a reason. An edit is there
  only when applying it as it is fixes the error.
- Broken input never makes the compiler panic. A violation that the verifier finds is a defect of the
  compiler.
- Every new diagnostic code needs a program in `refused/`. A code never changes its meaning.
- Every change of the language updates `docs/language.md`; a test checks its code blocks.
- Only the standard library of Rust: no crates, also not for tests. No GitHub Action except
  `actions/checkout`. No `unsafe`.
- Whole descriptive words as names, also in tests and scripts. No comments that restate the code, and
  no helper that is used only once unless it makes the caller clearer.
- Commits are signed, in English and in the imperative, without any mention of AI. Nobody pushes to
  `main` or rewrites history; changes come as pull requests.
- A pull request that changes how something works updates this file too, and one that builds a
  milestone updates the status line of the design.
