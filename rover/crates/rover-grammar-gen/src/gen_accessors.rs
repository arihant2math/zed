//! Emits `rover-core/src/psi/generated_accessors.rs`: stub-aware child accessors on
//! `PsiNode<RsFoo>` for every stubbed PSI type.
//!
//! The accessors delegate to two `PsiNode` methods implemented in `rover-core::psi::element`:
//! `stub_child(db, ast)` and `stub_children(db, ast)`. In stub mode they iterate the children of
//! the node in `db.file_stub(file_id)` and keep those castable to the child type, never loading
//! the AST; in AST mode they apply `ast`, the generated `rover-syntax` accessor.

use std::collections::BTreeSet;

use anyhow::Result;

use crate::gen_ast::{ast_types, psi_type};
use crate::grammar::Grammar;
use crate::psi::{AccessorKind, accessors};
use crate::writer::CodeWriter;

/// Whether nodes of the PSI type of `rule` (or one of its subtypes) can be stub children.
fn has_stubs(grammar: &Grammar, rule: usize) -> bool {
    grammar
        .extends_set(rule)
        .iter()
        .any(|kind| grammar.is_stubbed_kind(kind))
}

pub fn generate(grammar: &Grammar) -> Result<String> {
    let mut body = CodeWriter::default();
    let mut imports = BTreeSet::new();
    let mut uses_support = false;
    let types = ast_types(grammar);
    for stub in &grammar.stub_kinds {
        let rule = stub.rule;
        if types
            .iter()
            .any(|&(other, is_enum)| other == rule && is_enum)
        {
            continue;
        }
        let owner = psi_type(grammar, rule);
        let mut methods = Vec::new();
        for accessor in accessors(grammar, rule)? {
            let method = &accessor.name;
            let lines = match accessor.kind {
                AccessorKind::Node(target) if has_stubs(grammar, target) => {
                    let target = psi_type(grammar, target);
                    imports.insert(target.clone());
                    vec![
                        format!(
                            "pub fn {method}(&self, db: &RoverDb) -> Option<PsiNode<{target}>> {{"
                        ),
                        format!("self.stub_child(db, {owner}::{method})"),
                        "}".to_owned(),
                    ]
                }
                AccessorKind::Nodes(target) if has_stubs(grammar, target) => {
                    let target = psi_type(grammar, target);
                    imports.insert(target.clone());
                    vec![
                        format!(
                            "pub fn {method}(&self, db: &RoverDb) -> Vec<PsiNode<{target}>> {{"
                        ),
                        format!("self.stub_children(db, {owner}::{method})"),
                        "}".to_owned(),
                    ]
                }
                AccessorKind::NthNode(target, index) if has_stubs(grammar, target) => {
                    let target = psi_type(grammar, target);
                    imports.insert(target.clone());
                    uses_support = true;
                    vec![
                        format!(
                            "pub fn {method}(&self, db: &RoverDb) -> Option<PsiNode<{target}>> {{"
                        ),
                        format!(
                            "self.stub_children(db, |node: &{owner}| support::children::<{target}>(node.syntax()))"
                        ),
                        "    .into_iter()".to_owned(),
                        if index == 0 {
                            "    .next()".to_owned()
                        } else {
                            format!("    .nth({index})")
                        },
                        "}".to_owned(),
                    ]
                }
                _ => continue,
            };
            methods.push(lines);
        }
        if methods.is_empty() {
            continue;
        }
        imports.insert(owner.clone());
        body.line(format!("impl PsiNode<{owner}> {{"));
        for (index, lines) in methods.into_iter().enumerate() {
            if index > 0 {
                body.blank();
            }
            body.lines(lines);
        }
        body.line("}");
        body.blank();
    }
    let mut out = CodeWriter::new();
    out.line("use rover_db::RoverDb;");
    if uses_support {
        out.line("use rover_syntax::ast_traits::{AstNode, support};");
    }
    out.line("use rover_syntax::generated::nodes::{");
    for import in &imports {
        out.line(format!("{import},"));
    }
    out.line("};");
    out.blank();
    out.line("use crate::psi::element::PsiNode;");
    out.blank();
    let mut code = out.finish();
    code.push('\n');
    code.push_str(&body.finish());
    Ok(code)
}
