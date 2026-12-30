use nerez::source::{SourceFile, SourceSet};
use nerez::{compile, on_compiler_stack};

fn dump(text: &str) -> String {
    let sources = SourceSet::from_files(vec![SourceFile::new("a.nz", text)]);
    let compiled = on_compiler_stack(|| compile(&sources)).unwrap();
    compiled.unwrap().to_string()
}

#[test]
fn a_loop_becomes_blocks_over_places() {
    let text = "int sum(int limit)
        {
            mut int total = 0;
            for (mut int index = 0; index < limit; index++) total += index;
            return total;
        }";

    assert_eq!(
        dump(text),
        "\
function sum(limit%0: int) -> int
  total%1: int
  index%2: int
  %3: bool
block 0:
  total%1 = 0
  index%2 = 0
  jump 1
block 1:
  %3 = index%2 < limit%0
  branch %3 2 3
block 2:
  total%1 = total%1 + index%2
  jump 4
block 3:
  return total%1
block 4:
  index%2 = index%2 + 1
  jump 1
"
    );
}

#[test]
fn logic_evaluates_only_what_it_needs() {
    let text = "bool either(bool left, bool right) { return left || !right; }";

    assert_eq!(
        dump(text),
        "\
function either(left%0: bool, right%1: bool) -> bool
  %2: bool
block 0:
  branch left%0 1 4
block 1:
  %2 = true
  jump 3
block 2:
  %2 = false
  jump 3
block 3:
  return %2
block 4:
  branch right%1 2 1
"
    );
}

#[test]
fn an_assertion_keeps_both_sides_of_its_comparison() {
    let text = "byte half(byte value) { return byte(value / 2); }
        test \"half\" { assert half(4) == 2; assert true; }";

    assert_eq!(
        dump(text),
        "\
function half(value%0: byte) -> byte
  %1: byte
  %2: int
  %3: int
block 0:
  %3 = int(value%0)
  %2 = %3 / 2
  %1 = byte(%2)
  return %1

test \"half\"
  %0: int
  %1: byte
  %2: bool
block 0:
  %1 = half(4)
  %0 = int(%1)
  %2 = %0 == 2
  assert %2, %0, 2
  assert true
  return
"
    );
}

#[test]
fn code_that_cannot_be_reached_has_no_blocks() {
    let text = "int endless() { while (true) { } }
        int early() { return 1; while (true) { break; } }";

    assert_eq!(
        dump(text),
        "\
function endless() -> int
block 0:
  jump 1
block 1:
  jump 1

function early() -> int
block 0:
  return 1
"
    );
}
