//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/DestructureIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::{TyAdt, TyTuple};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPatBinding, RsPatIdent, RsPatStruct, RsPath, RsStructItem};
use rover_syntax::red::{SyntaxNode, SyntaxToken};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Replaces a binding of a struct or tuple type with a destructuring pattern and its field
/// accesses with the new bindings.
#[derive(Debug, Clone, Copy, Default)]
pub struct DestructureIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DestructureIntentionContext {
    pub pat_ident: PsiNode<RsPatIdent>,
    pub kind: DestructureIntentionContextKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DestructureIntentionContextKind {
    Struct {
        struct_: PsiNode<RsStructItem>,
        type_: TyAdt,
    },
    Tuple {
        tuple: TyTuple,
    },
}

impl RsElementBaseIntentionAction for DestructureIntention {
    type Ctx = DestructureIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.use.destructuring.declaration", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<DestructureIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: DestructureIntentionContext) {
        todo!()
    }
}

impl DestructureIntention {
    /// The names of all bindings visible at any of `usages`, except the destructured binding.
    fn find_bindings(
        db: &RoverDb,
        usages: &[PsiNode<RsPath>],
        pat_binding: &PsiNode<RsPatBinding>,
    ) -> FxHashSet<String> {
        todo!()
    }

    fn create_destructured_pat(
        ctx: &mut ActionContext<'_>,
        applicable: &DestructureIntentionContext,
        factory: &RsPsiFactory,
        to_rename: &mut Vec<PsiNode<RsPatBinding>>,
        bindings: &mut FxHashSet<String>,
    ) -> (AnyRsElement, ReplaceContext) {
        todo!()
    }

    /// Runs a template over the new bindings that had to be renamed so that the user can choose
    /// their names.
    fn rename_new_bindings(
        ctx: &mut ActionContext<'_>,
        context: &AnyRsElement,
        to_be_renamed: &[PsiNode<RsPatBinding>],
    ) {
        todo!()
    }
}

/// The scope to search the usages of `element` in: its block or function.
fn get_search_scope(db: &RoverDb, element: &SyntaxNode) -> SyntaxNode {
    todo!()
}

/// Allocates a fresh name for every field of the struct pattern `destructured_element` and
/// renames its bindings accordingly. Returns the allocated names by field name.
fn allocate_struct_field_names(
    ctx: &mut ActionContext<'_>,
    bindings: &mut FxHashSet<String>,
    destructured_element: &PsiNode<RsPatStruct>,
    to_rename: &mut Vec<PsiNode<RsPatBinding>>,
    field_names: &[String],
) -> FxHashMap<String, String> {
    todo!()
}

/// Allocates a fresh name `_0`, `_1`, ... for every field of the tuple (struct) pattern
/// `destructured_element` and renames its bindings accordingly.
fn allocate_tuple_field_names(
    ctx: &mut ActionContext<'_>,
    bindings: &mut FxHashSet<String>,
    destructured_element: &AnyRsElement,
    to_rename: &mut Vec<PsiNode<RsPatBinding>>,
    field_count: usize,
) -> Vec<String> {
    todo!()
}

fn replace_struct_usages(
    ctx: &mut ActionContext<'_>,
    context: &ReplaceContext,
    factory: &RsPsiFactory,
    usages: &[PsiNode<RsPath>],
) {
    todo!()
}

fn replace_tuple_usages(
    ctx: &mut ActionContext<'_>,
    context: &ReplaceContext,
    factory: &RsPsiFactory,
    usages: &[PsiNode<RsPath>],
) {
    todo!()
}

/// `base_name`, or `base_name` followed by the first index making it distinct from `bindings`;
/// the result is added to `bindings`.
fn allocate_name(bindings: &mut FxHashSet<String>, base_name: &str) -> String {
    let mut name = base_name.to_owned();
    let mut index = 0;
    while bindings.contains(&name) {
        name = format!("{base_name}{index}");
        index += 1;
    }
    bindings.insert(name.clone());
    name
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ReplaceContext {
    Struct {
        struct_: PsiNode<RsStructItem>,
        field_names: FxHashMap<String, String>,
    },
    Tuple {
        field_count: usize,
        field_names: Vec<String>,
        struct_name: Option<String>,
    },
}
