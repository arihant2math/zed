//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddTokioMainFix.kt

use rover_base::bundle::RsBundle;
use rover_cargo::manifest_edit::{add_cargo_dependency, find_dependency_features, toml_file};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    Attribute, PsiElementExt, RsDocAndAttributeOwnerRsOuterAttributeOwnerExt, RsElementExt,
    RsFunctionExt, RsOuterAttributeOwner,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::apply_and_reformat;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// The `tokio` features `#[tokio::main]` needs.
const REQUIRED_TOKIO_FEATURES: &[&str] = &["rt", "rt-multi-thread", "macros"];

/// Makes `main` async, adds `#[tokio::main]` to it and the `tokio` dependency to the crate.
#[derive(Debug, Clone)]
pub struct AddTokioMainFix {
    function: PsiNode<RsFunction>,
}

impl AddTokioMainFix {
    pub fn new(function: PsiNode<RsFunction>) -> AddTokioMainFix {
        AddTokioMainFix { function }
    }
}

impl RsQuickFixBase for AddTokioMainFix {
    type Element = PsiNode<RsFunction>;

    fn element(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.add.tokio.main", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.tokio.main", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsFunction>) {
        let db = ctx.db;
        let psi_factory = RsPsiFactory::new();
        let syntax = element.syntax_node(db);
        let mut editor = SyntaxEditor::new(syntax.syntax().clone());

        let attr_anchor = match element.outer_attr_list(db).first() {
            Some(attr) => SyntaxElement::Node(attr.syntax(db)),
            None => element.first_keyword(db),
        };
        let attribute = Attribute::new("tokio::main", None);
        element.add_outer_attribute(db, &mut editor, &attribute, &attr_anchor);
        editor.insert_before(attr_anchor, psi_factory.create_newline());

        if !element.is_async(db) {
            let anchor = syntax
                .unsafe_()
                .map(SyntaxElement::Token)
                .or_else(|| {
                    syntax
                        .extern_abi()
                        .map(|abi| SyntaxElement::Node(abi.syntax().clone()))
                })
                .or_else(|| syntax.fn_().map(SyntaxElement::Token));
            if let Some(anchor) = anchor {
                editor.insert_all_before(
                    anchor,
                    vec![
                        SyntaxElement::Token(psi_factory.create_async_keyword()),
                        SyntaxElement::Token(psi_factory.create_whitespace(" ")),
                    ],
                );
            }
        }

        let package = if element.is_intention_preview_element(db) {
            None
        } else {
            element
                .containing_crate(db)
                .cargo_target()
                .map(|target| target.pkg().clone())
        };
        if let Err(error) = apply_and_reformat(ctx, editor) {
            tracing::error!("cannot add `#[tokio::main]`: {error}");
            return;
        }

        let Some(package) = package else {
            return;
        };
        let Some(cargo_toml) = toml_file(db.vfs(), &package) else {
            return;
        };
        let Some(toml_file_id) = cargo_toml.syntax().file_id() else {
            return;
        };
        let required_features = if find_dependency_features(&cargo_toml, "tokio")
            .iter()
            .any(|feature| feature == "full")
        {
            Vec::new()
        } else {
            REQUIRED_TOKIO_FEATURES
                .iter()
                .map(|feature| (*feature).to_owned())
                .collect()
        };
        let edit = add_cargo_dependency(&cargo_toml, "tokio", "1.0.0", &required_features);
        let result = ctx
            .transaction
            .add_file_edit(toml_file_id, edit)
            .map_err(Into::into)
            .and_then(|()| ctx.commit());
        if let Err(error) = result {
            tracing::error!("cannot add the `tokio` dependency: {error}");
            return;
        }

        if let Some(cargo_projects) = db.cargo_projects() {
            cargo_projects.refresh_all_projects();
        }
    }
}
