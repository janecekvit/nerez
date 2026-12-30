# Nerez

> [!WARNING]
> **Nerez is an experiment, for testing purposes only. Do not use it for real work.**
> There is no compiler yet. The language will change without notice and without backward
> compatibility, and nobody has audited its safety.

Nerez is a memory-safe programming language with familiar C++ syntax, designed for coding agents.

*Nerez* is Czech for *stainless steel*.

## Goals

- **Agents first.** A check answers fast, and a diagnostic says where the problem is, why it is one
  and which edit fixes it.
- **Memory safe.** Ownership is checked at compile time, with no garbage collector.
- **As fast as C++.** Programs compile to native code through LLVM.
- **Familiar.** Whoever reads C++ reads Nerez: values, `struct`, `auto`, braces, types in front of
  names.

## Status

The [design of the first version](docs/design/first-version.md) describes what will be built and in
which order. Its first program is `brief`, a command-line tool that runs a command and returns a
short result to an agent.

## License

[Apache License 2.0](LICENSE)
