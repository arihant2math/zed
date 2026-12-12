//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/TypeRendering.kt

use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::toolchain::RustChannel;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTraitItem;
use rustc_hash::FxHashSet;

use crate::import::import_candidates_collector::ImportCandidatesCollector;
use crate::import::import_context::{ImportContext, Type};
use crate::psi::RsStability;
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiNode};
use crate::psi::ext::{
    AnyRsGenericParameter, AnyRsQualifiedNamedElement, RsDocAndAttributeOwnerExt, RsElementExt,
    RsGenericDeclaration, RsGenericDeclarationExt, RsNamedElement, RsQualifiedNamedElementExt,
    RsTraitItemExt, RsTraitOrImpl, RsUnsafetyOwner,
};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{Const, ConstKind};
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::regions::region::Region;
use crate::types::substitution::Substitution;
use crate::types::ty::{Ty, TyAdt, TyInfer, TyKind, TyProjection, Unsafety};
use crate::utils::evaluation::const_expr_evaluator::ConstExprEvaluatorRsExprExt;

const MAX_SHORT_TYPE_LEN: usize = 50;

const UNKNOWN: &str = "<unknown>";
const ANONYMOUS: &str = "<anonymous>";
const UNKNOWN_LIFETIME: &str = "'<unknown>";
const INTEGER: &str = "{integer}";
const FLOAT: &str = "{float}";

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn angle_bracketed(args: &[String]) -> String {
    if args.is_empty() {
        String::new()
    } else {
        format!("<{}>", args.join(", "))
    }
}

pub trait TypeRenderingExt {
    /// Renders the type the way it is shown to users. `level` limits the nesting depth; deeper
    /// types are elided as `…`.
    #[allow(clippy::too_many_arguments)]
    fn render(
        &self,
        db: &RoverDb,
        context: Option<&AnyRsElement>,
        level: usize,
        unknown: &str,
        anonymous: &str,
        unknown_lifetime: &str,
        unknown_const: &str,
        integer: &str,
        float: &str,
        use_qualified_name: &FxHashSet<AnyRsQualifiedNamedElement>,
        include_type_arguments: bool,
        include_lifetime_arguments: bool,
        use_alias_names: bool,
        skip_unchanged_default_generic_arguments: bool,
    ) -> String;

    /// Renders the type so that the text can be inserted into source code: unknown and inference
    /// parts become `_`.
    #[allow(clippy::too_many_arguments)]
    fn render_insertion_safe(
        &self,
        db: &RoverDb,
        context: Option<&AnyRsElement>,
        level: usize,
        use_qualified_name: &FxHashSet<AnyRsQualifiedNamedElement>,
        include_type_arguments: bool,
        include_lifetime_arguments: bool,
        use_alias_names: bool,
        skip_unchanged_default_generic_arguments: bool,
    ) -> String;

    fn render_insertion_safe_default(&self, db: &RoverDb) -> String {
        self.render_insertion_safe(
            db,
            None,
            usize::MAX,
            &FxHashSet::default(),
            true,
            false,
            true,
            true,
        )
    }

    /// The deepest rendering of the type that still fits into `MAX_SHORT_TYPE_LEN` characters.
    fn short_presentable_text(&self, db: &RoverDb) -> String;
}

impl TypeRenderingExt for Ty {
    fn render(
        &self,
        db: &RoverDb,
        context: Option<&AnyRsElement>,
        level: usize,
        unknown: &str,
        anonymous: &str,
        unknown_lifetime: &str,
        unknown_const: &str,
        integer: &str,
        float: &str,
        use_qualified_name: &FxHashSet<AnyRsQualifiedNamedElement>,
        include_type_arguments: bool,
        include_lifetime_arguments: bool,
        use_alias_names: bool,
        skip_unchanged_default_generic_arguments: bool,
    ) -> String {
        TypeRenderer {
            db,
            context,
            unknown,
            anonymous,
            unknown_lifetime,
            unknown_const,
            integer,
            float,
            use_qualified_name,
            include_type_arguments,
            include_lifetime_arguments,
            use_alias_names,
            skip_unchanged_default_generic_arguments,
        }
        .render_ty(self, level)
    }

    fn render_insertion_safe(
        &self,
        db: &RoverDb,
        context: Option<&AnyRsElement>,
        level: usize,
        use_qualified_name: &FxHashSet<AnyRsQualifiedNamedElement>,
        include_type_arguments: bool,
        include_lifetime_arguments: bool,
        use_alias_names: bool,
        skip_unchanged_default_generic_arguments: bool,
    ) -> String {
        TypeRenderer {
            db,
            context,
            unknown: "_",
            anonymous: "_",
            unknown_lifetime: "'_",
            unknown_const: "{}",
            integer: "_",
            float: "_",
            use_qualified_name,
            include_type_arguments,
            include_lifetime_arguments,
            use_alias_names,
            skip_unchanged_default_generic_arguments,
        }
        .render_ty(self, level)
    }

    fn short_presentable_text(&self, db: &RoverDb) -> String {
        let render_at = |level| {
            self.render(
                db,
                None,
                level,
                "?",
                ANONYMOUS,
                UNKNOWN_LIFETIME,
                UNKNOWN,
                INTEGER,
                FLOAT,
                &FxHashSet::default(),
                true,
                false,
                true,
                true,
            )
        };
        let mut result = render_at(1);
        for level in 2.. {
            let current = render_at(level);
            if current == result || utf16_len(&current) > MAX_SHORT_TYPE_LEN {
                break;
            }
            result = current;
        }
        result
    }
}

type RenderFn<'r> = &'r dyn Fn(&Ty) -> String;

struct TypeRenderer<'a> {
    db: &'a RoverDb,
    context: Option<&'a AnyRsElement>,
    unknown: &'a str,
    anonymous: &'a str,
    unknown_lifetime: &'a str,
    unknown_const: &'a str,
    integer: &'a str,
    float: &'a str,
    use_qualified_name: &'a FxHashSet<AnyRsQualifiedNamedElement>,
    include_type_arguments: bool,
    include_lifetime_arguments: bool,
    use_alias_names: bool,
    skip_unchanged_default_generic_arguments: bool,
}

impl TypeRenderer<'_> {
    fn render_ty(&self, ty: &Ty, level: usize) -> String {
        if ty.is_unknown() {
            return self.unknown.to_owned();
        }

        if level == 0 {
            return "…".to_owned();
        }

        let render = |sub_ty: &Ty| self.render_ty(sub_ty, level - 1);
        let render: RenderFn<'_> = &render;

        if let Some(aliased_by) = ty.aliased_by()
            && self.use_alias_names
        {
            return self.format_bound_element(aliased_by, render);
        }

        match ty.kind() {
            TyKind::Unknown => self.unknown.to_owned(),
            TyKind::Bool(_) => "bool".to_owned(),
            TyKind::Char(_) => "char".to_owned(),
            TyKind::Unit(_) => "()".to_owned(),
            TyKind::Never => "!".to_owned(),
            TyKind::Str(_) => "str".to_owned(),
            TyKind::Integer(it, _) => it.name().to_owned(),
            TyKind::Float(it, _) => it.name().to_owned(),
            TyKind::FunctionDef(it) => {
                let name = it.def.name(self.db);
                self.format_function_def(
                    name.as_deref(),
                    it.fn_sig.unsafety,
                    &it.fn_sig.param_types,
                    &it.fn_sig.ret_type,
                    render,
                )
            }
            TyKind::FunctionPointer(it) => self.format_fn_like(
                "fn",
                it.fn_sig.unsafety,
                &it.fn_sig.param_types,
                &it.fn_sig.ret_type,
                render,
            ),
            TyKind::Closure(it) => self.format_fn_like(
                "fn",
                it.fn_sig.unsafety,
                &it.fn_sig.param_types,
                &it.fn_sig.ret_type,
                render,
            ),
            TyKind::Slice(it) => format!("[{}]", render(&it.element_type)),
            TyKind::Tuple(it) => match it.types.as_slice() {
                [single] => format!("({},)", render(single)),
                types => format!(
                    "({})",
                    types.iter().map(render).collect::<Vec<_>>().join(", ")
                ),
            },
            TyKind::Array(it) => format!(
                "[{}; {}]",
                render(&it.base),
                self.render_const(&it.const_, false)
            ),
            TyKind::Reference(it) => {
                let mut result = String::from("&");
                if self.include_lifetime_arguments
                    && matches!(it.region, Region::ReEarlyBound(_) | Region::ReStatic)
                {
                    result.push_str(&self.render_region(&it.region));
                    result.push(' ');
                }
                if it.mutability.is_mut() {
                    result.push_str("mut ");
                }
                result.push_str(&self.render_ty(&it.referenced, level));
                result
            }
            TyKind::Pointer(it) => format!(
                "*{} {}",
                if it.mutability.is_mut() {
                    "mut"
                } else {
                    "const"
                },
                render(&it.referenced)
            ),
            TyKind::TypeParameter(it) => it
                .name(self.db)
                .map_or_else(|| self.anonymous.to_owned(), |it| it.to_string()),
            TyKind::Projection(it) => {
                let Some(trait_name) = it.trait_.element.name(self.db) else {
                    return self.anonymous.to_owned();
                };
                let mut result = String::new();
                if it.type_.is_self() {
                    result.push_str("Self::");
                } else {
                    result.push('<');
                    result.push_str(&it.type_.render(
                        self.db,
                        None,
                        usize::MAX,
                        UNKNOWN,
                        ANONYMOUS,
                        UNKNOWN_LIFETIME,
                        UNKNOWN,
                        INTEGER,
                        FLOAT,
                        &FxHashSet::default(),
                        true,
                        false,
                        false,
                        false,
                    ));
                    result.push_str(" as ");
                    result.push_str(&trait_name);
                    if self.include_type_arguments {
                        result.push_str(&self.format_trait_generics(&it.trait_, render, false));
                    }
                    result.push_str(">::");
                }
                match it.target.element.name(self.db) {
                    Some(name) => result.push_str(&name),
                    None => result.push_str("null"),
                }
                if self.include_type_arguments {
                    result.push_str(&self.format_projection_generics(it, render));
                }
                result
            }
            TyKind::TraitObject(it) => format!(
                "dyn {}",
                it.traits
                    .iter()
                    .map(|it| self.format_trait(it, render))
                    .collect::<Vec<_>>()
                    .join("+")
            ),
            TyKind::Anon(it) => format!(
                "impl {}",
                it.traits
                    .iter()
                    .map(|it| self.format_trait(it, render))
                    .collect::<Vec<_>>()
                    .join("+")
            ),
            TyKind::Adt(it) => {
                let Some(mut result) = self.get_name(&it.item) else {
                    return self.anonymous.to_owned();
                };
                if self.include_type_arguments {
                    result.push_str(&self.format_adt_generics(it, render));
                }
                result
            }
            TyKind::Infer(it) => match it {
                TyInfer::TyVar(_) => "_".to_owned(),
                TyInfer::IntVar(_) => self.integer.to_owned(),
                TyInfer::FloatVar(_) => self.float.to_owned(),
            },
            TyKind::Placeholder(_) => "_".to_owned(),
            TyKind::FreshInfer(_) => "<fresh>".to_owned(),
        }
    }

    fn render_region(&self, region: &Region) -> String {
        match region {
            Region::ReUnknown => self.unknown_lifetime.to_owned(),
            Region::ReStatic => "'static".to_owned(),
            Region::ReEarlyBound(it) => it
                .parameter
                .name(self.db)
                .map_or_else(|| UNKNOWN.to_owned(), |it| it.to_string()),
        }
    }

    fn render_const(&self, const_: &Const, wrap_parameter_in_braces: bool) -> String {
        match const_.kind() {
            ConstKind::Value(it) => it.to_string(),
            ConstKind::ConstParameter(it) => {
                let name = it
                    .parameter
                    .name(self.db)
                    .map_or_else(|| UNKNOWN.to_owned(), |it| it.to_string());
                if wrap_parameter_in_braces {
                    format!("{{ {name} }}")
                } else {
                    name
                }
            }
            _ => self.unknown_const.to_owned(),
        }
    }

    fn format_fn_like(
        &self,
        fn_type: &str,
        unsafety: Unsafety,
        param_types: &[Ty],
        ret_type: &Ty,
        render: RenderFn<'_>,
    ) -> String {
        let mut sb = String::new();
        self.build_fn_like_string(&mut sb, fn_type, unsafety, param_types, ret_type, render);
        sb
    }

    fn format_function_def(
        &self,
        name: Option<&str>,
        unsafety: Unsafety,
        param_types: &[Ty],
        ret_type: &Ty,
        render: RenderFn<'_>,
    ) -> String {
        let mut sb = String::new();
        self.build_fn_like_string(&mut sb, "fn", unsafety, param_types, ret_type, render);
        if let Some(name) = name {
            sb.push_str(" {");
            sb.push_str(name);
            sb.push('}');
        }
        sb
    }

    fn build_fn_like_string(
        &self,
        sb: &mut String,
        fn_type: &str,
        unsafety: Unsafety,
        param_types: &[Ty],
        ret_type: &Ty,
        render: RenderFn<'_>,
    ) {
        if unsafety == Unsafety::Unsafe {
            sb.push_str("unsafe ");
        }
        sb.push_str(fn_type);
        sb.push('(');
        for (i, param_type) in param_types.iter().enumerate() {
            if i > 0 {
                sb.push_str(", ");
            }
            sb.push_str(&render(param_type));
        }
        sb.push(')');
        if !ret_type.is_unit() {
            sb.push_str(" -> ");
            sb.push_str(&render(ret_type));
        }
    }

    fn format_trait(
        &self,
        trait_: &BoundElement<PsiNode<RsTraitItem>>,
        render: RenderFn<'_>,
    ) -> String {
        let Some(name) = trait_.element.name(self.db) else {
            return self.anonymous.to_owned();
        };
        let lang_attribute = trait_.element.lang_attribute(self.db);
        if matches!(lang_attribute.as_deref(), Some("fn" | "fn_once" | "fn_mut")) {
            let type_parameters = trait_.element.type_parameters(self.db);
            let param_types = match type_parameters.as_slice() {
                [it] => match trait_.subst.get_rs_type_parameter(self.db, it) {
                    Some(ty) => match ty.kind() {
                        TyKind::Tuple(tuple) => Some(&tuple.types),
                        _ => None,
                    },
                    None => None,
                },
                _ => None,
            };
            let Some(param_types) = param_types else {
                return self.unknown.to_owned();
            };
            let ret_type = trait_
                .assoc
                .iter()
                .find(|(key, _)| key.name(self.db).as_deref() == Some("Output"))
                .map_or_else(Ty::unit, |(_, value)| value.clone());
            self.format_fn_like(
                &name,
                Unsafety::from_boolean(trait_.element.is_unsafe(self.db)),
                param_types,
                &ret_type,
                render,
            )
        } else {
            let mut result = name.to_string();
            if self.include_type_arguments {
                result.push_str(&self.format_trait_generics(trait_, render, true));
            }
            result
        }
    }

    fn format_adt_generics(&self, adt: &TyAdt, render: RenderFn<'_>) -> String {
        let visible_types =
            self.format_generics(&adt.item, &adt.type_parameter_values(self.db), render);
        angle_bracketed(&visible_types)
    }

    fn format_projection_generics(
        &self,
        projection: &TyProjection,
        render: RenderFn<'_>,
    ) -> String {
        let visible_types = self.format_generics(
            &projection.target.element,
            projection.type_parameter_values(),
            render,
        );
        angle_bracketed(&visible_types)
    }

    fn format_trait_generics(
        &self,
        trait_: &BoundElement<PsiNode<RsTraitItem>>,
        render: RenderFn<'_>,
        include_assoc: bool,
    ) -> String {
        let mut visible_types = self.format_bound_element_generics(trait_, render);
        if include_assoc {
            for assoc in trait_.element.associated_types_transitively(self.db) {
                let Some(name) = assoc.name(self.db) else {
                    continue;
                };
                let value = trait_
                    .assoc
                    .get(&assoc)
                    .cloned()
                    .unwrap_or_else(Ty::unknown);
                visible_types.push(format!("{name}={}", render(&value)));
            }
        }
        angle_bracketed(&visible_types)
    }

    fn format_bound_element<T>(
        &self,
        bound_element: &BoundElement<T>,
        render: RenderFn<'_>,
    ) -> String
    where
        T: RsGenericDeclaration + RsNamedElement,
    {
        let Some(mut result) = self.get_name(&bound_element.element) else {
            return self.anonymous.to_owned();
        };
        let visible_types = self.format_bound_element_generics(bound_element, render);
        result.push_str(&angle_bracketed(&visible_types));
        result
    }

    fn format_bound_element_generics<T: RsGenericDeclaration>(
        &self,
        bound_element: &BoundElement<T>,
        render: RenderFn<'_>,
    ) -> Vec<String> {
        self.format_generics(&bound_element.element, &bound_element.subst, render)
    }

    fn format_generics<D: RsGenericDeclaration + ?Sized>(
        &self,
        declaration: &D,
        subst: &Substitution,
        render: RenderFn<'_>,
    ) -> Vec<String> {
        let db = self.db;
        let mut rendered_list = Vec::new();
        let mut non_default_param_found = false;
        for parameter in declaration
            .get_generic_parameters(db, true, true, true)
            .iter()
            .rev()
        {
            if !non_default_param_found
                && (self.skip_unchanged_default_generic_arguments
                    || is_hidden_unstable_type_parameter(db, parameter))
            {
                let is_unchanged_default = match parameter {
                    AnyRsGenericParameter::TypeParameter(it) => {
                        it.type_reference(db).is_some_and(|default| {
                            default
                                .norm_type(db)
                                .is_equivalent_to(subst.get_rs_type_parameter(db, it))
                        })
                    }
                    AnyRsGenericParameter::ConstParameter(it) => it.expr(db).is_some_and(|expr| {
                        let expected_ty = it
                            .type_reference(db)
                            .map_or_else(Ty::unknown, |it| it.norm_type(db));
                        Some(&expr.evaluate(db, &expected_ty, None))
                            == subst.get_rs_const_parameter(db, it)
                    }),
                    AnyRsGenericParameter::LifetimeParameter(_) => false,
                };
                if is_unchanged_default {
                    continue;
                }
                non_default_param_found = true;
            }

            let rendered = match parameter {
                AnyRsGenericParameter::LifetimeParameter(it) => {
                    if !self.include_lifetime_arguments {
                        continue;
                    }
                    let region = subst
                        .get_rs_lifetime_parameter(db, it)
                        .unwrap_or(&Region::ReUnknown);
                    self.render_region(region)
                }
                AnyRsGenericParameter::TypeParameter(it) => {
                    let ty = subst
                        .get_rs_type_parameter(db, it)
                        .cloned()
                        .unwrap_or_else(Ty::unknown);
                    render(&ty)
                }
                AnyRsGenericParameter::ConstParameter(it) => {
                    let const_ = subst
                        .get_rs_const_parameter(db, it)
                        .cloned()
                        .unwrap_or_else(Const::unknown);
                    self.render_const(&const_, true)
                }
            };
            rendered_list.push(rendered);
        }
        rendered_list.reverse();
        rendered_list
    }

    fn get_name<E: RsNamedElement + ?Sized>(&self, element: &E) -> Option<String> {
        let qualified = AnyRsQualifiedNamedElement::from_psi_node(element.psi())
            .filter(|it| self.use_qualified_name.contains(it));
        let Some(qualified) = qualified else {
            return element.name(self.db).map(|it| it.to_string());
        };
        let candidate = self.context.and_then(|context| {
            let import_context =
                ImportContext::from_rs_element(self.db, context, Type::Other, None)?;
            ImportCandidatesCollector::find_import_candidate(self.db, &import_context, &qualified)
        });
        match candidate {
            Some(candidate) => Some(candidate.info.use_path().to_owned()),
            None => qualified.qualified_name(self.db),
        }
    }
}

/// Whether `parameter` is a type parameter of a stdlib item marked `#[unstable]` while the
/// toolchain is stable, i.e. a parameter users can't name, so its default argument stays implicit.
fn is_hidden_unstable_type_parameter(db: &RoverDb, parameter: &AnyRsGenericParameter) -> bool {
    let AnyRsGenericParameter::TypeParameter(parameter) = parameter else {
        return false;
    };
    if parameter.type_reference(db).is_none()
        || parameter.containing_crate(db).origin() != PackageOrigin::Stdlib
        || parameter.query_attributes(db).stability(db) != Some(RsStability::Unstable)
    {
        return false;
    }
    parameter
        .cargo_project(db)
        .and_then(|project| Some(project.rustc_info()?.version.as_ref()?.channel))
        .is_some_and(|channel| matches!(channel, RustChannel::Stable | RustChannel::Beta))
}
