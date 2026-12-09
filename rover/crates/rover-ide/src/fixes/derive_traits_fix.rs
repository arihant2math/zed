//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/DeriveTraitsFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{
    RsDocAndAttributeOwnerRsOuterAttributeOwnerExt, RsNamedElement, RsStructOrEnumItemElementExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsOuterAttr;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Derives traits for a struct or an enum, extending its `derive` attribute if it has one.
#[derive(Debug, Clone)]
pub struct DeriveTraitsFix {
    item: AnyRsStructOrEnumItemElement,
    /// The comma-separated traits.
    traits: String,
    item_name: Option<String>,
}

impl DeriveTraitsFix {
    pub fn new(
        db: &RoverDb,
        item: AnyRsStructOrEnumItemElement,
        traits: String,
    ) -> DeriveTraitsFix {
        let item_name = DeriveTraitsFix::item_name(db, &item);
        DeriveTraitsFix {
            item,
            traits,
            item_name,
        }
    }

    fn item_name(db: &RoverDb, item: &AnyRsStructOrEnumItemElement) -> Option<String> {
        item.name(db).map(String::from)
    }

    /// Derives `traits`, comma-separated, for `item`.
    pub fn invoke(ctx: &mut ActionContext<'_>, item: &AnyRsStructOrEnumItemElement, traits: &str) {
        let psi_factory = RsPsiFactory::new();
        match item.find_outer_attr(ctx.db, "derive") {
            Some(existing_derive_attr) => DeriveTraitsFix::update_derive_attr(
                ctx,
                &psi_factory,
                &existing_derive_attr,
                traits,
            ),
            None => DeriveTraitsFix::create_derive_attr(ctx, &psi_factory, item, traits),
        }
    }

    /// Appends `traits` to the arguments of `derive_attr`.
    fn update_derive_attr(
        ctx: &mut ActionContext<'_>,
        psi_factory: &RsPsiFactory,
        derive_attr: &PsiNode<RsOuterAttr>,
        traits: &str,
    ) {
        let db = ctx.db;
        let Some(meta_item) = derive_attr.meta_item(db) else {
            return;
        };
        let old_attr_text = meta_item.text(db);
        let old_attr_text = old_attr_text
            .rsplit_once(')')
            .map_or(old_attr_text.as_str(), |(before, _)| before);
        let new_attr_text = format!("{old_attr_text}, {traits})");

        let new_derive_attr = psi_factory.create_meta_item(&new_attr_text);
        let meta_item = meta_item.syntax(db);
        let mut editor = SyntaxEditor::new(meta_item.clone());
        editor.replace(meta_item, new_derive_attr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot derive traits: {error}");
        }
    }

    /// Adds `#[derive(traits)]` before the first keyword of `item`.
    fn create_derive_attr(
        ctx: &mut ActionContext<'_>,
        psi_factory: &RsPsiFactory,
        item: &AnyRsStructOrEnumItemElement,
        traits: &str,
    ) {
        let db = ctx.db;
        let Some(keyword) = item.first_keyword(db) else {
            return;
        };
        let new_attr_text = format!("derive({traits})");
        let new_derive_attr = psi_factory.create_outer_attr(&new_attr_text);
        let separator = line_separator_before(&keyword);
        let mut editor = SyntaxEditor::new(item.syntax(db));
        editor.insert_all_before(
            keyword,
            vec![
                new_derive_attr.syntax().clone().into(),
                psi_factory.create_whitespace(&separator).into(),
            ],
        );
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot derive traits: {error}");
        }
    }
}

impl RsQuickFixBase for DeriveTraitsFix {
    type Element = AnyRsStructOrEnumItemElement;

    fn element(&self) -> &AnyRsStructOrEnumItemElement {
        &self.item
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.derive.trait", &[])
    }

    fn text(&self) -> String {
        RsBundle::message(
            "intention.name.add.derive.to",
            &[&self.traits, &self.item_name.as_deref().unwrap_or("")],
        )
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsStructOrEnumItemElement) {
        DeriveTraitsFix::invoke(ctx, element, &self.traits);
    }
}

/// The text separating an element from what precedes it: the line break and indentation if the
/// element starts a line, a space otherwise.
fn line_separator_before(element: &SyntaxElement) -> String {
    let first_token = match element {
        SyntaxElement::Node(node) => node.first_token(),
        SyntaxElement::Token(token) => Some(token.clone()),
    };
    match first_token.and_then(|token| token.prev_token()) {
        None => "\n".to_owned(),
        Some(previous)
            if previous.kind() == SyntaxKind::WHITE_SPACE.raw()
                && previous.text().contains('\n') =>
        {
            let indent = previous
                .text()
                .rsplit_once('\n')
                .map_or("", |(_, indent)| indent);
            format!("\n{indent}")
        }
        Some(_) => " ".to_owned(),
    }
}
