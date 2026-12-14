//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/CfgUtils.kt

use parking_lot::Mutex;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsExpr, RsFunction, RsMetaItem, RsModDeclItem, RsValueArgumentList,
};
use rover_syntax::red::SyntaxNode;
use rustc_hash::FxHashMap;

use crate::crate_::CrateRef;
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsFileNode, RsNode, StubRef};
use crate::psi::ext::rs_attr_proc_macro_owner::has_expanded_attr_macro;
use crate::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsDocAndAttributeOwner, AnyRsMod, AnyRsOuterAttributeOwner,
    LazyCfgEvaluator, PsiElementExt, RsAttr, RsDocAndAttributeOwner, RsDocAndAttributeOwnerExt,
    RsElementExt, RsFunctionExt, RsMetaItemExt, RsMetaItemRsMetaItemPsiOrStubExt, RsMod, RsModExt,
};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::stubs::common::RsMetaItemPsiOrStub;
use crate::stubs::index::rs_modules_index::RsModulesIndex;
use crate::stubs::stub_implementations::RsStubPayload;
use crate::stubs::stub_interfaces::RsAttributeOwnerStub;
use crate::utils::evaluation::{CfgEvaluator, ThreeValuedLogic};

pub trait CfgUtilsExt: PsiElement {
    /// Whether no `#[cfg()]` attribute of the element or of its ancestors disables it.
    fn is_enabled_by_cfg(&self, db: &RoverDb) -> bool {
        is_enabled_by_cfg_inner(db, self, None)
    }

    /// Whether the element [is enabled by cfg](CfgUtilsExt::is_enabled_by_cfg) and is not
    /// inside an element under an attribute procedural macro. It is `true` for the attribute
    /// macro itself:
    ///
    /// ```text
    /// #[a_macro]  // `true` for the attribute
    /// fn foo() {} // `false` for the function
    /// ```
    fn exists_after_expansion(&self, db: &RoverDb) -> bool {
        self.exists_after_expansion_with_crate(db, None)
    }

    fn exists_after_expansion_with_crate(&self, db: &RoverDb, crate_: Option<&CrateRef>) -> bool {
        matches!(
            self.get_code_status(db, crate_),
            RsCodeStatus::Code | RsCodeStatus::CfgUnknown
        )
    }

    fn is_enabled_by_cfg_with_crate(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        is_enabled_by_cfg_inner(db, self, Some(crate_))
    }

    /// Whether the `#[cfg()]` attributes of an ancestor evaluate to unknown.
    fn is_cfg_unknown(&self, db: &RoverDb) -> bool;

    /// The status of the code of the element. Prefer
    /// [`exists_after_expansion`](CfgUtilsExt::exists_after_expansion) or
    /// [`is_enabled_by_cfg`](CfgUtilsExt::is_enabled_by_cfg).
    fn get_code_status(&self, db: &RoverDb, crate_: Option<&CrateRef>) -> RsCodeStatus;

    /// Whether the element is under `#[cfg(test)]` or in a `#[test]` function.
    fn is_under_cfg_test(&self, db: &RoverDb) -> bool;
}

impl<T: PsiElement + ?Sized> CfgUtilsExt for T {
    fn is_cfg_unknown(&self, db: &RoverDb) -> bool {
        self.ancestors_of_type::<AnyRsDocAndAttributeOwner>(db)
            .any(|owner| owner.is_cfg_unknown_self(db))
    }

    fn get_code_status(&self, db: &RoverDb, crate_: Option<&CrateRef>) -> RsCodeStatus {
        let mut status = CodeStatusPrefix::default();
        let ancestors: Vec<_> = self.stub_ancestors(db).collect();
        for (i, element) in ancestors.iter().enumerate().rev() {
            status = status.enter(db, element, crate_);
            if let Some(came_from) = i.checked_sub(1).map(|i| &ancestors[i]) {
                status = status.descend(db, came_from);
            }
        }
        status.status()
    }

    fn is_under_cfg_test(&self, db: &RoverDb) -> bool {
        let element = self.psi();
        let crate_ = element.containing_crate(db);
        let true_evaluator =
            LazyCfgEvaluator::NonLazy(CfgEvaluator::for_crate_with_evaluate_unknown_cfg_to_false(
                &*crate_,
                true,
                ThreeValuedLogic::True,
            ));
        let false_evaluator =
            LazyCfgEvaluator::NonLazy(CfgEvaluator::for_crate_with_evaluate_unknown_cfg_to_false(
                &*crate_,
                true,
                ThreeValuedLogic::False,
            ));
        let is_under_cfg_test_self = |owner: &dyn CfgOwner| {
            owner.evaluate(db, &true_evaluator) == ThreeValuedLogic::True
                && owner.evaluate(db, &false_evaluator) == ThreeValuedLogic::False
        };

        for ancestor in element.contexts(db) {
            if let Some(function) = PsiNode::<RsFunction>::from_psi_node(ancestor.clone())
                && function.is_test(db)
            {
                return true;
            }
            if let Some(module) = AnyRsMod::from_psi_node(ancestor.clone()) {
                return module.super_mods(db).iter().any(|module| match module {
                    AnyRsMod::ModItem(_) => is_under_cfg_test_self(module),
                    AnyRsMod::File(file) => {
                        is_under_cfg_test_self(module)
                            || file_declaration(db, file).is_some_and(|declaration| {
                                is_under_cfg_test_self(&AnyRsDocAndAttributeOwner::ModDeclItem(
                                    declaration,
                                ))
                            })
                    }
                });
            }
            if let Some(owner) = AnyRsDocAndAttributeOwner::from_psi_node(ancestor)
                && is_under_cfg_test_self(&owner)
            {
                return true;
            }
        }
        false
    }
}

/// Evaluates the `#[cfg()]` attributes of an attribute owner.
trait CfgOwner {
    fn evaluate(&self, db: &RoverDb, evaluator: &LazyCfgEvaluator) -> ThreeValuedLogic;
}

impl<T: RsDocAndAttributeOwner> CfgOwner for T {
    fn evaluate(&self, db: &RoverDb, evaluator: &LazyCfgEvaluator) -> ThreeValuedLogic {
        self.evaluate_cfg_lazy_cfg_evaluator(db, evaluator)
    }
}

/// The code status of an element computed from the root of its tree down to it, see
/// [`CfgUtilsExt::get_code_status`].
#[derive(Debug, Clone, Default)]
struct CodeStatusPrefix {
    /// The status of the element if the ancestors already decide it.
    decided: Option<RsCodeStatus>,
    /// Whether the `#[cfg()]` attributes of an ancestor evaluate to unknown.
    unknown: bool,
    /// The attribute procedural macro of the last entered element.
    proc_macro_attr: Option<PsiNode<RsMetaItem>>,
}

impl CodeStatusPrefix {
    /// The status after the attributes of `element`, the child of the last entered element,
    /// are evaluated.
    fn enter(mut self, db: &RoverDb, element: &PsiNode<RsNode>, crate_: Option<&CrateRef>) -> Self {
        self.proc_macro_attr = None;
        if self.decided.is_some() {
            return self;
        }
        if let Some(owner) = AnyRsDocAndAttributeOwner::from_psi_node(element.clone()) {
            match owner.evaluate_cfg(db, crate_) {
                ThreeValuedLogic::False => {
                    self.decided = Some(RsCodeStatus::CfgDisabled);
                    return self;
                }
                ThreeValuedLogic::Unknown => self.unknown = true,
                ThreeValuedLogic::True => {}
            }
            if let Some(owner) = AnyRsAttrProcMacroOwner::from_psi_node(element.clone()) {
                let stub = owner.attribute_stub(db);
                let attribute = ProcMacroAttribute::get_proc_macro_attribute(
                    db,
                    &owner,
                    stub.as_ref().and_then(attribute_owner_stub),
                    crate_.map(|crate_| &**crate_),
                    false,
                    false,
                );
                if has_expanded_attr_macro(db, &owner, attribute.as_ref())
                    && let Some(ProcMacroAttribute::Attr { attr, .. }) = attribute
                {
                    self.proc_macro_attr = Some(attr);
                }
            }
        } else if let Some(meta_item) = PsiNode::<RsMetaItem>::from_psi_node(element.clone())
            && meta_item.is_root_meta_item(db, None)
            && RsMetaItemRsMetaItemPsiOrStubExt::name(&meta_item, db).as_deref() != Some("cfg_attr")
            && !is_in_query_attributes(db, &meta_item, crate_)
        {
            self.decided = Some(RsCodeStatus::CfgDisabled);
        }
        self
    }

    /// The status before `child`, a child of the last entered element, is entered: code
    /// under an attribute procedural macro is the macro call, except for the attribute.
    fn descend(mut self, db: &RoverDb, child: &PsiNode<RsNode>) -> Self {
        if let Some(attr) = self.proc_macro_attr.take()
            && self.decided.is_none()
            && !child.is_ancestor_of(db, &attr)
        {
            self.decided = Some(RsCodeStatus::AttrProcMacroCall);
        }
        self
    }

    /// The status of the last entered element.
    fn status(&self) -> RsCodeStatus {
        match self.decided {
            Some(status) => status,
            None if self.proc_macro_attr.is_some() => RsCodeStatus::AttrProcMacroCall,
            None if self.unknown => RsCodeStatus::CfgUnknown,
            None => RsCodeStatus::Code,
        }
    }
}

/// Remembers the [code status](CfgUtilsExt::get_code_status) of the nodes of syntax trees
/// that don't change while it is alive, so that the elements of a tree share the evaluation
/// of their common ancestors.
pub struct CodeStatusCache {
    crate_: Option<CrateRef>,
    prefixes: Mutex<FxHashMap<SyntaxNode, CodeStatusPrefix>>,
}

impl CodeStatusCache {
    /// Computes the statuses for `crate_`, see [`CfgUtilsExt::get_code_status`].
    pub fn new(crate_: Option<CrateRef>) -> CodeStatusCache {
        CodeStatusCache {
            crate_,
            prefixes: Mutex::default(),
        }
    }

    /// [`CfgUtilsExt::get_code_status`] of `element`.
    pub fn code_status(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> RsCodeStatus {
        match element.as_ast() {
            Some(node) => self.prefix(db, node.syntax()).status(),
            None => element.get_code_status(db, self.crate_.as_ref()),
        }
    }

    /// [`CfgUtilsExt::exists_after_expansion_with_crate`] of `element`.
    pub fn exists_after_expansion(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        matches!(
            self.code_status(db, element),
            RsCodeStatus::Code | RsCodeStatus::CfgUnknown
        )
    }

    /// [`CfgUtilsExt::is_enabled_by_cfg_with_crate`] of `element`.
    pub fn is_enabled_by_cfg(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        matches!(
            self.code_status(db, element),
            RsCodeStatus::Code | RsCodeStatus::AttrProcMacroCall | RsCodeStatus::CfgUnknown
        )
    }

    fn prefix(&self, db: &RoverDb, node: &SyntaxNode) -> CodeStatusPrefix {
        let mut chain = Vec::new();
        let mut parent_prefix = None;
        let mut current = Some(node.clone());
        while let Some(node) = current {
            if let Some(prefix) = self.prefixes.lock().get(&node) {
                parent_prefix = Some(prefix.clone());
                break;
            }
            current = if node.kind() == SyntaxKind::FILE.raw() {
                None
            } else {
                node.parent()
            };
            chain.push(node);
        }
        // `parent_prefix` is the prefix of the parent of the next node of the chain, or of
        // `node` once the chain is done
        for node in chain.into_iter().rev() {
            let element = PsiNode::new(RsNode::from(node.clone()));
            let prefix = parent_prefix
                .take()
                .map_or_else(CodeStatusPrefix::default, |it| it.descend(db, &element))
                .enter(db, &element, self.crate_.as_ref());
            self.prefixes.lock().insert(node, prefix.clone());
            parent_prefix = Some(prefix);
        }
        parent_prefix.unwrap_or_default()
    }
}

fn attribute_owner_stub(stub: &StubRef) -> Option<&dyn RsAttributeOwnerStub> {
    stub.payload::<RsStubPayload>()?.as_attribute_owner()
}

/// Whether `meta_item` is among the attributes of its owner after `#[cfg_attr()]` expansion.
fn is_in_query_attributes(
    db: &RoverDb,
    meta_item: &PsiNode<RsMetaItem>,
    crate_: Option<&CrateRef>,
) -> bool {
    meta_item.owner(db).is_some_and(|owner| {
        let stub = owner.attribute_stub(db);
        owner
            .get_query_attributes(db, crate_, stub.as_ref(), false)
            .meta_items
            .contains(meta_item)
    })
}

/// The `mod` declaration of the file, `RsFile.declaration`.
fn file_declaration(db: &RoverDb, file: &PsiNode<RsFileNode>) -> Option<PsiNode<RsModDeclItem>> {
    let RsFileBase::File(original) = RsFile::new(file.clone()).original_file(db) else {
        return None;
    };
    if original.psi_node().is_crate_root(db) {
        return None;
    }
    RsModulesIndex::get_declarations_for(db, &original)
        .into_iter()
        .next()
}

fn is_enabled_by_cfg_inner<T: CfgUtilsExt + ?Sized>(
    db: &RoverDb,
    element: &T,
    crate_: Option<&CrateRef>,
) -> bool {
    matches!(
        element.get_code_status(db, crate_),
        RsCodeStatus::Code | RsCodeStatus::AttrProcMacroCall | RsCodeStatus::CfgUnknown
    )
}

/// The status of a piece of code with respect to `#[cfg()]` attributes and attribute procedural
/// macros, see [`CfgUtilsExt::get_code_status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsCodeStatus {
    /// ```text
    /// #[cfg(feature = "foo")]
    /// fn foo() {}
    /// ```
    CfgDisabled,
    /// ```text
    /// #[cfg(some_unknown_cfg)]
    /// fn foo() {}
    /// ```
    ///
    /// See `Crate::evaluate_unknown_cfg_to_false`.
    CfgUnknown,
    /// ```text
    /// use my_proc_macro_crate::my_proc_macro;
    ///
    /// #[my_proc_macro]
    /// fn foo() {}
    /// ```
    AttrProcMacroCall,
    /// Regular Rust code.
    Code,
}

pub trait CfgUtilsRsAttrExt: RsAttr {
    /// Whether the attribute is a `#[cfg_attr()]` whose condition is false.
    fn is_disabled_cfg_attr_attribute(&self, db: &RoverDb, crate_: &CrateRef) -> bool;
}

impl<T: RsAttr + ?Sized> CfgUtilsRsAttrExt for T {
    fn is_disabled_cfg_attr_attribute(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        let Some(meta_item) = self.meta_item(db) else {
            return false;
        };
        if RsMetaItemRsMetaItemPsiOrStubExt::name(&meta_item, db).as_deref() != Some("cfg_attr") {
            return false;
        }
        let Some(condition) = RsMetaItemPsiOrStub::meta_item_args(&meta_item, db)
            .and_then(|args| args.meta_item_list(db).into_iter().next())
        else {
            return false;
        };
        CfgEvaluator::for_crate(db, &**crate_).evaluate_condition(db, &condition)
            == ThreeValuedLogic::False
    }
}

/// An element of a list (a call argument, a struct literal field) that is not disabled by its own
/// `#[cfg()]` attributes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CfgListElement<T> {
    pub element: T,
    /// Whether the `#[cfg()]` attributes of the element evaluate to unknown.
    pub cfg_unknown: bool,
}

/// The elements of `elements` that their own `#[cfg()]` attributes do not disable.
pub fn cfg_enabled_elements<T: PsiElement>(
    db: &RoverDb,
    elements: impl IntoIterator<Item = T>,
) -> Vec<CfgListElement<T>> {
    partition_by_cfg(db, elements).0
}

/// Splits `elements` into those their own `#[cfg()]` attributes do not disable and those they
/// disable.
pub fn partition_by_cfg<T: PsiElement>(
    db: &RoverDb,
    elements: impl IntoIterator<Item = T>,
) -> (Vec<CfgListElement<T>>, Vec<T>) {
    partition_by_cfg_of(db, elements, |element| element.psi())
}

/// Splits the arguments of a call into those their `#[cfg()]` attributes do not disable and
/// those they disable.
pub fn partition_arguments_by_cfg(
    db: &RoverDb,
    arguments: Option<&RsValueArgumentList>,
) -> (Vec<CfgListElement<PsiNode<RsExpr>>>, Vec<PsiNode<RsExpr>>) {
    let exprs = arguments
        .into_iter()
        .flat_map(|it| it.expr_list().map(PsiNode::new));
    partition_by_cfg_of(db, exprs, |expr| {
        PsiNode::new(RsNode::from(leading_attribute_owner(expr.syntax(db))))
    })
}

/// The arguments of a call that their `#[cfg()]` attributes do not disable.
pub fn cfg_enabled_arguments(
    db: &RoverDb,
    arguments: Option<&RsValueArgumentList>,
) -> Vec<CfgListElement<PsiNode<RsExpr>>> {
    partition_arguments_by_cfg(db, arguments).0
}

fn partition_by_cfg_of<T>(
    db: &RoverDb,
    elements: impl IntoIterator<Item = T>,
    attribute_owner: impl Fn(&T) -> PsiNode<RsNode>,
) -> (Vec<CfgListElement<T>>, Vec<T>) {
    let mut enabled = Vec::new();
    let mut disabled = Vec::new();
    for element in elements {
        let cfg = match AnyRsOuterAttributeOwner::from_psi_node(attribute_owner(&element)) {
            Some(owner) => owner.evaluate_cfg(db, None),
            None => ThreeValuedLogic::True,
        };
        match cfg {
            ThreeValuedLogic::False => disabled.push(element),
            _ => enabled.push(CfgListElement {
                element,
                cfg_unknown: cfg == ThreeValuedLogic::Unknown,
            }),
        }
    }
    (enabled, disabled)
}

/// The expression that holds the outer attributes written before `expr`: the attributes of
/// `#[cfg(unix)] self.field` belong to the path expression `self`, but apply to the whole
/// expression.
fn leading_attribute_owner(expr: SyntaxNode) -> SyntaxNode {
    let mut node = expr;
    while let Some(child) = node.first_child()
        && RsExpr::can_cast(child.kind())
        && child.text_range().start() == node.text_range().start()
    {
        node = child;
    }
    node
}

/// Splits `arguments` into those matched with `parameter_count` parameters, in order, and the
/// rest. All of them are matched unless their number differs from `parameter_count` and the
/// number of those whose cfg is known does not: then the ones under an unknown cfg are left out.
pub fn match_cfg_arguments<T: Clone>(
    arguments: &[CfgListElement<T>],
    parameter_count: usize,
) -> (Vec<T>, Vec<T>) {
    let known_count = arguments.iter().filter(|it| !it.cfg_unknown).count();
    if arguments.len() == parameter_count || known_count != parameter_count {
        let all = arguments.iter().map(|it| it.element.clone()).collect();
        return (all, Vec::new());
    }
    let (known, unknown): (Vec<_>, Vec<_>) = arguments.iter().partition(|it| !it.cfg_unknown);
    (
        known.into_iter().map(|it| it.element.clone()).collect(),
        unknown.into_iter().map(|it| it.element.clone()).collect(),
    )
}
