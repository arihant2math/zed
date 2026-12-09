//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/CreateTupleStructIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{AnyRsMod, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{PathResolveStatus, PsiElementExt, RsPathExt, RsReferenceElementBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr, RsInferType, RsPath, RsStructItem};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use super::utils::{Tracker, get_visibility, get_writable_path_mod, navigate_to};
use crate::framework::{ActionContext, Editor, RsElementBaseIntentionAction};
use crate::inspections::lints::RsNamingInspectionStringExt;
use crate::utils::PsiInsertionPlace;
use crate::utils::template::EditorExtExt;

#[derive(Debug, Clone, Copy, Default)]
pub struct CreateTupleStructIntention;

pub struct CreateTupleStructIntentionContext {
    pub name: SmolStr,
    pub call: PsiNode<RsCallExpr>,
    pub target_mod: AnyRsMod,
    pub place: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for CreateTupleStructIntention {
    type Ctx = CreateTupleStructIntentionContext;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.tuple.struct", &[])
    }

    fn text_for(&self, ctx: &CreateTupleStructIntentionContext) -> String {
        RsBundle::message("intention.name.create.tuple.struct", &[&ctx.name.as_str()])
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<CreateTupleStructIntentionContext> {
        let parent = PsiNode::new(RsNode::from(element.parent()?));
        let path = parent.context_or_self::<PsiNode<RsPath>>(db)?;
        let function_call = path.context_strict::<PsiNode<RsCallExpr>>(db)?;
        if !function_call.expr(db)?.is_context_of(db, &path) {
            return None;
        }
        if path.resolve_status(db) != PathResolveStatus::Unresolved {
            return None;
        }

        let target_mod = get_writable_path_mod(db, &path)?;

        let name = RsReferenceElementBase::reference_name(&path, db)?;
        if !name.is_camel_case() {
            return None;
        }

        let expected_type = function_call
            .cast::<RsExpr>()?
            .expected_type(db)
            .unwrap_or_else(Ty::unknown);
        // Do not offer the intention if the expected type is known
        if !expected_type.is_unknown() {
            return None;
        }
        let place = PsiInsertionPlace::for_item_in_mod_before(db, &target_mod, &function_call)?;

        Some(CreateTupleStructIntentionContext {
            name,
            call: function_call,
            target_mod,
            place,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: CreateTupleStructIntentionContext) {
        let db = ctx.db;
        let Some(new_struct) = Self::build_struct(db, &applicable) else {
            return;
        };
        let types: Vec<Ty> = argument_exprs(db, &applicable.call)
            .iter()
            .map(|expr| expr.type_(db))
            .collect();

        let mut editor = SyntaxEditor::new(applicable.place.root());
        applicable
            .place
            .insert(&mut editor, new_struct.syntax_node(db).syntax().clone());

        let mut tracker = Tracker::default();
        let Some(inserted) = tracker.insert(ctx, editor) else {
            return;
        };
        tracker.separate_by_lines(ctx, inserted);
        tracker.format(ctx, inserted);
        tracker.import_types::<RsStructItem>(ctx, inserted, &types);

        let Some(inserted_struct) = tracker.get(inserted).node::<RsStructItem>(db) else {
            return;
        };
        let fields = inserted_struct
            .tuple_fields(db)
            .map(|it| it.tuple_field_decl_list(db))
            .unwrap_or_default();
        let can_run_template = ctx
            .editor
            .as_deref()
            .is_some_and(|editor| editor.can_run_template_for(db, &inserted_struct));
        if can_run_template && !fields.is_empty() {
            let Some(editor) = ctx.editor.as_deref_mut() else {
                return;
            };
            let unknown_types = inserted_struct.descendants_of_type::<PsiNode<RsInferType>>(db);
            if !unknown_types.is_empty() {
                editor.build_and_run_template(db, &inserted_struct, unknown_types, None);
            } else {
                editor.move_caret_to_offset(fields[0].text_range().start());
            }
        } else {
            let offset = inserted_struct
                .syntax_node(db)
                .identifier()
                .map_or(tracker.get(inserted).range.start(), |it| {
                    it.text_range().start()
                });
            navigate_to(ctx, tracker.get(inserted), offset);
        }
    }
}

impl CreateTupleStructIntention {
    fn build_struct(
        db: &RoverDb,
        ctx: &CreateTupleStructIntentionContext,
    ) -> Option<PsiNode<RsStructItem>> {
        let factory = RsPsiFactory::new();
        let source = ctx.call.containing_mod(db)?;
        let visibility = get_visibility(db, &ctx.target_mod, &source);
        let fields = Self::generate_fields(db, &ctx.call, visibility);
        factory
            .try_create_struct(&format!("{visibility}struct {}{fields};", ctx.name))
            .map(PsiNode::new)
    }

    pub fn generate_fields(db: &RoverDb, call: &PsiNode<RsCallExpr>, visibility: &str) -> String {
        let fields = argument_exprs(db, call)
            .iter()
            .map(|expr| {
                let ty = expr.type_(db).render_insertion_safe(
                    db,
                    None,
                    usize::MAX,
                    &FxHashSet::default(),
                    true,
                    true,
                    true,
                    true,
                );
                format!("{visibility}{ty}")
            })
            .collect::<Vec<_>>();
        format!("({})", fields.join(", "))
    }
}

fn argument_exprs(db: &RoverDb, call: &PsiNode<RsCallExpr>) -> Vec<PsiNode<RsExpr>> {
    call.syntax_node(db)
        .value_argument_list()
        .map(|arguments| arguments.expr_list().map(PsiNode::new).collect())
        .unwrap_or_default()
}
