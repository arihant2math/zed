//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsNeedlessLifetimesInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, AnyRsItemElement, LifetimeName, PsiElementExt,
    PsiElementSyntaxElementExt, RsFunctionExt, RsGenericDeclarationExt, RsLifetimeOptionExt,
    RsLifetimeParameterExt, RsMethodOrPathExt, RsNamedElement, RsRefLikeTypeExt,
    RsReferenceElement, RsSelfParameterExt, RsTypeParameterExt,
};
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_core::resolve::ref_::rs_reference::RsReference;
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt;
use rover_core::types::regions::Region;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsBound, RsFnPointerType, RsFunction, RsLifetime, RsLifetimeParameter, RsPath,
    RsRefLikeType, RsSelfParameter, RsTraitType, RsTypeReference, RsWhereClause,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::fixes::elide_lifetimes_fix::ElideLifetimesFix;
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Checks for lifetime annotations which can be removed by relying on lifetime elision.
/// Corresponds to the `needless_lifetimes` lint of Clippy.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsNeedlessLifetimesInspection;

impl RsNeedlessLifetimesInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        fn_: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if could_use_elision(db, fn_) {
            self.register_problem(db, holder, fn_);
        }
    }

    fn register_problem(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        fn_: &PsiNode<RsFunction>,
    ) {
        let function = fn_.syntax_node(db);
        let Some(fn_token) = function.fn_() else {
            return;
        };
        let base = function.syntax().text_range().start();
        let start = fn_token.text_range().start() - base;
        let end = fn_
            .block(db)
            .and_then(|block| SyntaxElement::Node(block.syntax(db)).get_prev_non_comment_sibling())
            .map(|sibling| sibling.text_range().end())
            .or_else(|| function.identifier().map(|name| name.text_range().end()))
            .map_or(start, |end| end - base);
        self.register_lint_problem_with_range_in_element(
            db,
            holder,
            fn_,
            RsBundle::message(
                "inspection.message.explicit.lifetimes.given.in.parameter.types.where.they.could.be.elided",
                &[],
            ),
            TextRange::new(start, end),
            RsLintHighlightingType::WEAK_WARNING,
            vec![Box::new(ElideLifetimesFix::new(fn_.clone()))],
        );
    }
}

impl RsLocalInspectionTool for RsNeedlessLifetimesInspection {
    fn short_name(&self) -> &'static str {
        "RsNeedlessLifetimes"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.needless.lifetimes.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(fn_) = node_of::<RsFunction>(element) {
            self.visit_function(db, &fn_, holder);
        }
    }
}

impl RsLintInspection for RsNeedlessLifetimesInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::NeedlessLifetimes)
    }
}

/// There are two scenarios where elision works:
/// - no output references, all input references have different lifetimes
/// - output references, exactly one input reference with the same lifetime
///
/// All lifetimes must be unnamed, `'static` or defined without bounds on the level of the
/// current item. Note: async fn syntax does not allow lifetime elision outside of `&` and
/// `&mut` references.
fn could_use_elision(db: &RoverDb, fn_: &PsiNode<RsFunction>) -> bool {
    if has_where_lifetimes(db, fn_.where_clause(db).as_ref()) {
        return false;
    }

    let has_named_bound = fn_
        .type_parameters(db)
        .iter()
        .flat_map(|parameter| parameter.bounds(db))
        .filter_map(|polybound| polybound.bound(db))
        .any(|bound| has_named_reference_lifetime(db, &bound));
    if has_named_bound {
        return false;
    }

    let Some((input_collector, output_collector)) = collect_lifetimes_from_fn_signature(db, fn_)
    else {
        return false;
    };
    let input_lifetimes = &input_collector.lifetimes;
    let output_lifetimes = &output_collector.lifetimes;

    if fn_.is_async(db)
        && (input_collector.has_lifetime_outside_ref || output_collector.has_lifetime_outside_ref)
    {
        return false;
    }

    // no input lifetimes? easy case!
    if input_lifetimes.is_empty() {
        return false;
    }

    if check_lifetimes_used_in_body(db, fn_.block(db).as_ref()) {
        return false;
    }

    // check for lifetimes from higher scopes
    let allowed_lifetimes = allowed_lifetimes_from(db, &fn_.lifetime_parameters(db));
    if !input_lifetimes
        .iter()
        .chain(output_lifetimes)
        .all(|lifetime| allowed_lifetimes.contains(lifetime))
    {
        return false;
    }

    let distinct_inputs: FxHashSet<_> = input_lifetimes.iter().collect();
    let are_inputs_distinct = input_lifetimes.len() == distinct_inputs.len();

    // no output lifetimes, check distinctness of input lifetimes
    if output_lifetimes.is_empty() {
        // only unnamed and static, ok
        if !input_lifetimes
            .iter()
            .any(|lifetime| matches!(lifetime, ReferenceLifetime::Named(_)))
        {
            return false;
        }
        // we have no output reference, so we only need all distinct lifetimes
        return are_inputs_distinct;
    }

    let distinct_outputs: FxHashSet<_> = output_lifetimes.iter().collect();
    if distinct_outputs.len() > 1 {
        return false;
    }
    let self_is_ref_like = fn_
        .self_parameter(db)
        .is_some_and(|parameter| parameter.is_ref_like(db));
    if input_lifetimes.len() != 1 && !(self_is_ref_like && are_inputs_distinct) {
        return false;
    }
    match (&input_lifetimes[0], &output_lifetimes[0]) {
        (ReferenceLifetime::Named(input), ReferenceLifetime::Named(output)) => input == output,
        (ReferenceLifetime::Named(_), ReferenceLifetime::Unnamed) => true,
        (ReferenceLifetime::Unnamed, ReferenceLifetime::Unnamed) => input_lifetimes
            .iter()
            .any(|lifetime| matches!(lifetime, ReferenceLifetime::Named(_))),
        // different named lifetimes or something static going on
        _ => false,
    }
}

/// Collects the lifetimes of the references in a signature, skipping nested items.
struct LifetimesCollector<'db> {
    db: &'db RoverDb,
    is_for_input_params: bool,
    abort: bool,
    has_lifetime_outside_ref: bool,
    lifetimes: Vec<ReferenceLifetime>,
}

impl<'db> LifetimesCollector<'db> {
    fn new(db: &'db RoverDb, is_for_input_params: bool) -> LifetimesCollector<'db> {
        LifetimesCollector {
            db,
            is_for_input_params,
            abort: false,
            has_lifetime_outside_ref: false,
            lifetimes: Vec::new(),
        }
    }

    fn accept(&mut self, element: &impl PsiElement) {
        self.visit_element(&SyntaxElement::Node(element.syntax(self.db)));
    }

    fn visit_self_parameter(&mut self, self_parameter: &SyntaxNode) {
        let Some(syntax) = RsSelfParameter::cast(self_parameter.clone()) else {
            return;
        };
        let lifetime = syntax.lifetime().map(PsiNode::new);
        if let Some(lifetime) = &lifetime {
            self.visit_lifetime(lifetime);
        }
        let self_parameter = PsiNode::new(syntax);
        if self_parameter.is_ref(self.db) && lifetime.is_elided(self.db) {
            self.record(None);
        }
        if let Some(type_reference) = self_parameter.type_reference(self.db) {
            self.visit_type_reference(&type_reference.syntax(self.db));
        }
    }

    fn visit_ref_like_type(&mut self, ref_like: &SyntaxNode) {
        let Some(syntax) = RsRefLikeType::cast(ref_like.clone()) else {
            return;
        };
        let ref_like = PsiNode::new(syntax);
        if ref_like.is_ref(self.db) && ref_like.lifetime(self.db).is_elided(self.db) {
            self.record(None);
        }
    }

    fn visit_type_reference(&mut self, type_reference: &SyntaxNode) {
        if let Some(syntax) = RsTypeReference::cast(type_reference.clone()) {
            let ty = PsiNode::new(syntax).raw_type(self.db);
            if let TyKind::TraitObject(trait_object) = ty.kind() {
                if matches!(
                    trait_object.region,
                    Region::ReEarlyBound(_) | Region::ReStatic
                ) {
                    self.abort = true;
                }
            }
        }
        self.visit_node_children(type_reference);
    }

    fn visit_trait_type(&mut self, trait_type: &SyntaxNode) {
        let Some(syntax) = RsTraitType::cast(trait_type.clone()) else {
            return;
        };
        for polybound in PsiNode::new(syntax).polybound_list(self.db) {
            let Some(bound) = polybound.bound(self.db) else {
                continue;
            };
            if bound.lifetime(self.db).is_some() {
                self.record(None);
            }
            if self.is_for_input_params {
                self.abort = self.abort || has_named_reference_lifetime(self.db, &bound);
            }
        }
    }

    fn visit_path(&mut self, path: &SyntaxNode) {
        if let Some(syntax) = RsPath::cast(path.clone()) {
            self.collect_anonymous_lifetimes(&PsiNode::new(syntax));
        }
    }

    fn visit_lifetime(&mut self, lifetime: &PsiNode<RsLifetime>) {
        let inside_ref = lifetime
            .syntax(self.db)
            .parent()
            .is_some_and(|parent| RsRefLikeType::can_cast(parent.kind()));
        self.has_lifetime_outside_ref = self.has_lifetime_outside_ref || !inside_ref;
        self.record(Some(lifetime.clone()));
    }

    fn visit_node_children(&mut self, node: &SyntaxNode) {
        if self.abort {
            return;
        }
        if AnyRsItemElement::can_cast(node.kind()) {
            // ignore nested items
            return;
        }
        if self.process_fn_pointer_or_fn_trait(node) {
            return;
        }
        self.visit_children(&SyntaxElement::Node(node.clone()));
    }

    fn process_fn_pointer_or_fn_trait(&mut self, node: &SyntaxNode) -> bool {
        let is_fn_pointer = RsFnPointerType::can_cast(node.kind());
        let is_fn_trait =
            RsPath::cast(node.clone()).is_some_and(|path| path.value_parameter_list().is_some());
        if !is_fn_pointer && !is_fn_trait {
            return false;
        }

        // Ignore parameter lifetimes `Fn(&'a i32)` but process path lifetimes
        // `Fn(Self::AssocType<'a>)`
        let element = PsiNode::new(RsNode::from(node.clone()));
        for path in element.descendants_of_type::<PsiNode<RsPath>>(self.db) {
            self.collect_anonymous_lifetimes(&path);
            if let Some(list) = path.type_argument_list(self.db) {
                for lifetime in list.lifetime_list(self.db) {
                    self.record(Some(lifetime));
                }
            }
        }
        true
    }

    fn record(&mut self, lifetime: Option<PsiNode<RsLifetime>>) {
        self.lifetimes
            .push(to_reference_lifetime(&lifetime.typed_name(self.db)));
    }

    fn collect_anonymous_lifetimes(&mut self, path: &PsiNode<RsPath>) {
        if !path.lifetime_arguments(self.db).is_empty() {
            return;
        }
        let resolved = path
            .reference(self.db)
            .and_then(|reference| reference.resolve(self.db))
            .and_then(|resolved| AnyRsGenericDeclaration::from_psi_node(resolved.psi()));
        if let Some(
            declaration @ (AnyRsGenericDeclaration::StructItem(_)
            | AnyRsGenericDeclaration::EnumItem(_)
            | AnyRsGenericDeclaration::TraitItem(_)
            | AnyRsGenericDeclaration::TypeAlias(_)),
        ) = resolved
        {
            for _ in 0..declaration.lifetime_parameters(self.db).len() {
                self.record(None);
            }
        }
    }
}

impl RsRecursiveVisitor for LifetimesCollector<'_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        let SyntaxElement::Node(node) = element else {
            return;
        };
        let kind = node.kind();
        if RsSelfParameter::can_cast(kind) {
            self.visit_self_parameter(node);
            return;
        }
        if RsLifetime::can_cast(kind) {
            if let Some(lifetime) = RsLifetime::cast(node.clone()) {
                self.visit_lifetime(&PsiNode::new(lifetime));
            }
            return;
        }
        if RsRefLikeType::can_cast(kind) {
            self.visit_ref_like_type(node);
        } else if RsTraitType::can_cast(kind) {
            self.visit_trait_type(node);
        }
        if RsTypeReference::can_cast(kind) {
            self.visit_type_reference(node);
            return;
        }
        if RsPath::can_cast(kind) {
            self.visit_path(node);
        }
        self.visit_node_children(node);
    }
}

/// Checks whether named lifetimes are used in a function body, skipping nested items.
struct BodyLifetimeChecker<'db> {
    db: &'db RoverDb,
    lifetimes_used_in_body: bool,
}

impl RsRecursiveVisitor for BodyLifetimeChecker<'_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        let SyntaxElement::Node(node) = element else {
            return;
        };
        if let Some(lifetime) = RsLifetime::cast(node.clone()) {
            let name = Some(PsiNode::new(lifetime)).typed_name(self.db);
            if matches!(name, LifetimeName::Parameter(_)) {
                self.lifetimes_used_in_body = true;
            }
            return;
        }
        // ignore nested items
        if self.lifetimes_used_in_body || AnyRsItemElement::can_cast(node.kind()) {
            return;
        }
        self.visit_children(element);
    }
}

/// Collects the lifetimes of the input and the output types of `fn_`; `None` if the signature
/// contains lifetimes that cannot be reasoned about.
fn collect_lifetimes_from_fn_signature<'db>(
    db: &'db RoverDb,
    fn_: &PsiNode<RsFunction>,
) -> Option<(LifetimesCollector<'db>, LifetimesCollector<'db>)> {
    // these will collect all the lifetimes for references in arg/return types
    let mut input_collector = LifetimesCollector::new(db, true);
    let mut output_collector = LifetimesCollector::new(db, false);

    // extract lifetimes in input argument types
    if let Some(list) = fn_.value_parameter_list(db) {
        if let Some(self_parameter) = list.self_parameter(db) {
            input_collector.accept(&self_parameter);
        }
        for parameter in list.value_parameter_list(db) {
            if let Some(type_reference) = parameter.type_reference(db) {
                input_collector.accept(&type_reference);
            }
        }
    }
    if input_collector.abort {
        return None;
    }

    // extract lifetimes in output type
    if let Some(type_reference) = fn_.ret_type(db).and_then(|ret| ret.type_reference(db)) {
        output_collector.accept(&type_reference);
    }
    if output_collector.abort {
        return None;
    }

    Some((input_collector, output_collector))
}

fn allowed_lifetimes_from(
    db: &RoverDb,
    lifetime_parameters: &[PsiNode<RsLifetimeParameter>],
) -> FxHashSet<ReferenceLifetime> {
    let mut allowed_lifetimes: FxHashSet<ReferenceLifetime> = lifetime_parameters
        .iter()
        .filter(|parameter| parameter.bounds(db).is_empty())
        .filter_map(|parameter| parameter.name(db))
        .map(ReferenceLifetime::Named)
        .collect();
    allowed_lifetimes.insert(ReferenceLifetime::Unnamed);
    allowed_lifetimes.insert(ReferenceLifetime::Static);
    allowed_lifetimes
}

/// Are any lifetimes mentioned in the `where` clause? If yes, we don't try to reason about
/// elision.
fn has_where_lifetimes(db: &RoverDb, where_clause: Option<&PsiNode<RsWhereClause>>) -> bool {
    let Some(where_clause) = where_clause else {
        return false;
    };
    for predicate in where_clause.where_pred_list(db) {
        if predicate.lifetime(db).is_some() {
            return true;
        }

        // a predicate like F: Trait or F: for<'a> Trait<'a>

        // check the type F, it may not contain LT refs
        let mut collector = LifetimesCollector::new(db, false);
        if let Some(type_reference) = predicate.type_reference(db) {
            collector.accept(&type_reference);
        }
        if !collector.lifetimes.is_empty() {
            return true;
        }

        // if the bounds define new lifetimes, they are fine to occur
        let bound_lifetime_params = predicate
            .for_lifetimes(db)
            .map(|lifetimes| lifetimes.lifetime_parameter_list(db))
            .unwrap_or_default();
        let allowed_lifetimes = allowed_lifetimes_from(db, &bound_lifetime_params);
        // now walk the bounds
        if let Some(bounds) = predicate.type_param_bounds(db) {
            for bound in bounds
                .polybound_list(db)
                .iter()
                .filter_map(|polybound| polybound.bound(db))
            {
                collector.accept(&bound);
            }
        }
        // and check that all lifetimes are allowed
        if !collector
            .lifetimes
            .iter()
            .all(|lifetime| allowed_lifetimes.contains(lifetime))
        {
            return true;
        }
    }
    false
}

fn has_named_reference_lifetime(db: &RoverDb, bound: &PsiNode<RsBound>) -> bool {
    let mut collector = LifetimesCollector::new(db, false);
    collector.accept(bound);
    collector
        .lifetimes
        .iter()
        .any(|lifetime| matches!(lifetime, ReferenceLifetime::Named(_)))
}

/// Whether a lifetime is used in `body`.
fn check_lifetimes_used_in_body(db: &RoverDb, body: Option<&PsiNode<RsBlock>>) -> bool {
    let Some(body) = body else {
        return false;
    };
    let mut checker = BodyLifetimeChecker {
        db,
        lifetimes_used_in_body: false,
    };
    checker.visit_element(&SyntaxElement::Node(body.syntax(db)));
    checker.lifetimes_used_in_body
}

/// The lifetime of a `&`-reference.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ReferenceLifetime {
    Unnamed,
    Static,
    Named(SmolStr),
}

fn to_reference_lifetime(name: &LifetimeName) -> ReferenceLifetime {
    match name {
        LifetimeName::Parameter(name) => ReferenceLifetime::Named(name.clone()),
        LifetimeName::Static => ReferenceLifetime::Static,
        LifetimeName::Implicit | LifetimeName::Underscore => ReferenceLifetime::Unnamed,
    }
}

pub trait RsNeedlessLifetimesInspectionRsSelfParameterExt {
    /// Includes:
    /// - `&self` and `&mut self`
    /// - `self: &Self` and `self: &mut Self`
    /// - `self: Box<&Self>`, `self: Rc<&Self>`, `self: Arc<&Self>`, `self: Pin<&Self>`
    /// - `self: Rc<Box<&Self>>` and other combinations
    fn is_ref_like(&self, db: &RoverDb) -> bool;
}

impl RsNeedlessLifetimesInspectionRsSelfParameterExt for PsiNode<RsSelfParameter> {
    fn is_ref_like(&self, db: &RoverDb) -> bool {
        if self.is_ref(db) {
            return true;
        }
        // Ideally, we should check the presence of `&Self` possible wrapped in `Box`, `Arc`, etc,
        // But anything else is anyway not allowed - https://doc.rust-lang.org/error_codes/E0307.html
        let Some(type_reference) = self.type_reference(db) else {
            return false;
        };
        type_reference
            .descendants_of_type_or_self::<PsiNode<RsRefLikeType>>(db)
            .iter()
            .any(|ref_like| ref_like.syntax_node(db).and().is_some())
    }
}

pub trait RsNeedlessLifetimesInspectionRsFunctionExt {
    /// Whether the return type of the function has elided lifetimes that cannot be inferred
    /// from the parameters.
    fn has_missing_lifetimes(&self, db: &RoverDb) -> bool;
}

impl RsNeedlessLifetimesInspectionRsFunctionExt for PsiNode<RsFunction> {
    fn has_missing_lifetimes(&self, db: &RoverDb) -> bool {
        if self.ret_type(db).is_none() {
            return false;
        }
        if self
            .self_parameter(db)
            .is_some_and(|parameter| parameter.is_ref_like(db))
        {
            return false;
        }
        let Some((input_lifetimes, output_lifetimes)) =
            collect_lifetimes_from_fn_signature(db, self)
        else {
            return false;
        };
        output_lifetimes
            .lifetimes
            .iter()
            .any(|lifetime| *lifetime == ReferenceLifetime::Unnamed)
            && input_lifetimes.lifetimes.len() != 1
    }
}
