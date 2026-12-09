//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineTypeAlias/RsInlineTypeAliasHandler.kt

use rover_base::openapiext::utils::is_unit_test_mode;
use rover_base::text::TextSize;
use rover_core::macros::rs_expanded_element::RsExpandedElementPsiElementExt;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{RsNamedElement, RsReferenceElement};
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsMethodCall, RsPatBinding, RsPath, RsStructLiteralField, RsTypeAlias,
};
use rover_syntax::red::SyntaxNode;

use crate::framework::action::find_element_at;
use crate::framework::refactoring::{
    InlineData, InlineMode, InlineSymbolKind, InlineUi, RefactoringContext,
};
use crate::refactoring::inline_type_alias::rs_inline_type_alias_processor::RsInlineTypeAliasProcessor;

pub struct RsInlineTypeAliasHandler;

impl RsInlineTypeAliasHandler {
    /// Whether `element` is a type alias that can be inlined: a named alias of a type,
    /// without bounds (`type Foo: X = ...;`), declared in a module or a block and not expanded
    /// from a macro.
    pub fn can_inline_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        let Some(type_alias) = element.cast::<PsiNode<RsTypeAlias>>() else {
            return false;
        };
        type_alias.name(db).is_some()
            && type_alias.type_param_bounds(db).is_none()
            && type_alias.type_reference(db).is_some()
            && type_alias.parent(db).is_some_and(|parent| {
                parent.kind() == SyntaxKind::BLOCK || AnyRsMod::from_psi_node(parent).is_some()
            })
            && !type_alias.is_expanded_from_macro(db)
    }

    /// Inlines `type_alias`, asking the user for the inline mode of the dialog
    /// (`RsInlineTypeAliasDialog`) unless in unit test mode.
    pub fn inline_element(
        &self,
        ctx: &mut RefactoringContext<'_>,
        type_alias: &PsiNode<RsTypeAlias>,
    ) {
        let db = ctx.db;
        let reference = find_reference_at_caret(db, ctx);
        let inline_this_only = if is_unit_test_mode() {
            false
        } else {
            let data = InlineData {
                symbol_kind: InlineSymbolKind::TypeAlias,
                name: type_alias
                    .name(db)
                    .map(|name| name.to_string())
                    .unwrap_or_default(),
                occurrences_count: -1,
                is_writable: true,
                invoked_on_reference: reference.is_some(),
                allow_inline_this_only: reference.is_some(),
                allow_keep_declaration: false,
            };
            let Some(mode) = ctx.ui.choose_inline_mode(data) else {
                return;
            };
            mode == InlineMode::InlineThisOnly
        };
        let processor =
            RsInlineTypeAliasProcessor::new(type_alias.clone(), reference, inline_this_only);
        processor.run(ctx);
    }
}

/// The reference at the caret, IntelliJ's `TargetElementUtil.findReference`.
fn find_reference_at_caret(
    db: &RoverDb,
    ctx: &RefactoringContext<'_>,
) -> Option<Box<dyn RsReference>> {
    let offset = adjust_offset(ctx.editor.text(), ctx.editor.caret_offset());
    let token = find_element_at(&ctx.file.syntax(db), offset)?;
    token.parent_ancestors().find_map(|node| {
        let reference = reference_of(db, &node)?;
        let range = reference.range_in_element(db);
        let offset_in_element = offset - node.text_range().start();
        (range.start() <= offset_in_element && offset_in_element <= range.end())
            .then_some(reference)
    })
}

fn reference_of(db: &RoverDb, node: &SyntaxNode) -> Option<Box<dyn RsReference>> {
    let reference: Box<dyn RsReference> = match SyntaxKind::from_raw(node.kind())? {
        SyntaxKind::PATH => PsiNode::new(RsPath::cast(node.clone())?).reference(db)?,
        SyntaxKind::METHOD_CALL => PsiNode::new(RsMethodCall::cast(node.clone())?).reference(db)?,
        SyntaxKind::STRUCT_LITERAL_FIELD => {
            PsiNode::new(RsStructLiteralField::cast(node.clone())?).reference(db)?
        }
        SyntaxKind::PAT_BINDING => PsiNode::new(RsPatBinding::cast(node.clone())?).reference(db)?,
        _ => return None,
    };
    Some(reference)
}

/// The offset of the identifier the caret is at or right after, like IntelliJ's
/// `TargetElementUtil.adjustOffset`.
fn adjust_offset(text: &str, offset: TextSize) -> TextSize {
    let is_identifier_part = |offset: usize| {
        text.as_bytes()
            .get(offset)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    };
    let offset = usize::from(offset);
    let corrected = if offset >= text.len() || !is_identifier_part(offset) {
        offset.checked_sub(1)
    } else {
        Some(offset)
    };
    let adjusted = corrected
        .filter(|offset| is_identifier_part(*offset))
        .unwrap_or(offset);
    TextSize::try_from(adjusted).expect("invariant: the offset is inside the document")
}
