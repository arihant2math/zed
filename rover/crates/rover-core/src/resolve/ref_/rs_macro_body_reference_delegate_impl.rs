//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsMacroBodyReferenceDelegateImpl.kt

use rover_base::openapiext::Testmark;
use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::macros::rs_expanded_element::RsExpandedElementPsiElementExt;
use crate::psi::attr_cache::AttrCache;
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsNode};
use crate::psi::ext::RsReferenceElement;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;

/// A reference of an identifier in a macro body (`RsMacroBodyIdent` or
/// `RsMacroBodyQuoteIdent`) that delegates to the references of the elements the identifier
/// is expanded to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMacroBodyReferenceDelegateImpl {
    base: RsReferenceBase<RsNode>,
}

impl RsMacroBodyReferenceDelegateImpl {
    pub fn new(element: PsiNode<RsNode>) -> RsMacroBodyReferenceDelegateImpl {
        RsMacroBodyReferenceDelegateImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsNode> {
        &self.base.element
    }

    /// For each expansion of the identifier, the reference of its nearest ancestor (or itself)
    /// that has one.
    pub fn delegates(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>> {
        RsMacroBodyReferenceDelegateImplTestmarks::TOUCHED.hit();
        let Some(expansion_elements) = self
            .base
            .element
            .find_expansion_elements(db, &AttrCache::NoCache)
        else {
            return Vec::new();
        };
        expansion_elements
            .into_iter()
            .filter_map(|delegated| {
                delegated
                    .parent_ancestors()
                    .find_map(|ancestor| reference_of(db, &PsiNode::new(RsNode::from(ancestor))))
            })
            .collect()
    }
}

impl RsReference for RsMacroBodyReferenceDelegateImpl {
    fn element(&self) -> AnyRsElement {
        AnyRsElement::from_psi_node(self.base.element.clone())
            .expect("invariant: macro body identifiers are Rust elements")
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let mut resolved = Vec::new();
        for delegate in self.delegates(db) {
            for element in delegate.multi_resolve(db) {
                if !resolved.contains(&element) {
                    resolved.push(element);
                }
            }
        }
        resolved
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        self.delegates(db)
            .iter()
            .any(|delegate| delegate.is_reference_to(db, element))
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsMacroBodyReferenceDelegateImplTestmarks;

impl RsMacroBodyReferenceDelegateImplTestmarks {
    pub const TOUCHED: Testmark = Testmark::new("Touched");
}

/// The reference of `element`, if it is an element that has one.
pub fn reference_of(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<Box<dyn RsReference>> {
    macro_rules! reference_of {
        ($($kind:ident => $node:ident,)+) => {
            match SyntaxKind::from_raw(element.raw_kind())? {
                $(SyntaxKind::$kind => {
                    RsReferenceElement::reference(&element.cast::<nodes::$node>()?, db)
                })+
                SyntaxKind::PATH => {
                    RsReferenceElement::reference(&element.cast::<nodes::RsPath>()?, db)
                        .map(|it| it as Box<dyn RsReference>)
                }
                _ => None,
            }
        };
    }
    reference_of! {
        PAT_BINDING => RsPatBinding,
        METHOD_CALL => RsMethodCall,
        FIELD_LOOKUP => RsFieldLookup,
        STRUCT_LITERAL_FIELD => RsStructLiteralField,
        LABEL => RsLabel,
        LIFETIME => RsLifetime,
        MACRO_REFERENCE => RsMacroReference,
        EXTERN_CRATE_ITEM => RsExternCrateItem,
        MOD_DECL_ITEM => RsModDeclItem,
        BINARY_OP => RsBinaryOp,
        INDEX_EXPR => RsIndexExpr,
        MACRO_BODY_IDENT => RsMacroBodyIdent,
        MACRO_BODY_QUOTE_IDENT => RsMacroBodyQuoteIdent,
        PAT_FIELD_FULL => RsPatFieldFull,
    }
}
