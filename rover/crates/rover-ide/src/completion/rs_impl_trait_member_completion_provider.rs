//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsImplTraitMemberCompletionProvider.kt

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::presentation::{PsiRenderingOptions, PsiSubstitutingPsiRenderer, RsPsiRendererExt};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, RsAbstractable, RsBlockExt, RsFunctionExt, RsMembersExt, RsNamedElement,
    RsTraitOrImpl, RsTraitOrImplExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::path_psi_subst;
use rover_core::types::RsPsiSubstitution;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsConstant, RsFunction, RsImplItem, RsTypeAlias};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::pattern::{ProcessingContext, PsiPattern};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::RS_COMMENTS;

use crate::completion::lookup_elements::{
    LookupElementsInsertionContextExt, LookupElementsLookupElementExt,
};
use crate::completion::rs_common_completion_provider::edited_range;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::RsLookupElementProperties;
use crate::formatter::code_style_manager::reformat_editor;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};
use crate::framework::editor::{Editor, RangeMarkerId};
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::implement_members::MembersGenerator;
use crate::utils::import::ImportUtilsImportCandidateExt;
use crate::utils::template::EditorExtExt;

/// Completes the whole declarations of the not yet implemented members of the trait in trait
/// impls, possibly after an already typed `fn`, `const` or `type` keyword.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsImplTraitMemberCompletionProvider;

/// The keywords that start the declarations of the kinds of trait members.
const KEYWORD_TO_ABSTRACTABLE: &[(SyntaxKind, SyntaxKind)] = &[
    (SyntaxKind::FN, SyntaxKind::FUNCTION),
    (SyntaxKind::CONST, SyntaxKind::CONSTANT),
    (SyntaxKind::TYPE_KW, SyntaxKind::TYPE_ALIAS),
];

const KEYWORD_TOKEN_TYPES: TokenSet = TokenSet::new(&[
    SyntaxKind::FN.raw(),
    SyntaxKind::CONST.raw(),
    SyntaxKind::TYPE_KW.raw(),
    SyntaxKind::WHITE_SPACE.raw(),
    SyntaxKind::ERROR.raw(),
])
.union(RS_COMMENTS);

impl CompletionProvider for RsImplTraitMemberCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let element = &parameters.position;
        let Some(impl_) = element
            .parent_ancestors()
            .find_map(RsImplItem::cast)
            .map(PsiNode::new)
        else {
            return;
        };

        let Some(trait_ref) = impl_.trait_ref(db) else {
            return;
        };

        let Some(trait_) = impl_.implemented_trait(db) else {
            return;
        };
        let Some(trait_element) = AnyRsElement::from_psi_node(trait_.element.psi()) else {
            return;
        };
        let Some(path) = trait_ref.path(db) else {
            return;
        };
        let subst = path_psi_subst(db, &path, &trait_element, None);

        let Some(members) = RsTraitOrImpl::members(&trait_.element, db) else {
            return;
        };

        let mut parent_items = members.expanded_members(db);
        for item in impl_.expanded_members(db) {
            let name = item.name(db);
            parent_items.retain(|it| it.kind() != item.kind() || it.name(db) != name);
        }

        // Look for fn/const/type before the caret and filter out the corresponding items
        let keyword = Self::get_previous_keyword(element);
        let abstractable = keyword.as_ref().and_then(|keyword| {
            KEYWORD_TO_ABSTRACTABLE
                .iter()
                .find(|(kind, _)| kind.raw() == keyword.kind())
                .map(|&(_, abstractable)| abstractable)
        });
        if let Some(abstractable) = abstractable {
            parent_items.retain(|it| it.kind() == abstractable);
        } else if !Self::without_prefix_pattern().accepts(&element.clone().into()) {
            return;
        }

        for item in &parent_items {
            // have to create new generator for each item, so that `MembersGenerator::items_to_import`
            // don't mix up
            let member_generator =
                MembersGenerator::new(db, RsPsiFactory::new(), &impl_, trait_.clone());
            let lookup =
                get_completion(db, item, &impl_, &subst, member_generator, keyword.as_ref());
            result.add_element(lookup.to_rs_lookup_element(RsLookupElementProperties {
                is_full_line_completion: true,
                ..RsLookupElementProperties::default()
            }));
        }
    }
}

impl RsCompletionProvider for RsImplTraitMemberCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        RsPsiPattern::base_trait_or_impl_declaration().into()
    }
}

impl RsImplTraitMemberCompletionProvider {
    fn without_prefix_pattern() -> PsiPattern {
        RsPsiPattern::base_trait_or_impl_declaration().and(RsPsiPattern::on_statement_beginning())
    }

    /// The `fn`, `const` or `type` keyword typed before `element`.
    fn get_previous_keyword(element: &SyntaxToken) -> Option<SyntaxElement> {
        std::iter::successors(element.prev_sibling_or_token(), |it| {
            it.prev_sibling_or_token()
        })
        .take_while(|it| KEYWORD_TOKEN_TYPES.contains(it.kind()))
        .find(|it| {
            KEYWORD_TO_ABSTRACTABLE
                .iter()
                .any(|(kind, _)| kind.raw() == it.kind())
        })
    }
}

fn get_completion(
    db: &RoverDb,
    target: &AnyRsAbstractable,
    impl_: &PsiNode<RsImplItem>,
    substitution: &RsPsiSubstitution,
    member_generator: MembersGenerator,
    keyword: Option<&SyntaxElement>,
) -> LookupElement {
    match target {
        AnyRsAbstractable::Constant(target) => {
            complete_constant(db, target, impl_, member_generator, keyword)
        }
        AnyRsAbstractable::TypeAlias(target) => {
            complete_type(db, target, member_generator, keyword)
        }
        AnyRsAbstractable::Function(target) => {
            complete_function(db, target, impl_, substitution, member_generator, keyword)
        }
    }
}

fn complete_constant(
    db: &RoverDb,
    target: &PsiNode<RsConstant>,
    _impl_: &PsiNode<RsImplItem>,
    member_generator: MembersGenerator,
    keyword: Option<&SyntaxElement>,
) -> LookupElement {
    let text = remove_prefix(
        &member_generator.render_abstractable(db, &target.clone().into()),
        keyword,
    );
    let member_generator = Mutex::new(member_generator);

    LookupElement::create(text)
        .with_icon(target.icon(db, 0, true))
        .with_insert_handler(
            move |context: &mut InsertionContext<'_>, _: &LookupElement| {
                let db = context.db;
                let Some(element) = inserted_element::<PsiNode<RsConstant>>(context) else {
                    return;
                };
                let Some(element) = import_items(context, &member_generator, element.into()) else {
                    return;
                };
                let Some(reformatted) = reformat(context.editor, db, &element) else {
                    return;
                };
                let Some(expr) = reformatted
                    .cast::<PsiNode<RsConstant>>()
                    .and_then(|it| it.expr(db))
                else {
                    return;
                };
                run_template(context.editor, db, &expr);
            },
        )
}

fn complete_type(
    db: &RoverDb,
    target: &PsiNode<RsTypeAlias>,
    member_generator: MembersGenerator,
    keyword: Option<&SyntaxElement>,
) -> LookupElement {
    let text = remove_prefix(
        &member_generator.render_abstractable(db, &target.clone().into()),
        keyword,
    );
    LookupElement::create(text)
        .with_icon(target.icon(db, 0, true))
        .with_insert_handler(|context: &mut InsertionContext<'_>, _: &LookupElement| {
            let db = context.db;
            let Some(element) = inserted_element::<PsiNode<RsTypeAlias>>(context) else {
                return;
            };
            let Some(type_reference) = element.type_reference(db) else {
                return;
            };
            run_template(context.editor, db, &type_reference);
        })
}

fn complete_function(
    db: &RoverDb,
    target: &PsiNode<RsFunction>,
    _impl_: &PsiNode<RsImplItem>,
    substitution: &RsPsiSubstitution,
    member_generator: MembersGenerator,
    keyword: Option<&SyntaxElement>,
) -> LookupElement {
    let short_renderer = PsiSubstitutingPsiRenderer::new(
        PsiRenderingOptions {
            render_generics_and_where: false,
            ..PsiRenderingOptions::default()
        },
        vec![substitution.clone()],
    );
    let short_signature = remove_prefix(
        &short_renderer.render_function_signature(db, target),
        keyword,
    );
    let text = remove_prefix(
        &member_generator.render_abstractable(db, &target.clone().into()),
        keyword,
    );
    let member_generator = Mutex::new(member_generator);

    LookupElement::create(text)
        .with_icon(target.icon(db, 0, true))
        .with_insert_handler(
            move |context: &mut InsertionContext<'_>, _: &LookupElement| {
                let db = context.db;
                let Some(element) = inserted_element::<PsiNode<RsFunction>>(context) else {
                    return;
                };
                let Some(element) = import_items(context, &member_generator, element.into()) else {
                    return;
                };
                let Some(reformatted) = reformat(context.editor, db, &element) else {
                    return;
                };
                let Some(body) = reformatted
                    .cast::<PsiNode<RsFunction>>()
                    .and_then(|it| RsFunctionExt::block(&it, db))
                    .and_then(|it| it.syntax_tail_stmt(db))
                else {
                    return;
                };
                run_template(context.editor, db, &body);
            },
        )
        .with_presentable_text(format!("{short_signature} {{ ... }}"))
}

/// The element of type `T` at the end of the text inserted by completion, found in the
/// committed document.
fn inserted_element<T: FromPsiNode>(context: &mut InsertionContext<'_>) -> Option<T> {
    context.commit_document().ok()?;
    context.get_element_of_type::<T>(false)
}

/// Imports the items the rendered member refers to into the module of the impl `element` is in.
/// Returns `element` as it is after the modifications of the document.
fn import_items(
    context: &mut InsertionContext<'_>,
    member_generator: &Mutex<MembersGenerator>,
    element: AnyRsElement,
) -> Option<AnyRsElement> {
    let db = context.db;
    let generator: MutexGuard<'_, MembersGenerator> = member_generator
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let candidates = generator.items_to_import();
    if candidates.is_empty() {
        return Some(element);
    }

    let kind = element.raw_kind();
    let marker = context.editor.create_range_marker(element.text_range());
    let mut current = Some(element);
    for candidate in &*candidates {
        let Some(element) = current.take() else {
            break;
        };
        let editor = &mut *context.editor;
        let imported = element
            .ancestor_strict::<PsiNode<RsImplItem>>(db)
            .and_then(|impl_| {
                let mut syntax_editor = SyntaxEditor::new(element.syntax(db).root());
                candidate.import(db, &mut syntax_editor, &impl_);
                let edit = syntax_editor.finish_text_edit();
                editor.apply_edit(&edit).ok()?;
                if let Some(range) = edited_range(&edit) {
                    reformat_editor(editor, Some(range), &code_style_settings(db)).ok()?;
                }
                editor.commit(db).ok()
            });
        if imported.is_some() {
            current = element_at_marker(db, editor, marker, kind);
        }
    }
    context.editor.dispose_range_marker(marker);
    current
}

/// The element of `kind` that covers exactly the range of `marker` in the committed document.
fn element_at_marker(
    db: &RoverDb,
    editor: &Editor,
    marker: RangeMarkerId,
    kind: RawSyntaxKind,
) -> Option<AnyRsElement> {
    let range = editor.marker_range(marker)?;
    let root = db.rust_syntax(editor.file_id())?;
    let node = match root.covering_element(range) {
        SyntaxElement::Node(node) => node,
        SyntaxElement::Token(token) => token.parent()?,
    };
    let node = node
        .ancestors()
        .find(|it| it.kind() == kind && it.text_range() == range)?;
    AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node)))
}

/// Reformats the text of `element` and returns the element at its place afterwards.
fn reformat(editor: &mut Editor, db: &RoverDb, element: &AnyRsElement) -> Option<AnyRsElement> {
    let kind = element.raw_kind();
    let range = element.text_range();
    let marker = editor.create_range_marker(range);

    let settings = code_style_settings(db);
    let model = RsFormattingModelBuilder.create_model(&element.syntax(db).root(), &settings);
    let edit = format_ranges(&*model, editor.text(), &[range], settings.common_settings());
    let reformatted = editor
        .apply_edit(&edit)
        .ok()
        .and_then(|()| editor.commit(db).ok())
        .and_then(|_| element_at_marker(db, editor, marker, kind));
    editor.dispose_range_marker(marker);
    reformatted
}

fn code_style_settings(db: &RoverDb) -> Arc<CodeStyleSettings> {
    db.try_service::<CodeStyleSettings>().unwrap_or_else(|| {
        Arc::new(CodeStyleSettings::new(
            CommonCodeStyleSettings::default(),
            RsCodeStyleSettings::default(),
        ))
    })
}

/// Runs a template with a single segment over `element`.
fn run_template(editor: &mut Editor, db: &RoverDb, element: &impl PsiElement) {
    let Some(parent) = element.parent(db) else {
        return;
    };
    editor.build_and_run_template(db, &parent, [element.psi()], None);
}

/// `text` without the leading `keyword` that was typed before the caret.
fn remove_prefix(text: &str, keyword: Option<&SyntaxElement>) -> String {
    match keyword {
        Some(keyword) => {
            let keyword = keyword.text();
            text.strip_prefix(keyword.as_str())
                .unwrap_or(text)
                .trim_start()
                .to_owned()
        }
        None => text.to_owned(),
    }
}
