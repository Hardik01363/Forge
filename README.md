# Forge

Forge is a hand-written C compiler in Rust targeting x86-64 (System V AMD64 ABI). No lexer generators, no parser generators, and no LLVM or Cranelift dependencies—every stage from byte-level scanning to instruction selection and assembly emission is written from scratch.

*(In active development.)*

## Compilation Pipeline

```text
C source (.c...)
   │  gcc -E -P
   ▼
Preprocessed source
   │  Lexer (zero-copy byte scanner, exact byte spans)
   ▼
Token stream
   │  Recursive Descent + Pratt Parser (VecDeque lookahead)
   ▼
Arena AST (AstArena with 32-bit ExprId handles)
   │  Resolver (scope stack, external linkage, lvalues, loop/switch/goto)
   │  Typechecker (SymbolTable, function signatures, call arity)
   ▼
Validated AST
   │  IrLowerer (Three-Address Code with infinite virtual temporaries)
   ▼
TAC IR
   │  Codegen (x86-64 instruction selection, System V ABI, hardware fixups)
   ▼
GAS assembly (.s) ──► gcc -c / ld ──► ELF object / binary
```

## What It Compiles Today

- **Lexing:** C keywords, identifiers, decimal/octal/hex/C23 binary integer literals with suffixes (`u`, `l`, `ll`) and C23 `'` digit separators, decimal floats, `//` and `/* */` comments, UTF-8-safe error recovery.
- **Expressions:** Arithmetic (`+`, `-`, `*`, `/`, `%`), unary (`-`, `~`, `!`), relational/equality (`<`, `<=`, `>`, `>=`, `==`, `!=`), short-circuit logical (`&&`, `||`), bitwise and shifts (`&`, `|`, `^`, `<<`, `>>`), ternary conditional (`? :`), assignments (`=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`), prefix/postfix `++` / `--`, and function calls.
- **Statements & Functions:** Multi-function translation units, forward declarations (file and block scope), variable declarations, lexical block scopes (`{ ... }`), `return`, `if` / `else`, `while`, `do-while`, `for`, `break`, `continue`, `switch` / `case` / `default`, `goto`, labeled statements, and null `;` statements.
- **x86-64 Backend:** Full System V AMD64 calling convention (`%rdi`–`%r9` + reverse stack arguments, 16-byte stack alignment padding, `@PLT` external calls), `%rbp`-relative stack frames, two-address arithmetic/shift/division (`cdq`, `idivl`, `%cl` shift counts), branchless condition codes (`setcc`, `movzbl`), and hardware constraint fixup passes.

## Build & Usage

Requires a stable Rust toolchain and `gcc` (used for preprocessing via `gcc -E -P` and assembling/linking).

```bash
cargo build
./target/debug/forge main.c helper.c -o program
./program
```

Driver flags:
- `--lex` — tokenize and print tokens, then exit
- `--parse` — run up to AST construction, then exit
- `--validate` — run semantic analysis and type checking, then exit
- `--codegen` — run up to x86-64 instruction selection, then exit
- `-S` — emit GNU Assembler (`.s`) without assembling
- `-c` — emit relocatable object file (`.o`) without linking
- `-l<lib>` — link against external libraries (forwarded to `gcc`)
- `-o <path>` — specify output path

Run tests and checks:
```bash
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

## Repository Layout

| File | Responsibility |
| :--- | :--- |
| `src/lexer.rs` | Byte-oriented C23 tokenizer with `Span` tracking |
| `src/ast.rs` | Index-based `AstArena`, `ExprId`, statements, Clang-style tree dumper |
| `src/parser.rs` | Multi-token lookahead recursive descent + Pratt expression parser |
| `src/resolve.rs` | Scope stack, external linkage, lvalues, loop/switch/`goto` resolution |
| `src/typecheck.rs` | Global `SymbolTable`, signature checking, and call-site validation |
| `src/ir.rs` | Target-independent Three-Address Code (TAC) IR and AST lowerer |
| `src/codegen.rs` | x86-64 instruction AST, System V ABI, hardware fixups, GAS emitter |
| `src/main.rs` | Multi-file CLI driver and `gcc` preprocessor/assembler/linker integration |

## Roadmap

- Complete core C language support (file-scope/static storage, `long`/`unsigned`/`double`, pointers, arrays, structs, `typedef`, `enum`, `union`).
- Upgrade the TAC middle end to SSA form (CFG, dominators, Braun's SSA construction, GVN, SCCP, LICM) with a graph-coloring register allocator.
- Add a second backend targeting RISC-V (`RV64GC`), followed by differential fuzzing (`Csmith`, `YARPGen`) and compiling real C codebases.

## License

MIT
