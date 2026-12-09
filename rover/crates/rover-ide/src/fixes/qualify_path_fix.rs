//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/QualifyPathFix.kt

use rover_base::bundle::RsBundle;
use rover_core::import::ImportInfo;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsPath;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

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
        todo!()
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
        RsBundle::message("intention.name.qualify.path.to", &[&self.import_info.use_path()])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsPath>) {
        QualifyPathFix::qualify(ctx, element, &self.import_info);
    }
}
