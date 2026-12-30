# The first version of Nerez

Status: milestone 1 is built, the rest is not.

## Intent

Coding agents work in a loop: write, check, fix. C++ gives them slow builds, long diagnostics and
memory errors that show up at run time or not at all. Nerez keeps the syntax and the value model of
C++ and removes those three problems.

When the two goals conflict, the agent's loop wins over the speed of the program. The speed of the
program still has to stay at the level of C++.

## Goals of the first version

1. The language is large enough to write [`brief`](#the-first-program-brief).
2. A program that passes the check has no use after free, no dangling view, no data race, no
   out-of-bounds access and no read of an uninitialized value. This rests on the compiler, the
   runtime, LLVM and the operating system being correct.
3. Tests run without LLVM and without a linker.
4. Windows x86-64 and Linux x86-64 are equal from the first milestone, and CI runs both.

## Not in the first version

Threads, network, user interface, microcontrollers, packages, generics defined by the user, calls to
C libraries, closures, a compiler written in Nerez, stable syntax.

Excluded for good: null references, exceptions, implementation inheritance, header files, textual
macros, implicit conversions that lose information, uninitialized variables.

## Approaches considered

| Approach | For | Against |
|---|---|---|
| **Own intermediate representation, an interpreter for tests, LLVM for binaries (chosen)** | Fast loop, safety is checked before code generation, native speed | Two ways to run a program that must agree |
| Translation to C++ | Direct use of C++ libraries, any chip with a C++ compiler | Slow builds, diagnostics that point into generated code |
| A checker over existing C++ | No new language to learn | Headers do not say what a function borrows, so the check has holes |

The compiler is written in Rust: `enum` and `match` fit a compiler, and an agent that works on it
gets precise errors. Moving the compiler to Nerez is a later decision. It makes sense once Nerez can
express the whole compiler; until then the Rust one is the only one.

## The language

```cpp
struct finding
{
	string file;
	int line;
	string message;
};

optional<finding> parse_error(view<string> text)
{
	auto parts = text.split_once(": error ")?;
	auto place = parse_place(parts.before)?;
	return finding{ move place.file, place.line, parts.after.copy() };
}

int main(arguments args) fails
{
	auto command = args.after("--").or_fail("usage: brief -- <command>")?;
	auto run = process::run(command)?;
	mut vector<finding> findings;

	for (auto line : run.output.lines())
	{
		if (auto found = parse_error(line))
			findings.push(move found);
	}

	print(json(findings));
	return run.exit_code;
}

test "a line without an error is no finding"
{
	assert !parse_error("Build succeeded.");
}
```

### Programs

- Source files end with `.nz`, in UTF-8, with LF or CRLF. A command takes a file or a directory, the
  current directory by default. All `.nz` files under a directory are one program with one namespace,
  without imports. Directories starting with `.` are skipped, links to directories are not followed,
  and files are taken in the order of their path.
- There is no overloading, no default arguments, no shadowing and no `?:`. Assignment, compound
  assignment, `++` and `--` are statements, not expressions.

### Types

- `bool`, `int` (always 64 bits, signed), `byte`, `float` (64 bits), `string` (always valid UTF-8).
- `struct` for data and `enum` whose cases carry data, read with a `match` that must cover every case.
- `optional<T>`, `vector<T>`, `map<K, V>` and `view<T>` are built in.
- A type can contain itself only through a `vector` or a `map`.
- Sizes and indexes are `int`. There is no mix of signed and unsigned numbers.
- `int(x)`, `byte(x)` and `float(x)` convert explicitly. They stop when the value does not fit or is
  NaN; `int` of a `float` cuts towards zero. The only implicit conversion is `byte` to `int`, and
  arithmetic on `byte` gives `int`. A literal that fits may initialize a `byte`.
- `float` follows IEEE 754 and never stops. It has no `%`.

### Safe by default

- A variable is immutable unless it is `mut`, and it always has a value: it is declared with an
  initializer, and only a container may start empty without one. `auto` works for local variables
  only.
- Integer overflow, division by zero and an index out of bounds stop the program with a message and
  the place in the source. They never continue with a wrong value.
- Running out of stack or memory also stops the program; it never overwrites other data.

### Errors

- A function that can fail says `fails`. The caller handles the error or passes it on with `?`.
- In a function that returns `optional`, `?` on an empty value returns an empty one. In a `fails`
  function, `.or_fail("message")` turns an empty value into an error first.
- Dropping an error or an unused result does not compile.

### Ownership

- A value has one owner. A parameter borrows for reading, `mut` borrows exclusively and `move` takes
  the value over. `mut` and `move` are written at the call too.
- At any point a value has one writer or any number of readers. Fields of a local variable are
  tracked one by one; the elements of a container are one place.
- Numbers and `bool` copy on assignment. Everything else moves or is copied with `.copy()`, so an
  allocation is visible in the source.
- `view<T>` borrows. A view, or a value that contains one, lives in a local variable, a parameter or
  a result. It cannot be stored in a `struct` declared by the user or in a container, so the language
  needs no lifetime parameters.
- A returned view is tied to every argument it could come from, as the signature shows them. The body
  of a function therefore never changes what is allowed at its callers, and an edit of a body needs
  no new check of them.

There is no `unsafe`. What needs raw memory or the operating system lives in the runtime.

## The compiler

```
source -> syntax tree -> typed tree -> Nerez IR -> ownership check -+-> interpreter (nerez test)
                                                                    +-> LLVM IR -> clang (nerez build)
```

- **Nerez IR** is a control flow graph with explicit moves, borrows and drops. The ownership check
  runs on it, and both ways of running a program start from it, so neither sees unchecked code.
- **LLVM IR** is written as text and passed to an installed Clang. The first version does not link
  LLVM. On Windows, Clang needs the linker and libraries of the Visual Studio build tools.
- **The runtime** (memory, strings, files, processes) is one Rust library. The interpreter calls it
  directly and binaries link it, so both behave the same.

### Commands

| Command | Does |
|---|---|
| `nerez check` | Types and ownership |
| `nerez test` | The check, then the tests in the interpreter |
| `nerez build` | The check, then a native binary |

Each takes `--json`. A diagnostic then has a stable code, a file, a range, a reason, related places
and, where the compiler knows it, an edit that can be applied as it is.

## The first program: `brief`

```
> brief -- cmake --build out/build/debug
{ "exit_code": 1, "seconds": 14.2, "lines": 2319, "recognized": true,
  "findings": [ { "file": "src/main.cpp", "line": 42, "message": "'total': undeclared identifier" } ],
  "full_log": ".brief/0007.log" }
```

- It ends with the exit code of the command. If the command cannot be started, it reports that and
  ends with 127.
- Standard output and standard error of the command go through one pipe, in the order they arrive.
- The whole output is always saved to the file in `full_log`.
- It recognizes MSVC, Clang, GCC and GoogleTest. For anything else `recognized` is `false` and the
  last 40 lines come back in `tail`. The same happens when the command fails and no finding is
  recognized, so a failure is never reported without its reason.

Similar tools exist. `brief` is here to prove the language on a small, useful program.

## How it is verified

- **Refused programs.** Every safety rule has programs that must not compile, each with the
  diagnostic code it expects.
- **Two ways, one result.** Every program of the test suite runs in the interpreter and as a binary.
  Output, exit code and the place of a stop must match.
- **Fuzzing.** Generated programs that pass the check run under AddressSanitizer without a report.
- **Speed.** A set of small programs is compared with the same programs in C++ built with
  `clang++ -O3`. The target is at most 10 % slower on each, overflow and bounds checks included.
- **Agents.** An agent gets the language guide and a fixed set of tasks. Counted are the solved tasks
  and the rounds of check and fix, against the same tasks in C++ and Rust.

## Milestones

Each one is a pull request, with CI on Windows and Linux.

1. Syntax, types, functions, numbers and control flow; Nerez IR; interpreter; `nerez check` and
   `nerez test`.
2. `struct`, `enum`, `match`, `optional`, strings, containers and errors, without `view`.
3. `view` and the ownership check with its refused programs.
4. LLVM backend and the comparison of both ways of running.
5. Runtime for files, processes and JSON; `brief`.
6. Measurements of speed and of agents, and a decision whether the language is worth continuing.

Until milestone 3 is done, moved values are the only ownership rule that is checked, and nothing but
the test suite should be written in Nerez.
