//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/CfgUtils.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsMetaItem, RsModDeclItem};

use crate::crate_::CrateRef;
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsFileNode, StubRef};
use crate::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsDocAndAttributeOwner, AnyRsMod, LazyCfgEvaluator, PsiElementExt,
    RsAttr, RsDocAndAttributeOwner, RsDocAndAttributeOwnerExt, RsElementExt, RsFunctionExt,
    RsMetaItemExt, RsMetaItemRsMetaItemPsiOrStubExt, RsMod, RsModExt,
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
        let mut result = RsCodeStatus::Code;
        let ancestors: Vec<_> = self.stub_ancestors(db).collect();
        for (i, element) in ancestors.iter().enumerate().rev() {
            let came_from = i.checked_sub(1).map(|i| &ancestors[i]);
            if let Some(owner) = AnyRsDocAndAttributeOwner::from_psi_node(element.clone()) {
                match owner.evaluate_cfg(db, crate_) {
                    ThreeValuedLogic::False => return RsCodeStatus::CfgDisabled,
                    ThreeValuedLogic::Unknown => result = RsCodeStatus::CfgUnknown,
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
                    if let Some(ProcMacroAttribute::Attr { attr, .. }) = attribute
                        && came_from.is_none_or(|came_from| !came_from.is_ancestor_of(db, &attr))
                    {
                        return RsCodeStatus::AttrProcMacroCall;
                    }
                }
            } else if let Some(meta_item) = PsiNode::<RsMetaItem>::from_psi_node(element.clone())
                && meta_item.is_root_meta_item(db, None)
                && RsMetaItemRsMetaItemPsiOrStubExt::name(&meta_item, db).as_deref()
                    != Some("cfg_attr")
                && !is_in_query_attributes(db, &meta_item, crate_)
            {
                return RsCodeStatus::CfgDisabled;
            }
        }
        result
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
