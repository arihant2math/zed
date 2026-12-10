//! Errors of `use<..>` precise capturing bounds.

use rover_base::bundle::RsBundle;
use rover_core::lang_core::compiler_feature::CompilerFeature;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{
    InScopeGenericParameters, PreciseCapturingArg, RsAbstractableExt, RsAbstractableOwner,
    RsGenericDeclarationExt, RsPreciseCapturingExt, RsReferenceElement, RsTraitTypeCapturesExt,
    RsTraitTypeExt, lifetimes_in_bounds,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsFunction, RsPreciseCapturing, RsTraitType, RsTypeReference,
};
use rover_syntax::red::SyntaxElement;
use rustc_hash::FxHashSet;

use super::{Checker, node_element};

impl Checker<'_, '_> {
    pub(super) fn check_precise_capturing(&mut self, o: &PsiNode<RsPreciseCapturing>) {
        let db = self.db;
        let element = node_element(o, db);
        let Some(trait_type) = o.impl_trait_type(db) else {
            let location = self.precise_capturing_location(o);
            self.precise_capturing_error(
                &element,
                "inspection.message.precise.capturing.not.allowed.in",
                &[&location],
            );
            return;
        };
        let Some(function) = trait_type.rpit_function(db) else {
            if is_in_argument_position(self, &trait_type) {
                self.precise_capturing_error(
                    &element,
                    "inspection.message.precise.capturing.not.allowed.in.argument.position",
                    &[],
                );
            }
            return;
        };
        if trait_type.precise_capturings(db).first() != Some(o) {
            self.precise_capturing_error(
                &element,
                "inspection.message.duplicate.precise.capturing",
                &[],
            );
            return;
        }

        let owner = function.owner(db);
        let (feature, message) = match &owner {
            RsAbstractableOwner::Trait(_)
            | RsAbstractableOwner::Impl {
                is_inherent: false, ..
            } => (
                CompilerFeature::precise_capturing_in_traits(),
                "inspection.message.precise.capturing.in.traits.is.not.allowed",
            ),
            _ => (
                CompilerFeature::precise_capturing(),
                "inspection.message.precise.captures.on.impl.trait.are.experimental",
            ),
        };
        self.check_feature_range(
            feature,
            element.clone(),
            None,
            RsBundle::message(message, &[]),
            Vec::new(),
        );

        let args = o.args(db);
        self.check_precise_capturing_args(&args);

        let captured: Vec<AnyRsElement> = args.iter().filter_map(|arg| arg.resolve(db)).collect();
        let is_captured = |parameter: AnyRsElement| captured.contains(&parameter);
        let in_scope = InScopeGenericParameters::of(db, &function);
        let has_uncaptured_types = has_impl_trait_parameters(self, &function)
            || in_scope
                .types
                .iter()
                .any(|it| !is_captured(it.clone().into()));
        let has_uncaptured_consts = in_scope
            .consts
            .iter()
            .any(|it| !is_captured(it.clone().into()));
        for (has_uncaptured, kind) in [
            (has_uncaptured_types, "type"),
            (has_uncaptured_consts, "const"),
        ] {
            if has_uncaptured {
                self.precise_capturing_error(
                    &element,
                    "inspection.message.impl.trait.must.mention.all.parameters.in.scope",
                    &[&kind],
                );
            }
        }
        if let RsAbstractableOwner::Trait(trait_) = &owner {
            let mentions_self = args.iter().any(
                |arg| matches!(arg, PreciseCapturingArg::Path(path) if path.text(db) == "Self"),
            );
            if !mentions_self {
                self.precise_capturing_error(
                    &element,
                    "inspection.message.impl.trait.must.mention.self.type.of.trait",
                    &[],
                );
            }
            // Lifetime parameters of the trait are always captured
            if trait_
                .lifetime_parameters(db)
                .into_iter()
                .any(|it| !is_captured(it.into()))
            {
                self.precise_capturing_error(
                    &element,
                    "inspection.message.impl.trait.captures.lifetime.not.mentioned.in.precise.captures",
                    &[],
                );
            }
        }

        // Lifetimes mentioned in the bounds are captured
        let in_scope_lifetimes: Vec<AnyRsElement> =
            in_scope.lifetimes.into_iter().map(Into::into).collect();
        for lifetime in lifetimes_in_bounds(db, &trait_type) {
            let Some(resolved) = lifetime
                .reference(db)
                .and_then(|reference| reference.resolve(db))
            else {
                continue;
            };
            if in_scope_lifetimes.contains(&resolved) && !is_captured(resolved) {
                self.precise_capturing_error(
                    &node_element(&lifetime, db),
                    "inspection.message.impl.trait.captures.lifetime.not.mentioned.in.precise.captures",
                    &[],
                );
            }
        }
    }

    fn check_precise_capturing_args(&mut self, args: &[PreciseCapturingArg]) {
        let db = self.db;
        let mut seen_non_lifetime = false;
        let mut names = FxHashSet::default();
        for arg in args {
            let element = node_element(&arg.psi(), db);
            let name = arg.psi().text(db);
            match arg {
                PreciseCapturingArg::Lifetime(_) if seen_non_lifetime => {
                    self.precise_capturing_error(
                        &element,
                        "inspection.message.lifetime.must.be.listed.before.non.lifetime.parameters",
                        &[&name],
                    );
                }
                PreciseCapturingArg::Lifetime(_) => {}
                PreciseCapturingArg::Path(_) => {
                    seen_non_lifetime = true;
                    let is_self_alias = name == "Self"
                        && arg
                            .resolve(db)
                            .is_some_and(|it| it.kind() == SyntaxKind::IMPL_ITEM);
                    if is_self_alias {
                        self.precise_capturing_error(
                            &element,
                            "inspection.message.self.can.t.be.captured.in.precise.captures.list",
                            &[],
                        );
                    }
                }
            }
            if name != "'_" && !names.insert(name.clone()) {
                self.precise_capturing_error(
                    &element,
                    "inspection.message.cannot.capture.parameter.twice",
                    &[&name],
                );
            }
        }
    }

    /// Where a `use<..>` bound that does not bound `impl Trait` is, as rustc names it.
    fn precise_capturing_location(&self, o: &PsiNode<RsPreciseCapturing>) -> String {
        let db = self.db;
        let parent = o.parent(db);
        let key = match parent.as_ref().map(|it| it.kind()) {
            Some(SyntaxKind::TRAIT_TYPE) => "precise.capturing.location.dyn.trait.object.bounds",
            Some(SyntaxKind::TYPE_PARAM_BOUNDS)
                if parent
                    .as_ref()
                    .and_then(|it| it.parent(db))
                    .is_some_and(|it| {
                        matches!(it.kind(), SyntaxKind::TRAIT_ITEM | SyntaxKind::TRAIT_ALIAS)
                    }) =>
            {
                "precise.capturing.location.supertrait.lists"
            }
            _ => "precise.capturing.location.bounds",
        };
        RsBundle::message(key, &[])
    }

    fn precise_capturing_error(
        &mut self,
        element: &SyntaxElement,
        key: &str,
        args: &[&dyn rover_base::bundle::MessageArg],
    ) {
        self.create_error_annotation(element, RsBundle::message(key, args), Vec::new());
    }
}

/// Whether `trait_type` is an argument position `impl Trait`.
fn is_in_argument_position(checker: &Checker<'_, '_>, trait_type: &PsiNode<RsTraitType>) -> bool {
    let db = checker.db;
    trait_type
        .ancestors(db)
        .skip(1)
        .find(|it| {
            !(RsTypeReference::can_cast(it.raw_kind())
                || matches!(
                    it.kind(),
                    SyntaxKind::TYPE_ARGUMENT_LIST
                        | SyntaxKind::ASSOC_TYPE_BINDING
                        | SyntaxKind::PATH
                        | SyntaxKind::TRAIT_REF
                        | SyntaxKind::BOUND
                        | SyntaxKind::POLYBOUND
                ))
        })
        .is_some_and(|it| it.kind() == SyntaxKind::VALUE_PARAMETER)
}

/// Whether `function` has argument position `impl Trait` parameters, whose anonymous type
/// parameters can't be named in `use<..>`.
fn has_impl_trait_parameters(checker: &Checker<'_, '_>, function: &PsiNode<RsFunction>) -> bool {
    let db = checker.db;
    function
        .syntax_node(db)
        .value_parameter_list()
        .is_some_and(|list| {
            list.syntax()
                .descendants()
                .filter_map(RsTraitType::cast)
                .any(|it| PsiNode::new(it).is_impl(db))
        })
}
