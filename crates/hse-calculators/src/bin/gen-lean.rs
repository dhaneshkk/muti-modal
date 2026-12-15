//! `gen-lean [--check] <path>` — write (or verify) the Lean proof file.
use std::{env, fs, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let paths: Vec<&String> = args.iter().filter(|a| *a != "--check").collect();
    let [path] = paths.as_slice() else {
        eprintln!("usage: gen-lean [--check] proofs/HseTables.lean");
        return ExitCode::from(2);
    };
    let src = hse_calculators::lean::build_lean_source();
    if check {
        return if fs::read_to_string(path).is_ok_and(|s| s == src) {
            println!("{path} matches the Rust tables.");
            ExitCode::SUCCESS
        } else {
            eprintln!("{path} is out of date with the Rust tables; run: cargo run --bin gen-lean -- {path}");
            ExitCode::FAILURE
        };
    }
    if let Err(e) = fs::write(path, src) {
        eprintln!("cannot write {path}: {e}");
        return ExitCode::FAILURE;
    }
    println!("wrote {path}");
    ExitCode::SUCCESS
}
