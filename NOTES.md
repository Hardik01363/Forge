I'll write all my design decisions, bugs solved, problems encountered over here in this file to help in creating the README and Design doc after finishing the project. The only places where I use AI are for writing NOTES.ms, README.md and DESIGN.md. I handcode everything else, as, my main motive for this project is to learn as much as i can.

# Forge: Architecture, Design Decisions & Engineering Notes

Forge is a hand-crafted C-subset compiler written in Rust targeting x86-64, RISC-V, and AArch64 with an SSA-based middle end.

---

## 1. Stage 1: Rust & Machine Foundations

### 1.1 Lexer Architecture (`src/lexer.rs`)

The lexer is written entirely by hand without parser/lexer generators (no `logos`, `lex`, `pest`, etc.) to understand zero-overhead scanning, exact byte-span tracking, and compiler error recovery.

#### Key Architectural Choices & Strengths
- **Zero-Copy Borrowing:** `Lexer<'a>` borrows `&'a str` source directly without heap allocations for tokens (except token kinds that explicitly need ownership, e.g. identifiers).
- **Exact Spans:** Every `Token` and `LexError` tracks half-open byte ranges `Span { start, end }`, mapping 1:1 back to the source text for precise diagnostic printing.
- **Iterator Protocol with Resilient Recovery:** Implements `Iterator<Item = Result<Token, LexError>>`. On lexical errors (e.g. invalid suffixes, integer overflow, illegal characters), the lexer emits `Some(Err(LexError))` and advances its position past the erroneous sequence. The caller can continue collecting errors across the entire translation unit rather than aborting at the first failure.
- **Explicit EOF Token:** Emits a single `TokenKind::Eof` with a zero-length span at the end of input before returning `None`, simplifying parser peek and lookahead logic.
- **UTF-8 Defensive Decoding:** Character-level skipping uses `chars().next()` and `len_utf8()`. Invalid or unexpected input (e.g. emojis, arbitrary multi-byte UTF-8) will never panic or land `pos` on an unaligned byte boundary inside a multi-byte sequence.
- **C23 Standards Compliance:**
  - Strict suffix validation: rejects non-standard mixed-case suffixes like `lL` and `Ll` while accepting `ll`, `LL`, `uLL`, etc.
  - C23 digit separators (`'`): parsed cleanly across decimal (`1'000'000`), hex (`0xDE'AD`), octal (`0'77`), and binary (`0b10'11`). Rejects illegal placement (consecutive separators `1''0`, trailing separators `100'`, or immediate post-prefix placement `0x'12`).
  - Integer bases: Decimal, Octal (`0...`), Hex (`0x...`), and C23 Binary (`0b...`).
  - Floating-point constants: Decimal floats with fraction (`3.25`, `.5`), exponent (`1e3`, `2.5e-2`), and suffixes (`f`, `F`, `l`, `L`).
- **Comprehensive Test Suite:** 22 unit tests covering boundary conditions (`u64::MAX`, overflow, recovery, suffixes, UTF-8 safety, bases, floating-point precision, digit separators).

#### Known Gaps & Deliberate Deferrals
- **Hexadecimal Floating Constants:** C99/C23 hex floats (e.g. `0x1.fp3`) are currently unsupported.
- **Precision of `long double`:** Constants with suffix `L` or `l` are stored as 64-bit IEEE 754 floats (`f64`). x86-64 80-bit extended precision / 128-bit IEEE quad will be addressed when types are formalized in Stage 2.
- **ASCII-only Identifiers:** Identifiers follow `[a-zA-Z_][a-zA-Z0-9_]*`. C23 extended Unicode identifier syntax (UCNs / XID_Start / XID_Continue) is deferred.

---

## Expression AST Architecture (`src/ast.rs`)

### Design & Storage Strategy: Index-Based Arena
Rather than traditional recursive heap-allocated pointer trees (`Box<Expr>`), Forge uses an **Index-Based Arena** (`AstArena` with strongly-typed 32-bit `ExprId`).

- **Cache Locality & Amortized $O(1)$ Allocation:** All expression nodes live contiguously in a single `Vec<ExprNode>`. Allocating a node is an amortized $O(1)$ push without per-node heap fragmentation.
- **Compact Identifiers:** `ExprId(u32)` is a 4-byte `Copy` value, halving the memory footprint compared to 8-byte 64-bit pointers and eliminating lifetime parameters across AST consumers.
- **Type Safety via Newtype Pattern:** `ExprId` prevents accidental mixing of expression indices with statement IDs or basic block indices.
- **Ergonomics:** Implements `std::ops::Index<ExprId>`, allowing idiomatic array-like access (`arena[id]`) while maintaining safe indexing.
- **Source Mapping:** Every `ExprNode` maintains an exact `Span`, preserving full source provenance for diagnostics and error reporting.

### AST Output Format
Forge implements a Clang-style **Indented Tree Pretty-Printer** (`dump_tree`) displaying operator hierarchy, literal values, and operand relationships. This structure scales seamlessly to statement blocks, symbol resolutions, and explicit type casts in later stages.

---

## Pratt Expression Parser (`src/parser.rs`)

### Parsing Algorithm: Vaughan Pratt's Top-Down Operator Precedence
Expressions are parsed using a single, unified Pratt parsing loop parameterized by **Binding Power** `(left_bp, right_bp)` rather than cascading recursive descent functions:

- **Precedence Hierarchy:**
  - Prefix unary operators (`-`, `~`, `!`): Right binding power `9`.
  - Multiplicative operators (`*`, `/`, `%`): Binding power `(7, 8)`.
  - Additive operators (`+`, `-`): Binding power `(5, 6)`.
- **Associativity via Binding Asymmetry:** Left-associative binary operators enforce `left_bp < right_bp` (e.g. `(5, 6)` for `+` and `-`). In expressions like `a - b - c`, the right binding power of the first operator (`6`) exceeds the left binding power of the second (`5`), naturally forcing left-to-right grouping `(a - b) - c`.
- **Grouping:** Parenthesized sub-expressions `(expr)` reset the minimum binding power to `0` and parse recursively until matching `)`.
- **Lookahead & Diagnostics:** The parser maintains a 1-token lookahead buffer (`peek_token`), converting lexer errors cleanly via `From<LexError>` and emitting detailed `ParseError` diagnostics with offending spans.
- **Snapshot Testing:** Integrated with `insta` for regression-free inline snapshot tests verifying exact AST tree dumps across operator precedence, left-associativity, and nested unary operators.

---

## Target-Independent Intermediate Representation (TAC IR) (`src/ir.rs`)

### Design: Three-Address Code (TAC)
Forge uses a target-independent Three-Address Code intermediate representation. Instructions operate on at most two source operands and write to a single destination operand (`dst = op(src1, src2)`).

- **Operand Representation (`Val`):** Operands are either immediate integer constants (`Val::Constant(i64)`) or named variables/temporaries (`Val::Var(String)`).
- **Infinite Virtual Register Model:** Expressions are linearized by generating fresh, uniquely indexed temporary variables (`tmp.0`, `tmp.1`, etc.) via `var_counter` ($2^{64}-1$ capacity). Temporaries are deliberately not reused at this stage, avoiding artificial anti-dependencies and keeping the IR in a clean static-single-assignment form prior to the middle-end optimizer.
- **Instruction Set:** Supports `Return(Val)`, `Unary { op, src, dst }`, `Binary { op, left, right, dst }`, and `Copy { src, dst }`.
- **Multi-Function Program Container:** `IrProgram` models translation units as `Vec<IrFunction>`, ensuring zero architectural refactoring when progressing from single-function to multi-function programs.

---

## x86-64 Target Architecture & Code Generation (`src/codegen.rs`)

### Two-Step Code Generation Pipeline
To enable future machine-level peephole optimizations, instruction scheduling, and graph-coloring register allocation, Forge avoids direct text emission from IR. Instead, it operates in two distinct stages:

$$\text{TAC IR} \xrightarrow{\text{Instruction Selection}} \text{x86-64 AST} \xrightarrow{\text{Emitter}} \text{GAS / AT\&T Assembly}$$

- **Target-Specific Instruction AST:** Defines explicit target registers (`X86Reg::AX`), operands (`X86Operand::Imm`, `X86Operand::Reg`), and machine instructions (`X86Instruction::Mov`, `X86Instruction::Ret`).
- **System V AMD64 ABI Adherence:**
  - 32-bit integer return values are placed in `%eax`.
  - Emits `.globl <name>` symbol directives for function exports visible to `ld`.
  - Appends `.section .note.GNU-stack,"",@progbits` to mark the stack non-executable, adhering to modern Linux security standards.
- **Assembly Syntax:** Emits standard GNU Assembler (GAS) AT&T syntax (operands formatted as `$imm`, `%reg`).

---

## Compiler Driver & Toolchain Integration (`src/main.rs`)

The compiler executable provides a full driver pipeline adhering to standard compiler interface specifications:
- **Phase Flags:** `--lex` (token dump), `--parse` (AST verification), `--codegen` (IR/x86 AST verification), and `-S` (emit assembly text to `.s`).
- **End-to-End Native Compilation:** Compiles C source files directly to native ELF executables by coordinating with the host toolchain (`gcc` assembler and linker).
- **Test Suite Conformance:** Passes 100% of Nora Sandler's official test suite for minimal C translation units (including line `//` and block `/* ... */` comment stripping).

---

## Unary Operators & Runtime Stack Frame Architecture (`src/codegen.rs`)

### In-Place x86 Unary Instructions & Branchless Logical NOT
- **Negation and Complement:** Lowered to in-place x86 instructions `negl` (two's complement) and `notl` (one's complement bitwise NOT). The compiler first copies the source operand into the destination (`movl src, dst`), then applies the in-place operation.
- **Branchless Logical NOT (`!`):** Synthesized without jump labels using standard branchless condition code idioms:
  ```nasm
  cmpl    $0, <dst>
  sete    %al
  movzbl  %al, <dst>

---

## Binary Operators & x86 Hardware Constraints (`src/codegen.rs`)

### Two-Address Arithmetic Lowering (`+`, `-`, `*`)
- Three-Address Code binary operations (`dst = left OP right`) are lowered into x86's two-address format:
  1. `movl <left>, <dst>`
  2. `<op>l <right>, <dst>` (where `<op>` is `addl`, `subl`, or `imull`).
- **Memory Fixups:**
  - `addl` and `subl` forbid both operands in memory (`addl -4(%rbp), -8(%rbp)`). Fixed by staging the source operand into `%r10d`.
  - `imull` destination **cannot be a memory operand** in two-address form. Fixed by staging `<dst>` into scratch register `%r11d`, multiplying, and writing the product back to `<dst>`.

### Hardware Division & Modulo Quirks (`/`, `%`)
- In x86-64, signed division is executed exclusively via `idivl`:
  1. The 32-bit dividend is moved to `%eax`.
  2. Sign-extended into the 64-bit pair `%edx:%eax` using `cdq` (Convert Doubleword to Quadword).
  3. `idivl <divisor>` produces the quotient in `%eax` and the remainder in `%edx`.
  4. The divisor **cannot be an immediate constant** (`idivl $3` is illegal). Fixed by staging immediate constants into `%r10d`.

---

## Relational Operators, Short-Circuit Evaluation & Control Flow (`src/ir.rs`, `src/codegen.rs`)

### Preprocessor Integration in Driver (`src/main.rs`)
To conform with standard C compilation pipelines and support preprocessor directives (`#ifdef`, `#include`, line markers), the compiler driver invokes the host preprocessor (`gcc -E -P`) before lexical analysis.

### Branchless Relational Operators
- Relational operators (`==`, `!=`, `<`, `<=`, `>`, `>=`) evaluate to boolean values (`0` or `1`) using x86 condition codes:
  1. `cmpl <right>, <left>` (sets CPU EFLAGS based on `<left> - <right>`).
  2. `set<cc> %al` (where `<cc>` is `e`, `ne`, `l`, `le`, `g`, `ge`).
  3. `movzbl %al, <dst>` (zero-extends the 8-bit result to a 32-bit integer).
- **Instruction Fixup:** `movzbl` cannot write directly to memory in GAS. The fixup pass routes through scratch register `%r10d` when `<dst>` is a stack operand:
  ```nasm
  movzbl  %al, %r10d
  movl    %r10d, -dst(%rbp)

---

## Local Variables & Semantic Analysis (`src/resolve.rs`, `src/parser.rs`, `src/ir.rs`)

### Multi-Item Function Bodies & Right-Associative Assignment
- **Block Items:** Function bodies hold `Vec<BlockItem>`, unifying variable declarations (`int a = 5;`, `int b;`) and statements (`return`, expression statements, and empty `;` null statements) in arbitrary order.
- **Pratt Assignment Precedence:** `=` is parsed as a right-associative infix operator with binding power `(2, 1)` (`left_bp > right_bp`), naturally grouping chained assignments right-to-left (`a = b = 5` $\rightarrow$ `a = (b = 5)`).

### Semantic Analysis Pass (`Resolver`)
A dedicated semantic validation pass runs between parsing and IR lowering (`--validate` driver flag):
- **Symbol Resolution & Unique Renaming:** Maps source identifiers to unique internal names (`a` $\rightarrow$ `a.0`), preparing for nested block scoping without modifying IR lowering.
- **Declaration Rules:** Rejects duplicate declarations within the same scope and undeclared identifier references, while permitting self-referential initializers (`int a = a;`) per C scope rules.
- **Lvalue Validation:** Enforces modifiable lvalue checks on the left-hand side of assignments (`2 = 3` rejected semantically rather than syntactically), keeping the parser ready for future pointer dereferences and array subscripts.

### TAC Lowering & Implicit Return
- Assignments evaluate the right-hand side first, emit `Instruction::Copy`, and yield the target variable so assignments compose inside larger expressions.
- Functions without a trailing `return` automatically emit `Return(Constant(0))` per C99/C23 `main` semantics.

---

## Bitwise Ops, Compound Assignment, `++`/`--`, Conditionals, and `goto`

### Parser Upgrades (`src/parser.rs`)
- **2-Token Lookahead (`VecDeque`):** Replaced single-token `peek_token` with a `VecDeque` lookahead buffer (`peek_kind_at(idx)`), enabling disambiguation of labeled statements (`identifier : statement`) from expression statements without backtracking.
- **Postfix & Ternary Pratt Extensions:**
  - Added `postfix_binding_power` (`27`) for postfix `++` / `--`, binding tighter than prefix unary (`25`) so expressions like `*p++` group correctly.
  - Added right-associative ternary `? :` at `(4, 3)` above assignment `(2, 1)` and below `||` `(5, 6)`; the middle branch parses at binding power `0` between `?` and `:`.
- **Dangling `else`:** `parse_statement` greedily consumes an optional `else` immediately after the `then` branch, binding every `else` to the nearest enclosing `if`.

### Semantic Validation (`src/resolve.rs`)
- **Compound Assignments & `++`/`--`:** Enforces modifiable lvalue checks on the target of `+=`, `-=`, etc., and prefix/postfix `++`/`--`.
- **Function-Scoped `goto` Labels:** Maintains a `label_map` separate from `variable_map` (preserving C's distinct label/variable namespaces) and a `pending_gotos` list checked at the end of each function so both forward and backward jumps validate in one pass. User labels are namespaced as `.Luser.<fn>.<label>` to avoid colliding with compiler-generated labels.

### TAC & x86-64 Codegen Details (`src/ir.rs`, `src/codegen.rs`)
- **Evaluation Semantics:**
  - Compound assignments (`a += b`) evaluate the target lvalue once and emit `Binary` directly into `dst` rather than desugaring in the parser.
  - Prefix `++x` updates `x` and yields the new value; postfix `x++` copies `x` to a fresh temporary before incrementing and yields the saved value.
  - Ternary `cond ? e1 : e2` lowers with `JumpIfZero` and labels so only the taken branch is evaluated.
- **x86-64 Bitwise & Shift Hardware Rules:**
  - `andl`, `orl`, and `xorl` follow the same memory-to-memory fixup via `%r10d` as `addl`/`subl`.
  - `sall` (`<<`) and arithmetic `sarl` (`>>`) require the shift count to be either an immediate or the 8-bit `%cl` register; non-immediate shift counts are moved into `%ecx` (`X86Reg::CX`) during the fixup pass and formatted as `%cl`.

---

## Compound Statements & Lexical Block Scoping (`src/ast.rs`, `src/parser.rs`, `src/resolve.rs`)

### Unified Block Parsing
- `Statement::Compound(Vec<BlockItem>)` models `{ ... }` blocks anywhere a statement is valid, sharing `parse_block` directly with function bodies.
- Declarations and statements can appear interleaved inside any compound block per C99/C23 rules.

### Scope-Stack Symbol Resolution (`Resolver`)
- Replaced the flat `variable_map` with a lexical scope stack (`scopes: Vec<HashMap<String, String>>`):
  - **Block entry (`{`):** pushes a fresh empty `HashMap`.
  - **Block exit (`}`):** pops the top scope in $O(1)$ without cloning outer symbol tables.
  - **Declaration check:** inspects only the innermost scope (`scopes.last()`), rejecting duplicate declarations in the same block while allowing inner blocks to shadow outer variables (`a` $\rightarrow$ `a.0`, inner `a` $\rightarrow$ `a.1`).
  - **Variable lookup:** searches `scopes.iter().rev()` from innermost to outermost, resolving each identifier to its nearest enclosing binding.
- `goto` labels remain function-scoped in `label_map`, independent of block nesting.

---

## Loops (`while`, `do-while`, `for`) & `switch` Statements (`src/parser.rs`, `src/resolve.rs`, `src/ir.rs`)

### Loop Control & Scoping (`Resolver`)
- **Separate `break` and `continue` Stacks:** `Resolver` maintains `break_stack` (pushed by loops and `switch`) and `continue_stack` (pushed only by loops). This naturally handles `continue` inside a `switch` nested within a loop, targeting the enclosing loop while `break` exits the `switch`.
- **`for` Header Scoping:** `Statement::For` pushes a dedicated variable scope around `(init, condition, post, body)` so loop-header declarations (`for (int i = 0; ...)`) remain scoped to the loop.
- **Label Placement:**
  - `while`: `continue` targets the condition check; `break` targets the loop exit.
  - `do-while`: `continue` targets the condition check *after* the loop body; `break` targets the exit.
  - `for`: `continue` targets the `post` expression *before* jumping back to the condition check.

### `switch` / `case` / `default`
- **Compile-Time Constant Evaluation:** `eval_const_expr` folds constant integer expressions in `case` labels using 32-bit C wrapping semantics, rejecting non-constant expressions (`Identifier`, `Float`, `++`/`--`) and duplicate `case` values via a per-switch `HashSet<i64>`.
- **Dispatch & Fallthrough:** `IrLowerer` evaluates the `switch` expression once, emits an `Equal` + `JumpIfNotZero` dispatch table for every `case` (falling back to `default` or `break_label`), and then lowers the `switch` body linearly so C fallthrough works naturally.

---

## Multi-Function Programs, Type Checking & System V ABI Calls (`src/typecheck.rs`, `src/codegen.rs`, `src/main.rs`)

### Parser & External-Linkage Resolution (`src/parser.rs`, `src/resolve.rs`)
- **Multi-Function Translation Units:** `Program` holds `Vec<FunctionDeclaration>`, supporting arbitrary numbers of forward declarations (`body: None`) and definitions (`body: Some(...)`), plus block-scope forward function declarations (`int helper(int x);` disambiguated via 3-token `VecDeque` lookahead).
- **External Linkage vs. Local Shadowing:** `Resolver` tracks `has_linkage: bool` on scope entries. Local variables get unique renamed identifiers (`a.0`), while function declarations preserve their exact linker symbol name and forbid incompatible redeclarations in the same scope.

### Type Checking Pass (`src/typecheck.rs`)
- Runs immediately after `Resolver` (`--validate`) and builds the global `SymbolTable` distinguishing `Type::Int` from `Type::FunType { param_count }`.
- Enforces:
  - Consistent function parameter counts across declarations and definitions.
  - No duplicate function definitions.
  - Call-site arity matching (`foo(a, b)`).
  - Separation of callable vs. value symbols (rejects calling an `int` or using a function name as a variable).

### System V AMD64 Calling Convention (`src/codegen.rs`)
- **Outgoing Calls (`FunCall`):**
  1. First 6 arguments are moved into `%edi`, `%esi`, `%edx`, `%ecx`, `%r8d`, `%r9d`.
  2. Arguments 7+ are pushed onto the stack in reverse order via `pushq` (with 8 bytes of pre-call padding if the stack-argument count is odd so `%rsp` remains 16-byte aligned at `call`).
  3. Calls locally defined functions directly (`call <name>`) and external/libc symbols via the Procedure Linkage Table (`call <name>@PLT`).
  4. Cleans up stack arguments and padding with `addq $N, %rsp`, then reads the return value from `%eax`.
- **Callee Prologue:** Copies incoming arguments 1–6 from argument registers and arguments 7+ from positive `%rbp` offsets (`16(%rbp)`, `24(%rbp)`, ...) into their local stack slots.
- **Translation-Unit Label Counter:** `IrLowerer` maintains a single `label_counter` across all functions in a file so compiler-generated labels never collide in the emitted `.s` file.

### Multi-File Driver (`src/main.rs`)
- Added `-c` (emit `.o` object files) and support for compiling multiple `.c` inputs, linking prebuilt `.o`/`.s` files, and forwarding `-l<lib>` flags through `gcc`.
