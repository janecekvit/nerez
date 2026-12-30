# Writing Nerez

This guide says what works now: numbers, functions, control flow and tests. Nerez looks like C++;
what this guide does not mention is either the same as in C++ or not there yet.

## The loop

- `nerez check [path]` checks a program. `nerez test [path]` checks it and runs its tests.
- The path is a `.nz` file or a directory, the current directory by default. All `.nz` files under a
  directory are one program: every function sees every other, in any order, without imports or
  declarations.
- Both commands exit with 0 when everything is all right, with 1 when the program has errors or a
  test did not pass, and with 2 when they could not run.
- One run reports all independent errors. With `--json` the output is one JSON object. Where an error
  has `edits`, apply all of them as they are; they fix that error.

## A program

```cpp
// Adds the odd numbers below the limit.
int odd_sum(int limit)
{
	mut int total = 0;
	for (mut int number = 1; number < limit; number += 2)
	{
		total += number;
	}
	return total;
}

test "the sum of odd numbers"
{
	assert odd_sum(0) == 0;
	assert odd_sum(10) == 25;
}
```

A program consists of functions and tests. There are no global variables, and `main` has no special
meaning yet: write tests to run code.

## Variables

A variable gets its value where it is declared, and it is immutable unless it is `mut`. A counter of
a loop needs `mut` too. `auto` takes the type of the value and works for local variables only.

```cpp
int next(int value)
{
	auto step = 1;
	mut int result = value;
	result += step;
	return result;
}

test "next" { assert next(1) == 2; }
```

```cpp refused N0307
int next(int value)
{
	int result = value;
	result += 1;
	return result;
}
```

```text
example.nz:4:2: error N0307: `result` cannot be changed
    	result += 1;
    	^^^^^^
  reason: a variable keeps its first value unless it is declared `mut`
  related: example.nz:3:6: it is declared here
  edit: at 3:2 insert `mut `
```

Parameters are always immutable; copy one to a `mut` variable to change it. A name means one thing
in its scope: a local variable cannot reuse the name of a variable around it or of a function. Two
blocks beside each other can use the same name.

## Types

| Type | Values | Literals |
|---|---|---|
| `bool` | `true`, `false` | `true` |
| `int` | 64 bits, signed | `42`, `1'000'000`, `0xff`, `0b1010` |
| `byte` | 0 to 255 | an `int` literal that fits, where a `byte` is expected |
| `float` | 64 bits, IEEE 754 | `1.5`, `0.25`, `1.0e-9` |

- `010` is refused, because it means 8 in C++. A `float` literal has digits on both sides of the dot.
- Only a `byte` becomes an `int` by itself. Every other conversion is written `int(x)`, `byte(x)` or
  `float(x)`, and it stops the program when the value does not fit. `int` and `byte` of a `float` cut
  towards zero.
- Arithmetic on `byte` gives `int`, so storing it back needs `byte(...)`.
- There is no conversion from or to `bool`: a condition is a comparison, never a number.

```cpp
float average(int sum, int count)
{
	return float(sum) / float(count);
}

byte brighter(byte value)
{
	if (value > 245) return 255;
	return byte(value + 10);
}

test "conversions"
{
	assert average(7, 2) == 3.5;
	assert int(3.9) == 3;
	assert brighter(20) == 30;
	assert brighter(250) == 255;
}
```

```cpp refused N0309 N0301
float half(float value)
{
	return value / 2;
}

bool is_set(int flags)
{
	if (flags) return true;
	return false;
}
```

## Operators

`+ - * / %`, `== != < <= > >=`, `&& || !` with the precedence of C++. There are no bit operators and
no `?:`.

- Operands are evaluated from left to right. `&&` and `||` evaluate the right side only when it
  decides.
- `/` on `int` cuts towards zero, and `%` has the sign of the left side. `float` has no `%`.
- Comparisons do not chain: write `0 <= x && x < 10`.
- `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `++` and `--` are statements, not values.

## Statements

`if` / `else`, `while`, `for (start; condition; step)`, `break`, `continue`, `return`, `assert`,
blocks, declarations, assignments and calls. Braces are optional around a single statement.

A function with a result returns on every path; `while (true)` without `break` never ends, so
nothing has to follow it. A `void` function returns nothing. The result of a call has to be used.

```cpp
int first_divisor(int number)
{
	mut int divisor = 2;
	while (true)
	{
		if (number % divisor == 0) return divisor;
		divisor++;
	}
}

test "the first divisor" { assert first_divisor(91) == 7; }
```

```cpp refused N0401 N0312
int sign(int value)
{
	if (value < 0) return -1;
	else if (value > 0) return 1;
}

test "sign" { sign(5); }
```

## What stops a program

An operation that has no right result stops the program with a message and the place. It never goes
on with a wrong value.

- `int`: overflow of `+`, `-`, `*`, unary `-` and compound assignment; `/` and `%` by zero, and of the
  smallest `int` by -1.
- A conversion whose value does not fit, and NaN to `int` or `byte`.
- More than 10,000 nested calls.
- A test that needs more than 100 million steps; `nerez test --step-limit <count>` changes that.

`float` never stops: division by zero gives an infinity or NaN.

## Tests

`test "name" { ... }` stands beside the functions, and its name is unique in the program. `assert`
takes a `bool`; when a comparison fails, the report shows both sides. A test ends at its first failed
`assert`, and the other tests run anyway.

```cpp stops
int share(int total, int people)
{
	return total / people;
}

test "everybody gets a half" { assert share(10, 2) == 4; }

test "nobody is there" { assert share(10, 0) == 0; }
```

```text
example.nz:6:32: test "everybody gets a half" failed: the assertion does not hold
    test "everybody gets a half" { assert share(10, 2) == 4; }
                                   ^^^^^^^^^^^^^^^^^^^^^^^^^
  left: 5
  right: 4
example.nz:3:9: test "nobody is there" stopped: division by zero: 10 / 0
    	return total / people;
    	       ^^^^^^^^^^^^^^
  in `share`, called at example.nz:8:33
2 tests: 0 passed, 1 failed, 1 stopped
```

## Not there yet

`struct`, `enum`, `match`, `optional`, `string`, `vector`, `map`, `view`, `move`, `fails`, `print`,
`mut` parameters, bit operators and variables outside functions. The words are reserved, and using
one gives the error N0203.

Names consist of ASCII letters, digits and `_`. Comments are `//` and `/* */`, without nesting.
