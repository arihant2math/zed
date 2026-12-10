//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsLookupElementTest.kt

use std::sync::Arc;

use rover_base::stdext::MultiMap;
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    AnyRsMethodOrField, RsNamedElement, RsReferenceElementBase, RsTupleFieldDeclExt,
};
use rover_core::psi::rs_file::RsFile;
use rover_core::resolve::Namespaces;
use rover_core::resolve::processors::AnyScopeEntry;
use rover_core::resolve::scope_entry::SimpleScopeEntry;
use rover_db::RoverDb;
use rover_ide::completion::lookup_elements::{
    CompletionScopeEntry, RsDefaultInsertHandler, create_lookup_element_scope_entry,
};
use rover_ide::completion::rs_common_completion_provider::{
    RsCommonCompletionProvider, RsCompletionContext,
};
use rover_ide::framework::completion::{CompletionResultSet, LookupElement};
use rover_syntax::generated::nodes::RsTupleFieldDecl;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{
    Arg, CorpusRunner, DriverContext, MethodContext, Unsupported,
};

use crate::engine::resolve::innermost_at;

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsLookupElementTest", "check", check);
    runner.register("RsLookupElementTest", "checkInner", check);
    runner.register("RsLookupElementTest", "checkProvider", check_provider);
    runner.register_ported("RsLookupElementTest", "test mod", test_mod);
}

/// The element class `T` of `checkInner<T>`.
#[derive(Clone, Copy)]
enum ElementClass {
    NamedElement,
    TupleFieldDecl,
}

impl ElementClass {
    fn of(ctx: &DriverContext<'_>) -> Result<ElementClass, Unsupported> {
        match ctx.call.type_args.first().map(String::as_str) {
            None | Some("RsNamedElement") => Ok(ElementClass::NamedElement),
            Some("RsTupleFieldDecl") => Ok(ElementClass::TupleFieldDecl),
            Some(other) => Err(Unsupported::new(format!(
                "`checkInner` with an unsupported element class `{other}`"
            ))),
        }
    }

    fn accepts(self, node: &PsiNode<RsNode>) -> bool {
        match self {
            ElementClass::NamedElement => AnyRsNamedElement::from_psi_node(node.clone()).is_some(),
            ElementClass::TupleFieldDecl => node.cast::<RsTupleFieldDecl>().is_some(),
        }
    }

    fn name(self, db: &RoverDb, node: &PsiNode<RsNode>) -> Option<smol_str::SmolStr> {
        match self {
            ElementClass::NamedElement => AnyRsNamedElement::from_psi_node(node.clone())?.name(db),
            ElementClass::TupleFieldDecl => node.cast::<RsTupleFieldDecl>()?.name(db),
        }
    }
}

/// The expected presentation of a lookup element.
struct Presentation<'a> {
    tail_text: Option<&'a str>,
    type_text: Option<&'a str>,
    is_bold: bool,
    is_strikeout: bool,
}

impl<'a> Presentation<'a> {
    fn of(ctx: &'a DriverContext<'_>) -> Result<Presentation<'a>, Unsupported> {
        let text = |name: &str| match ctx.call.named(name) {
            None => Ok(None),
            Some(Arg::Literal { value }) if value.is_null() => Ok(None),
            Some(arg) => arg.as_str().map(Some).ok_or_else(|| {
                Unsupported::new(format!("`{name}` of `{}` is not a string", ctx.call.callee))
            }),
        };
        Ok(Presentation {
            tail_text: text("tailText")?,
            type_text: text("typeText")?,
            is_bold: ctx.call.named_bool("isBold").unwrap_or(false),
            is_strikeout: ctx.call.named_bool("isStrikeout").unwrap_or(false),
        })
    }

    /// `checkLookupPresentation`.
    #[track_caller]
    fn check(&self, lookup: &LookupElement) {
        assert!(lookup.icon().is_some(), "Item icon should be not null");
        assert_eq!(self.tail_text, lookup.tail_text(), "Tail text mismatch");
        assert_eq!(self.type_text, lookup.type_text(), "Type text mismatch");
        assert_eq!(
            self.is_bold,
            lookup.is_bold(),
            "Bold text attribute mismatch"
        );
        assert_eq!(
            self.is_strikeout,
            lookup.is_strikeout(),
            "Strikeout text attribute mismatch"
        );
    }
}

/// `check(code, ...)` and `checkInner<T>(code, ...)`: the presentation of the lookup element
/// of the `T` at the `//^` marker.
fn check(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let class = ElementClass::of(ctx)?;
    let code = ctx.call.string(0)?;
    let presentation = Presentation::of(ctx)?;
    ctx.base().run(|fixture| {
        if code.contains("//-") {
            fixture.create_and_open_file_with_caret_marker(&file_tree_from_text(code));
        } else {
            fixture.inline_file(code, "main.rs");
        }
        let element = find_element_in_editor(fixture, class);
        let db = fixture.db();
        let name = class
            .name(db, &element)
            .expect("the element at the marker has a name");
        let element = AnyRsElement::from_psi_node(element).expect("a Rust element");
        let entry = SimpleScopeEntry::new(name, element, Namespaces::TYPES_N_VALUES);
        let lookup = create_lookup_element_scope_entry(
            db,
            CompletionScopeEntry::Scope(AnyScopeEntry::from(entry)),
            &RsCompletionContext::new(db, None, None, false),
            None,
            Arc::new(RsDefaultInsertHandler),
        );
        presentation.check(&lookup);
    });
    Ok(())
}

/// `checkProvider(code, ...)`: the presentation of the lookup element `RsCommonCompletionProvider`
/// adds for the reference at the `//^` marker.
fn check_provider(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let presentation = Presentation::of(ctx)?;
    ctx.base().run(|fixture| {
        fixture.inline_file(code, "main.rs");
        let marker = fixture.find_marker("^");
        assert!(marker.data.is_empty(), "Did not expect marker data");
        let db = fixture.db();
        let reference = innermost_at(db, fixture.file_id(), marker.offset, |it| {
            it.is_reference_element()
        })
        .expect("the opened file is a Rust file")
        .expect("No reference element at the marker");
        let reference_name = reference.reference_name(db);
        let element = AnyRsElement::from_psi_node(reference.clone()).expect("a Rust element");
        let context = RsCompletionContext::new(db, Some(element.clone()), None, false);

        let mut result = CompletionResultSet::new("");
        RsCommonCompletionProvider::add_completion_variants(
            db,
            &element,
            &mut result,
            &context,
            &mut MultiMap::new(),
        );
        if let Some(method_or_field) = AnyRsMethodOrField::from_psi_node(reference) {
            RsCommonCompletionProvider::add_method_and_field_completion(
                db,
                &method_or_field,
                &mut result,
                &context,
            );
        }

        let lookups: Vec<LookupElement> = result
            .finish()
            .into_iter()
            .map(|it| it.element)
            .filter(|lookup| {
                let name = lookup.psi_element().and_then(|key| {
                    let node =
                        PsiNode::<RsNode>::from_file_ptr(db, key.tree_id.file_id()?, key.ptr)?;
                    AnyRsNamedElement::from_psi_node(node)?.name(db)
                });
                name.is_some() && name == reference_name
            })
            .collect();
        let [lookup] = lookups.as_slice() else {
            panic!(
                "Expected a single lookup element named `{}`, got {}",
                reference_name.as_deref().unwrap_or_default(),
                lookups.len()
            );
        };
        presentation.check(lookup);
    });
    Ok(())
}

#[track_caller]
fn find_element_in_editor(fixture: &TestFixture, class: ElementClass) -> PsiNode<RsNode> {
    let marker = fixture.find_marker("^");
    assert!(marker.data.is_empty(), "Did not expect marker data");
    innermost_at(fixture.db(), fixture.file_id(), marker.offset, |it| {
        class.accepts(it)
    })
    .expect("the opened file is a Rust file")
    .expect("No element of the expected class at the marker")
}

fn test_mod(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let file_id = fixture.configure_by_text_named("foo.rs", "");
        let db = fixture.db();
        let file = RsFile::from_file_id(db, file_id).expect("a Rust file");
        let element = AnyRsElement::from_psi_node(file.psi()).expect("a file is an element");
        let entry = SimpleScopeEntry::new("foo".into(), element, Namespaces::TYPES);
        let lookup = create_lookup_element_scope_entry(
            db,
            CompletionScopeEntry::Scope(AnyScopeEntry::from(entry)),
            &RsCompletionContext::new(db, None, None, false),
            None,
            Arc::new(RsDefaultInsertHandler),
        );
        assert!(lookup.icon().is_some());
        assert_eq!("foo", lookup.presentable_text());
    });
}
