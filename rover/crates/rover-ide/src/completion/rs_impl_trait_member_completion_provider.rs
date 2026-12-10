//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsImplTraitMemberCompletionProvider.kt

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rover_base::text::TextRange;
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
/// impls, possibly after already typed keywords like `fn`, `async fn`, `const` or `type`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsImplTraitMemberCompletionProvider;

/// The keywords that start the declarations of the kinds of trait members, with the kind of
/// member declared when the keyword is the last one typed.
const KEYWORD_TO_ABSTRACTABLE: &[(SyntaxKind, SyntaxKind)] = &[
    (SyntaxKind::FN, SyntaxKind::FUNCTION),
    (SyntaxKind::ASYNC, SyntaxKind::FUNCTION),
    (SyntaxKind::UNSAFE, SyntaxKind::FUNCTION),
    (SyntaxKind::CONST, SyntaxKind::CONSTANT),
    (SyntaxKind::TYPE_KW, SyntaxKind::TYPE_ALIAS),
];

const KEYWORD_TOKEN_TYPES: TokenSet = TokenSet::new(&[
    SyntaxKind::FN.raw(),
    SyntaxKind::ASYNC.raw(),
    SyntaxKind::UNSAFE.raw(),
    SyntaxKind::CONST.raw(),
    SyntaxKind::TYPE_KW.raw(),
    SyntaxKind::WHITE_SPACE.raw(),
    SyntaxKind::ERROR.raw(),
])
.union(RS_COMMENTS);

/// The keywords of a member declaration typed before the completion position, e.g. `async fn`.
struct TypedKeywords {
    /// The keywords in source order.
    words: Vec<String>,
    range: TextRange,
    /// The kind of member the keywords declare.
    abstractable: SyntaxKind,
}

impl TypedKeywords {
    fn text(&self) -> String {
        self.words.join(" ")
    }
}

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

        // Look for fn/async/unsafe/const/type before the caret and filter out the corresponding
        // items
        let keywords = Self::get_previous_keywords(element);
        if let Some(keywords) = &keywords {
            parent_items.retain(|it| it.kind() == keywords.abstractable);
        } else if !Self::without_prefix_pattern().accepts(&element.clone().into()) {
            return;
        }

        for item in &parent_items {
            // have to create new generator for each item, so that `MembersGenerator::items_to_import`
            // don't mix up
            let member_generator =
                MembersGenerator::new(db, RsPsiFactory::new(), &impl_, trait_.clone());
            let Some(lookup) = get_completion(
                db,
                item,
                &impl_,
                &subst,
                member_generator,
                keywords.as_ref(),
            ) else {
                continue;
            };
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

    /// The `fn`, `async`, `unsafe`, `const` or `type` keywords typed before `element`.
    fn get_previous_keywords(element: &SyntaxToken) -> Option<TypedKeywords> {
        let mut keywords: Vec<(SyntaxElement, SyntaxKind)> =
            std::iter::successors(element.prev_sibling_or_token(), |it| {
                it.prev_sibling_or_token()
            })
            .take_while(|it| KEYWORD_TOKEN_TYPES.contains(it.kind()))
            .filter_map(|it| {
                KEYWORD_TO_ABSTRACTABLE
                    .iter()
                    .find(|(kind, _)| kind.raw() == it.kind())
                    .map(|&(_, abstractable)| (it, abstractable))
            })
            .collect();
        keywords.reverse();
        let (first, _) = keywords.first()?;
        let &(ref last, abstractable) = keywords.last()?;
        Some(TypedKeywords {
            words: keywords
                .iter()
                .map(|(it, _)| it.text().to_string())
                .collect(),
            range: TextRange::new(first.text_range().start(), last.text_range().end()),
            abstractable,
        })
    }
}

fn get_completion(
    db: &RoverDb,
    target: &AnyRsAbstractable,
    impl_: &PsiNode<RsImplItem>,
    substitution: &RsPsiSubstitution,
    member_generator: MembersGenerator,
    keywords: Option<&TypedKeywords>,
) -> Option<LookupElement> {
    match target {
        AnyRsAbstractable::Constant(target) => Some(complete_constant(
            db,
            target,
            impl_,
            member_generator,
            keywords,
        )),
        AnyRsAbstractable::TypeAlias(target) => {
            Some(complete_type(db, target, member_generator, keywords))
        }
        AnyRsAbstractable::Function(target) => {
            complete_function(db, target, impl_, substitution, member_generator, keywords)
        }
    }
}

fn complete_constant(
    db: &RoverDb,
    target: &PsiNode<RsConstant>,
    _impl_: &PsiNode<RsImplItem>,
    member_generator: MembersGenerator,
    keywords: Option<&TypedKeywords>,
) -> LookupElement {
    let text = remove_prefix(
        &member_generator.render_abstractable(db, &target.clone().into()),
        keywords,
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
    keywords: Option<&TypedKeywords>,
) -> LookupElement {
    let text = remove_prefix(
        &member_generator.render_abstractable(db, &target.clone().into()),
        keywords,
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
    keywords: Option<&TypedKeywords>,
) -> Option<LookupElement> {
    let short_renderer = PsiSubstitutingPsiRenderer::new(
        PsiRenderingOptions {
            render_generics_and_where: false,
            ..PsiRenderingOptions::default()
        },
        vec![substitution.clone()],
    );
    let short_signature = split_function_header(
        &short_renderer.render_function_signature(db, target),
        keywords,
    )?;
    let text = split_function_header(
        &member_generator.render_abstractable(db, &target.clone().into()),
        keywords,
    )?;
    let member_generator = Mutex::new(member_generator);
    let header_replacement = keywords
        .zip(text.header)
        .map(|(keywords, header)| (keywords.range, header));

    let lookup = LookupElement::create(text.rest)
        .with_icon(target.icon(db, 0, true))
        .with_insert_handler(
            move |context: &mut InsertionContext<'_>, _: &LookupElement| {
                let db = context.db;
                if let Some((range, header)) = &header_replacement
                    && context.editor.replace_string(*range, header).is_err()
                {
                    return;
                }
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
        .with_presentable_text(format!("{} {{ ... }}", short_signature.presentable_text()));
    Some(lookup)
}

/// The text of a function to insert after the keywords typed before the caret.
struct FunctionCompletionText {
    /// The text to insert at the caret.
    rest: String,
    /// The qualifiers and the `fn` keyword of the function that replace the typed keywords
    /// because they don't start the function, e.g. `async fn` when only `fn` is typed.
    header: Option<String>,
}

impl FunctionCompletionText {
    fn presentable_text(&self) -> String {
        match &self.header {
            Some(header) => format!("{header} {}", self.rest),
            None => self.rest.clone(),
        }
    }
}

/// Splits the rendered `function` (`async unsafe fn foo(...)`) into the text to insert after
/// the typed `keywords` and the header that replaces them if they are not its prefix. `None`
/// if the keywords contain a qualifier the function doesn't have.
fn split_function_header(
    function: &str,
    keywords: Option<&TypedKeywords>,
) -> Option<FunctionCompletionText> {
    let Some(keywords) = keywords else {
        return Some(FunctionCompletionText {
            rest: function.to_owned(),
            header: None,
        });
    };
    let name_start = function
        .match_indices("fn ")
        .map(|(index, _)| index)
        .find(|&index| index == 0 || function[..index].ends_with(' '))?
        + "fn ".len();
    let (header, rest) = function.split_at(name_start);
    let header_words: Vec<&str> = header.split_whitespace().collect();
    let typed_words: Vec<&str> = keywords.words.iter().map(String::as_str).collect();
    if !typed_words.iter().all(|word| header_words.contains(word)) {
        return None;
    }
    if header_words.starts_with(&typed_words)
        && let Some(rest) = function.strip_prefix(keywords.text().as_str())
    {
        return Some(FunctionCompletionText {
            rest: rest.trim_start().to_owned(),
            header: None,
        });
    }
    Some(FunctionCompletionText {
        rest: rest.to_owned(),
        header: Some(header.trim_end().to_owned()),
    })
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

/// `text` without the leading `keywords` that were typed before the caret.
fn remove_prefix(text: &str, keywords: Option<&TypedKeywords>) -> String {
    match keywords {
        Some(keywords) => text
            .strip_prefix(keywords.text().as_str())
            .unwrap_or(text)
            .trim_start()
            .to_owned(),
        None => text.to_owned(),
    }
}
