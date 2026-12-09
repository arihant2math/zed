//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsSelfConventionInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    RsAbstractableExt as _, RsAbstractableOwner, RsFunctionExt as _, RsSelfParameterExt as _,
};
use rover_core::resolve::ImplLookup;
use rover_core::types::extensions::{
    ExtensionsRsTraitOrImplExt as _, ExtensionsRsTypeReferenceExt as _,
};
use rover_core::types::infer::type_inference_walker::{
    TypeInferenceWalkerRsFunctionExt as _, TypeInferenceWalkerRsSelfParameterExt as _,
};
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

const SELF_CONVENTIONS: [SelfConvention; 6] = [
    SelfConvention::new(
        "as_",
        &[SelfSignature::BY_REF, SelfSignature::BY_MUT_REF],
        None,
    ),
    SelfConvention::new("from_", &[SelfSignature::NO_SELF], None),
    SelfConvention::new("into_", &[SelfSignature::BY_VAL], None),
    SelfConvention::new(
        "is_",
        &[SelfSignature::BY_REF, SelfSignature::NO_SELF],
        None,
    ),
    SelfConvention::new("to_", &[SelfSignature::BY_MUT_REF], Some("_mut")),
    SelfConvention::new("to_", &[SelfSignature::BY_REF, SelfSignature::BY_VAL], None),
];

/// Analogue of Clippy's `wrong_self_convention`: reports methods whose `self` parameter does
/// not match the convention of their name prefix, e.g. `as_*` methods taking `self` by value.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsSelfConventionInspection;

impl RsSelfConventionInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        m: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let owner = m.owner(db);
        let trait_or_impl = match &owner {
            RsAbstractableOwner::Trait(trait_) => Some(trait_.psi()),
            RsAbstractableOwner::Impl {
                impl_,
                is_inherent: true,
            } => Some(impl_.psi()),
            _ => None,
        };
        let Some(trait_or_impl) = trait_or_impl else {
            return;
        };

        let Some(identifier) = m.syntax_node(db).identifier() else {
            return;
        };
        let name = identifier.text();
        let Some(convention) = SELF_CONVENTIONS.iter().find(|convention| {
            name.starts_with(convention.prefix) && name.ends_with(convention.postfix.unwrap_or(""))
        }) else {
            return;
        };

        let self_signature = self_signature(db, m);
        if let SelfSignature::BasicSelfSignature(signature) = self_signature
            && convention.self_signatures.contains(&signature)
        {
            return;
        }

        // Ignore the inspection if the self type is arbitrary
        if self_signature == SelfSignature::ArbitrarySelfSignature
            && convention.self_signatures != [SelfSignature::NO_SELF]
        {
            return;
        }

        if self_signature == SelfSignature::BY_VAL.into() {
            let (self_type, impl_lookup) = match &owner {
                RsAbstractableOwner::Trait(trait_) => {
                    (trait_.self_type(db), ImplLookup::relative_to(db, trait_))
                }
                RsAbstractableOwner::Impl { impl_, .. } => {
                    (impl_.self_type(db), ImplLookup::relative_to(db, impl_))
                }
                _ => return,
            };
            if matches!(self_type.kind(), TyKind::Unknown)
                || !impl_lookup.is_copy(&self_type).is_false()
            {
                return;
            }
        }

        match m.self_parameter(db) {
            Some(self_parameter) => {
                if !self.is_suppressed_for(db, &self_parameter.psi()) {
                    register_problem(db, holder, &self_parameter, None, convention);
                }
            }
            None => {
                if !self.is_suppressed_for(db, &m.psi()) {
                    let range = identifier.text_range() - m.text_range().start();
                    register_problem(db, holder, m, Some(range), convention);
                }
            }
        }
    }
}

impl RsLocalInspectionTool for RsSelfConventionInspection {
    fn short_name(&self) -> &'static str {
        "RsSelfConvention"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.self.convention.display.name", &[])
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(m) = node_of::<RsFunction>(element) {
            self.visit_function(db, &m, holder);
        }
    }
}

impl RsLintInspection for RsSelfConventionInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::WrongSelfConvention)
    }
}

/// How a method takes `self`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelfSignature {
    /// `self` of a type other than `Self`, `&Self` and `&mut Self`, e.g. `self: Box<Self>`.
    ArbitrarySelfSignature,
    BasicSelfSignature(BasicSelfSignature),
}

impl SelfSignature {
    pub const NO_SELF: BasicSelfSignature = BasicSelfSignature::new("no self");
    pub const BY_VAL: BasicSelfSignature = BasicSelfSignature::new("self by value");
    pub const BY_REF: BasicSelfSignature = BasicSelfSignature::new("self by reference");
    pub const BY_MUT_REF: BasicSelfSignature = BasicSelfSignature::new("self by mutable reference");
}

impl From<BasicSelfSignature> for SelfSignature {
    fn from(signature: BasicSelfSignature) -> SelfSignature {
        SelfSignature::BasicSelfSignature(signature)
    }
}

/// One of [`SelfSignature::NO_SELF`], [`SelfSignature::BY_VAL`], [`SelfSignature::BY_REF`] and
/// [`SelfSignature::BY_MUT_REF`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BasicSelfSignature {
    pub description: &'static str,
}

impl BasicSelfSignature {
    const fn new(description: &'static str) -> BasicSelfSignature {
        BasicSelfSignature { description }
    }
}

/// The `self` signatures allowed for methods named `{prefix}*{postfix}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SelfConvention {
    pub prefix: &'static str,
    pub self_signatures: &'static [BasicSelfSignature],
    pub postfix: Option<&'static str>,
}

impl SelfConvention {
    pub const fn new(
        prefix: &'static str,
        self_signatures: &'static [BasicSelfSignature],
        postfix: Option<&'static str>,
    ) -> SelfConvention {
        SelfConvention {
            prefix,
            self_signatures,
            postfix,
        }
    }
}

fn self_signature(db: &RoverDb, function: &PsiNode<RsFunction>) -> SelfSignature {
    let Some(self_parameter) = function.self_parameter(db) else {
        return SelfSignature::NO_SELF.into();
    };

    // self: Self, self: &Self, self: Box<Self>, ...
    if self_parameter.is_explicit_type(db) {
        let expected_self_type = function.self_type(db).unwrap_or_else(Ty::unknown);
        let actual_self_type = self_parameter.type_of_value(db);

        let signature = if expected_self_type.is_equivalent_to(Some(&actual_self_type)) {
            Some(SelfSignature::BY_VAL)
        } else if let TyKind::Reference(reference) = actual_self_type.kind() {
            if expected_self_type.is_equivalent_to(Some(&reference.referenced)) {
                Some(if reference.mutability.is_mut() {
                    SelfSignature::BY_MUT_REF
                } else {
                    SelfSignature::BY_REF
                })
            } else {
                None
            }
        } else {
            None
        };
        signature.map_or(SelfSignature::ArbitrarySelfSignature, SelfSignature::from)
    } else if self_parameter.is_ref(db) && self_parameter.mutability(db).is_mut() {
        SelfSignature::BY_MUT_REF.into()
    } else if self_parameter.is_ref(db) {
        SelfSignature::BY_REF.into()
    } else {
        SelfSignature::BY_VAL.into()
    }
}

/// Reports `convention` as violated at `range_in_element` of `element`, at the whole element if
/// there is no range.
fn register_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &impl PsiElement,
    range_in_element: Option<TextRange>,
    convention: &SelfConvention,
) {
    let self_types = convention
        .self_signatures
        .iter()
        .map(|signature| signature.description)
        .collect::<Vec<_>>()
        .join(" or ");

    let description = RsBundle::message(
        "inspection.message.methods.called.usually.take.consider.choosing.less.ambiguous.name",
        &[
            &convention.prefix,
            &convention.postfix.unwrap_or(""),
            &self_types,
        ],
    );

    match range_in_element {
        Some(range) => {
            holder.register_problem_with_range_in_element(
                db,
                element,
                range,
                description,
                Vec::new(),
                false,
            );
        }
        None => holder.register_problem(db, element, description, Vec::new()),
    }
}
