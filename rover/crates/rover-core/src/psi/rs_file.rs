//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsFile.kt

use rover_base::constants::MOD_RS_FILE;
use rover_base::ids::FileId;
use rover_base::vfs::VfsPath;
use rover_cargo::util::rust_crate_util::AutoInjectedCrates;
use rover_db::RoverDb;
use rover_db::files::FileKind;
use rover_db::index::SourceRootKind;
use rover_db::stubs::StubTree;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxNode, TreeOrigin};
use rover_syntax::text_edit::TextEdit;

use crate::psi::completion_utils::{OriginalFile, original_file, set_original_file};
use crate::psi::element::{
    AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, PsiNodeRepr, RsElement, RsFileNode,
    RsNode, StubRef,
};
use crate::psi::rs_code_fragment::RsCodeFragment;

/// A Rust file: the root of a physical file, of a macro expansion, or of a synthetic file
/// built by `RsPsiFactory`. Stub-backed for physical files that have stubs, so that file-level
/// queries do not load the syntax tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFile(PsiNode<RsFileNode>);

impl RsFile {
    pub fn new(node: PsiNode<RsFileNode>) -> RsFile {
        RsFile(node)
    }

    /// The Rust file `file_id`, backed by its root stub if it has stubs. `None` if the file
    /// does not exist or is not a Rust file.
    pub fn from_file_id(db: &RoverDb, file_id: FileId) -> Option<RsFile> {
        if db.file_data(file_id)?.kind() != FileKind::Rust {
            return None;
        }
        if let Some(tree) = db.file_stub(file_id)
            && let Some(root) = PsiNode::from_stub_tree(file_id, &tree, StubTree::ROOT)
        {
            return Some(RsFile(root));
        }
        let root = db.rust_syntax(file_id)?;
        RsFileNode::cast(root).map(|root| RsFile(PsiNode::new(root)))
    }

    /// The file whose root is `root`.
    pub fn from_root(root: &SyntaxNode) -> Option<RsFile> {
        if !root.is_root() {
            return None;
        }
        RsFileNode::cast(root.clone()).map(|root| RsFile(PsiNode::new(root)))
    }

    pub fn psi_node(&self) -> &PsiNode<RsFileNode> {
        &self.0
    }

    pub fn into_psi_node(self) -> PsiNode<RsFileNode> {
        self.0
    }

    /// The physical file, IntelliJ's `virtualFile`. `None` for in-memory files.
    pub fn file_id(&self) -> Option<FileId> {
        self.0.file_id()
    }

    /// The path of the file, IntelliJ's `virtualFile.path`. A file injected into a doc comment
    /// has the in-memory path `/<name of the host file>`, like its `VirtualFileWindow`.
    pub fn path(&self, db: &RoverDb) -> Option<VfsPath> {
        if let Some(file_id) = self.file_id() {
            return db.file_path(file_id);
        }
        let root = self.0.as_ast()?;
        let TreeOrigin::Doctest { host_file, .. } = root.syntax().origin() else {
            return None;
        };
        let host_path = db.file_path(*host_file)?;
        Some(VfsPath::new_memory(&format!("/{}", host_path.name())))
    }

    /// The name of the file, `None` for in-memory files other than doctest injections.
    pub fn name(&self, db: &RoverDb) -> Option<String> {
        self.path(db).map(|path| path.name().to_owned())
    }

    /// Whether the file is a `mod.rs` file.
    pub fn is_mod_rs_file(&self, db: &RoverDb) -> bool {
        self.name(db).as_deref() == Some(MOD_RS_FILE)
    }

    /// The file stub, IntelliJ's `greenStub as RsFileStub?`.
    pub fn stub(&self, db: &RoverDb) -> Option<StubRef> {
        self.0.stub(db)
    }

    pub fn syntax_node(&self, db: &RoverDb) -> RsFileNode {
        self.0.syntax_node(db)
    }

    /// Whether the file is an expansion file of the macro expansion file system.
    pub fn is_macro_expansion_file(&self, db: &RoverDb) -> bool {
        self.file_id()
            .is_some_and(|file_id| db.source_root(file_id) == SourceRootKind::MacroExpansion)
    }

    /// The file this file is a copy of, or the file itself, IntelliJ's `getOriginalFile`. The
    /// original of a copy of a code fragment is the code fragment.
    pub fn original_file(&self, db: &RoverDb) -> RsFileBase {
        RsFileBase::File(self.clone()).original_file(db)
    }

    /// A copy of the file with `edit` applied, as used by completion. Elements of the copy map
    /// back to the file through `original_or_self`.
    pub fn copy_with_edit(&self, db: &RoverDb, edit: TextEdit) -> Option<RsFile> {
        let text = edit.try_apply(&self.0.text(db)).ok()?;
        let root = parse_file_with_origin(&text, TreeOrigin::synthetic()).syntax_node();
        set_original_file(
            &root,
            OriginalFile {
                root: self.0.upcast(),
                edit,
            },
        );
        RsFile::from_root(&root)
    }
}

impl PsiElement for RsFile {
    fn psi(&self) -> PsiNode<RsNode> {
        self.0.upcast()
    }

    fn node_key(&self) -> NodeKey {
        self.0.node_key()
    }
}

impl RsElement for RsFile {}

impl FromPsiNode for RsFile {
    fn from_psi_node(node: PsiNode<RsNode>) -> Option<RsFile> {
        node.cast().map(RsFile)
    }
}

impl From<RsFile> for AnyRsMod {
    fn from(file: RsFile) -> AnyRsMod {
        AnyRsMod::File(file.0)
    }
}

impl From<RsFile> for AnyRsElement {
    fn from(file: RsFile) -> AnyRsElement {
        AnyRsElement::File(file.0)
    }
}

/// IntelliJ-Rust's `RsFileBase`: a Rust file or a code fragment.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsFileBase {
    File(RsFile),
    CodeFragment(RsCodeFragment),
}

impl RsFileBase {
    /// The file whose root is `root`.
    pub fn from_root(root: &SyntaxNode) -> Option<RsFileBase> {
        if let Some(file) = RsFile::from_root(root) {
            return Some(RsFileBase::File(file));
        }
        RsCodeFragment::from_root(root).map(RsFileBase::CodeFragment)
    }

    pub fn from_file_id(db: &RoverDb, file_id: FileId) -> Option<RsFileBase> {
        RsFile::from_file_id(db, file_id).map(RsFileBase::File)
    }

    pub fn as_file(&self) -> Option<&RsFile> {
        match self {
            RsFileBase::File(file) => Some(file),
            RsFileBase::CodeFragment(_) => None,
        }
    }

    pub fn as_code_fragment(&self) -> Option<&RsCodeFragment> {
        match self {
            RsFileBase::File(_) => None,
            RsFileBase::CodeFragment(fragment) => Some(fragment),
        }
    }

    /// The file this file is a copy of, or the file itself, IntelliJ's `getOriginalFile`.
    pub fn original_file(&self, db: &RoverDb) -> RsFileBase {
        let psi = self.psi();
        let Some(root) = psi.as_ast().map(|root| root.syntax().clone()) else {
            return self.clone();
        };
        let Some(original) = original_file(&root) else {
            return self.clone();
        };
        match original.root.repr() {
            PsiNodeRepr::Stub { file_id, .. } => {
                RsFileBase::from_file_id(db, *file_id).unwrap_or_else(|| self.clone())
            }
            PsiNodeRepr::Ast(node) => {
                RsFileBase::from_root(node.syntax()).unwrap_or_else(|| self.clone())
            }
        }
    }

    /// The Rust file the file belongs to, looking through code fragments into the files of
    /// their contexts, IntelliJ's `containingRsFileSkippingCodeFragments`.
    pub fn rs_file_skipping_code_fragments(&self, db: &RoverDb) -> Option<RsFile> {
        let mut file = self.original_file(db);
        loop {
            match file {
                RsFileBase::File(file) => return Some(file),
                RsFileBase::CodeFragment(fragment) => {
                    file = fragment.context().containing_file(db)?.original_file(db);
                }
            }
        }
    }
}

impl PsiElement for RsFileBase {
    fn psi(&self) -> PsiNode<RsNode> {
        match self {
            RsFileBase::File(file) => file.psi(),
            RsFileBase::CodeFragment(fragment) => fragment.psi(),
        }
    }

    fn node_key(&self) -> NodeKey {
        match self {
            RsFileBase::File(file) => file.node_key(),
            RsFileBase::CodeFragment(fragment) => fragment.node_key(),
        }
    }
}

impl RsElement for RsFileBase {}

impl FromPsiNode for RsFileBase {
    fn from_psi_node(node: PsiNode<RsNode>) -> Option<RsFileBase> {
        if let Some(file) = RsFile::from_psi_node(node.clone()) {
            return Some(RsFileBase::File(file));
        }
        RsCodeFragment::from_psi_node(node).map(RsFileBase::CodeFragment)
    }
}

/// The crate attributes that control which standard library crates are injected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Attributes {
    NoCore,
    NoStd,
    None,
}

impl Attributes {
    pub fn get_auto_injected_crate(self) -> Option<&'static str> {
        match self {
            Attributes::None => Some(AutoInjectedCrates::STD),
            Attributes::NoStd => Some(AutoInjectedCrates::CORE),
            Attributes::NoCore => None,
        }
    }

    pub fn can_use_stdlib_crate(self, crate_name: &str) -> bool {
        match self {
            Attributes::None => true,
            Attributes::NoStd => crate_name != AutoInjectedCrates::STD,
            Attributes::NoCore => {
                crate_name != AutoInjectedCrates::STD && crate_name != AutoInjectedCrates::CORE
            }
        }
    }
}

/// IntelliJ's `VirtualFile.isRustFile`.
pub fn is_rust_file(path: &VfsPath) -> bool {
    FileKind::of(path) == FileKind::Rust
}

pub fn is_not_rust_file(path: &VfsPath) -> bool {
    !is_rust_file(path)
}

#[cfg(test)]
mod tests {
    use rover_syntax::generated::nodes::RsFunction;

    use super::*;
    use crate::psi::element::test_utils::*;

    #[test]
    fn file_handles() {
        let db = db_with_stubs();
        let file_id = add_file(&db, "/src/mod.rs", "fn main() {}\n");
        db.check_ast_not_loaded(move |it| it == file_id);
        let file = RsFile::from_file_id(&db, file_id).unwrap();
        assert!(file.psi_node().is_stub_based());
        assert_eq!(file.name(&db).as_deref(), Some("mod.rs"));
        assert!(file.is_mod_rs_file(&db));
        assert!(!file.is_macro_expansion_file(&db));
        assert_eq!(file.original_file(&db), RsFileBase::File(file.clone()));
        assert_eq!(file.containing_mod(&db), Some(AnyRsMod::from(file.clone())));
        let function = first_stub::<RsFunction>(&db, file_id);
        assert_eq!(
            function.containing_file(&db),
            Some(RsFileBase::File(file.clone()))
        );
        assert_eq!(
            RsFileBase::File(file.clone()).rs_file_skipping_code_fragments(&db),
            Some(file)
        );
        assert!(is_rust_file(&VfsPath::new_memory("/a.rs")));
        assert!(is_not_rust_file(&VfsPath::new_memory("/Cargo.toml")));
    }

    #[test]
    fn stdlib_attributes() {
        assert_eq!(Attributes::None.get_auto_injected_crate(), Some("std"));
        assert_eq!(Attributes::NoStd.get_auto_injected_crate(), Some("core"));
        assert_eq!(Attributes::NoCore.get_auto_injected_crate(), None);
        assert!(Attributes::NoStd.can_use_stdlib_crate("core"));
        assert!(!Attributes::NoStd.can_use_stdlib_crate("std"));
        assert!(!Attributes::NoCore.can_use_stdlib_crate("core"));
        assert!(Attributes::NoCore.can_use_stdlib_crate("alloc"));
    }
}
