//! `rover-grammar-gen`: generates the Rust syntax kinds, typed AST, parser and stub-aware PSI
//! accessors from intellij-rust's Grammar-Kit grammar `RustParser.bnf`.
//!
//! ```text
//! rover-grammar-gen --bnf <path> [--out-ast <dir>] [--out-parser <file>]
//!                   [--out-psi-accessors <file>] [--check]
//! ```

mod attr_pattern;
mod bnf;
mod first;
mod gen_accessors;
mod gen_ast;
mod gen_parser;
mod grammar;
mod naming;
mod psi;
mod writer;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};

use crate::grammar::Grammar;

#[derive(Debug, Default)]
struct Args {
    bnf: Option<PathBuf>,
    out_ast: Option<PathBuf>,
    out_parser: Option<PathBuf>,
    out_psi_accessors: Option<PathBuf>,
    check: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args> {
    let mut parsed = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| {
            args.next()
                .map(PathBuf::from)
                .with_context(|| format!("{flag} requires a value"))
        };
        match arg.as_str() {
            "--bnf" => parsed.bnf = Some(value("--bnf")?),
            "--out-ast" => parsed.out_ast = Some(value("--out-ast")?),
            "--out-parser" => parsed.out_parser = Some(value("--out-parser")?),
            "--out-psi-accessors" => parsed.out_psi_accessors = Some(value("--out-psi-accessors")?),
            "--check" => parsed.check = true,
            other => bail!("unknown argument `{other}`"),
        }
    }
    Ok(parsed)
}

/// The files to generate for the requested targets.
fn outputs(grammar: &Grammar, args: &Args) -> Result<Vec<(PathBuf, String)>> {
    let mut outputs = Vec::new();
    if let Some(dir) = &args.out_ast {
        outputs.push((dir.join("syntax_kind.rs"), gen_ast::syntax_kind(grammar)));
        outputs.push((dir.join("nodes.rs"), gen_ast::nodes(grammar)?));
        outputs.push((dir.join("stub_kinds.rs"), gen_ast::stub_kinds(grammar)));
    }
    if let Some(file) = &args.out_parser {
        outputs.push((file.clone(), gen_parser::generate(grammar)?.code));
    }
    if let Some(file) = &args.out_psi_accessors {
        outputs.push((file.clone(), gen_accessors::generate(grammar)?));
    }
    Ok(outputs)
}

/// Writes the outputs, or with `check` compares them to the files on disk. Returns the paths
/// that differ from the generated content.
fn apply(outputs: &[(PathBuf, String)], check: bool) -> Result<Vec<PathBuf>> {
    let mut drifted = Vec::new();
    for (path, content) in outputs {
        let current = std::fs::read_to_string(path).ok();
        if current.as_deref() == Some(content.as_str()) {
            continue;
        }
        if check {
            drifted.push(path.clone());
            continue;
        }
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        std::fs::write(path, content)
            .with_context(|| format!("failed to write {}", path.display()))?;
        drifted.push(path.clone());
    }
    Ok(drifted)
}

fn run(args: Args) -> Result<ExitCode> {
    let Some(bnf) = &args.bnf else {
        bail!(
            "usage: rover-grammar-gen --bnf <path> [--out-ast <dir>] [--out-parser <file>] \
             [--out-psi-accessors <file>] [--check]"
        );
    };
    let grammar = grammar::load(bnf)?;
    let outputs = outputs(&grammar, &args)?;
    let changed = apply(&outputs, args.check)?;
    if args.check {
        for path in &changed {
            eprintln!("{} is out of date", display(path));
        }
        if !changed.is_empty() {
            eprintln!("rerun rover-grammar-gen without --check to update the generated files");
            return Ok(ExitCode::FAILURE);
        }
        eprintln!("{} generated files are up to date", outputs.len());
    } else {
        for path in &changed {
            eprintln!("wrote {}", display(path));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

fn main() -> ExitCode {
    let result = parse_args(std::env::args().skip(1)).and_then(run);
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
