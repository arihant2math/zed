//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsEdition2018KeywordsAnnotator.kt

use rover_base::bundle::RsBundle;
use rover_base::colors::RsColor;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{
    CfgUtilsExt, RsElementPsiElementExt, RsNameIdentifierOwner, RsReferenceElementBase,
};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAlias, RsConstParameter, RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem,
    RsFunction, RsLabelDecl, RsLifetime, RsLifetimeParameter, RsMacro, RsMacro2, RsMacroBinding,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPatBinding, RsSelfParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::token_type::RS_EDITION_2018_KEYWORDS;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};

const EDITION_2018_RESERVED_NAMES: &[&str] = &["async", "await", "try"];

/// Highlights the keywords introduced in edition 2018 and reports their use as names in
/// edition 2018 and as keywords in edition 2015.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsEdition2018KeywordsAnnotator;

impl RsEdition2018KeywordsAnnotator {
    /// Whether `element` is a keyword of edition 2018 (or an identifier reserved as such) outside
    /// of `use` items and attribute arguments.
    pub fn is_edition2018_keyword(element: &SyntaxElement) -> bool {
        let kind = element.kind();
        let is_keyword = RS_EDITION_2018_KEYWORDS.contains(kind);
        let is_reserved_identifier = !is_keyword
            && kind == SyntaxKind::IDENTIFIER.raw()
            && element
                .as_token()
                .is_some_and(|token| EDITION_2018_RESERVED_NAMES.contains(&token.text()));
        if !is_keyword && !is_reserved_identifier {
            return false;
        }
        let parent = element.parent();
        if is_reserved_identifier {
            let parent_kind = parent.as_ref().map(SyntaxNode::kind);
            let grandparent_kind = parent
                .as_ref()
                .and_then(SyntaxNode::parent)
                .map(|grandparent| grandparent.kind());
            if parent_kind == Some(SyntaxKind::MACRO.raw())
                || grandparent_kind == Some(SyntaxKind::MACRO_CALL.raw())
                || parent_kind == Some(SyntaxKind::FIELD_LOOKUP.raw())
            {
                return false;
            }
        }
        !parent.is_some_and(|parent| {
            parent.ancestors().any(|ancestor| {
                ancestor.kind() == SyntaxKind::USE_ITEM.raw()
                    || ancestor.kind() == SyntaxKind::META_ITEM_ARGS.raw()
            })
        })
    }

    /// Whether `element` is the name identifier of its parent, or the reference name of a
    /// reference.
    pub fn is_name_identifier(db: &RoverDb, element: &SyntaxElement) -> bool {
        let (Some(token), Some(parent)) = (element.as_token(), element.parent()) else {
            return false;
        };
        let parent = psi(parent);
        let is_reference_name = is_reference_element(parent.kind())
            && RsReferenceElementBase::reference_name_element(&parent, db).as_ref() == Some(token);
        is_reference_name || name_identifier(db, &parent).as_ref() == Some(token)
    }
}

impl AnnotatorBase for RsEdition2018KeywordsAnnotator {
    const NAME: &'static str = "RsEdition2018KeywordsAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        // The syntactic checks are much cheaper than looking up the edition of the crate
        if !Self::is_edition2018_keyword(element) {
            return;
        }
        let Some(context) = context_of(element) else {
            return;
        };
        if context.edition(db).is_none() {
            return;
        }

        let is_at_least_edition2018 = context.is_at_least_edition_2018(db);
        let is_identifier = element.kind() == SyntaxKind::IDENTIFIER.raw();
        let is_enabled_by_cfg = context.is_enabled_by_cfg(db);
        let range = element.text_range();
        let is_batch_mode = holder.is_batch_mode();

        if is_at_least_edition2018 && is_identifier && Self::is_name_identifier(db, element) {
            holder
                .new_annotation(
                    HighlightSeverity::Error,
                    RsBundle::message(
                        "inspection.message.reserved.keyword.in.edition",
                        &[&element.text()],
                    ),
                )
                .range(range)
                .create();
        } else if is_at_least_edition2018 && !is_identifier && is_enabled_by_cfg {
            if !is_batch_mode {
                holder
                    .new_silent_annotation(HighlightSeverity::Information)
                    .range(range)
                    .text_attributes(RsColor::Keyword)
                    .create();
            }
        } else if is_at_least_edition2018 && !is_identifier && !is_enabled_by_cfg {
            // The text attributes of a keyword in disabled code are merged from both colors
            if !is_batch_mode {
                for color in [RsColor::Keyword, RsColor::CfgDisabledCode] {
                    holder
                        .new_silent_annotation(HighlightSeverity::Information)
                        .range(range)
                        .text_attributes(color)
                        .create();
                }
            }
        } else if !is_at_least_edition2018 && !is_identifier {
            holder
                .new_annotation(
                    HighlightSeverity::Error,
                    RsBundle::message(
                        "inspection.message.this.feature.only.available.in.edition",
                        &[],
                    ),
                )
                .range(range)
                .create();
        }
    }
}

fn psi(node: SyntaxNode) -> PsiNode<RsNode> {
    PsiNode::new(RsNode::from(node))
}

/// The element itself if it is a node, the parent of a token.
fn context_of(element: &SyntaxElement) -> Option<PsiNode<RsNode>> {
    match element {
        SyntaxElement::Node(node) => Some(psi(node.clone())),
        SyntaxElement::Token(token) => token.parent().map(psi),
    }
}

/// Whether nodes of `kind` are `RsReferenceElement`s. The elements of macro bodies only
/// provide `RsReferenceElementBase`.
fn is_reference_element(kind: SyntaxKind) -> bool {
    !matches!(
        kind,
        SyntaxKind::MACRO_BODY_IDENT | SyntaxKind::MACRO_BODY_QUOTE_IDENT
    )
}

/// The name identifier of `element` if it is an `RsNameIdentifierOwner`.
fn name_identifier(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<SyntaxToken> {
    macro_rules! name_identifier_of {
        ($($ty:ty),+ $(,)?) => {
            $(
                if let Some(it) = element.cast::<$ty>() {
                    return RsNameIdentifierOwner::name_identifier(&it, db);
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
