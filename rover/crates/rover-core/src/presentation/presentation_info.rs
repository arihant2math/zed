//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/PresentationInfo.kt

use rover_base::openapiext::utils::UtilsStringExt;
use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsForExpr, RsLabelDecl, RsLetDecl, RsLetExpr, RsLoopExpr, RsMatchArm, RsPat, RsPatBinding,
    RsValueParameter, RsWhileExpr,
};
use rover_syntax::generated::syntax_kind::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

use crate::psi::element::{AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement};
use crate::psi::ext::{RsMod, RsNameIdentifierOwner, RsNamedElement};
use crate::psi::rs_file::RsFileBase;

/// The pieces of an element declaration used to render it in quick documentation and in
/// member choosers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PresentationInfo {
    pub type_: Option<String>,
    pub name: String,
    declaration: DeclarationInfo,
    location: String,
    short_signature_text: String,
    pub signature_text: String,
}

impl PresentationInfo {
    pub fn new(
        db: &RoverDb,
        element: &AnyRsNamedElement,
        type_: Option<String>,
        name: String,
        declaration: DeclarationInfo,
    ) -> PresentationInfo {
        let location = element
            .containing_file(db)
            .and_then(|file| match file {
                RsFileBase::File(file) => file.name(db),
                RsFileBase::CodeFragment(_) => None,
            })
            .map(|name| format!(" [{name}]"))
            .unwrap_or_default();
        let short_signature_text = format!("<b>{name}</b>{}", declaration.suffix.escaped());
        let signature_text = format!("{}{short_signature_text}", declaration.prefix);
        PresentationInfo {
            type_,
            name,
            declaration,
            location,
            short_signature_text,
            signature_text,
        }
    }

    pub fn project_structure_item_text(&self) -> String {
        format!("{}{}", self.name, self.declaration.suffix)
    }

    pub fn quick_documentation_text(&self) -> String {
        let type_prefix = match &self.type_ {
            Some(type_) if self.declaration.is_ambiguous => format!("<i>{type_}:</i> "),
            _ => String::new(),
        };
        format!(
            "{type_prefix}{}{}{}",
            self.signature_text,
            self.value_text().escaped(),
            self.location
        )
    }

    fn value_text(&self) -> String {
        if self.declaration.value.is_empty() {
            String::new()
        } else {
            format!(" {}", self.declaration.value)
        }
    }
}

pub trait PresentationInfoExt {
    fn presentation_info(&self, db: &RoverDb) -> Option<PresentationInfo>;
}

impl<T: RsNamedElement + ?Sized> PresentationInfoExt for T {
    fn presentation_info(&self, db: &RoverDb) -> Option<PresentationInfo> {
        let element_name = self.name(db)?;
        let element = AnyRsNamedElement::from_psi_node(self.psi())?;
        let (type_, declaration) = match &element {
            AnyRsNamedElement::Function(it) => {
                let it = it.syntax_node(db);
                (
                    "function",
                    declaration(
                        &it,
                        token(it.identifier()),
                        false,
                        &[
                            node(it.where_clause()),
                            node(it.ret_type()),
                            node(it.value_parameter_list()),
                        ],
                        None,
                    ),
                )
            }
            AnyRsNamedElement::StructItem(it) => {
                let it = it.syntax_node(db);
                let stop_at = if it.block_fields().is_some() {
                    vec![node(it.where_clause())]
                } else {
                    vec![node(it.where_clause()), node(it.tuple_fields())]
                };
                (
                    "struct",
                    declaration(&it, token(it.identifier()), false, &stop_at, None),
                )
            }
            AnyRsNamedElement::NamedFieldDecl(it) => {
                let it = it.syntax_node(db);
                (
                    "field",
                    declaration(
                        &it,
                        token(it.identifier()),
                        false,
                        &[node(it.type_reference())],
                        None,
                    ),
                )
            }
            AnyRsNamedElement::EnumItem(it) => {
                let it = it.syntax_node(db);
                (
                    "enum",
                    declaration(
                        &it,
                        token(it.identifier()),
                        false,
                        &[node(it.where_clause())],
                        None,
                    ),
                )
            }
            AnyRsNamedElement::EnumVariant(it) => {
                let it = it.syntax_node(db);
                (
                    "enum variant",
                    declaration(
                        &it,
                        token(it.identifier()),
                        false,
                        &[node(it.tuple_fields())],
                        None,
                    ),
                )
            }
            AnyRsNamedElement::TraitItem(it) => {
                let it = it.syntax_node(db);
                (
                    "trait",
                    declaration(
                        &it,
                        token(it.identifier()),
                        false,
                        &[node(it.where_clause())],
                        None,
                    ),
                )
            }
            AnyRsNamedElement::TypeAlias(it) => {
                let it = it.syntax_node(db);
                (
                    "type alias",
                    declaration(
                        &it,
                        token(it.identifier()),
                        false,
                        &[
                            node(it.type_reference()),
                            node(it.type_param_bounds()),
                            node(it.where_clause_list().next()),
                            node(it.type_parameter_list()),
                        ],
                        token(it.eq()),
                    ),
                )
            }
            AnyRsNamedElement::Constant(it) => {
                let it = it.syntax_node(db);
                (
                    "constant",
                    declaration(
                        &it,
                        token(it.identifier()),
                        false,
                        &[node(it.expr()), node(it.type_reference())],
                        token(it.eq()),
                    ),
                )
            }
            AnyRsNamedElement::SelfParameter(it) => {
                let it = it.syntax_node(db);
                (
                    "parameter",
                    declaration(
                        &it,
                        token(it.self_()),
                        false,
                        &[node(it.type_reference())],
                        None,
                    ),
                )
            }
            AnyRsNamedElement::TypeParameter(it) => {
                let it = it.syntax_node(db);
                (
                    "type parameter",
                    declaration(&it, token(it.identifier()), true, &[], None),
                )
            }
            AnyRsNamedElement::LifetimeParameter(it) => {
                let it = it.syntax_node(db);
                (
                    "lifetime",
                    declaration(&it, token(it.quote_identifier()), true, &[], None),
                )
            }
            AnyRsNamedElement::ModItem(it) => {
                let it = it.syntax_node(db);
                (
                    "module",
                    declaration(&it, token(it.identifier()), false, &[], None),
                )
            }
            AnyRsNamedElement::Macro(it) => {
                let it = it.syntax_node(db);
                (
                    "macro",
                    declaration(&it, token(it.identifier()), false, &[], None),
                )
            }
            AnyRsNamedElement::LabelDecl(it) => {
                let it = it.syntax_node(db);
                ("label", label_declaration(&it))
            }
            AnyRsNamedElement::PatBinding(it) => {
                let it = it.syntax_node(db);
                binding_declaration(&it)
            }
            AnyRsNamedElement::File(_) => {
                let module = AnyRsMod::from_psi_node(self.psi())?;
                if module.is_crate_root(db) {
                    return Some(PresentationInfo::new(
                        db,
                        &element,
                        Some("crate".to_owned()),
                        "crate".to_owned(),
                        DeclarationInfo::default(),
                    ));
                }
                let (type_, name, declaration) = match module.mod_name(db) {
                    Some(mod_name) => (
                        "module ",
                        mod_name.to_string(),
                        DeclarationInfo {
                            prefix: "mod ".to_owned(),
                            ..DeclarationInfo::default()
                        },
                    ),
                    None => ("file", element_name.to_string(), DeclarationInfo::default()),
                };
                return Some(PresentationInfo::new(
                    db,
                    &element,
                    Some(type_.to_owned()),
                    name,
                    declaration,
                ));
            }
            _ => {
                let (class_name, name_identifier) = unlisted_element(db, &element);
                let declaration = element.psi().try_syntax(db).and_then(|decl| {
                    create_declaration_info(
                        &decl,
                        name_identifier.map(SyntaxElement::from).as_ref(),
                        true,
                        &[],
                        None,
                    )
                });
                (class_name, declaration)
            }
        };
        Some(PresentationInfo::new(
            db,
            &element,
            Some(type_.to_owned()),
            element_name.to_string(),
            declaration?,
        ))
    }
}

fn node(node: Option<impl AstNode>) -> Option<SyntaxElement> {
    node.map(|node| SyntaxElement::from(node.syntax().clone()))
}

fn token(token: Option<SyntaxToken>) -> Option<SyntaxElement> {
    token.map(SyntaxElement::from)
}

fn declaration(
    decl: &impl AstNode,
    name: Option<SyntaxElement>,
    is_ambiguous: bool,
    stop_at: &[Option<SyntaxElement>],
    value_separator: Option<SyntaxElement>,
) -> Option<DeclarationInfo> {
    create_declaration_info(
        decl.syntax(),
        name.as_ref(),
        is_ambiguous,
        stop_at,
        value_separator.as_ref(),
    )
}

/// The Kotlin class name and the name identifier of named elements that have no dedicated
/// presentation.
fn unlisted_element(
    db: &RoverDb,
    element: &AnyRsNamedElement,
) -> (&'static str, Option<SyntaxToken>) {
    match element {
        AnyRsNamedElement::Lifetime(it) => ("RsLifetimeImpl", it.name_identifier(db)),
        AnyRsNamedElement::ConstParameter(it) => ("RsConstParameterImpl", it.name_identifier(db)),
        AnyRsNamedElement::Alias(it) => ("RsAliasImpl", it.name_identifier(db)),
        AnyRsNamedElement::ExternCrateItem(it) => ("RsExternCrateItemImpl", it.name_identifier(db)),
        AnyRsNamedElement::ModDeclItem(it) => ("RsModDeclItemImpl", it.name_identifier(db)),
        AnyRsNamedElement::TraitAlias(it) => ("RsTraitAliasImpl", it.name_identifier(db)),
        AnyRsNamedElement::MacroBinding(it) => ("RsMacroBindingImpl", it.name_identifier(db)),
        AnyRsNamedElement::Macro2(it) => ("RsMacro2Impl", it.name_identifier(db)),
        AnyRsNamedElement::TypeReferenceCodeFragmentElement(_) => {
            ("RsTypeReferenceCodeFragment", None)
        }
        _ => ("RsNamedElement", None),
    }
}

fn label_declaration(label: &RsLabelDecl) -> Option<DeclarationInfo> {
    let Some(parent) = label.syntax().parent() else {
        return declaration(label, token(label.quote_identifier()), true, &[], None);
    };
    if let Some(parent) = RsLoopExpr::cast(parent.clone()) {
        let name = token(parent.label_decl().and_then(|it| it.quote_identifier()));
        declaration(&parent, name, false, &[token(parent.loop_())], None)
    } else if let Some(parent) = RsForExpr::cast(parent.clone()) {
        let name = token(parent.label_decl().and_then(|it| it.quote_identifier()));
        let stop_at = [
            node(parent.expr()),
            token(parent.in_()),
            token(parent.for_()),
        ];
        declaration(&parent, name, false, &stop_at, None)
    } else if let Some(parent) = RsWhileExpr::cast(parent) {
        let name = token(parent.label_decl().and_then(|it| it.quote_identifier()));
        let stop_at = [node(parent.condition()), token(parent.while_())];
        declaration(&parent, name, false, &stop_at, None)
    } else {
        declaration(label, token(label.quote_identifier()), true, &[], None)
    }
}

fn binding_declaration(binding: &RsPatBinding) -> (&'static str, Option<DeclarationInfo>) {
    let name = || token(binding.identifier());
    let pat_owner = top_level_pattern(binding.syntax()).and_then(|pat| pat.parent());
    let Some(pat_owner) = pat_owner else {
        return ("binding", declaration(binding, name(), true, &[], None));
    };
    let match_arm =
        |owner: &RsMatchArm| declaration(owner, name(), true, &[node(owner.pat())], None);
    let condition = |owner: &SyntaxNode| {
        let last_child = owner.last_child_or_token();
        create_declaration_info(owner, name().as_ref(), true, &[last_child], None)
    };
    match SyntaxKind::from_raw(pat_owner.kind()) {
        Some(SyntaxKind::LET_DECL) => {
            let owner = RsLetDecl::cast(pat_owner);
            let info = owner.and_then(|owner| {
                declaration(&owner, name(), false, &[node(owner.type_reference())], None)
            });
            ("variable", info)
        }
        Some(SyntaxKind::LET_EXPR) => {
            let enclosing = pat_owner.ancestors().skip(1).find(|it| {
                matches!(
                    SyntaxKind::from_raw(it.kind()),
                    Some(SyntaxKind::MATCH_ARM | SyntaxKind::CONDITION)
                )
            });
            match enclosing.map(|it| SyntaxKind::from_raw(it.kind())) {
                Some(Some(SyntaxKind::MATCH_ARM)) => {
                    let owner = RsLetExpr::cast(pat_owner);
                    let info = owner.and_then(|owner| {
                        declaration(&owner, name(), true, &[node(owner.pat())], None)
                    });
                    ("match arm binding", info)
                }
                Some(Some(SyntaxKind::CONDITION)) => ("condition binding", condition(&pat_owner)),
                _ => ("binding", declaration(binding, name(), true, &[], None)),
            }
        }
        Some(SyntaxKind::VALUE_PARAMETER) => {
            let owner = RsValueParameter::cast(pat_owner);
            let info = owner.and_then(|owner| {
                declaration(&owner, name(), true, &[node(owner.type_reference())], None)
            });
            ("value parameter", info)
        }
        Some(SyntaxKind::MATCH_ARM) => {
            let info = RsMatchArm::cast(pat_owner).and_then(|owner| match_arm(&owner));
            ("match arm binding", info)
        }
        Some(SyntaxKind::CONDITION) => ("condition binding", condition(&pat_owner)),
        _ => ("binding", declaration(binding, name(), true, &[], None)),
    }
}

/// The outermost pattern a binding is part of.
fn top_level_pattern(binding: &SyntaxNode) -> Option<SyntaxNode> {
    let is_pat = |node: &SyntaxNode| {
        RsPat::can_cast(node.kind())
            || SyntaxKind::from_raw(node.kind()) == Some(SyntaxKind::PAT_FIELD)
    };
    binding
        .ancestors()
        .skip_while(is_pat)
        .filter(|node| RsPat::can_cast(node.kind()))
        .last()
}

/// A declaration split around its name, e.g. for `pub const Foo: u32 = 100;` the prefix is
/// `pub const `, the suffix is `: u32` and the value is `= 100`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct DeclarationInfo {
    pub prefix: String,
    pub suffix: String,
    pub value: String,
    pub is_ambiguous: bool,
}

fn create_declaration_info(
    decl: &SyntaxNode,
    name: Option<&SyntaxElement>,
    is_ambiguous: bool,
    stop_at: &[Option<SyntaxElement>],
    value_separator: Option<&SyntaxElement>,
) -> Option<DeclarationInfo> {
    let name = name?;

    let signature_start = decl.children_with_tokens().find(|child| {
        !SyntaxKind::from_raw(child.kind())
            .is_some_and(|kind| kind.is_trivia() || kind == SyntaxKind::OUTER_ATTR)
    })?;
    let signature_start = start_offset_in_parent(&signature_start);

    let name_start = offset_in(name, decl);
    let name_end = name_start + name.text_range().len();

    let end = stop_at
        .iter()
        .flatten()
        .next()
        .map(|it| start_offset_in_parent(it) + it.text_range().len())
        .unwrap_or(name_end);

    let value_start = value_separator.map_or(end, |it| offset_in(it, decl));

    let text = decl.text();
    if !(signature_start <= name_start
        && name_end <= value_start
        && value_start <= end
        && usize::from(end) <= text.len())
    {
        tracing::error!("Can't generate signature for `{text}`");
        return None;
    }

    let slice = |from: TextSize, to: TextSize| text.get(usize::from(from)..usize::from(to));
    let prefix = slice(signature_start, name_start)?.escaped();
    let value = slice(value_start, end)?;
    let suffix = normalize_suffix(slice(name_end, end - TextSize::of(value))?);

    Some(DeclarationInfo {
        prefix,
        suffix,
        value: value.to_owned(),
        is_ambiguous,
    })
}

/// Collapses whitespace runs and removes the spaces inside parentheses and before commas.
fn normalize_suffix(text: &str) -> String {
    let mut collapsed = String::with_capacity(text.len());
    let mut in_whitespace = false;
    for c in text.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r') {
            if !in_whitespace {
                collapsed.push(' ');
            }
            in_whitespace = true;
        } else {
            collapsed.push(c);
            in_whitespace = false;
        }
    }
    collapsed
        .replace("( ", "(")
        .replace(" )", ")")
        .replace(" ,", ",")
        .trim_end()
        .to_owned()
}

fn start_offset_in_parent(element: &SyntaxElement) -> TextSize {
    match element.parent() {
        Some(parent) => element.text_range().start() - parent.text_range().start(),
        None => TextSize::ZERO,
    }
}

fn offset_in(element: &SyntaxElement, owner: &SyntaxNode) -> TextSize {
    let mut offset = TextSize::ZERO;
    let mut current = element.clone();
    while current.as_node() != Some(owner) {
        offset += start_offset_in_parent(&current);
        match current.parent() {
            Some(parent) => current = parent.into(),
            None => break,
        }
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::normalize_suffix;

    #[test]
    fn normalizes_suffix_whitespace() {
        assert_eq!(
            normalize_suffix("( a: u32 ,\n   b: u8 )  "),
            "(a: u32, b: u8)"
        );
        assert_eq!(normalize_suffix(""), "");
    }
}
