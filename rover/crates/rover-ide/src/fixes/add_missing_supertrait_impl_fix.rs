//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddMissingSupertraitImplFix.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::presentation::{ImportingPsiRenderer, PsiRenderingOptions, RsPsiRendererExt};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{RsTraitOrImpl, RsTraitRefExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::path_psi_subst;
use rover_core::types::infer::FoldExt;
use rover_core::types::ty::Ty;
use rover_core::types::{
    BoundElement, ExtensionsRsElementExt, ExtensionsRsTypeReferenceExt, RsPsiSubstitution, TraitRef,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsImplItem, RsTraitItem, RsTraitRef, RsTypeReference};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};
use rustc_hash::FxHashSet;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::refactoring::implement_members::generate_missing_trait_members;
use crate::utils::import::ImportUtilsImportCandidateExt;
use crate::utils::{GenericConstraints, PsiInsertionPlace};

/// The supertraits of the trait of an impl that its type does not implement.
struct MissingSuperTraits {
    trait_: BoundElement<PsiNode<RsTraitItem>>,
    type_reference: PsiNode<RsTypeReference>,
    substitutions: Vec<RsPsiSubstitution>,
    missing: Vec<(BoundElement<PsiNode<RsTraitItem>>, PsiNode<RsTraitRef>)>,
}

impl MissingSuperTraits {
    fn collect(db: &RoverDb, impl_item: &PsiNode<RsImplItem>) -> Option<MissingSuperTraits> {
        let trait_ref = impl_item.trait_ref(db)?;
        let trait_ = impl_item.implemented_trait(db)?;

        let type_reference = impl_item.type_reference(db)?;
        let impl_lookup = impl_item.impl_lookup(db);
        let type_ = type_reference.norm_type_impl_lookup(db, &impl_lookup);

        let mut traits = Vec::new();
        let trait_element = AnyRsElement::from_psi_node(trait_.element.upcast())?;
        let mut substitutions = vec![path_psi_subst(
            db,
            &trait_ref.path(db)?,
            &trait_element,
            None,
        )];
        collect_super_traits(
            db,
            &trait_,
            &trait_ref,
            &mut substitutions,
            &mut traits,
            &mut FxHashSet::default(),
        );

        let missing = traits
            .into_iter()
            .filter(|(super_trait, _)| *super_trait != trait_)
            .filter(|(super_trait, _)| {
                !impl_lookup.can_select(&TraitRef::new(type_.clone(), super_trait.clone()), 0)
            })
            .collect();
        Some(MissingSuperTraits {
            trait_,
            type_reference,
            substitutions,
            missing,
        })
    }
}

/// Implements the supertraits of the trait of an impl that the type does not implement:
///
/// ```text
/// trait A {}
/// trait B: A {}
///
/// struct S;
///
/// impl B/*caret*/ for S {}
///
/// // the fix adds
/// impl A for S {}
/// ```
#[derive(Debug, Clone)]
pub struct AddMissingSupertraitImplFix {
    impl_item: PsiNode<RsImplItem>,
}

impl AddMissingSupertraitImplFix {
    pub fn new(impl_item: PsiNode<RsImplItem>) -> AddMissingSupertraitImplFix {
        AddMissingSupertraitImplFix { impl_item }
    }
}

impl RsQuickFixBase for AddMissingSupertraitImplFix {
    type Element = PsiNode<RsImplItem>;

    fn element(&self) -> &PsiNode<RsImplItem> {
        &self.impl_item
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.implement.missing.supertrait.s", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsImplItem>) {
        let db = ctx.db;
        let Some(file_id) = element.file_id() else {
            return;
        };
        let mut context = element.clone();
        let mut rounds = None;
        // Each implementation changes the file, so the supertraits left are collected again.
        loop {
            let Some(collected) = MissingSuperTraits::collect(db, &context) else {
                return;
            };
            let rounds_left = rounds.unwrap_or(collected.missing.len());
            let Some((_, ref_)) = collected.missing.first() else {
                return;
            };
            if rounds_left == 0 {
                return;
            }
            rounds = Some(rounds_left - 1);

            let Some(old_text) = db.file_text(file_id) else {
                return;
            };
            let tail_len = TextSize::of(&*old_text) - context.text_range().start();
            implement_trait(
                ctx,
                &context,
                ref_,
                &collected.type_reference,
                &collected.trait_,
                &collected.substitutions,
            );

            let Some(new_text) = db.file_text(file_id) else {
                return;
            };
            if new_text == old_text {
                return;
            }
            let Some(start) = TextSize::of(&*new_text).checked_sub(tail_len) else {
                return;
            };
            let Some(root) = db.rust_syntax(file_id) else {
                return;
            };
            let Some(relocated) = root
                .descendants()
                .filter_map(RsImplItem::cast)
                .find(|it| it.syntax().text_range().start() == start)
            else {
                return;
            };
            context = PsiNode::new(relocated);
        }
    }
}

/// Inserts `impl SuperTrait for Type {}` with the generic parameters and bounds it needs before
/// `context`, imports what it mentions and generates its missing members.
fn implement_trait(
    ctx: &mut ActionContext<'_>,
    context: &PsiNode<RsImplItem>,
    super_trait_ref: &PsiNode<RsTraitRef>,
    type_reference: &PsiNode<RsTypeReference>,
    trait_: &BoundElement<PsiNode<RsTraitItem>>,
    substitutions: &[RsPsiSubstitution],
) {
    let db = ctx.db;
    let Some(context_element) = AnyRsElement::from_psi_node(context.upcast()) else {
        return;
    };
    let renderer = ImportingPsiRenderer::new(
        db,
        PsiRenderingOptions::default(),
        substitutions.to_vec(),
        context_element,
    );
    let factory = RsPsiFactory::new();

    let mut type_references: Vec<PsiNode<RsTypeReference>> =
        super_trait_ref.descendants_of_type(db);
    type_references.extend(type_reference.descendants_of_type::<PsiNode<RsTypeReference>>(db));
    let types: Vec<Ty> = type_references
        .iter()
        .map(|it| it.raw_type(db).substitute(&trait_.subst))
        .collect();
    let constraints = GenericConstraints::create(db, context).filter_by_types(db, &types);

    let type_parameters = constraints.build_type_parameters(db);
    let trait_text = renderer.render_trait_ref(db, super_trait_ref);
    let type_text = renderer.render_type_reference(db, type_reference);
    let where_clause = constraints.build_where_clause(db);

    let text = format!("impl{type_parameters} {trait_text} for {type_text}{where_clause} {{}}");
    let Some(impl_) = factory.try_create_impl_item(&text) else {
        return;
    };

    let Some(place) = PsiInsertionPlace::for_item_before(db, context) else {
        return;
    };

    let impl_text = impl_.syntax().text().to_string();
    let mut editor = SyntaxEditor::new(place.root());
    let Some(file_id) = editor.root().file_id() else {
        return;
    };
    place.insert(&mut editor, impl_.syntax().clone());
    let edit = match editor.finish() {
        Ok(edit) => edit.text_edit,
        Err(error) => {
            tracing::error!("cannot insert an impl: {error}");
            return;
        }
    };
    let Some(mut range) = inserted_range(&edit, &impl_text) else {
        return;
    };
    let mut ref_range = (super_trait_ref.file_id() == Some(file_id))
        .then(|| shift_range(&edit, super_trait_ref.text_range()));
    if commit(ctx, file_id, edit).is_none() {
        return;
    }

    let Some(file_text) = db.file_text(file_id) else {
        return;
    };
    let edit = spacing_edit(&file_text, range);
    range = shift_range(&edit, range);
    ref_range = ref_range.map(|it| shift_range(&edit, it));
    if commit(ctx, file_id, edit).is_none() {
        return;
    }

    let Some(mut inserted) = find_node::<RsImplItem>(db, file_id, range) else {
        return;
    };
    let candidates = renderer.items_to_import().to_vec();
    if !candidates.is_empty() {
        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };
        let mut editor = SyntaxEditor::new(root);
        for candidate in &candidates {
            candidate.import(db, &mut editor, &inserted);
        }
        let edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("cannot import the items of an impl: {error}");
                return;
            }
        };
        range = shift_range(&edit, range);
        ref_range = ref_range.map(|it| shift_range(&edit, it));
        if commit(ctx, file_id, edit).is_none() {
            return;
        }
        let Some(relocated) = find_node::<RsImplItem>(db, file_id, range) else {
            return;
        };
        inserted = relocated;
    }

    let super_trait_ref = ref_range
        .and_then(|range| find_node::<RsTraitRef>(db, file_id, range))
        .unwrap_or_else(|| super_trait_ref.clone());
    generate_missing_trait_members(ctx, &inserted, &super_trait_ref);
}

fn commit(ctx: &mut ActionContext<'_>, file_id: FileId, edit: TextEdit) -> Option<()> {
    if edit.is_empty() {
        return Some(());
    }
    let result = ctx
        .transaction
        .add_file_edit(file_id, edit)
        .map_err(Into::into)
        .and_then(|()| ctx.commit());
    if let Err(error) = result {
        tracing::error!("cannot implement a supertrait: {error}");
        return None;
    }
    Some(())
}

/// The node of type `N` at `range` in the current version of `file_id`.
fn find_node<N: AstNode>(db: &RoverDb, file_id: FileId, range: TextRange) -> Option<PsiNode<N>> {
    let root = db.rust_syntax(file_id)?;
    root.descendants()
        .filter_map(N::cast)
        .find(|it| it.syntax().text_range() == range)
        .map(PsiNode::new)
}

fn len_delta(indel: &Indel) -> i64 {
    i64::from(u32::from(TextSize::of(&indel.insert))) - i64::from(u32::from(indel.delete.len()))
}

/// Where `text` ends up after applying `edit`, if it is a part of the text inserted by `edit`.
fn inserted_range(edit: &TextEdit, text: &str) -> Option<TextRange> {
    let mut shift = 0i64;
    for indel in edit {
        if let Some(position) = indel.insert.find(text) {
            let start = i64::from(u32::from(indel.delete.start())) + shift + position as i64;
            return Some(TextRange::at(
                TextSize::new(u32::try_from(start).ok()?),
                TextSize::of(text),
            ));
        }
        shift += len_delta(indel);
    }
    None
}

/// Where `range` ends up after applying `edit`, which does not replace the text at the bounds
/// of the range, but may insert text before it and change whitespace around and inside of it.
fn shift_range(edit: &TextEdit, range: TextRange) -> TextRange {
    let mut start = i64::from(u32::from(range.start()));
    let mut len = i64::from(u32::from(range.len()));
    for indel in edit {
        if indel.delete.end() <= range.start() {
            start += len_delta(indel);
        } else if indel.delete.start() >= range.start() && indel.delete.start() < range.end() {
            len += len_delta(indel);
        }
    }
    TextRange::at(
        TextSize::new(u32::try_from(start).unwrap_or_default()),
        TextSize::new(u32::try_from(len).unwrap_or_default()),
    )
}

/// Separates the item at `range` from its neighbours with blank lines, keeping its indentation.
fn spacing_edit(text: &str, range: TextRange) -> TextEdit {
    const WHITESPACE: [char; 4] = [' ', '\t', '\n', '\r'];
    let start = usize::from(range.start());
    let end = usize::from(range.end());

    let before = &text[..start];
    let content_before = before.trim_end_matches(WHITESPACE);
    let line_start = before.rfind('\n').map_or(0, |it| it + 1);
    let indent = &text[line_start..start];
    let indent = &indent[..indent.len() - indent.trim_start_matches(WHITESPACE).len()];
    let needed_before = match content_before {
        "" => 0,
        _ if content_before.ends_with('{') => 1,
        _ => 2,
    };

    let after = &text[end..];
    let content_after = after.trim_start_matches(WHITESPACE);
    let after_whitespace = &after[..after.len() - content_after.len()];
    let needed_after = match content_after {
        "" => 0,
        _ if content_after.starts_with('}') => 1,
        _ => 2,
    };

    let line_breaks = |whitespace: &str| whitespace.matches('\n').count();
    let mut indels = Vec::new();
    if line_breaks(&before[content_before.len()..]) < needed_before {
        indels.push(Indel::replace(
            TextRange::new(TextSize::of(content_before), range.start()),
            format!("{}{indent}", "\n".repeat(needed_before)),
        ));
    }
    if line_breaks(after_whitespace) < needed_after {
        let indent = if needed_after == 1 { "" } else { indent };
        indels.push(Indel::replace(
            TextRange::new(
                range.end(),
                TextSize::of(text) - TextSize::of(content_after),
            ),
            format!("{}{indent}", "\n".repeat(needed_after)),
        ));
    }
    TextEdit::from_indels(indels).unwrap_or_default()
}

/// Collects `trait_` and its supertraits, transitively, in depth-first order with the trait
/// references naming them, and the substitutions of those references.
fn collect_super_traits(
    db: &RoverDb,
    trait_: &BoundElement<PsiNode<RsTraitItem>>,
    ref_: &PsiNode<RsTraitRef>,
    substitutions: &mut Vec<RsPsiSubstitution>,
    ordered: &mut Vec<(BoundElement<PsiNode<RsTraitItem>>, PsiNode<RsTraitRef>)>,
    visited: &mut FxHashSet<BoundElement<PsiNode<RsTraitItem>>>,
) {
    if !visited.insert(trait_.clone()) {
        return;
    }
    ordered.push((trait_.clone(), ref_.clone()));

    let Some(bounds) = trait_.element.type_param_bounds(db) else {
        return;
    };
    for polybound in bounds.polybound_list(db) {
        let Some(trait_ref) = polybound.bound(db).and_then(|it| it.trait_ref(db)) else {
            continue;
        };
        let Some(super_trait) = trait_ref.resolve_to_bound_trait(db) else {
            continue;
        };
        let Some(path) = trait_ref.path(db) else {
            continue;
        };
        let Some(super_trait_element) = AnyRsElement::from_psi_node(super_trait.element.upcast())
        else {
            continue;
        };
        substitutions.push(path_psi_subst(db, &path, &super_trait_element, None));
        collect_super_traits(
            db,
            &super_trait.substitute(&trait_.subst),
            &trait_ref,
            substitutions,
            ordered,
            visited,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    fn insert_before(text: &str, anchor: &str, item: &str) -> (String, TextRange) {
        let offset = text.find(anchor).unwrap();
        let edit = TextEdit::insert(TextSize::new(offset as u32), item);
        let range = inserted_range(&edit, item).unwrap();
        let text = edit.apply(text);
        let spacing = spacing_edit(&text, range);
        (spacing.apply(&text), shift_range(&spacing, range))
    }

    #[test]
    fn spacing_separates_items_with_blank_lines() {
        let (text, range) = insert_before(
            "struct S;\n\nimpl B for S {}\n",
            "impl B",
            "impl A for S {}",
        );
        assert_eq!(text, "struct S;\n\nimpl A for S {}\n\nimpl B for S {}\n");
        assert_eq!(
            &text[usize::from(range.start())..usize::from(range.end())],
            "impl A for S {}"
        );
    }

    #[test]
    fn spacing_keeps_indentation() {
        let (text, range) = insert_before(
            "mod m {\n    struct S;\n    impl B for S {}\n}\n",
            "impl B",
            "impl A for S {}",
        );
        assert_eq!(
            text,
            "mod m {\n    struct S;\n\n    impl A for S {}\n\n    impl B for S {}\n}\n"
        );
        assert_eq!(
            &text[usize::from(range.start())..usize::from(range.end())],
            "impl A for S {}"
        );
    }

    #[test]
    fn spacing_at_start_of_file() {
        let (text, _) = insert_before("impl B for S {}", "impl B", "impl A for S {}");
        assert_eq!(text, "impl A for S {}\n\nimpl B for S {}");
    }

    #[test]
    fn shift_follows_insertions_before_the_range() {
        let edit = TextEdit::insert(TextSize::new(4), "use a;\n");
        assert_eq!(shift_range(&edit, range(4, 9)), range(11, 16));
        assert_eq!(shift_range(&edit, range(0, 3)), range(0, 3));
    }
}
