//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/type/RsTypeHintsPresentationFactory.kt

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, PsiNodeRepr, RsNode,
};
use rover_core::psi::ext::{
    AnyRsStructOrEnumItemElement, RsGenericDeclarationExt, RsNamedElement, RsTraitOrImpl,
};
use rover_core::types::BoundElement;
use rover_core::types::consts::const_::{Const, ConstKind, CtConstParameter};
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt;
use rover_core::types::ty::{
    FnSig, Ty, TyAdt, TyAnon, TyArray, TyKind, TyPointer, TyProjection, TyReference, TySlice,
    TyTraitObject, TyTuple, TyTypeParameter, TypeParameter,
};
use rover_core::utils::evaluation::ConstExprEvaluatorRsExprExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsConstParameter, RsTraitItem, RsTypeAlias, RsTypeParameter};
use rover_syntax::lexer::{Lexer, RsLexer};
use rover_syntax::red::SyntaxNode;

use crate::framework::{InlayHintPresentation, NavigationTarget};

const PLACEHOLDER: &str = "…";
const FOLDING_THRESHOLD: usize = 3;

/// A generic argument a hint is built for: a type or a constant.
#[derive(Debug, Clone)]
enum HintKind {
    Ty(Ty),
    Const(Const),
}

/// A type or const argument paired with the parameter it is passed for.
enum GenericArgument {
    Type(Ty, PsiNode<RsTypeParameter>),
    Const(Const, PsiNode<RsConstParameter>),
}

impl GenericArgument {
    fn start_offset(&self) -> TextSize {
        match self {
            GenericArgument::Type(_, parameter) => parameter.text_range().start(),
            GenericArgument::Const(_, parameter) => parameter.text_range().start(),
        }
    }
}

/// The type and const parameters of a trait in declaration order.
enum GenericParameter {
    Type(PsiNode<RsTypeParameter>),
    Const(PsiNode<RsConstParameter>),
}

impl GenericParameter {
    fn start_offset(&self) -> TextSize {
        match self {
            GenericParameter::Type(parameter) => parameter.text_range().start(),
            GenericParameter::Const(parameter) => parameter.text_range().start(),
        }
    }
}

fn item_type_parameters(
    db: &RoverDb,
    item: &AnyRsStructOrEnumItemElement,
) -> Vec<PsiNode<RsTypeParameter>> {
    match item {
        AnyRsStructOrEnumItemElement::StructItem(it) => it.type_parameters(db),
        AnyRsStructOrEnumItemElement::EnumItem(it) => it.type_parameters(db),
    }
}

fn item_const_parameters(
    db: &RoverDb,
    item: &AnyRsStructOrEnumItemElement,
) -> Vec<PsiNode<RsConstParameter>> {
    match item {
        AnyRsStructOrEnumItemElement::StructItem(it) => it.const_parameters(db),
        AnyRsStructOrEnumItemElement::EnumItem(it) => it.const_parameters(db),
    }
}

/// Builds the presentation of a type for inlay hints: `: Foo<i32, …>` where nested type
/// arguments beyond [`FOLDING_THRESHOLD`] start collapsed and type names navigate to their
/// declarations.
pub struct RsTypeHintsPresentationFactory<'db> {
    db: &'db RoverDb,
    show_obvious_types: bool,
}

impl<'db> RsTypeHintsPresentationFactory<'db> {
    pub fn new(db: &'db RoverDb, show_obvious_types: bool) -> RsTypeHintsPresentationFactory<'db> {
        RsTypeHintsPresentationFactory {
            db,
            show_obvious_types,
        }
    }

    pub fn type_hint(&self, type_: &Ty) -> InlayHintPresentation {
        InlayHintPresentation::seq([
            self.text(Some(": ")),
            self.hint(&HintKind::Ty(type_.clone()), 1),
        ])
    }

    fn hint(&self, kind: &HintKind, level: usize) -> InlayHintPresentation {
        if let HintKind::Ty(ty) = kind
            && let Some(alias) = ty.aliased_by()
        {
            return self.alias_type_hint(alias, level);
        }

        match kind {
            HintKind::Ty(ty) => match ty.kind() {
                TyKind::Tuple(it) => self.tuple_type_hint(it, level),
                TyKind::Adt(it) => self.adt_type_hint(it, level),
                TyKind::FunctionDef(it) => self.function_type_hint(&it.fn_sig, level),
                TyKind::FunctionPointer(it) => self.function_type_hint(&it.fn_sig, level),
                TyKind::Closure(it) => self.function_type_hint(&it.fn_sig, level),
                TyKind::Reference(it) => self.reference_type_hint(it, level),
                TyKind::Pointer(it) => self.pointer_type_hint(it, level),
                TyKind::Projection(it) => self.projection_type_hint(it, level),
                TyKind::TypeParameter(it) => self.type_parameter_type_hint(it),
                TyKind::Array(it) => self.array_type_hint(it, level),
                TyKind::Slice(it) => self.slice_type_hint(it, level),
                TyKind::TraitObject(it) => self.trait_object_type_hint(it, level),
                TyKind::Anon(it) => self.anon_type_hint(it, level),
                _ => self.text(Some(&ty.short_presentable_text(self.db))),
            },
            HintKind::Const(const_) => match const_.kind() {
                ConstKind::ConstParameter(it) => self.const_parameter_type_hint(it),
                ConstKind::Value(it) => self.text(Some(&it.to_string())),
                _ => self.text(None),
            },
        }
    }

    fn function_type_hint(&self, fn_sig: &FnSig, level: usize) -> InlayHintPresentation {
        let parameters = &fn_sig.param_types;
        let return_type = &fn_sig.ret_type;

        let start_with_placeholder = self.check_size(level, parameters.len() + 1);
        let fn_ = if parameters.is_empty() {
            self.text(Some("fn()"))
        } else {
            let kinds: Vec<_> = parameters.iter().cloned().map(HintKind::Ty).collect();
            self.collapsible(
                self.text(Some("fn(")),
                self.parameters_hint(&kinds, level + 1),
                self.text(Some(")")),
                start_with_placeholder,
            )
        };

        if !matches!(return_type.kind(), TyKind::Unit(_)) {
            let ret = self.collapsible(
                self.text(Some(" → ")),
                self.hint(&HintKind::Ty(return_type.clone()), level + 1),
                self.text(Some("")),
                start_with_placeholder,
            );
            return InlayHintPresentation::seq([fn_, ret]);
        }

        fn_
    }

    fn tuple_type_hint(&self, type_: &TyTuple, level: usize) -> InlayHintPresentation {
        self.collapsible(
            self.text(Some("(")),
            self.tuple_types_hint(&type_.types, level + 1),
            self.text(Some(")")),
            self.check_size(level, type_.types.len()),
        )
    }

    fn tuple_types_hint(&self, types: &[Ty], level: usize) -> InlayHintPresentation {
        if let [single] = types {
            InlayHintPresentation::seq([
                self.hint(&HintKind::Ty(single.clone()), level),
                self.text(Some(",")),
            ])
        } else {
            let hints = types
                .iter()
                .map(|it| self.hint(&HintKind::Ty(it.clone()), level))
                .collect();
            self.join(hints, ", ")
        }
    }

    fn adt_type_hint(&self, type_: &TyAdt, level: usize) -> InlayHintPresentation {
        let item = &type_.item;
        let name = item.name(self.db);
        let type_name_presentation = self.psi_single_reference(
            self.text(name.as_deref()),
            &AnyRsElement::from_psi_node(item.psi())
                .expect("invariant: every Rust PSI element is an AnyRsElement"),
        );
        let type_arguments = type_
            .type_arguments
            .iter()
            .cloned()
            .zip(item_type_parameters(self.db, item))
            .collect();
        let const_arguments = type_
            .const_arguments
            .iter()
            .cloned()
            .zip(item_const_parameters(self.db, item))
            .collect();
        self.with_generics_type_hint(
            type_name_presentation,
            type_arguments,
            const_arguments,
            level,
        )
    }

    fn alias_type_hint(
        &self,
        bound_element: &BoundElement<PsiNode<RsTypeAlias>>,
        level: usize,
    ) -> InlayHintPresentation {
        let alias = &bound_element.element;
        let name = alias.name(self.db);
        let type_name_presentation = self.psi_single_reference(
            self.text(name.as_deref()),
            &AnyRsElement::from(alias.clone()),
        );
        let type_arguments = alias
            .type_parameters(self.db)
            .into_iter()
            .map(|it| {
                let argument = bound_element
                    .subst
                    .get_rs_type_parameter(self.db, &it)
                    .cloned()
                    .unwrap_or_else(Ty::unknown);
                (argument, it)
            })
            .collect();
        let const_arguments = alias
            .const_parameters(self.db)
            .into_iter()
            .map(|it| {
                let argument = bound_element
                    .subst
                    .get_rs_const_parameter(self.db, &it)
                    .cloned()
                    .unwrap_or_else(Const::unknown);
                (argument, it)
            })
            .collect();
        self.with_generics_type_hint(
            type_name_presentation,
            type_arguments,
            const_arguments,
            level,
        )
    }

    fn projection_type_hint(&self, type_: &TyProjection, level: usize) -> InlayHintPresentation {
        let expanded = {
            let type_presentation = self.hint(&HintKind::Ty(type_.type_.clone()), level + 1);
            let trait_presentation = self.trait_item_type_hint(&type_.trait_, level + 1, false);
            self.join(vec![type_presentation, trait_presentation], " as ")
        };
        let collapsible = self.collapsible(
            self.text(Some("<")),
            expanded,
            self.text(Some(">")),
            self.check_size(level, 2),
        );

        let target = &type_.target.element;
        let target_name = target.name(self.db);
        let target_presentation = self.psi_single_reference(
            self.text(target_name.as_deref()),
            &AnyRsElement::from(target.clone()),
        );
        let type_name_presentation = self.join(vec![collapsible, target_presentation], "::");
        let type_arguments = type_
            .type_arguments(self.db)
            .into_iter()
            .zip(target.type_parameters(self.db))
            .collect();
        self.with_generics_type_hint(type_name_presentation, type_arguments, Vec::new(), level)
    }

    fn with_generics_type_hint(
        &self,
        type_name_presentation: InlayHintPresentation,
        type_arguments: Vec<(Ty, PsiNode<RsTypeParameter>)>,
        const_arguments: Vec<(Const, PsiNode<RsConstParameter>)>,
        level: usize,
    ) -> InlayHintPresentation {
        let mut generic_arguments: Vec<GenericArgument> = type_arguments
            .into_iter()
            .map(|(argument, parameter)| GenericArgument::Type(argument, parameter))
            .chain(
                const_arguments
                    .into_iter()
                    .map(|(argument, parameter)| GenericArgument::Const(argument, parameter)),
            )
            .collect();
        generic_arguments.sort_by_key(GenericArgument::start_offset);

        let mut user_visible_arguments = Vec::new();
        for argument in generic_arguments {
            match argument {
                GenericArgument::Type(argument, parameter) => {
                    if !self.show_obvious_types
                        && self.is_default_type_parameter(&argument, &parameter)
                    {
                        continue;
                    }
                    user_visible_arguments.push(HintKind::Ty(argument));
                }
                GenericArgument::Const(argument, parameter) => {
                    if !self.show_obvious_types
                        && self.is_default_const_parameter(&argument, &parameter)
                    {
                        continue;
                    }
                    user_visible_arguments.push(HintKind::Const(argument));
                }
            }
        }

        if !user_visible_arguments.is_empty() {
            let collapsible = self.collapsible(
                self.text(Some("<")),
                self.parameters_hint(&user_visible_arguments, level + 1),
                self.text(Some(">")),
                self.check_size(level, user_visible_arguments.len()),
            );
            return InlayHintPresentation::seq([type_name_presentation, collapsible]);
        }

        type_name_presentation
    }

    fn reference_type_hint(&self, type_: &TyReference, level: usize) -> InlayHintPresentation {
        InlayHintPresentation::seq([
            self.text(Some(if type_.mutability.is_mut() {
                "&mut "
            } else {
                "&"
            })),
            // level is not incremented intentionally
            self.hint(&HintKind::Ty(type_.referenced.clone()), level),
        ])
    }

    fn pointer_type_hint(&self, type_: &TyPointer, level: usize) -> InlayHintPresentation {
        InlayHintPresentation::seq([
            self.text(Some(if type_.mutability.is_mut() {
                "*mut "
            } else {
                "*const "
            })),
            // level is not incremented intentionally
            self.hint(&HintKind::Ty(type_.referenced.clone()), level),
        ])
    }

    fn type_parameter_type_hint(&self, type_: &TyTypeParameter) -> InlayHintPresentation {
        let name = type_.parameter.name(self.db);
        let presentation = self.text(name.as_deref());
        match &type_.parameter {
            TypeParameter::Named(parameter) => {
                self.psi_single_reference(presentation, &AnyRsElement::from(parameter.clone()))
            }
            TypeParameter::Self_ => presentation,
        }
    }

    fn const_parameter_type_hint(&self, const_: &CtConstParameter) -> InlayHintPresentation {
        let name = const_.parameter.name(self.db);
        self.psi_single_reference(
            self.text(name.as_deref()),
            &AnyRsElement::from(const_.parameter.clone()),
        )
    }

    fn array_type_hint(&self, type_: &TyArray, level: usize) -> InlayHintPresentation {
        let expanded = {
            let base_presentation = self.hint(&HintKind::Ty(type_.base.clone()), level + 1);
            let size_presentation = self.text(type_.size().map(|it| it.to_string()).as_deref());
            self.join(vec![base_presentation, size_presentation], "; ")
        };
        self.collapsible(
            self.text(Some("[")),
            expanded,
            self.text(Some("]")),
            self.check_size(level, 1),
        )
    }

    fn slice_type_hint(&self, type_: &TySlice, level: usize) -> InlayHintPresentation {
        self.collapsible(
            self.text(Some("[")),
            self.hint(&HintKind::Ty(type_.element_type.clone()), level + 1),
            self.text(Some("]")),
            self.check_size(level, 1),
        )
    }

    fn trait_object_type_hint(&self, type_: &TyTraitObject, level: usize) -> InlayHintPresentation {
        let traits = type_
            .traits
            .iter()
            .map(|it| self.trait_item_type_hint(it, level + 1, true))
            .collect();
        self.collapsible(
            self.text(Some("dyn ")),
            self.join(traits, "+"),
            self.text(Some("")),
            self.check_size(level, 1),
        )
    }

    fn anon_type_hint(&self, type_: &TyAnon, level: usize) -> InlayHintPresentation {
        let traits = type_
            .traits
            .iter()
            .map(|it| self.trait_item_type_hint(it, level + 1, true))
            .collect();
        self.collapsible(
            self.text(Some("impl ")),
            self.join(traits, "+"),
            self.text(Some("")),
            self.check_size(level, type_.traits.len()),
        )
    }

    fn parameters_hint(&self, kinds: &[HintKind], level: usize) -> InlayHintPresentation {
        let hints = kinds.iter().map(|it| self.hint(it, level)).collect();
        self.join(hints, ", ")
    }

    fn trait_item_type_hint(
        &self,
        trait_: &BoundElement<PsiNode<RsTraitItem>>,
        level: usize,
        include_assoc: bool,
    ) -> InlayHintPresentation {
        let db = self.db;
        let trait_element = &trait_.element;
        let trait_name = trait_element.name(db);
        let trait_presentation = self.psi_single_reference(
            self.text(trait_name.as_deref()),
            &AnyRsElement::from(trait_element.clone()),
        );

        let mut generic_parameters: Vec<GenericParameter> = trait_element
            .type_parameters(db)
            .into_iter()
            .map(GenericParameter::Type)
            .chain(
                trait_element
                    .const_parameters(db)
                    .into_iter()
                    .map(GenericParameter::Const),
            )
            .collect();
        generic_parameters.sort_by_key(GenericParameter::start_offset);

        let mut inner_presentations = Vec::new();
        for parameter in generic_parameters {
            let argument = match parameter {
                GenericParameter::Type(parameter) => {
                    let Some(argument) = trait_.subst.get_rs_type_parameter(db, &parameter) else {
                        continue;
                    };
                    if !self.show_obvious_types
                        && self.is_default_type_parameter(argument, &parameter)
                    {
                        continue;
                    }
                    HintKind::Ty(argument.clone())
                }
                GenericParameter::Const(parameter) => {
                    let Some(argument) = trait_.subst.get_rs_const_parameter(db, &parameter) else {
                        continue;
                    };
                    if !self.show_obvious_types
                        && self.is_default_const_parameter(argument, &parameter)
                    {
                        continue;
                    }
                    HintKind::Const(argument.clone())
                }
            };
            inner_presentations.push(self.hint(&argument, level + 1));
        }

        if include_assoc {
            for alias in trait_element.associated_types_transitively(db) {
                let Some(alias_name) = alias.name(db) else {
                    continue;
                };
                let Some(type_) = trait_.assoc.get(&alias) else {
                    continue;
                };
                if !self.show_obvious_types && self.is_default_type_alias(type_, &alias) {
                    continue;
                }

                let alias_presentation = self.psi_single_reference(
                    self.text(Some(&alias_name)),
                    &AnyRsElement::from(alias.clone()),
                );
                inner_presentations.push(InlayHintPresentation::seq([
                    alias_presentation,
                    self.text(Some("=")),
                    self.hint(&HintKind::Ty(type_.clone()), level + 1),
                ]));
            }
        }

        if inner_presentations.is_empty() {
            return trait_presentation;
        }
        let inner_count = inner_presentations.len();
        let trait_types_presentation = self.collapsible(
            self.text(Some("<")),
            self.join(inner_presentations, ", "),
            self.text(Some(">")),
            self.check_size(level, inner_count),
        );
        InlayHintPresentation::seq([trait_presentation, trait_types_presentation])
    }

    fn check_size(&self, level: usize, elements_count: usize) -> bool {
        level + elements_count > FOLDING_THRESHOLD
    }

    fn is_default_type_parameter(
        &self,
        argument: &Ty,
        parameter: &PsiNode<RsTypeParameter>,
    ) -> bool {
        let default = parameter
            .type_reference(self.db)
            .map(|it| it.norm_type(self.db));
        argument.is_equivalent_to(default.as_ref())
    }

    fn is_default_const_parameter(
        &self,
        argument: &Const,
        parameter: &PsiNode<RsConstParameter>,
    ) -> bool {
        let expected_ty = parameter
            .type_reference(self.db)
            .map_or_else(Ty::unknown, |it| it.norm_type(self.db));
        let default_value = parameter
            .expr(self.db)
            .map(|it| it.evaluate(self.db, &expected_ty, None));
        default_value.is_some_and(|it| !it.is_unknown() && argument == &it)
    }

    fn is_default_type_alias(&self, argument: &Ty, alias: &PsiNode<RsTypeAlias>) -> bool {
        let default = alias
            .type_reference(self.db)
            .map(|it| it.norm_type(self.db));
        argument.is_equivalent_to(default.as_ref())
    }

    /// `prefix`, then `expanded` shown collapsed to [`PLACEHOLDER`] when `start_with_placeholder`
    /// is set, then `suffix`.
    fn collapsible(
        &self,
        prefix: InlayHintPresentation,
        expanded: InlayHintPresentation,
        suffix: InlayHintPresentation,
        start_with_placeholder: bool,
    ) -> InlayHintPresentation {
        InlayHintPresentation::seq([
            prefix,
            InlayHintPresentation::Collapsible {
                collapsed: Box::new(self.text(Some(PLACEHOLDER))),
                expanded: Box::new(expanded),
                starts_collapsed: start_with_placeholder,
            },
            suffix,
        ])
    }

    /// `presentation` navigating to `element` on click.
    fn psi_single_reference(
        &self,
        presentation: InlayHintPresentation,
        element: &AnyRsElement,
    ) -> InlayHintPresentation {
        let psi = element.psi();
        let Some(file_id) = psi.file_id() else {
            return presentation;
        };
        let name = AnyRsNamedElement::from_psi_node(psi.clone())
            .and_then(|it| it.name(self.db))
            .unwrap_or_default();
        let focus_range = name_identifier_range(self.db, &psi, &name);
        let mut target = NavigationTarget::new(file_id, psi.text_range(), name);
        target.focus_range = focus_range;
        target.element = Some(psi.node_key());
        InlayHintPresentation::Navigable {
            target: Box::new(target),
            inner: Box::new(presentation),
        }
    }

    fn join(
        &self,
        presentations: Vec<InlayHintPresentation>,
        separator: &str,
    ) -> InlayHintPresentation {
        if separator.is_empty() {
            return InlayHintPresentation::seq(presentations);
        }
        let mut joined = Vec::with_capacity(presentations.len() * 2);
        for (index, presentation) in presentations.into_iter().enumerate() {
            if index != 0 {
                joined.push(self.text(Some(separator)));
            }
            joined.push(presentation);
        }
        InlayHintPresentation::seq(joined)
    }

    fn text(&self, text: Option<&str>) -> InlayHintPresentation {
        InlayHintPresentation::text(text.unwrap_or("?"))
    }
}

/// The range of the first `IDENTIFIER` child of `psi`, its name. The syntax tree of a stub-backed
/// element is not loaded for it when lexing the start of the element finds the name.
fn name_identifier_range(db: &RoverDb, psi: &PsiNode<RsNode>, name: &str) -> Option<TextRange> {
    let identifier = |node: SyntaxNode| {
        support::token(&node, SyntaxKind::IDENTIFIER.raw()).map(|it| it.text_range())
    };
    if let Some(node) = psi.loaded_syntax(db) {
        return identifier(node);
    }
    if let &PsiNodeRepr::Stub { file_id, ptr, .. } = psi.repr()
        && let Some(range) = lexed_name_identifier_range(db, file_id, ptr.range, name)
    {
        return Some(range);
    }
    identifier(psi.syntax(db))
}

/// Identifiers the parser turns into keywords in some positions, so that an identifier with
/// the text of the name may precede the name.
const CONTEXTUAL_KEYWORDS: &[&str] = &["auto", "async", "default", "dyn", "raw", "try", "union"];

/// The range of `name` among the tokens of the element at `range` that are not enclosed in
/// brackets (attributes, visibility restrictions), if it comes before the generics, the body or
/// the bounds of the element.
fn lexed_name_identifier_range(
    db: &RoverDb,
    file_id: FileId,
    range: TextRange,
    name: &str,
) -> Option<TextRange> {
    if name.is_empty() || CONTEXTUAL_KEYWORDS.contains(&name) {
        return None;
    }
    let text = db.file_text(file_id)?;
    let element = text.get(std::ops::Range::<usize>::from(range))?;
    let mut lexer = RsLexer::new(element);
    lexer.start_text(element);
    let mut depth = 0usize;
    while let Some(kind) = lexer.token_type() {
        match kind {
            SyntaxKind::LPAREN | SyntaxKind::LBRACK => depth += 1,
            SyntaxKind::RPAREN | SyntaxKind::RBRACK => depth = depth.checked_sub(1)?,
            _ if depth > 0 => {}
            SyntaxKind::IDENTIFIER if lexer.token_text() == name => {
                let start = range.start() + TextSize::try_from(lexer.token_start()).ok()?;
                return Some(TextRange::at(start, TextSize::of(name)));
            }
            SyntaxKind::LBRACE
            | SyntaxKind::RBRACE
            | SyntaxKind::LT
            | SyntaxKind::SEMICOLON
            | SyntaxKind::EQ
            | SyntaxKind::COLON => return None,
            _ => {}
        }
        lexer.advance();
    }
    None
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    #[test]
    fn lexed_name_identifiers_are_the_name_children() {
        let text = r#"
/// Docs mentioning Foo.
#[cfg_attr(feature = "x", derive(Foo))]
#[doc = "struct Foo"]
pub(in crate::a) struct Foo<T: Clone = Vec<u8>, const N: usize>(T);
pub(crate) enum Bar where Self: Sized { A, B }
union Baz { a: u8 }
union union { a: u8 }
pub unsafe auto trait Qux {}
trait Quux<#[may_dangle] U>: Sized { type Assoc<'a>: Clone where Self: 'a; }
type Alias</* T */ T> = Option<T>;
struct r#Raw;
struct auto;
struct /* Foo */ Unit;
"#;
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let mut lexed = 0;
        for node in root.descendants() {
            let kind = SyntaxKind::from_raw(node.kind());
            if !matches!(
                kind,
                Some(
                    SyntaxKind::STRUCT_ITEM
                        | SyntaxKind::ENUM_ITEM
                        | SyntaxKind::TRAIT_ITEM
                        | SyntaxKind::TYPE_ALIAS
                        | SyntaxKind::TYPE_PARAMETER
                        | SyntaxKind::CONST_PARAMETER
                )
            ) {
                continue;
            }
            let identifier = support::token(&node, SyntaxKind::IDENTIFIER.raw()).unwrap();
            let range =
                lexed_name_identifier_range(&db, file_id, node.text_range(), identifier.text());
            if let Some(range) = range {
                assert_eq!(range, identifier.text_range(), "{node:?}");
                lexed += 1;
            } else {
                assert!(CONTEXTUAL_KEYWORDS.contains(&identifier.text()), "{node:?}");
            }
        }
        assert_eq!(lexed, 13);
    }
}
