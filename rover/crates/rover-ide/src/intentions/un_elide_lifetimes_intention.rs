//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnElideLifetimesIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::*;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt;
use rover_core::types::infer::fold::FoldExt;
use rover_core::types::regions::Region;
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsFunction, RsLifetime, RsPathType, RsRefLikeType, RsSelfParameter, RsTypeReference,
};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::RS_DOC_COMMENTS;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Names the elided lifetimes of a function signature: `fn foo(x: &i32) -> &i32` becomes
/// `fn foo<'a>(x: &'a i32) -> &'a i32`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnElideLifetimesIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LifetimeContext {
    pub fn_: PsiNode<RsFunction>,
    pub inputs: Vec<PotentialLifetimeRef>,
    pub output: Option<PotentialLifetimeRef>,
    pub self_: Option<PotentialLifetimeRef>,
}

/// A part of a signature that may have elided lifetimes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PotentialLifetimeRef {
    Self_ {
        self_: PsiNode<RsSelfParameter>,
    },
    RefLike {
        ref_: PsiNode<RsRefLikeType>,
    },
    PathType {
        path_type: PsiNode<RsPathType>,
        type_: Ty,
    },
}

impl PotentialLifetimeRef {
    pub fn element(&self) -> AnyRsElement {
        match self {
            PotentialLifetimeRef::Self_ { self_ } => self_.clone().into(),
            PotentialLifetimeRef::RefLike { ref_ } => ref_.clone().into(),
            PotentialLifetimeRef::PathType { path_type, .. } => path_type.clone().into(),
        }
    }

    /// The early-bound lifetime parameters of the type a path type refers to; empty for the
    /// other kinds.
    pub fn type_lifetimes(&self, db: &RoverDb) -> Vec<Region> {
        let PotentialLifetimeRef::PathType { path_type, .. } = self else {
            return Vec::new();
        };
        let Some(type_reference) = path_type.cast::<RsTypeReference>() else {
            return Vec::new();
        };
        match type_reference.raw_type(db).kind() {
            TyKind::Adt(adt) => adt
                .region_arguments
                .iter()
                .filter(|it| it.has_re_early_bounds())
                .cloned()
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The lifetimes written for each lifetime the element may have, `None` where elided.
    pub fn lifetimes(&self, db: &RoverDb) -> Vec<Option<PsiNode<RsLifetime>>> {
        match self {
            PotentialLifetimeRef::Self_ { self_ } => vec![self_.lifetime(db)],
            PotentialLifetimeRef::RefLike { ref_ } => vec![ref_.lifetime(db)],
            PotentialLifetimeRef::PathType { path_type, .. } => {
                let lifetimes = self.type_lifetimes(db);
                let actual_lifetimes = path_type
                    .path(db)
                    .and_then(|path| path.type_argument_list(db))
                    .map(|list| list.lifetime_list(db))
                    .unwrap_or_default();
                (0..lifetimes.len())
                    .map(|index| actual_lifetimes.get(index).cloned())
                    .collect()
            }
        }
    }
}

impl RsElementBaseIntentionAction for UnElideLifetimesIntention {
    type Ctx = LifetimeContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.un.elide.lifetimes", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<LifetimeContext> {
        if RS_DOC_COMMENTS.contains(element.kind()) {
            return None;
        }
        let parent = PsiNode::new(RsNode::from(element.parent()?));
        let fn_ = parent.ancestor_or_self_with_stop_at::<PsiNode<RsFunction>>(
            db,
            TokenSet::new(&[SyntaxKind::BLOCK.raw()]),
        )?;

        let ctx = get_lifetime_context(db, &fn_)?;
        if let Some(output) = &ctx.output {
            let output_lifetimes = output.lifetimes(db);
            if output_lifetimes.iter().any(Option::is_some) || output_lifetimes.len() > 1 {
                return None;
            }
        }

        let input_lifetimes: Vec<_> = ctx
            .inputs
            .iter()
            .flat_map(|it| it.lifetimes(db))
            .chain(ctx.self_.iter().flat_map(|it| it.lifetimes(db)))
            .collect();
        if input_lifetimes.is_empty() || input_lifetimes.iter().any(Option::is_some) {
            return None;
        }

        Some(ctx)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: LifetimeContext) {
        let db = ctx.db;
        let LifetimeContext {
            fn_,
            inputs,
            output,
            self_,
        } = applicable;
        let fn_syntax = fn_.syntax_node(db);
        let mut syntax_editor = SyntaxEditor::new(fn_syntax.syntax().clone());
        let factory = RsPsiFactory::new();

        let mut added_lifetimes = Vec::new();
        let mut generator = name_generator();
        for ref_ in self_.iter().chain(&inputs) {
            let names: Vec<String> = generator.by_ref().take(ref_.lifetimes(db).len()).collect();
            add_lifetime_parameter(db, &mut syntax_editor, ref_, &names);
            added_lifetimes.extend(names);
        }

        let generic_params = added_lifetimes.iter().cloned().chain(
            fn_.get_generic_parameters(db, false, true, true)
                .into_iter()
                .map(|it| it.text(db)),
        );
        let generic_params = factory.create_type_parameter_list_iterable(generic_params);
        match fn_syntax.type_parameter_list() {
            Some(old) => {
                syntax_editor.replace(old.syntax().clone(), generic_params.syntax().clone())
            }
            None => {
                if let Some(identifier) = fn_syntax.identifier() {
                    syntax_editor.insert_after(identifier, generic_params.syntax().clone());
                }
            }
        }

        let mut select_unknown_lifetime = false;
        if let Some(output) = &output {
            if self_.is_some() || inputs.len() == 1 {
                let first = added_lifetimes
                    .first()
                    .expect("invariant: an applicable function has an input lifetime");
                add_lifetime_parameter(db, &mut syntax_editor, output, std::slice::from_ref(first));
            } else {
                add_lifetime_parameter(db, &mut syntax_editor, output, &[UNKNOWN_LIFETIME.into()]);
                select_unknown_lifetime = true;
            }
        }

        let Some(file_id) = syntax_editor.root().file_id() else {
            tracing::error!("cannot un-elide lifetimes: the function does not belong to a file");
            return;
        };
        let fn_start = fn_syntax.syntax().text_range().start();
        let edit = match syntax_editor.finish() {
            Ok(edit) => edit,
            Err(error) => {
                tracing::error!("cannot un-elide lifetimes: {error}");
                return;
            }
        };
        let result = ctx
            .transaction
            .add_file_edit(file_id, edit.text_edit)
            .map_err(Into::into)
            .and_then(|()| ctx.commit());
        if let Err(error) = result {
            tracing::error!("cannot un-elide lifetimes: {error}");
            return;
        }

        if !select_unknown_lifetime {
            return;
        }
        let new_fn = edit.new_root.descendants().find_map(|node| {
            RsFunction::cast(node).filter(|it| it.syntax().text_range().start() == fn_start)
        });
        let Some(new_output) = new_fn
            .and_then(|it| it.ret_type())
            .and_then(|it| it.type_reference())
        else {
            return;
        };
        let unknown_lifetime = new_output
            .syntax()
            .descendants()
            .filter_map(RsLifetime::cast)
            .filter(|it| {
                it.quote_identifier()
                    .is_some_and(|it| it.text() == UNKNOWN_LIFETIME)
            })
            .last();
        if let (Some(lifetime), Some(editor)) = (unknown_lifetime, ctx.editor()) {
            let range = lifetime.syntax().text_range();
            let start = range.start() + TextSize::new(1);
            editor.move_caret_to_offset(start);
            editor.set_selection(start, range.end());
        }
    }
}

const UNKNOWN_LIFETIME: &str = "'_";

/// `'a`, `'b`, ..., `'z`, `'a1`, `'b1`, ...
fn name_generator() -> impl Iterator<Item = String> {
    let abc_size = u32::from(b'z' - b'a' + 1);
    (0u32..).map(move |it| {
        let letter = char::from_u32(u32::from('a') + it % abc_size)
            .expect("invariant: a letter between 'a' and 'z'");
        let index = it / abc_size;
        if index == 0 {
            format!("'{letter}")
        } else {
            format!("'{letter}{index}")
        }
    })
}

fn is_potential_lifetime_adt(db: &RoverDb, ref_: &PsiNode<RsTypeReference>) -> bool {
    match ref_.raw_type(db).kind() {
        TyKind::Adt(adt) => adt
            .region_arguments
            .iter()
            .all(|it| it.has_re_early_bounds()),
        _ => false,
    }
}

fn parse_potential_lifetime_type(
    db: &RoverDb,
    ref_: &PsiNode<RsTypeReference>,
) -> Option<PotentialLifetimeRef> {
    if let Some(ref_like) = ref_.cast::<RsRefLikeType>() {
        Some(PotentialLifetimeRef::RefLike { ref_: ref_like })
    } else if let Some(path_type) = ref_.cast::<RsPathType>()
        && is_potential_lifetime_adt(db, ref_)
    {
        Some(PotentialLifetimeRef::PathType {
            path_type,
            type_: ref_.raw_type(db),
        })
    } else {
        None
    }
}

/// `None` if a parameter has a `#[cfg]` attribute, which the intention doesn't handle.
fn get_lifetime_context(db: &RoverDb, fn_: &PsiNode<RsFunction>) -> Option<LifetimeContext> {
    let value_parameters = fn_.raw_value_parameters(db);

    // The intention works incorrectly in the case of function parameters with `#[cfg]`
    // attributes
    if value_parameters
        .iter()
        .any(|it| it.query_attributes(db).has_cfg_attr(db))
    {
        return None;
    }

    let input_args = value_parameters
        .iter()
        .filter_map(|it| it.type_reference(db))
        .filter_map(|it| parse_potential_lifetime_type(db, &it))
        .collect();
    let ret_type = fn_
        .ret_type(db)
        .and_then(|it| it.type_reference(db))
        .and_then(|it| parse_potential_lifetime_type(db, &it));

    Some(LifetimeContext {
        fn_: fn_.clone(),
        inputs: input_args,
        output: ret_type,
        self_: fn_
            .self_parameter(db)
            .map(|self_| PotentialLifetimeRef::Self_ { self_ }),
    })
}

/// Replaces the element of `ref_` with a copy having the lifetimes `names`.
fn add_lifetime_parameter(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    ref_: &PotentialLifetimeRef,
    names: &[String],
) {
    let factory = RsPsiFactory::new();
    match ref_ {
        PotentialLifetimeRef::Self_ { self_ } => {
            let text = self_.text(db).replacen('&', &format!("&{} ", names[0]), 1);
            editor.replace(self_.syntax(db), factory.create_method_param(&text));
        }
        PotentialLifetimeRef::RefLike { ref_ } => {
            let text = ref_.text(db).replacen('&', &format!("&{} ", names[0]), 1);
            editor.replace(ref_.syntax(db), factory.create_type(&text).syntax().clone());
        }
        PotentialLifetimeRef::PathType { path_type, .. } => {
            let Some(path) = path_type.path(db) else {
                return;
            };
            let rest_args = path
                .get_generic_arguments(db, false, true, true, true)
                .into_iter()
                .map(|it| it.text(db));
            let types = factory.create_type_argument_list(names.iter().cloned().chain(rest_args));
            let reference_name = path.reference_name(db).unwrap_or_default();
            let replacement =
                factory.create_type(&format!("{reference_name}{}", types.syntax().text()));
            editor.replace(path_type.syntax(db), replacement.syntax().clone());
        }
    }
}
