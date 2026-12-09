//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddFeatureAttributeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, RsMetaItemRsMetaItemPsiOrStubExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsInnerAttr;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds `#![feature(<feature_name>)]` to the crate root.
#[derive(Debug, Clone)]
pub struct AddFeatureAttributeFix {
    feature_name: String,
    element: SyntaxElement,
}

impl AddFeatureAttributeFix {
    pub fn new(feature_name: String, element: SyntaxElement) -> AddFeatureAttributeFix {
        AddFeatureAttributeFix {
            feature_name,
            element,
        }
    }

    /// Adds `#![feature(<feature_name>)]` to the crate root of `context`, after its last
    /// `feature` attribute or at the start of the file.
    pub fn add_feature_attribute(
        ctx: &mut ActionContext<'_>,
        context: &SyntaxElement,
        feature_name: &str,
    ) {
        let db = ctx.db;
        let Some(node) = (match context {
            SyntaxElement::Node(node) => Some(node.clone()),
            SyntaxElement::Token(token) => token.parent(),
        }) else {
            return;
        };
        let Some(crate_root) = PsiNode::new(RsNode::from(node)).crate_root(db) else {
            return;
        };
        let mod_ = crate_root.syntax(db);
        let last_feature_attribute = mod_
            .children()
            .filter_map(RsInnerAttr::cast)
            .filter(|attr| {
                attr.meta_item()
                    .and_then(|meta_item| PsiNode::new(meta_item).name(db))
                    .is_some_and(|name| name == "feature")
            })
            .last();

        let factory = RsPsiFactory::new();
        let attr = factory.create_inner_attr(&format!("feature({feature_name})"));
        let mut editor = SyntaxEditor::new(mod_.clone());
        match last_feature_attribute {
            Some(last) => editor.insert_all_after(
                last.syntax().clone(),
                vec![
                    factory.create_newline().into(),
                    attr.syntax().clone().into(),
                ],
            ),
            None => match mod_.first_child_or_token() {
                Some(first) => {
                    let existing_newlines = match &first {
                        SyntaxElement::Token(token)
                            if token.kind() == SyntaxKind::WHITE_SPACE.raw() =>
                        {
                            token.text().matches('\n').count()
                        }
                        _ => 0,
                    };
                    let mut new_elements: Vec<SyntaxElement> = vec![attr.syntax().clone().into()];
                    new_elements.extend(
                        (existing_newlines..2)
                            .map(|_| SyntaxElement::from(factory.create_newline())),
                    );
                    editor.insert_all_before(first, new_elements);
                }
                None => editor.append_child(&mod_, attr.syntax().clone()),
            },
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot add the feature attribute `{feature_name}`: {error}");
        }
    }
}

impl RsQuickFixBase for AddFeatureAttributeFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.feature.attribute", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.feature", &[&self.feature_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        AddFeatureAttributeFix::add_feature_attribute(ctx, element, &self.feature_name);
    }
}
