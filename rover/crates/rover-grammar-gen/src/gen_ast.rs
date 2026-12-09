//! Emits `syntax_kind.rs`, `nodes.rs` and `stub_kinds.rs` for `rover-syntax/src/generated/`.

use anyhow::Result;

use crate::bnf::AttrValue;
use crate::grammar::{Grammar, KindClass};
use crate::psi::{AccessorKind, accessors};
use crate::writer::CodeWriter;

/// The name of the PSI type of the PSI rule `rule`, Grammar-Kit's `psiClassPrefix` + rule name.
pub fn psi_type(grammar: &Grammar, rule: usize) -> String {
    let prefix = grammar
        .global_attr("psiClassPrefix")
        .and_then(AttrValue::as_text)
        .unwrap_or_default();
    format!("{prefix}{}", grammar.rules[rule].name)
}

/// PSI rules that become `AstNode` types, in rule order: hierarchy roots become enums over
/// their subtypes, the others become structs.
pub fn ast_types(grammar: &Grammar) -> Vec<(usize, bool)> {
    let roots = grammar.hierarchy_roots();
    (0..grammar.rules.len())
        .filter(|&rule| grammar.info[rule].defines_psi)
        .map(|rule| {
            (
                rule,
                roots.contains(&rule) || !grammar.psi_subtypes(rule).is_empty(),
            )
        })
        .collect()
}

pub fn syntax_kind(grammar: &Grammar) -> String {
    let mut out = CodeWriter::new();
    out.line("use crate::green::RawSyntaxKind;");
    out.blank();
    out.line(
        "/// The kinds of the tokens and nodes of Rust syntax trees, IntelliJ's `RsElementTypes`.",
    );
    out.line("#[allow(non_camel_case_types)]");
    out.line("#[repr(u16)]");
    out.line("#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]");
    out.line("pub enum SyntaxKind {");
    let mut class = None;
    for kind in &grammar.kinds {
        if class != Some(kind.class) {
            class = Some(kind.class);
            out.line(match kind.class {
                KindClass::Special => "// Special kinds",
                KindClass::Token => "// Tokens",
                KindClass::Composite => "// Composite element types",
            });
        }
        out.line(format!("{},", kind.name));
    }
    out.line("}");
    out.blank();
    out.line("use SyntaxKind::*;");
    out.blank();
    out.line("impl SyntaxKind {");
    out.line("/// Every kind, indexed by its raw value.");
    out.line(format!(
        "pub const ALL: [SyntaxKind; {}] = [",
        grammar.kinds.len()
    ));
    for kind in &grammar.kinds {
        out.line(format!("{},", kind.name));
    }
    out.line("];");
    out.blank();
    out.line("pub const fn to_u16(self) -> u16 {");
    out.line("self as u16");
    out.line("}");
    out.blank();
    out.line("pub const fn from_u16(raw: u16) -> Option<SyntaxKind> {");
    out.line("if (raw as usize) < SyntaxKind::ALL.len() {");
    out.line("Some(SyntaxKind::ALL[raw as usize])");
    out.line("} else {");
    out.line("None");
    out.line("}");
    out.line("}");
    out.blank();
    out.line("pub const fn raw(self) -> RawSyntaxKind {");
    out.line("RawSyntaxKind::new(self as u16)");
    out.line("}");
    out.blank();
    out.line("pub const fn from_raw(raw: RawSyntaxKind) -> Option<SyntaxKind> {");
    out.line("SyntaxKind::from_u16(raw.raw())");
    out.line("}");
    out.blank();
    write_kind_predicate(
        &mut out,
        grammar,
        "is_token",
        "Whether the kind is a leaf token.",
        |kind| kind.class == KindClass::Token,
    );
    write_kind_predicate(
        &mut out,
        grammar,
        "is_keyword",
        "Whether the kind is a (possibly contextual) keyword.",
        |kind| kind.is_keyword,
    );
    write_kind_predicate(
        &mut out,
        grammar,
        "is_trivia",
        "Whether the kind is whitespace or a comment.",
        |kind| kind.is_trivia,
    );
    out.line("/// The debug name of the kind, used in parser error messages.");
    out.line("pub const fn debug_name(self) -> &'static str {");
    out.line("match self {");
    for kind in &grammar.kinds {
        out.line(format!("{} => {:?},", kind.name, kind.debug_name));
    }
    out.line("}");
    out.line("}");
    out.line("}");
    out.blank();
    out.line("impl From<SyntaxKind> for RawSyntaxKind {");
    out.line("fn from(kind: SyntaxKind) -> RawSyntaxKind {");
    out.line("kind.raw()");
    out.line("}");
    out.line("}");
    out.finish()
}

fn write_kind_predicate(
    out: &mut CodeWriter,
    grammar: &Grammar,
    name: &str,
    doc: &str,
    predicate: impl Fn(&crate::grammar::Kind) -> bool,
) {
    let kinds: Vec<&str> = grammar
        .kinds
        .iter()
        .filter(|kind| predicate(kind))
        .map(|kind| kind.name.as_str())
        .collect();
    out.line(format!("/// {doc}"));
    out.line(format!("pub const fn {name}(self) -> bool {{"));
    if kinds.is_empty() {
        out.line("false");
    } else {
        out.line("matches!(");
        out.line("self,");
        for (index, kind) in kinds.iter().enumerate() {
            let separator = if index + 1 < kinds.len() { " |" } else { "" };
            out.line(format!("{kind}{separator}"));
        }
        out.line(")");
    }
    out.line("}");
    out.blank();
}

pub fn nodes(grammar: &Grammar) -> Result<String> {
    let mut out = CodeWriter::new();
    out.line("use crate::ast_traits::{AstChildren, AstNode, support};");
    out.line("use crate::generated::syntax_kind::SyntaxKind;");
    out.line("use crate::green::RawSyntaxKind;");
    out.line("use crate::red::{SyntaxNode, SyntaxToken};");
    out.blank();
    let types = ast_types(grammar);
    let mut markers: Vec<String> = Vec::new();
    for &(rule, _) in &types {
        for marker in grammar.implements(rule) {
            if !markers.contains(&marker) {
                markers.push(marker);
            }
        }
    }
    for marker in &markers {
        out.line(format!(
            "/// Syntax nodes implementing the PSI interface `{marker}`."
        ));
        out.line(format!("pub trait {marker}: AstNode {{}}"));
        out.blank();
    }
    for &(rule, is_enum) in &types {
        let name = psi_type(grammar, rule);
        out.line(format!("// {}", grammar.rules[rule].name));
        out.line("#[derive(Debug, Clone, PartialEq, Eq, Hash)]");
        if is_enum {
            write_enum(&mut out, grammar, rule, &name, &types);
        } else {
            write_struct(&mut out, grammar, rule, &name)?;
        }
        for marker in grammar.implements(rule) {
            out.line(format!("impl {marker} for {name} {{}}"));
        }
        out.blank();
    }
    Ok(out.finish())
}

fn write_struct(out: &mut CodeWriter, grammar: &Grammar, rule: usize, name: &str) -> Result<()> {
    let kind = grammar.info[rule].kind.as_deref().unwrap_or_default();
    out.line(format!("pub struct {name}(SyntaxNode);"));
    out.blank();
    out.line(format!("impl AstNode for {name} {{"));
    out.line("fn can_cast(kind: RawSyntaxKind) -> bool {");
    out.line(format!("kind == SyntaxKind::{kind}.raw()"));
    out.line("}");
    out.blank();
    out.line(format!("fn cast(syntax: SyntaxNode) -> Option<{name}> {{"));
    out.line(format!(
        "Self::can_cast(syntax.kind()).then(|| {name}(syntax))"
    ));
    out.line("}");
    out.blank();
    out.line("fn syntax(&self) -> &SyntaxNode {");
    out.line("&self.0");
    out.line("}");
    out.line("}");
    let accessors = accessors(grammar, rule)?;
    if accessors.is_empty() {
        out.blank();
        return Ok(());
    }
    out.blank();
    out.line(format!("impl {name} {{"));
    for (index, accessor) in accessors.iter().enumerate() {
        if index > 0 {
            out.blank();
        }
        let method = &accessor.name;
        match &accessor.kind {
            AccessorKind::Node(target) => {
                let target = psi_type(grammar, *target);
                out.line(format!("pub fn {method}(&self) -> Option<{target}> {{"));
                out.line("support::child(&self.0)");
            }
            AccessorKind::Nodes(target) => {
                let target = psi_type(grammar, *target);
                out.line(format!(
                    "pub fn {method}(&self) -> AstChildren<{target}> {{"
                ));
                out.line("support::children(&self.0)");
            }
            AccessorKind::NthNode(target, index) => {
                let target = psi_type(grammar, *target);
                out.line(format!("pub fn {method}(&self) -> Option<{target}> {{"));
                out.line(format!("support::nth_child(&self.0, {index})"));
            }
            AccessorKind::Token(kind) => {
                out.line(format!("pub fn {method}(&self) -> Option<SyntaxToken> {{"));
                out.line(format!("support::token(&self.0, SyntaxKind::{kind}.raw())"));
            }
        }
        out.line("}");
    }
    out.line("}");
    out.blank();
    Ok(())
}

fn write_enum(
    out: &mut CodeWriter,
    grammar: &Grammar,
    rule: usize,
    name: &str,
    types: &[(usize, bool)],
) {
    let variants: Vec<(String, usize, bool)> = grammar
        .psi_subtypes(rule)
        .into_iter()
        .map(|subtype| {
            let is_enum = types
                .iter()
                .any(|&(rule, is_enum)| rule == subtype && is_enum);
            (grammar.rules[subtype].name.clone(), subtype, is_enum)
        })
        .collect();
    out.line(format!("pub enum {name} {{"));
    for (variant, subtype, _) in &variants {
        out.line(format!("{variant}({}),", psi_type(grammar, *subtype)));
    }
    out.line("}");
    out.blank();
    out.line(format!("impl AstNode for {name} {{"));
    out.line("fn can_cast(kind: RawSyntaxKind) -> bool {");
    let struct_kinds: Vec<String> = variants
        .iter()
        .filter(|(_, _, is_enum)| !is_enum)
        .filter_map(|(_, subtype, _)| grammar.info[*subtype].kind.clone())
        .map(|kind| format!("SyntaxKind::{kind}"))
        .collect();
    let mut conditions = Vec::new();
    if !struct_kinds.is_empty() {
        conditions.push(format!(
            "matches!(SyntaxKind::from_raw(kind), Some({}))",
            struct_kinds.join(" | ")
        ));
    }
    for (_, subtype, is_enum) in &variants {
        if *is_enum {
            conditions.push(format!("{}::can_cast(kind)", psi_type(grammar, *subtype)));
        }
    }
    if conditions.is_empty() {
        conditions.push("false".to_owned());
    }
    out.line(conditions.join(" || "));
    out.line("}");
    out.blank();
    out.line(format!("fn cast(syntax: SyntaxNode) -> Option<{name}> {{"));
    out.line("let node = match SyntaxKind::from_raw(syntax.kind())? {");
    for (variant, subtype, is_enum) in &variants {
        let subtype_name = psi_type(grammar, *subtype);
        if *is_enum {
            out.line(format!(
                "kind if {subtype_name}::can_cast(kind.raw()) => {name}::{variant}({subtype_name}::cast(syntax)?),"
            ));
        } else if let Some(kind) = &grammar.info[*subtype].kind {
            out.line(format!(
                "SyntaxKind::{kind} => {name}::{variant}({subtype_name}(syntax)),"
            ));
        }
    }
    out.line("_ => return None,");
    out.line("};");
    out.line("Some(node)");
    out.line("}");
    out.blank();
    out.line("fn syntax(&self) -> &SyntaxNode {");
    out.line("match self {");
    for (variant, _, _) in &variants {
        out.line(format!("{name}::{variant}(node) => node.syntax(),"));
    }
    out.line("}");
    out.line("}");
    out.line("}");
    out.blank();
    for (variant, subtype, _) in &variants {
        let subtype_name = psi_type(grammar, *subtype);
        out.line(format!("impl From<{subtype_name}> for {name} {{"));
        out.line(format!("fn from(node: {subtype_name}) -> {name} {{"));
        out.line(format!("{name}::{variant}(node)"));
        out.line("}");
        out.line("}");
        out.blank();
    }
}

pub fn stub_kinds(grammar: &Grammar) -> String {
    let mut out = CodeWriter::new();
    out.line("use crate::generated::syntax_kind::SyntaxKind;");
    out.line("use crate::token_set::TokenSet;");
    out.blank();
    out.line("/// The stub metadata Grammar-Kit attaches to a stubbed element type.");
    out.line("#[derive(Debug, Clone, Copy, PartialEq, Eq)]");
    out.line("pub struct StubKindInfo {");
    out.line("pub kind: SyntaxKind,");
    out.line("/// The grammar rule defining the element type.");
    out.line("pub rule: &'static str,");
    out.line("/// The simple name of the rule's `stubClass`, if declared.");
    out.line("pub stub_class: Option<&'static str>,");
    out.line("/// Whether the element type is created by the stub element type factory.");
    out.line("pub has_stub_factory: bool,");
    out.line("}");
    out.blank();
    out.line("pub const STUB_KINDS: &[StubKindInfo] = &[");
    for stub in &grammar.stub_kinds {
        out.line("StubKindInfo {");
        out.line(format!("kind: SyntaxKind::{},", stub.kind));
        out.line(format!("rule: {:?},", grammar.rules[stub.rule].name));
        match &stub.stub_class {
            Some(class) => out.line(format!("stub_class: Some({class:?}),")),
            None => out.line("stub_class: None,"),
        }
        out.line(format!("has_stub_factory: {},", stub.has_stub_factory));
        out.line("},");
    }
    out.line("];");
    out.blank();
    out.line("/// The kinds of [`STUB_KINDS`].");
    out.line("pub const STUBBED_KINDS: TokenSet = TokenSet::new(&[");
    for stub in &grammar.stub_kinds {
        out.line(format!("SyntaxKind::{}.raw(),", stub.kind));
    }
    out.line("]);");
    out.blank();
    out.line("pub fn stub_kind_info(kind: SyntaxKind) -> Option<&'static StubKindInfo> {");
    out.line("STUB_KINDS.iter().find(|info| info.kind == kind)");
    out.line("}");
    out.finish()
}
