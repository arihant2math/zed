//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/TypeRendering.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTraitItem;
use rustc_hash::FxHashSet;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{AnyRsQualifiedNamedElement, RsGenericDeclaration, RsNamedElement};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::Const;
use crate::types::regions::region::Region;
use crate::types::substitution::Substitution;
use crate::types::ty::{Ty, TyAdt, TyProjection, Unsafety};

const MAX_SHORT_TYPE_LEN: usize = 50;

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
        todo!()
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
        todo!()
    }

    fn render_region(&self, region: &Region) -> String {
        todo!()
    }

    fn render_const(&self, const_: &Const, wrap_parameter_in_braces: bool) -> String {
        todo!()
    }

    fn format_fn_like(
        &self,
        fn_type: &str,
        unsafety: Unsafety,
        param_types: &[Ty],
        ret_type: &Ty,
        render: RenderFn<'_>,
    ) -> String {
        todo!()
    }

    fn format_function_def(
        &self,
        name: Option<&str>,
        unsafety: Unsafety,
        param_types: &[Ty],
        ret_type: &Ty,
        render: RenderFn<'_>,
    ) -> String {
        todo!()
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
        todo!()
    }

    fn format_trait(
        &self,
        trait_: &BoundElement<PsiNode<RsTraitItem>>,
        render: RenderFn<'_>,
    ) -> String {
        todo!()
    }

    fn format_adt_generics(&self, adt: &TyAdt, render: RenderFn<'_>) -> String {
        todo!()
    }

    fn format_projection_generics(
        &self,
        projection: &TyProjection,
        render: RenderFn<'_>,
    ) -> String {
        todo!()
    }

    fn format_trait_generics(
        &self,
        trait_: &BoundElement<PsiNode<RsTraitItem>>,
        render: RenderFn<'_>,
        include_assoc: bool,
    ) -> String {
        todo!()
    }

    fn format_bound_element<T>(
        &self,
        bound_element: &BoundElement<T>,
        render: RenderFn<'_>,
    ) -> String
    where
        T: RsGenericDeclaration + RsNamedElement,
    {
        todo!()
    }

    fn format_bound_element_generics<T: RsGenericDeclaration>(
        &self,
        bound_element: &BoundElement<T>,
        render: RenderFn<'_>,
    ) -> Vec<String> {
        todo!()
    }

    fn format_generics<D: RsGenericDeclaration + ?Sized>(
        &self,
        declaration: &D,
        subst: &Substitution,
        render: RenderFn<'_>,
    ) -> Vec<String> {
        todo!()
    }

    fn get_name<E: RsNamedElement + ?Sized>(&self, element: &E) -> Option<String> {
        todo!()
    }
}
