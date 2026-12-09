//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/type/RsImplicitTraitsTest.kt

use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode};
use rover_core::psi::ext::*;
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_file::RsFile;
use rover_core::resolve::Namespaces;
use rover_core::resolve::impl_lookup::ImplLookup;
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt;
use rover_core::types::trait_ref::TraitRef;
use rover_core::types::ty::{TyFloat, TyInteger};
use rover_syntax::generated::nodes::{RsTraitItem, RsTypeReference};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use crate::engine::types::render;
use crate::psi_util::find_element_in_editor;

fn do_test(ctx: &DriverContext<'_>, code: &str) {
    let full_test_code = format!(
        r#"
            #[lang = "sized"]  pub trait Sized {{}}
            #[lang = "copy"]   pub trait Copy {{}}
            #[lang = "unsize"] pub trait Unsize<T: ?Sized> {{}}
            #[lang = "sync"]   pub unsafe auto trait Sync {{}}

            {code}
        "#
    );
    ctx.base().run(|fixture| {
        let file_id = fixture.inline_file(&full_test_code, "main.rs");
        let db = fixture.db();
        let type_ref = find_element_in_editor::<RsTypeReference>(fixture);
        let data = fixture.find_marker("^").data;
        let (trait_name, must_have_impl) = match data.strip_prefix('!') {
            Some(name) => (name, false),
            None => (data.as_str(), true),
        };

        let lookup = ImplLookup::relative_to(db, &type_ref);
        let file = RsFile::from_file_id(db, file_id)
            .and_then(|it| AnyRsElement::from_psi_node(it.psi()))
            .expect("the opened file is a Rust file");
        let trait_path = RsCodeFragmentFactory::new(db)
            .create_path(trait_name, &file, PathParsingMode::Type, Namespaces::TYPES)
            .unwrap_or_else(|| panic!("Cannot parse path `{trait_name}`"));
        let trait_ = trait_path
            .reference(db)
            .and_then(|it| it.advanced_resolve(db))
            .and_then(|it| it.downcast::<PsiNode<RsTraitItem>>())
            .expect("Cannot resolve path `traitName` to a trait");
        let raw_type = type_ref.raw_type(db);
        let has_impl = lookup.can_select(&TraitRef::new(raw_type.clone(), trait_), 0);

        if must_have_impl {
            assert!(
                has_impl,
                "The trait `{trait_name}` must be implemented for the type `{}`, but it actually doesn't",
                render(db, &raw_type)
            );
        } else {
            assert!(
                !has_impl,
                "The trait `{trait_name}` must NOT be implemented for the type `{}`, but it is actually implemented",
                render(db, &raw_type)
            );
        }
    });
}

fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    do_test(ctx, ctx.call.string(0)?);
    Ok(())
}

/// `checkPrimitiveTypes(traitName)`: every primitive type implements the trait.
fn check_primitive_types(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let trait_name = ctx.call.string(0)?;
    let types = ["bool", "char", "()", "!"]
        .into_iter()
        .chain(TyInteger::VALUES.into_iter().map(TyInteger::name))
        .chain(TyFloat::VALUES.into_iter().map(TyFloat::name));
    for ty in types {
        do_test(
            ctx,
            &format!(
                "
                fn foo() -> {ty} {{ unimplemented!() }}
                          //^ {trait_name}
            "
            ),
        );
    }
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsImplicitTraitsTest", "doTest", do_test_driver);
    runner.register(
        "RsImplicitTraitsTest",
        "checkPrimitiveTypes",
        check_primitive_types,
    );
}
