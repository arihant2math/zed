//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsCodeFragmentFactory.kt

use rover_base::user_data::Key;
use rover_cargo::project::workspace::Target;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::parser::rust_parser_util::PathParsingMode;

use crate::psi::element::{
    AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, set_tree_context,
};
use crate::psi::rs_code_fragment::RsCodeFragment;
use crate::psi::rs_file::RsFile;
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::resolve::Namespaces;

pub const TMP_MOD_NAME: &str = "__tmp__";

/// The namespaces a path code fragment is resolved in, stored in the tree of the fragment.
pub(crate) static PATH_CODE_FRAGMENT_NAMESPACES: Key<Namespaces> =
    Key::new("PATH_CODE_FRAGMENT_NAMESPACES");

/// Creates paths parsed and resolved in the context of other elements.
pub struct RsCodeFragmentFactory<'db> {
    pub db: &'db RoverDb,
    psi_factory: RsPsiFactory,
}

impl<'db> RsCodeFragmentFactory<'db> {
    pub fn new(db: &'db RoverDb) -> RsCodeFragmentFactory<'db> {
        RsCodeFragmentFactory {
            db,
            psi_factory: RsPsiFactory::new(),
        }
    }

    /// A path relative to the crate root of `target`; `path_text` must not start with `::`.
    pub fn create_crate_relative_path(
        &self,
        path_text: &str,
        target: &Target,
    ) -> Option<PsiNode<RsPath>> {
        debug_assert!(
            !path_text.starts_with("::"),
            "crate relative path must not start with `::`: {path_text}"
        );
        let file_id = self.db.vfs().find_file(&target.crate_root())?.file_id();
        let crate_root = RsFile::from_file_id(self.db, file_id)?;
        let context = AnyRsElement::from_psi_node(crate_root.psi())?;
        self.create_path(
            path_text,
            &context,
            PathParsingMode::Type,
            Namespaces::TYPES_N_VALUES_N_MACROS,
        )
    }

    /// Parses `path` in `mode` as a path that resolves to items of the namespaces `ns` in the
    /// context of `context`.
    pub fn create_path(
        &self,
        path: &str,
        context: &AnyRsElement,
        mode: PathParsingMode,
        ns: Namespaces,
    ) -> Option<PsiNode<RsPath>> {
        let fragment = RsCodeFragment::new_path(path, context.clone(), mode);
        fragment
            .root()
            .tree_root()
            .user_data()
            .put(&PATH_CODE_FRAGMENT_NAMESPACES, ns);
        fragment.path()
    }

    /// Parses `importing_path_name` in a temporary module placed in `context` that imports
    /// everything from `context` and `use_path` (from the extern crate `crate_name` if any).
    pub fn create_path_in_tmp_mod(
        &self,
        importing_path_name: &str,
        context: &AnyRsMod,
        mode: PathParsingMode,
        ns: Namespaces,
        use_path: &str,
        crate_name: Option<&str>,
    ) -> Option<PsiNode<RsPath>> {
        let (extern_crate_item, use_item) = match crate_name {
            Some(crate_name) => (
                format!("extern crate {crate_name};"),
                format!("use self::{use_path};"),
            ),
            None => (String::new(), format!("use {use_path};")),
        };
        let mod_text = format!(
            "
            {extern_crate_item}
            use super::*;
            {use_item}
            "
        );
        let mod_item = self.psi_factory.create_mod_item(TMP_MOD_NAME, &mod_text);
        set_tree_context(&mod_item.syntax().root(), context.clone().into());
        let mod_element = AnyRsElement::from_psi_node(PsiNode::new(mod_item).upcast())?;
        self.create_path(importing_path_name, &mod_element, mode, ns)
    }
}
