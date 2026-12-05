# Forge

Forge is a hand-written C compiler in Rust targeting x86-64 (System V AMD64 ABI), RV64GC and AARCH64. No lexer generators, no parser generators, and no LLVM or Cranelift dependencies—every stage from byte-level scanning to instruction selection and assembly emission is written from scratch.

*(In active development.)*

## Compilation Pipeline

```text
C source (.c)
   │  gcc -E -P
   ▼
Preprocessed source
   │  Lexer (zero-copy byte scanner, exact byte spans)
   ▼
Token stream
   │  Recursive Descent + Pratt Parser (VecDeque 2-token lookahead)
   ▼
Arena AST (AstArena with 32-bit ExprId handles)
   │  Resolver (scope/lvalue validation, unique renaming, goto/label checks)
   ▼
Resolved AST
   │  IrLowerer (Three-Address Code with infinite virtual temporaries)
   ▼
TAC IR
   │  Codegen (x86-64 instruction selection + hardware fixup pass)
   ▼
GAS assembly (.s) ──► gcc ──► ELF binary
```

## What It Compiles Today

- **Lexing:** C keywords, identifiers, decimal/octal/hex/C23 binary integer literals with suffixes (`u`, `l`, `ll`) and C23 `'` digit separators, decimal floats, `//` and `/* */` comments, UTF-8-safe error recovery.
- **Expressions:** Arithmetic (`+`, `-`, `*`, `/`, `%`), unary (`-`, `~`, `!`), relational/equality (`<`, `<=`, `>`, `>=`, `==`, `!=`), short-circuit logical (`&&`, `||`), bitwise and shifts (`&`, `|`, `^`, `<<`, `>>`), ternary conditional (`? :`), assignments (`=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`), and prefix/postfix `++` / `--`.
- **Statements & Control Flow:** Variable declarations, expression statements, `return`, `if` / `else`, `goto`, labeled statements, and null `;` statements.
- **x86-64 Backend:** Stack-frame allocation (`%rbp`-relative slots, 16-byte ABI alignment), two-address arithmetic/shift/division (`cdq`, `idivl`, `%cl` shift counts), branchless condition codes (`setcc`, `movzbl`), and a dedicated fixup pass for x86 memory-to-memory and immediate-operand hardware constraints.

## Build & Usage

Requires a stable Rust toolchain and `gcc` (used for preprocessing via `gcc -E -P` and assembling/linking the emitted `.s` file).

```bash
cargo build
./target/debug/forge program.c -o program
./program
```

Driver flags:
- `--lex` — tokenize and print tokens, then exit
- `--parse` — run up to AST construction, then exit
- `--validate` — run semantic analysis and variable/label resolution, then exit
- `--codegen` — run up to x86-64 instruction selection, then exit
- `-S` — emit GNU Assembler (`.s`) without linking
- `-o <path>` — specify output path

Run tests and checks:
```bash
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

Many Test Cases are added in the code itself by me, and Nora Sandler's C Compiler Test Suite is also added in the dir compiler-tests/ (view compiler-tests/README.md for its details).

## Repository Layout

| File | Responsibility |
| :--- | :--- |
| `src/lexer.rs` | Byte-oriented C23 tokenizer with `Span` tracking |
| `src/ast.rs` | Index-based `AstArena`, `ExprId`, statements, Clang-style tree dumper |
| `src/parser.rs` | 2-token lookahead recursive descent + Pratt expression parser |
| `src/resolve.rs` | Semantic validation, lvalue checks, variable and `goto`/label resolution |
| `src/ir.rs` | Target-independent Three-Address Code (TAC) IR and AST lowerer |
| `src/codegen.rs` | x86-64 instruction AST, stack layout, hardware fixups, GAS emitter |
| `src/main.rs` | CLI driver and `gcc` preprocessor/linker integration |

## Roadmap

- Complete core C language support (loops, compound blocks, multi-function calls, file-scope/static storage, `long`/`unsigned`/`double`, pointers, arrays, structs, `typedef`, `enum`, `union`, `switch`).
- Upgrade the TAC middle end to SSA form (CFG, dominators, Braun's SSA construction, GVN, SCCP, LICM) with a graph-coloring register allocator.
- Add a second backend targeting RISC-V (`RV64GC`), followed by differential fuzzing (`Csmith`, `YARPGen`) and compiling real C codebases.

## License

MIT
