//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/QualifyPathFix.kt

use rover_base::bundle::RsBundle;
use rover_core::import::ImportInfo;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::parser::rust_parser_util::PathParsingMode;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::import::import_utils::{ImportUtilsImportInfoExt, SyntaxEditors};

/// Replaces a path with the path an item is imported by.
#[derive(Debug, Clone)]
pub struct QualifyPathFix {
    path: PsiNode<RsPath>,
    import_info: ImportInfo,
}

impl QualifyPathFix {
    pub fn new(path: PsiNode<RsPath>, import_info: ImportInfo) -> QualifyPathFix {
        QualifyPathFix { path, import_info }
    }

    /// Replaces `path` with the use path of `import_info`, keeping its type arguments, and
    /// inserts the `extern crate` item the import needs.
    pub fn qualify(ctx: &mut ActionContext<'_>, path: &PsiNode<RsPath>, import_info: &ImportInfo) {
        let db = ctx.db;
        let type_arguments = path
            .try_syntax_node(db)
            .and_then(|path| path.type_argument_list())
            .map(|list| list.syntax().text())
            .unwrap_or_default();
        let full_path = format!("{}{type_arguments}", import_info.use_path());
        let Some(new_path) = RsPsiFactory::new().try_create_path(&full_path, PathParsingMode::Type)
        else {
            return;
        };

        let mut editors = SyntaxEditors::new();
        editors
            .editor(&path.syntax(db))
            .replace(path.syntax(db), new_path.syntax().clone());
        import_info.insert_extern_crate_if_needed(db, &mut editors, path);
        for editor in editors {
            if let Err(error) = ctx.add_syntax_edit(editor) {
                tracing::error!("cannot qualify the path to `{full_path}`: {error}");
            }
        }
    }
}

impl RsQuickFixBase for QualifyPathFix {
    type Element = PsiNode<RsPath>;

    fn element(&self) -> &PsiNode<RsPath> {
        &self.path
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.qualify.path", &[])
    }

    fn text(&self) -> String {
        RsBundle::message(
            "intention.name.qualify.path.to",
            &[&self.import_info.use_path()],
        )
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsPath>) {
        QualifyPathFix::qualify(ctx, element, &self.import_info);
    }
}
