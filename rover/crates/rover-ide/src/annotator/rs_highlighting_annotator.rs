//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsHighlightingAnnotator.kt

use rover_base::colors::RsColor;
use rover_base::user_data::Key;
use rover_core::macros::RsExpandedElementSyntaxTokenExt;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAttr, CfgUtilsRsAttrExt, PathKind, RsAbstractableExt, RsAbstractableOwner, RsConstantExt,
    RsConstantKind, RsElementPsiElementExt, RsFunctionExt, RsMacroCallExt, RsMod,
    RsNameIdentifierOwner, RsPatBindingExt, RsPathExt, RsReferenceElement, RsReferenceElementBase,
    RsStructItemExt, RsStructKind,
};
use rover_core::types::ty::TyPrimitive;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::generated::nodes::{
    RsAlias, RsBinaryOp, RsConstParameter, RsConstant, RsEnumItem, RsEnumVariant,
    RsExternCrateItem, RsFieldLookup, RsFunction, RsIndexExpr, RsLabel, RsLabelDecl, RsLifetime,
    RsLifetimeParameter, RsMacro, RsMacro2, RsMacroBinding, RsMacroCall, RsMacroReference,
    RsMethodCall, RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPatBinding, RsPatFieldFull, RsPath,
    RsSelfParameter, RsStructItem, RsStructLiteralField, RsTraitAlias, RsTraitItem, RsTypeAlias,
    RsTypeParameter, RsValueParameter,
};
use rover_syntax::lexer::TokenType;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_CONTEXTUAL_KEYWORDS, RS_LITERALS, token_set_of};

use crate::annotator::annotation_session_ex::AnnotationSessionExAnnotationHolderExt;
use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};
use crate::highlight::RsHighlighter;
use crate::todo::{IndexPatternProvider, RsTodoSearcherExt};

static IS_TODO_HIGHLIGHTING_ENABLED: Key<bool> = Key::new("IS_TODO_HIGHLIGHTING_ENABLED");

const HIGHLIGHTED_ELEMENTS: TokenSet = token_set_of(&[
    DOLLAR,
    IDENTIFIER,
    QUOTE_IDENTIFIER,
    SELF,
    FLOAT_LITERAL,
    Q,
    COLON,
    MUL,
    PLUS,
    LPAREN,
    LBRACE,
    RPAREN,
    RBRACE,
    EXCL,
])
.union(RS_CONTEXTUAL_KEYWORDS)
.union(RS_LITERALS);

/// The kinds of the elements that are `RsReferenceElement`s in IntelliJ-Rust. The elements of the
/// macro bodies (`RsMacroBodyIdent`, `RsMacroBodyQuoteIdent`) only provide `RsReferenceElementBase`.
const REFERENCE_ELEMENTS: TokenSet = token_set_of(&[
    BINARY_OP,
    EXTERN_CRATE_ITEM,
    FIELD_LOOKUP,
    INDEX_EXPR,
    LABEL,
    LIFETIME,
    METHOD_CALL,
    MOD_DECL_ITEM,
    PAT_BINDING,
    PAT_FIELD_FULL,
    PATH,
    STRUCT_LITERAL_FIELD,
    MACRO_REFERENCE,
]);

/// Semantic highlighting of leaves: references colored by what they resolve to, declarations,
/// macros, contextual keywords and literals in attributes. Leaves in macro call bodies are
/// colored by their expansions.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsHighlightingAnnotator;

impl AnnotatorBase for RsHighlightingAnnotator {
    const NAME: &'static str = "RsHighlightingAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        if holder.is_batch_mode() {
            return;
        }
        let Some(token) = element.as_token() else {
            return;
        };
        if !HIGHLIGHTED_ELEMENTS.contains(token.kind()) {
            return;
        }
        let Some(kind) = SyntaxKind::from_raw(token.kind()) else {
            return;
        };

        let Some(color) = highlight_leaf_in_macro_call_body(db, token, holder)
            .or_else(|| highlight_leaf_outside_of_macro_call_body(db, token, kind, holder))
        else {
            return;
        };

        holder
            .new_silent_annotation(HighlightSeverity::Information)
            .range(token.text_range())
            .text_attributes(color)
            .create();
    }
}

fn highlight_leaf_in_macro_call_body(
    db: &RoverDb,
    element: &SyntaxToken,
    holder: &AnnotationHolder,
) -> Option<RsColor> {
    let expansion_elements = {
        let attr_cache = holder.attr_cache(db);
        let attr_cache = attr_cache.lock();
        element.find_expansion_elements(db, &attr_cache)?
    };

    for expansion_element in expansion_elements {
        let Some(kind) = SyntaxKind::from_raw(expansion_element.kind()) else {
            continue;
        };
        let Some(color) = highlight_leaf(db, &expansion_element, kind, holder) else {
            continue;
        };
        if !should_highlight_element(db, &expansion_element, holder) {
            continue;
        }
        return Some(color);
    }
    None
}

fn highlight_leaf_outside_of_macro_call_body(
    db: &RoverDb,
    element: &SyntaxToken,
    kind: SyntaxKind,
    holder: &AnnotationHolder,
) -> Option<RsColor> {
    let color = highlight_leaf(db, element, kind, holder)?;
    should_highlight_element(db, element, holder).then_some(color)
}

fn should_highlight_element(
    db: &RoverDb,
    element: &SyntaxToken,
    holder: &AnnotationHolder,
) -> bool {
    let Some(crate_) = holder.current_crate(db) else {
        return true;
    };
    let Some(parent) = element.parent() else {
        return true;
    };
    let parent = psi(parent);
    if !holder
        .code_status_cache(db)
        .exists_after_expansion(db, &parent)
    {
        return false;
    }
    !parent.ancestors(db).any(|ancestor| {
        AnyRsAttr::from_psi_node(ancestor)
            .is_some_and(|attr| attr.is_disabled_cfg_attr_attribute(db, &crate_))
    })
}

fn highlight_leaf(
    db: &RoverDb,
    element: &SyntaxToken,
    kind: SyntaxKind,
    holder: &AnnotationHolder,
) -> Option<RsColor> {
    let parent = psi(element.parent()?);
    if !AnyRsElement::can_cast(parent.raw_kind()) {
        return None;
    }

    match kind {
        DOLLAR => Some(RsColor::Macro),
        IDENTIFIER | QUOTE_IDENTIFIER | SELF => highlight_identifier(db, element, &parent, holder),
        // Although we remap tokens from identifier to keyword, this happens in the
        // parser's pass, so we can't use HighlightingLexer to color these
        kind if RS_CONTEXTUAL_KEYWORDS.contains(kind.raw()) => Some(RsColor::Keyword),
        FLOAT_LITERAL => Some(RsColor::Number),
        Q => {
            if parent.kind() == TRY_EXPR {
                Some(RsColor::QOperator)
            } else {
                macro_group_color(&parent)
            }
        }
        COLON => (parent.kind() == MACRO_BINDING).then_some(RsColor::Macro),
        MUL | PLUS | LPAREN | LBRACE | RPAREN | RBRACE => macro_group_color(&parent),
        EXCL => {
            let highlighted = match parent.kind() {
                MACRO => true,
                MACRO_CALL => parent
                    .cast::<RsMacroCall>()
                    .is_some_and(|call| should_highlight_macro_call(db, &call, holder)),
                _ => false,
            };
            highlighted.then_some(RsColor::Macro)
        }
        kind if RS_LITERALS.contains(kind.raw()) => {
            if parent.kind() != LIT_EXPR {
                return None;
            }
            match parent.parent(db)?.kind() {
                META_ITEM | META_ITEM_ARGS => RsHighlighter::map(TokenType::Rust(kind)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn highlight_identifier(
    db: &RoverDb,
    element: &SyntaxToken,
    parent: &PsiNode<RsNode>,
    holder: &AnnotationHolder,
) -> Option<RsColor> {
    let parent_kind = parent.kind();
    if REFERENCE_ELEMENTS.contains(parent.raw_kind())
        && parent_kind != MOD_DECL_ITEM
        && (parent_kind != PAT_BINDING
            || parent
                .cast::<RsPatBinding>()
                .is_some_and(|binding| binding.is_reference_to_constant(db)))
        && RsReferenceElementBase::reference_name_element(parent, db).as_ref() == Some(element)
    {
        return highlight_reference(db, parent, holder);
    }
    match parent_kind {
        // Highlight `macro_rules`
        MACRO => {
            let identifier = parent.cast::<RsMacro>()?.syntax_node(db).identifier();
            (identifier.as_ref() == Some(element)).then_some(RsColor::Macro)
        }
        META_VAR_IDENTIFIER => Some(RsColor::Function),
        MACRO_BINDING => Some(RsColor::Macro),
        _ => {
            if name_identifier(db, parent)?.as_ref() != Some(element) {
                return None;
            }
            color_for(db, &AnyRsElement::from_psi_node(parent.clone())?)
        }
    }
}

fn highlight_reference(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    holder: &AnnotationHolder,
) -> Option<RsColor> {
    let path = element.cast::<RsPath>();
    // These should be highlighted as keywords by the lexer
    if let Some(path) = &path {
        if path.path_kind(db) != PathKind::Identifier {
            return None;
        }
        if path.is_inside_doc_link(db) {
            return None;
        }
    }
    if let Some(extern_crate) = element.cast::<RsExternCrateItem>()
        && extern_crate.syntax_node(db).self_().is_some()
    {
        return None;
    }

    let parent = element.parent(db);
    let is_primitive_type = path
        .as_ref()
        .is_some_and(|path| TyPrimitive::from_path(db, path, true, None).is_some());

    if is_primitive_type {
        return Some(RsColor::PrimitiveType);
    }
    if let Some(call) = parent.as_ref().and_then(|it| it.cast::<RsMacroCall>()) {
        return should_highlight_macro_call(db, &call, holder).then_some(RsColor::Macro);
    }
    if element.kind() == METHOD_CALL {
        return Some(RsColor::MethodCall);
    }
    if let Some(lookup) = element.cast::<RsFieldLookup>()
        && lookup
            .syntax_node(db)
            .identifier()
            .is_some_and(|identifier| identifier.text() == "await")
        && lookup.is_at_least_edition_2018(db)
    {
        return Some(RsColor::Keyword);
    }
    if let Some(path) = &path {
        if is_call(db, path) {
            let resolved = resolve_reference(db, element)?;
            return if let AnyRsElement::Function(function) = &resolved {
                Some(if function.is_assoc_fn(db) {
                    RsColor::AssocFunctionCall
                } else if function.is_method(db) {
                    RsColor::MethodCall
                } else {
                    RsColor::FunctionCall
                })
            } else {
                color_for(db, &resolved)
            };
        }
        if parent.is_some_and(|it| it.kind() == TRAIT_REF) {
            return Some(RsColor::Trait);
        }
    }
    // Highlight the element dependent on what it's referencing.
    let resolved = resolve_reference(db, element)?;
    color_for(db, &resolved)
}

fn resolve_reference(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<AnyRsElement> {
    macro_rules! resolve_as {
        ($($ty:ty),+ $(,)?) => {
            $(
                if let Some(it) = element.cast::<$ty>() {
                    return it.reference(db)?.resolve(db);
                }
            )+
        };
    }
    resolve_as!(
        RsBinaryOp,
        RsExternCrateItem,
        RsFieldLookup,
        RsIndexExpr,
        RsLabel,
        RsLifetime,
        RsMacroReference,
        RsMethodCall,
        RsModDeclItem,
        RsPatBinding,
        RsPatFieldFull,
        RsPath,
        RsStructLiteralField,
    );
    None
}

fn is_call(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    let mut expr = path.parent(db).and_then(|parent| parent.parent(db));
    while let Some(paren) = expr.as_ref().filter(|it| it.kind() == PAREN_EXPR) {
        expr = paren.parent(db);
    }
    expr.is_some_and(|it| it.kind() == CALL_EXPR)
}

fn should_highlight_macro_call(
    db: &RoverDb,
    element: &PsiNode<RsMacroCall>,
    holder: &AnnotationHolder,
) -> bool {
    if element.macro_name(db) != "todo" {
        return true;
    }
    !is_todo_highlighting_enabled(db, holder)
}

/// Whether the TODO items are highlighted by the editor: some index pattern finds `todo`. The
/// patterns are those of the registered [`IndexPatternProvider`], the default ones (`todo` and
/// `fixme`) if there is none.
fn is_todo_highlighting_enabled(db: &RoverDb, holder: &AnnotationHolder) -> bool {
    *holder
        .session()
        .user_data
        .get_or_insert_with(&IS_TODO_HIGHLIGHTING_ENABLED, || match db
            .try_service::<dyn IndexPatternProvider + Send + Sync>()
        {
            Some(provider) => provider
                .index_patterns()
                .iter()
                .any(|pattern| pattern.is_todo_pattern()),
            None => true,
        })
}

fn macro_group_color(parent: &PsiNode<RsNode>) -> Option<RsColor> {
    matches!(
        parent.kind(),
        MACRO_EXPANSION_REFERENCE_GROUP | MACRO_BINDING_GROUP
    )
    .then_some(RsColor::Macro)
}

fn psi(node: SyntaxNode) -> PsiNode<RsNode> {
    PsiNode::new(RsNode::from(node))
}

/// The name identifier of `element` if it is an `RsNameIdentifierOwner`.
fn name_identifier(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<Option<SyntaxToken>> {
    macro_rules! name_identifier_of {
        ($($ty:ty),+ $(,)?) => {
            $(
                if let Some(it) = element.cast::<$ty>() {
                    return Some(RsNameIdentifierOwner::name_identifier(&it, db));
                }
            )+
        };
    }
    name_identifier_of!(
        RsLifetime,
        RsSelfParameter,
        RsLifetimeParameter,
        RsTypeParameter,
        RsConstParameter,
        RsFunction,
        RsPatBinding,
        RsConstant,
        RsAlias,
        RsExternCrateItem,
        RsModItem,
        RsModDeclItem,
        RsStructItem,
        RsEnumItem,
        RsEnumVariant,
        RsNamedFieldDecl,
        RsTraitItem,
        RsTraitAlias,
        RsTypeAlias,
        RsLabelDecl,
        RsMacro,
        RsMacroBinding,
        RsMacro2,
    );
    None
}

// If possible, this should use only stubs because this will be called
// on elements in other files when highlighting references.
fn color_for(db: &RoverDb, element: &AnyRsElement) -> Option<RsColor> {
    let color = match element {
        AnyRsElement::Macro(_) => RsColor::Macro,
        AnyRsElement::SelfParameter(_) => RsColor::SelfParameter,
        AnyRsElement::EnumItem(_) => RsColor::Enum,
        AnyRsElement::EnumVariant(_) => RsColor::EnumVariant,
        AnyRsElement::ExternCrateItem(_) => RsColor::Crate,
        AnyRsElement::Constant(constant) => match constant.constant_kind(db) {
            RsConstantKind::Static => RsColor::Static,
            RsConstantKind::MutStatic => RsColor::MutStatic,
            RsConstantKind::Const => RsColor::Constant,
        },
        AnyRsElement::NamedFieldDecl(_) => RsColor::Field,
        AnyRsElement::Function(function) => match function.owner(db) {
            RsAbstractableOwner::Foreign | RsAbstractableOwner::Free => RsColor::Function,
            RsAbstractableOwner::Trait(_) | RsAbstractableOwner::Impl { .. } => {
                if function.is_assoc_fn(db) {
                    RsColor::AssocFunction
                } else {
                    RsColor::Method
                }
            }
        },
        AnyRsElement::ModDeclItem(_) => RsColor::Module,
        AnyRsElement::File(file) => mod_color(RsMod::is_crate_root(file, db)),
        AnyRsElement::ModItem(mod_item) => mod_color(RsMod::is_crate_root(mod_item, db)),
        AnyRsElement::PatBinding(binding) => {
            if binding
                .ancestor_strict::<PsiNode<RsValueParameter>>(db)
                .is_some()
            {
                RsColor::Parameter
            } else {
                RsColor::Variable
            }
        }
        AnyRsElement::StructItem(item) => match item.struct_kind(db) {
            RsStructKind::Struct => RsColor::Struct,
            RsStructKind::Union => RsColor::Union,
        },
        AnyRsElement::TraitItem(_) => RsColor::Trait,
        AnyRsElement::TypeAlias(_) => RsColor::TypeAlias,
        AnyRsElement::TypeParameter(_) => RsColor::TypeParameter,
        AnyRsElement::ConstParameter(_) => RsColor::ConstParameter,
        _ => return None,
    };
    Some(color)
}

fn mod_color(is_crate_root: bool) -> RsColor {
    if is_crate_root {
        RsColor::Crate
    } else {
        RsColor::Module
    }
}
