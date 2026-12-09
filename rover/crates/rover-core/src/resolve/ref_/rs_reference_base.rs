//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsReferenceBase.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{
    self, IDENTIFIER, META_VAR_IDENTIFIER, QUOTE_IDENTIFIER,
};
use rover_syntax::generated::nodes::{
    RsBinaryOp, RsExternCrateItem, RsFieldLookup, RsIndexExpr, RsLabel, RsLifetime,
    RsMacroBodyIdent, RsMacroBodyQuoteIdent, RsMacroReference, RsMethodCall, RsModDeclItem,
    RsPatBinding, RsPatFieldFull, RsPath, RsStructLiteralField,
};
use rover_syntax::literal::escape_identifier_if_needed;
use rover_syntax::names_validator::is_valid_rust_variable_identifier;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, PsiNode, RsNode};
use crate::psi::ext::{RsReferenceElement, RsReferenceElementBase};
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::resolve::ref_::rs_reference::RsReference;

/// The state and behaviour shared by all [`RsReference`]s: a reference of an element `T`
/// (an `RsReferenceElementBase`) named by its `referenceNameElement`.
///
/// References compare and hash by their element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsReferenceBase<T: AstNode> {
    pub element: PsiNode<T>,
}

impl<T: AstNode> RsReferenceBase<T> {
    pub fn new(element: PsiNode<T>) -> RsReferenceBase<T> {
        RsReferenceBase { element }
    }

    pub fn element(&self) -> &PsiNode<T> {
        &self.element
    }
}

impl<T: AstNode> RsReferenceBase<T>
where
    PsiNode<T>: RsReferenceElementBase,
{
    /// The child of the element the reference range covers: its `referenceNameElement`.
    pub fn reference_anchor(&self, db: &RoverDb) -> Option<SyntaxElement> {
        self.element
            .reference_name_element(db)
            .map(SyntaxElement::from)
    }

    /// The range of [`RsReferenceBase::reference_anchor`] in the element, or an empty range if
    /// there is no anchor.
    pub fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.calculate_default_range_in_element(db)
    }

    pub fn calculate_default_range_in_element(&self, db: &RoverDb) -> TextRange {
        let Some(anchor) = self.reference_anchor(db) else {
            return TextRange::EMPTY_RANGE;
        };
        debug_assert!(
            anchor
                .parent()
                .is_some_and(|parent| parent.node_key() == self.element.node_key()),
            "the reference anchor must be a child of the reference element"
        );
        anchor
            .text_range()
            .relative_to(self.element.text_range())
            .unwrap_or(TextRange::EMPTY_RANGE)
    }

    /// The default [`RsReference::is_reference_to`]: whether `reference` resolves to `element`.
    pub fn is_reference_to(
        &self,
        db: &RoverDb,
        reference: &(impl RsReference + ?Sized),
        element: &AnyRsElement,
    ) -> bool {
        reference.multi_resolve(db).contains(element)
    }

    /// The default [`RsReference::handle_element_rename`]: renames the `referenceNameElement`.
    pub fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        if let Some(reference_name_element) = self.reference_anchor(db) {
            RsReferenceBase::do_rename(db, editor, &reference_name_element, new_name);
        }
    }
}

impl RsReferenceBase<RsNode> {
    /// Replaces the identifier, quote identifier or meta variable identifier `identifier` with
    /// one named `new_name`. Invalid identifiers (e.g. file names on file rename) are ignored.
    pub fn do_rename(
        _db: &RoverDb,
        editor: &mut SyntaxEditor,
        identifier: &SyntaxElement,
        new_name: &str,
    ) {
        let factory = RsPsiFactory::new();
        let new_id: SyntaxElement = match identifier.kind() {
            kind if kind == IDENTIFIER.raw() => {
                // Renaming files is tricky: we don't want to change `RenamePsiFileProcessor`,
                // so we must be ready for invalid names here
                let name = new_name.replace(".rs", "");
                let name = escape_identifier_if_needed(&name);
                if !is_valid_rust_variable_identifier(&name) {
                    return;
                }
                factory.create_identifier(&name).into()
            }
            kind if kind == QUOTE_IDENTIFIER.raw() => {
                factory.create_quote_identifier(new_name).into()
            }
            kind if kind == META_VAR_IDENTIFIER.raw() => factory
                .create_metavar_identifier(new_name)
                .syntax()
                .clone()
                .into(),
            kind => {
                tracing::error!(
                    "Unsupported identifier type for `{new_name}` ({:?})",
                    SyntaxKind::from_raw(kind)
                );
                return;
            }
        };
        editor.replace(identifier.clone(), new_id);
    }
}

macro_rules! dispatch_reference_element {
    ($node:expr, |$it:ident| $body:expr) => {{
        dispatch_reference_element!(@try $node, $it, $body;
            RsBinaryOp, RsExternCrateItem, RsFieldLookup, RsIndexExpr, RsLabel, RsLifetime,
            RsMacroBodyIdent, RsMacroBodyQuoteIdent, RsMacroReference, RsMethodCall,
            RsModDeclItem, RsPatBinding, RsPatFieldFull, RsPath, RsStructLiteralField);
        None
    }};
    (@try $node:expr, $it:ident, $body:expr; $($ty:ident),+) => {
        $(
            if let Some($it) = $node.cast::<$ty>() {
                return $body;
            }
        )+
    };
}

/// The reference element of any kind, for references that work on arbitrary elements.
impl RsReferenceElementBase for PsiNode<RsNode> {
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        dispatch_reference_element!(self, |it| it.reference_name_element(db))
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_reference_element!(self, |it| it.reference_name(db))
    }
}

impl PsiNode<RsNode> {
    /// Whether the element is a reference element of any kind, `RsReferenceElementBase`.
    pub fn is_reference_element(&self) -> bool {
        matches!(
            self.kind(),
            SyntaxKind::BINARY_OP
                | SyntaxKind::EXTERN_CRATE_ITEM
                | SyntaxKind::FIELD_LOOKUP
                | SyntaxKind::INDEX_EXPR
                | SyntaxKind::LABEL
                | SyntaxKind::LIFETIME
                | SyntaxKind::MACRO_BODY_IDENT
                | SyntaxKind::MACRO_BODY_QUOTE_IDENT
                | SyntaxKind::MACRO_REFERENCE
                | SyntaxKind::METHOD_CALL
                | SyntaxKind::MOD_DECL_ITEM
                | SyntaxKind::PAT_BINDING
                | SyntaxKind::PAT_FIELD_FULL
                | SyntaxKind::PATH
                | SyntaxKind::STRUCT_LITERAL_FIELD
        )
    }
}

/// The reference of a reference element of any kind, `PsiElement.reference`.
impl RsReferenceElement for PsiNode<RsNode> {
    type Reference = dyn RsReference;

    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        macro_rules! reference {
            ($($ty:ident),+) => {
                $(
                    if let Some(it) = self.cast::<$ty>() {
                        return it.reference(db);
                    }
                )+
            };
        }
        if let Some(path) = self.cast::<RsPath>() {
            return path.reference(db).map(|it| it as Box<dyn RsReference>);
        }
        reference!(
            RsBinaryOp,
            RsExternCrateItem,
            RsFieldLookup,
            RsIndexExpr,
            RsLabel,
            RsLifetime,
            RsMacroBodyIdent,
            RsMacroBodyQuoteIdent,
            RsMacroReference,
            RsMethodCall,
            RsModDeclItem,
            RsPatBinding,
            RsPatFieldFull,
            RsStructLiteralField
        );
        None
    }
}
