//! Values cached for one file must not keep stub-backed nodes of another file whose stub
//! tree changed (QA round 4, Q4.5 edit-loop stress).

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsInferenceContextOwner, RsNamedElement, RsReferenceElement};
use rover_core::psi::openapiext::psi::{TreeStatus, process_elements_with_macros};
use rover_core::types::extensions::{ExtensionsPsiElementExt, self_inference_result};
use rover_db::{Change, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsMethodCall};
use rover_syntax::text_edit::TextEdit;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::RsTestBase;

use crate::engine::RoverEngine;

fn offset_of(db: &RoverDb, file: FileId, needle: &str) -> TextSize {
    let text = db.file_text(file).unwrap();
    let offset = text
        .find(needle)
        .unwrap_or_else(|| panic!("no `{needle}` in\n{text}"));
    TextSize::new(offset as u32)
}

/// Infers the types of every function of `file`, including the functions expanded from
/// macro calls, and checks that every reference resolves to a node of the current version of
/// its file. Returns the number of functions.
fn analyze(db: &RoverDb, file: FileId) -> usize {
    let root = PsiNode::new(RsNode::from(db.rust_syntax(file).unwrap()));
    let mut functions = 0;
    process_elements_with_macros(db, &root, |node: &PsiNode<RsNode>| {
        if node.kind() == SyntaxKind::FUNCTION {
            let function = node.cast::<RsFunction>().unwrap();
            self_inference_result(db, &AnyRsInferenceContextOwner::from(function));
            functions += 1;
        }
        if node.is_reference_element()
            && let Some(target) = node.reference(db).and_then(|it| it.resolve(db))
        {
            assert!(
                target.psi().try_syntax(db).is_some(),
                "{node:?} resolves to the stale {target:?}"
            );
        }
        TreeStatus::VisitChildren
    });
    functions
}

/// Applies `edits` (text to find in the trait file and the text to insert before it) to the
/// trait file one after another, analyzing the other file after each of them, then undoes
/// them in reverse order, analyzing it again after each step.
fn check_edits_of_trait_file(user: &str, edits: &[(&str, &str)]) {
    RsTestBase::new().run_with_hooks(Arc::new(RoverEngine::new()), |fixture| {
        fixture.create_file_tree(&file_tree_from_text(&format!(
            "
            //- main.rs
            mod de;
            mod private;
            //- de.rs
            pub enum Unexpected {{ Bytes(u8), Other }}
            impl Unexpected {{
                pub fn describe(&self) -> &'static str {{
                    match self {{ Unexpected::Bytes(_) => \"byte array\", Unexpected::Other => \"other\" }}
                }}
            }}
            pub trait Expected {{ fn expected(&self) -> u8 {{ 0 }} }}
            pub trait Visitor<'de>: Sized where Self: Expected {{
                type Value;
                fn visit_u8(self, v: u8) -> Option<Self::Value> {{ None }}
            }}
            //- private.rs
            {user}
            ",
        )));
        let db = fixture.db().clone();
        let de = fixture.find_file_in_temp_dir("de.rs").unwrap();
        let private = fixture.find_file_in_temp_dir("private.rs").unwrap();
        let functions = analyze(&db, private);
        let mut undo = Vec::new();
        for (at, insert) in edits {
            let offset = offset_of(&db, de, at);
            apply(&db, de, TextEdit::insert(offset, *insert));
            undo.push(TextRange::at(offset, TextSize::of(*insert)));
            assert_eq!(analyze(&db, private), functions);
        }
        for range in undo.into_iter().rev() {
            apply(&db, de, TextEdit::delete(range));
            assert_eq!(analyze(&db, private), functions);
        }
    });
}

fn apply(db: &RoverDb, file: FileId, edit: TextEdit) {
    db.apply_change(Change::new().edit_file(file, edit).clone())
        .unwrap();
}

/// A function expanded from a macro call of a workspace crate, with a bound on a trait of
/// another workspace file: the bounds cached for it must go with the trait's file version.
const EXPANDED_BOUND: &str = "
use crate::de::{Expected, Visitor};
macro_rules! forward {
    ($($name:ident)*) => {
        $(
            pub fn $name<'de, V>(self, visitor: V) -> Option<V::Value>
            where
                V: Visitor<'de>,
            {
                visitor.visit_u8(1)
            }
        )*
    };
}
pub struct Content;
impl Content {
    forward! { deserialize_any deserialize_u8 }
}
";

/// Like [`EXPANDED_BOUND`], but the macro call is a statement of a function body, so that its
/// expansion is an in-memory tree, which is kept across the changes of the files.
const LOCAL_EXPANDED_BOUND: &str = "
use crate::de::{Expected, Visitor};
macro_rules! forward {
    ($ty:ident $($name:ident)*) => {
        impl $ty {
            $(
                pub fn $name<'de, V>(self, visitor: V) -> Option<V::Value>
                where
                    V: Visitor<'de>,
                {
                    visitor.visit_u8(1)
                }
            )*
        }
    };
}
pub fn deserialize() {
    struct Content;
    forward! { Content deserialize_any deserialize_u8 }
}
";

#[test]
fn locally_expanded_bounds_after_an_unbalanced_brace_before_the_trait() {
    check_edits_of_trait_file(LOCAL_EXPANDED_BOUND, &[("Unexpected::Other =>", "{")]);
}

#[test]
fn locally_expanded_bounds_after_edits_around_the_trait() {
    check_edits_of_trait_file(
        LOCAL_EXPANDED_BOUND,
        &[
            ("fn visit_u8", "/// & \n"),
            ("byte array", "e_s"),
            ("Self: Expected", "<"),
        ],
    );
}

#[test]
fn expanded_bounds_after_an_unbalanced_brace_before_the_trait() {
    check_edits_of_trait_file(EXPANDED_BOUND, &[("Unexpected::Other =>", "{")]);
}

#[test]
fn expanded_bounds_after_a_body_edit_before_the_trait() {
    check_edits_of_trait_file(EXPANDED_BOUND, &[("byte array", "x")]);
}

#[test]
fn expanded_bounds_after_edits_around_the_trait() {
    check_edits_of_trait_file(
        EXPANDED_BOUND,
        &[
            ("fn visit_u8", "/// & \n"),
            ("byte array", "e_s"),
            ("Self: Expected", "<"),
        ],
    );
}

/// A method call resolved through an impl in another file, of a trait declared in the edited
/// file: the inference result moved to the reparsed file must not keep the trait the impl
/// implemented in the version of the file before the edit.
#[test]
fn trait_of_an_impl_in_another_file_after_a_body_edit_before_the_trait() {
    RsTestBase::new().run_with_hooks(Arc::new(RoverEngine::new()), |fixture| {
        fixture.create_file_tree(&file_tree_from_text(
            "
            //- main.rs
            mod iter;
            mod items;
            //- iter.rs
            pub fn first() -> u32 { 1 }
            pub trait ParallelIterator: Sized {
                fn count(self) -> usize { 0 }
            }
            pub fn count_all(items: crate::items::Items) -> usize {
                items.count()
            }
            //- items.rs
            pub struct Items;
            impl crate::iter::ParallelIterator for Items {}
            ",
        ));
        let db = fixture.db().clone();
        let iter = fixture.find_file_in_temp_dir("iter.rs").unwrap();
        let required_trait = || {
            let root = db.rust_syntax(iter).unwrap();
            let call = root
                .descendants()
                .find_map(RsMethodCall::cast)
                .map(PsiNode::new)
                .expect("a method call");
            let variants = call.inference(&db).unwrap().get_resolved_method(&call);
            assert_eq!(variants.len(), 1);
            let trait_ = variants[0]
                .source
                .required_trait_in_scope(&db)
                .expect("a required trait");
            assert!(
                trait_.try_syntax(&db).is_some(),
                "the method is resolved through the stale {trait_:?}"
            );
            trait_.name(&db)
        };
        assert_eq!(required_trait().as_deref(), Some("ParallelIterator"));
        let body = offset_of(&db, iter, "{ 1 }") + TextSize::new(2);
        apply(&db, iter, TextEdit::insert(body, "1 + "));
        assert_eq!(required_trait().as_deref(), Some("ParallelIterator"));
        let inserted = TextRange::at(body, TextSize::of("1 + "));
        apply(&db, iter, TextEdit::delete(inserted));
        assert_eq!(required_trait().as_deref(), Some("ParallelIterator"));
    });
}
