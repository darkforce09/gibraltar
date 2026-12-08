//! Repository maintenance runner (`cargo xtask`). Exit codes: 0 every check held,
//! 1 a check failed, 2 invalid arguments or runtime error.

#![forbid(unsafe_code)]

mod code_map;
mod commands;
mod laws;

use std::path::Path;
use std::process::ExitCode;

use commands::{commit_scope, git_hook, process, repo_paths};

const USAGE: &str = "usage: cargo xtask <command>

commands:
  check commit-scope             verify staged diff stays within single-iteration size ceiling
  check fmt                      cargo fmt --all -- --check
  check clippy                   cargo clippy --locked --all-targets --workspace -- -D warnings
  check test                     cargo test --locked --workspace
  check laws [--only <law>...]   static repository laws (all, or named ones)
  check code-map                 verify /documentation/architecture/code_map.md is up to date
  check all                      fmt, clippy, test, laws, code-map; stops at first failure
  code-map                       regenerate /documentation/architecture/code_map.md
  install-hooks                  install git pre-commit hook (commit-scope + fmt + laws + code-map)
  help                           print this message";

const FMT: &[&str] = &["fmt", "--all", "--", "--check"];
const CLIPPY: &[&str] = &[
    "clippy",
    "--locked",
    "--all-targets",
    "--workspace",
    "--",
    "-D",
    "warnings",
];
const TEST: &[&str] = &["test", "--locked", "--workspace"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<u8, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["help" | "-h" | "--help"] => {
            println!("{USAGE}");
            Ok(0)
        }
        ["install-hooks"] => git_hook::install(&repo_paths::root()?),
        ["code-map"] => code_map::write_code_map(&repo_paths::root()?),
        ["check", target, rest @ ..] => check(&repo_paths::root()?, target, rest),
        _ => Err(format!(
            "unrecognised arguments `{}`\n\n{USAGE}",
            words.join(" ")
        )),
    }
}

fn check(root: &Path, target: &str, rest: &[&str]) -> Result<u8, String> {
    if target != "laws" && !rest.is_empty() {
        return Err(format!("`check {target}` takes no arguments\n\n{USAGE}"));
    }
    match target {
        "commit-scope" => commit_scope::check(root),
        "fmt" => process::run(root, "cargo", FMT),
        "clippy" => process::run(root, "cargo", CLIPPY),
        "test" => process::run(root, "cargo", TEST),
        "laws" => check_laws(root, &parse_only(rest)?),
        "code-map" => code_map::check_code_map(root),
        "all" => {
            for (label, args) in [("fmt", FMT), ("clippy", CLIPPY), ("test", TEST)] {
                println!("==> check {label}");
                let code = process::run(root, "cargo", args)?;
                if code != 0 {
                    return Ok(code);
                }
            }
            println!("==> check laws");
            let code = check_laws(root, &[])?;
            if code != 0 {
                return Ok(code);
            }
            println!("==> check code-map");
            code_map::check_code_map(root)
        }
        other => Err(format!("unknown check `{other}`\n\n{USAGE}")),
    }
}

fn parse_only(rest: &[&str]) -> Result<Vec<String>, String> {
    let mut only = Vec::new();
    let mut in_only = false;
    for word in rest {
        if *word == "--only" {
            in_only = true;
        } else if in_only && !word.starts_with('-') {
            only.push((*word).to_owned());
        } else {
            return Err(format!("unexpected argument `{word}` for `check laws`"));
        }
    }
    if in_only && only.is_empty() {
        return Err("`--only` needs at least one law name".to_owned());
    }
    Ok(only)
}

fn check_laws(root: &Path, only: &[String]) -> Result<u8, String> {
    let (names, findings) = laws::run(root, only)?;
    let mut failed = 0usize;
    for name in &names {
        let own: Vec<_> = findings.iter().filter(|f| f.law == *name).collect();
        if own.is_empty() {
            println!("[held]   {name}");
            continue;
        }
        failed += 1;
        println!("[failed] {name}: {} finding(s)", own.len());
        for finding in own {
            println!("  {}", finding.render());
        }
    }
    println!("laws: {} held, {failed} failed", names.len() - failed);
    Ok(u8::from(failed > 0))
}
