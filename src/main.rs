use forge::codegen::Codegen;
use forge::ir::IrLowerer;
use forge::parser::Parser;
use forge::resolve::Resolver;
use forge::typecheck::Typechecker;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};

fn print_usage_and_exit() -> ! {
    eprintln!(
        "Usage: forge <source.c...> [--lex | --parse | --validate | --codegen | -S | -c] [-o <output>]"
    );
    exit(1);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StopAfter {
    Lex,
    Parse,
    Validate,
    Codegen,
    Asm,
    Object,
    Link,
}

fn compile_c_to_asm(source_path: &Path, stop_after: StopAfter) -> Option<String> {
    let preprocessed_path = source_path.with_extension("i");

    let pp_status = Command::new("gcc")
        .arg("-E")
        .arg("-P")
        .arg(source_path)
        .arg("-o")
        .arg(&preprocessed_path)
        .status();

    match pp_status {
        Ok(status) if status.success() => {}
        Ok(status) => {
            eprintln!("Preprocessing failed with status: {status}");
            exit(status.code().unwrap_or(1));
        }
        Err(err) => {
            eprintln!("Failed to execute gcc preprocessor: {err}");
            exit(1);
        }
    }

    let source_code = fs::read_to_string(&preprocessed_path).unwrap_or_else(|err| {
        eprintln!("Error reading '{}': {err}", source_path.display());
        let _ = fs::remove_file(&preprocessed_path);
        exit(1);
    });
    let _ = fs::remove_file(&preprocessed_path);

    if stop_after == StopAfter::Lex {
        let lexer = forge::lexer::Lexer::new(&source_code);
        for token_res in lexer {
            match token_res {
                Ok(token) => println!("{token:?}"),
                Err(err) => {
                    eprintln!("LexError at {:?}: {}", err.span, err.message);
                    exit(1);
                }
            }
        }
        return None;
    }

    let mut parsed = match Parser::parse_program(&source_code) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("ParseError at {:?}: {}", err.span, err.message);
            exit(1);
        }
    };
    if stop_after == StopAfter::Parse {
        return None;
    }

    if let Err(err) = Resolver::resolve_program(&mut parsed) {
        eprintln!("SemanticError at {:?}: {}", err.span, err.message);
        exit(1);
    }
    let symbols = match Typechecker::check_program(&parsed) {
        Ok(syms) => syms,
        Err(err) => {
            eprintln!("TypeError at {:?}: {}", err.span, err.message);
            exit(1);
        }
    };
    if stop_after == StopAfter::Validate {
        return None;
    }

    let ir = IrLowerer::lower_program(&parsed.arena, &parsed.program);
    let x86 = Codegen::generate_x86(&ir, &symbols);
    if stop_after == StopAfter::Codegen {
        return None;
    }

    Some(Codegen::emit_assembly(&x86))
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage_and_exit();
    }

    let mut input_files: Vec<String> = Vec::new();
    let mut link_libs: Vec<String> = Vec::new();
    let mut output_file: Option<String> = None;
    let mut stop_after = StopAfter::Link;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--lex" => stop_after = StopAfter::Lex,
            "--parse" => stop_after = StopAfter::Parse,
            "--validate" => stop_after = StopAfter::Validate,
            "--codegen" => stop_after = StopAfter::Codegen,
            "-S" => stop_after = StopAfter::Asm,
            "-c" => stop_after = StopAfter::Object,
            "-o" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("Error: -o requires an argument");
                    exit(1);
                }
                output_file = Some(args[i].clone());
            }
            arg if arg.starts_with("-l") => {
                link_libs.push(arg.to_string());
            }
            arg if arg.starts_with('-') => {
                eprintln!("Error: unrecognized flag '{arg}'");
                print_usage_and_exit();
            }
            file => input_files.push(file.to_string()),
        }
        i += 1;
    }

    if input_files.is_empty() {
        eprintln!("Error: no source files provided");
        print_usage_and_exit();
    }

    let mut link_inputs: Vec<PathBuf> = Vec::new();
    let mut temp_files: Vec<PathBuf> = Vec::new();

    for input in &input_files {
        let path = Path::new(input);
        let ext = path.extension().and_then(|e| e.to_str());

        if ext == Some("c") {
            let Some(asm_text) = compile_c_to_asm(path, stop_after) else {
                continue;
            };

            if stop_after == StopAfter::Asm {
                let target_asm = output_file
                    .as_ref()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| path.with_extension("s"));
                fs::write(&target_asm, asm_text).unwrap_or_else(|err| {
                    eprintln!("Error writing '{}': {err}", target_asm.display());
                    exit(1);
                });
                continue;
            }

            let asm_path = path.with_extension("s");
            fs::write(&asm_path, asm_text).unwrap_or_else(|err| {
                eprintln!("Error writing assembly: {err}");
                exit(1);
            });

            let obj_path = if stop_after == StopAfter::Object {
                output_file
                    .as_ref()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| path.with_extension("o"))
            } else {
                path.with_extension("o")
            };

            let status = Command::new("gcc")
                .arg("-c")
                .arg(&asm_path)
                .arg("-o")
                .arg(&obj_path)
                .status();
            let _ = fs::remove_file(&asm_path);

            match status {
                Ok(s) if s.success() => {}
                Ok(s) => exit(s.code().unwrap_or(1)),
                Err(err) => {
                    eprintln!("Failed to execute gcc -c: {err}");
                    exit(1);
                }
            }

            if stop_after == StopAfter::Link {
                temp_files.push(obj_path.clone());
                link_inputs.push(obj_path);
            }
        } else {
            link_inputs.push(path.to_path_buf());
        }
    }

    if stop_after != StopAfter::Link {
        return;
    }

    let first_path = Path::new(&input_files[0]);
    let target_binary = output_file
        .map(PathBuf::from)
        .unwrap_or_else(|| first_path.with_extension(""));

    let mut cmd = Command::new("gcc");
    for obj in &link_inputs {
        cmd.arg(obj);
    }
    for lib in &link_libs {
        cmd.arg(lib);
    }
    cmd.arg("-o").arg(&target_binary);

    let gcc_status = cmd.status();
    for tmp in temp_files {
        let _ = fs::remove_file(tmp);
    }

    match gcc_status {
        Ok(status) if status.success() => {}
        Ok(status) => {
            eprintln!("GCC linking failed with status: {status}");
            exit(status.code().unwrap_or(1));
        }
        Err(err) => {
            eprintln!("Failed to execute gcc: {err}");
            exit(1);
        }
    }
}
