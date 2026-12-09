//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsCodeFragment.kt
//!
//! Code fragments: snippets of Rust code (an expression typed into a debugger, a type typed
//! into a refactoring dialog, a REPL line, ...) parsed in the context of an element of another
//! tree. Their trees have a [`TreeOrigin::CodeFragment`] origin, and their roots have the
//! context element as their context, so that name resolution walks up from the exact context
//! element and sees its local variables, type parameters and imports.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use indexmap::IndexMap;
use parking_lot::RwLock;
use rover_base::ids::TreeId;
use rover_base::user_data::Key;
use rover_db::GlobalSearchScope;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsPath, RsStmt, RsTypeReference};
use rover_syntax::literal::unescape_identifier;
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::parser::{
    parse_expression_code_fragment, parse_repl_code_fragment, parse_statement_code_fragment,
    parse_type_path_code_fragment, parse_type_reference_code_fragment,
    parse_value_path_code_fragment,
};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxNode, TreeOrigin};
use rover_syntax::text_edit::TextEdit;

pub use rover_syntax::red::CodeFragmentKind;

use crate::psi::completion_utils::{OriginalFile, set_original_file};
use crate::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsNode, TREE_CONTEXT, is_expanded_element_kind,
};

#[derive(Debug)]
struct CodeFragmentData {
    kind: CodeFragmentKind,
    /// Whether the fragment is an `RsDebuggerExpressionCodeFragment`.
    is_debugger: bool,
    import_target: Option<AnyRsElement>,
    is_physical: bool,
    forced_resolve_scope: RwLock<Option<GlobalSearchScope>>,
}

static CODE_FRAGMENT: Key<CodeFragmentData> = Key::new("CODE_FRAGMENT");

/// A code fragment, the root of a tree with a [`TreeOrigin::CodeFragment`] origin.
///
/// The kinds of fragments correspond to IntelliJ-Rust's `RsExpressionCodeFragment` (and its
/// subclass `RsDebuggerExpressionCodeFragment`), `RsStatementCodeFragment`,
/// `RsTypeReferenceCodeFragment`, `RsPathCodeFragment` (value and type paths) and
/// `RsReplCodeFragment`.
#[derive(Clone)]
pub struct RsCodeFragment {
    root: SyntaxNode,
    data: Arc<CodeFragmentData>,
}

impl RsCodeFragment {
    /// Parses `text` as a fragment of `kind` in the context of `context`. `import_target` is
    /// the items owner that imports needed by the fragment are added to.
    pub fn new(
        text: &str,
        kind: CodeFragmentKind,
        context: AnyRsElement,
        import_target: Option<AnyRsElement>,
    ) -> RsCodeFragment {
        RsCodeFragment::create(
            text,
            kind,
            context,
            CodeFragmentData {
                kind,
                is_debugger: false,
                import_target,
                is_physical: true,
                forced_resolve_scope: RwLock::new(None),
            },
        )
    }

    pub fn new_expression(
        text: &str,
        context: AnyRsElement,
        import_target: Option<AnyRsElement>,
    ) -> RsCodeFragment {
        RsCodeFragment::new(text, CodeFragmentKind::Expression, context, import_target)
    }

    /// An expression fragment typed into the debugger.
    pub fn new_debugger_expression(text: &str, context: AnyRsElement) -> RsCodeFragment {
        RsCodeFragment::create(
            text,
            CodeFragmentKind::Expression,
            context,
            CodeFragmentData {
                kind: CodeFragmentKind::Expression,
                is_debugger: true,
                import_target: None,
                is_physical: true,
                forced_resolve_scope: RwLock::new(None),
            },
        )
    }

    pub fn new_statement(text: &str, context: AnyRsElement) -> RsCodeFragment {
        RsCodeFragment::new(text, CodeFragmentKind::Statement, context, None)
    }

    pub fn new_type_reference(
        text: &str,
        context: AnyRsElement,
        import_target: Option<AnyRsElement>,
    ) -> RsCodeFragment {
        RsCodeFragment::new(
            text,
            CodeFragmentKind::TypeReference,
            context,
            import_target,
        )
    }

    /// A path fragment parsed in `mode`, which must be `Type` or `Value`.
    pub fn new_path(text: &str, context: AnyRsElement, mode: PathParsingMode) -> RsCodeFragment {
        let kind = match mode {
            PathParsingMode::Type => CodeFragmentKind::TypePath,
            PathParsingMode::Value => CodeFragmentKind::ValuePath,
            PathParsingMode::NoTypeArgs => {
                tracing::error!("NoTypeArgs mode is not supported; use Type");
                CodeFragmentKind::TypePath
            }
        };
        RsCodeFragment::new(text, kind, context, None)
    }

    pub fn new_repl(text: &str, context: AnyRsElement) -> RsCodeFragment {
        RsCodeFragment::new(text, CodeFragmentKind::Repl, context, None)
    }

    fn create(
        text: &str,
        kind: CodeFragmentKind,
        context: AnyRsElement,
        data: CodeFragmentData,
    ) -> RsCodeFragment {
        let context_key = context.node_key();
        let origin = TreeOrigin::CodeFragment {
            tree_id: TreeId::next_ephemeral(),
            context_tree: context_key.tree_id,
            context_ptr: context_key.ptr,
            kind,
        };
        let root = match kind {
            CodeFragmentKind::Expression => {
                parse_expression_code_fragment(text, origin).syntax_node()
            }
            CodeFragmentKind::Statement => {
                parse_statement_code_fragment(text, origin).syntax_node()
            }
            CodeFragmentKind::TypeReference => {
                parse_type_reference_code_fragment(text, origin).syntax_node()
            }
            CodeFragmentKind::ValuePath => {
                parse_value_path_code_fragment(text, origin).syntax_node()
            }
            CodeFragmentKind::TypePath => parse_type_path_code_fragment(text, origin).syntax_node(),
            CodeFragmentKind::Repl => parse_repl_code_fragment(text, origin).syntax_node(),
        };
        let data = Arc::new(data);
        let user_data = root.tree_root().user_data();
        user_data.put(&TREE_CONTEXT, context);
        user_data.put_arc(&CODE_FRAGMENT, data.clone());
        RsCodeFragment { root, data }
    }

    /// The code fragment whose root is `root`.
    pub fn from_root(root: &SyntaxNode) -> Option<RsCodeFragment> {
        if !root.is_root() {
            return None;
        }
        let data = root.tree_root().user_data().get(&CODE_FRAGMENT)?;
        Some(RsCodeFragment {
            root: root.clone(),
            data,
        })
    }

    pub fn root(&self) -> &SyntaxNode {
        &self.root
    }

    pub fn kind(&self) -> CodeFragmentKind {
        self.data.kind
    }

    pub fn is_debugger_fragment(&self) -> bool {
        self.data.is_debugger
    }

    /// The element the fragment was created in.
    pub fn context(&self) -> AnyRsElement {
        let context = self
            .root
            .tree_root()
            .user_data()
            .get(&TREE_CONTEXT)
            .expect("invariant: code fragments are created with a context");
        (*context).clone()
    }

    /// Moves the fragment to another context, as the REPL does after every executed line.
    pub fn set_context(&self, context: AnyRsElement) {
        self.root
            .tree_root()
            .user_data()
            .put(&TREE_CONTEXT, context);
    }

    pub fn import_target(&self) -> Option<&AnyRsElement> {
        self.data.import_target.as_ref()
    }

    /// Whether the fragment is an original fragment rather than a copy made for completion.
    pub fn is_physical(&self) -> bool {
        self.data.is_physical
    }

    pub fn force_resolve_scope(&self, scope: Option<GlobalSearchScope>) {
        *self.data.forced_resolve_scope.write() = scope;
    }

    pub fn forced_resolve_scope(&self) -> Option<GlobalSearchScope> {
        self.data.forced_resolve_scope.read().clone()
    }

    /// The fragment as an inference context owner: expression, path and REPL fragments are
    /// type-checked on their own.
    pub fn as_inference_context_owner(&self) -> Option<AnyRsInferenceContextOwner> {
        AnyRsInferenceContextOwner::from_psi_node(self.psi())
    }

    fn child_of_type<N: AstNode>(&self) -> Option<PsiNode<N>> {
        self.root.children().find_map(N::cast).map(PsiNode::new)
    }

    /// The expression of an expression fragment.
    pub fn expr(&self) -> Option<PsiNode<RsExpr>> {
        self.child_of_type()
    }

    /// The statement of a statement fragment.
    pub fn stmt(&self) -> Option<PsiNode<RsStmt>> {
        self.child_of_type()
    }

    /// The type of a type reference fragment.
    pub fn type_reference(&self) -> Option<PsiNode<RsTypeReference>> {
        self.child_of_type()
    }

    /// The path of a path fragment.
    pub fn path(&self) -> Option<PsiNode<RsPath>> {
        self.child_of_type()
    }

    fn expanded_children(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        self.root
            .children()
            .filter(|child| is_expanded_element_kind(child.kind()))
    }

    /// The statements, items and macro calls of a REPL fragment.
    pub fn stmt_list(&self) -> Vec<AnyRsElement> {
        self.expanded_children()
            .filter_map(|child| AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(child))))
            .collect()
    }

    /// The named elements of a REPL fragment by name. If several elements have the same name,
    /// only the last one is kept.
    pub fn named_elements_unique(&self) -> IndexMap<String, AnyRsNamedElement> {
        let mut elements = IndexMap::new();
        for child in self.expanded_children() {
            let Some(name) = support::token(&child, SyntaxKind::IDENTIFIER.raw())
                .map(|identifier| unescape_identifier(identifier.text()).to_owned())
            else {
                continue;
            };
            if let Some(named) = AnyRsNamedElement::from_psi_node(PsiNode::new(RsNode::from(child)))
            {
                elements.insert(name, named);
            }
        }
        elements
    }

    /// A copy of the fragment with `edit` applied, as used by completion. Elements of the copy
    /// map back to the fragment through `original_or_self`.
    pub fn copy_with_edit(&self, edit: TextEdit) -> Option<RsCodeFragment> {
        let text = edit.try_apply(&self.root.text()).ok()?;
        let copy = RsCodeFragment::create(
            &text,
            self.data.kind,
            self.context(),
            CodeFragmentData {
                kind: self.data.kind,
                is_debugger: self.data.is_debugger,
                import_target: self.data.import_target.clone(),
                is_physical: false,
                forced_resolve_scope: RwLock::new(self.forced_resolve_scope()),
            },
        );
        set_original_file(
            &copy.root,
            OriginalFile {
                root: self.psi(),
                edit,
            },
        );
        Some(copy)
    }
}

impl PsiElement for RsCodeFragment {
    fn psi(&self) -> PsiNode<RsNode> {
        PsiNode::new(RsNode::from(self.root.clone()))
    }

    fn node_key(&self) -> NodeKey {
        self.root.node_key()
    }
}

impl RsElement for RsCodeFragment {}

impl FromPsiNode for RsCodeFragment {
    fn from_psi_node(node: PsiNode<RsNode>) -> Option<RsCodeFragment> {
        RsCodeFragment::from_root(node.as_ast()?.syntax())
    }
}

impl From<RsCodeFragment> for AnyRsElement {
    fn from(fragment: RsCodeFragment) -> AnyRsElement {
        AnyRsElement::from_psi_node(fragment.psi())
            .expect("invariant: code fragment roots are Rust elements")
    }
}

impl PartialEq for RsCodeFragment {
    fn eq(&self, other: &RsCodeFragment) -> bool {
        self.root.node_key() == other.root.node_key()
    }
}

impl Eq for RsCodeFragment {}

impl Hash for RsCodeFragment {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.root.node_key().hash(state);
    }
}

impl fmt::Debug for RsCodeFragment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RsCodeFragment")
            .field("kind", &self.data.kind)
            .field("text", &self.root.text())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use rover_db::RoverDb;
    use rover_syntax::generated::nodes::{RsFunction, RsPatBinding};
    use rover_syntax::red::TreeOrigin;

    use super::*;
    use crate::psi::completion_utils::original_or_self;
    use crate::psi::element::AnyRsMod;
    use crate::psi::element::test_utils::*;
    use crate::psi::rs_file::RsFileBase;

    const TEXT: &str = "mod inner {\n    fn foo(x: i32) {\n        let y = x;\n    }\n}\n";

    fn context(db: &RoverDb) -> AnyRsElement {
        let file = add_file(db, "/main.rs", TEXT);
        let binding = first_ast::<RsPatBinding>(db, file);
        binding.into()
    }

    #[test]
    fn fragment_kinds() {
        let db = db_with_stubs();
        let context = context(&db);

        let expr = RsCodeFragment::new_expression("x + 1", context.clone(), None);
        assert_eq!(expr.kind(), CodeFragmentKind::Expression);
        assert_eq!(expr.expr().unwrap().text(&db), "x + 1");
        assert!(expr.as_inference_context_owner().is_some());
        assert!(!expr.is_debugger_fragment());
        assert!(
            RsCodeFragment::new_debugger_expression("x", context.clone()).is_debugger_fragment()
        );

        let stmt = RsCodeFragment::new_statement("let z = 1;", context.clone());
        assert_eq!(stmt.stmt().unwrap().text(&db), "let z = 1;");
        assert!(stmt.as_inference_context_owner().is_none());

        let type_ = RsCodeFragment::new_type_reference("Vec<i32>", context.clone(), None);
        assert_eq!(type_.type_reference().unwrap().text(&db), "Vec<i32>");
        assert!(AnyRsNamedElement::from_psi_node(type_.psi()).is_some());

        let value_path =
            RsCodeFragment::new_path("foo::<u8>", context.clone(), PathParsingMode::Value);
        assert_eq!(value_path.kind(), CodeFragmentKind::ValuePath);
        assert_eq!(value_path.path().unwrap().text(&db), "foo::<u8>");
        let type_path = RsCodeFragment::new_path("Vec<u8>", context.clone(), PathParsingMode::Type);
        assert_eq!(type_path.kind(), CodeFragmentKind::TypePath);
        assert_eq!(type_path.path().unwrap().text(&db), "Vec<u8>");
        assert!(type_path.as_inference_context_owner().is_some());

        let repl =
            RsCodeFragment::new_repl("fn a() {}\nlet b = 1;\nstruct a;\na();", context.clone());
        assert_eq!(repl.stmt_list().len(), 4);
        let named = repl.named_elements_unique();
        assert_eq!(named.keys().collect::<Vec<_>>(), ["a"]);
        assert_eq!(named["a"].kind(), SyntaxKind::STRUCT_ITEM);
    }

    #[test]
    fn fragments_see_their_context() {
        let db = db_with_stubs();
        let context = context(&db);
        let fragment = RsCodeFragment::new_expression("y", context.clone(), None);
        let TreeOrigin::CodeFragment {
            context_ptr, kind, ..
        } = fragment.root().origin()
        else {
            panic!("unexpected origin");
        };
        assert_eq!(*context_ptr, context.node_key().ptr);
        assert_eq!(*kind, CodeFragmentKind::Expression);
        assert_eq!(fragment.context(), context);

        let expr = fragment.expr().unwrap();
        assert_eq!(expr.context(&db).unwrap(), fragment.psi());
        assert_eq!(PsiElement::context(&fragment, &db), Some(context.psi()));
        let function = expr.context_strict::<PsiNode<RsFunction>>(&db).unwrap();
        assert_eq!(function.text(&db).lines().next(), Some("fn foo(x: i32) {"));
        let module = expr.containing_mod(&db).unwrap();
        assert!(matches!(module, AnyRsMod::ModItem(_)));
        assert_eq!(fragment.containing_mod(&db), Some(module));
        assert!(matches!(
            expr.containing_file(&db),
            Some(RsFileBase::CodeFragment(_))
        ));
        assert_eq!(
            RsCodeFragment::from_psi_node(fragment.psi()),
            Some(fragment.clone())
        );

        let other = context_of_other_line(&db);
        fragment.set_context(other.clone());
        assert_eq!(fragment.context(), other);
    }

    fn context_of_other_line(db: &RoverDb) -> AnyRsElement {
        let file = add_file(db, "/other.rs", "fn bar() {}");
        first_ast::<RsFunction>(db, file).into()
    }

    #[test]
    fn copies_of_fragments() {
        let db = db_with_stubs();
        let context = context(&db);
        let fragment = RsCodeFragment::new_expression("foo(x)", context, None);
        fragment.force_resolve_scope(Some(GlobalSearchScope::Project));
        let copy = fragment
            .copy_with_edit(TextEdit::insert(3.into(), "Dummy"))
            .unwrap();
        assert!(fragment.is_physical());
        assert!(!copy.is_physical());
        assert_eq!(
            copy.forced_resolve_scope(),
            Some(GlobalSearchScope::Project)
        );
        assert_eq!(copy.root().text(), "fooDummy(x)");
        assert_eq!(copy.context(), fragment.context());
        assert_eq!(
            RsFileBase::CodeFragment(copy.clone()).original_file(&db),
            RsFileBase::CodeFragment(fragment.clone())
        );
        let call = copy.expr().unwrap();
        let original = original_or_self(&db, &call);
        assert_eq!(original, fragment.expr().unwrap());
    }
}
