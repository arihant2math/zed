//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractTrait/RsExtractTraitProcessor.kt

use indexmap::IndexSet;
use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_core::import::ImportCandidate;
use rover_core::import::RsImportHelper;
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsNode,
};
use rover_core::psi::ext::{
    AnyRsQualifiedNamedElement, AnyRsTraitOrImpl, RsAttr, RsElementExt, RsInnerAttributeOwner,
    RsMetaItemRsMetaItemPsiOrStubExt, RsNamedElement, RsOuterAttributeOwner, RsTraitItemExt,
    RsTraitOrImpl, RsTraitOrImplExt, RsVisibility, RsVisible,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsConstant, RsFunction, RsImplItem, RsTraitItem, RsTypeAlias, RsTypeReference, RsVis,
};
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, TreeOrigin};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::formatter::impl_::utils::UtilsPsiElementExt;
use crate::framework::refactoring::RefactoringContext;
use crate::utils::extract_utils::GenericConstraints;
use crate::utils::import::ImportUtilsImportCandidateExt;

/// This refactoring can be applied to either inherent impl or trait.
///
/// ## `impl Struct`
/// - Create `trait NewTrait` and `impl NewTrait for Struct`
/// - Move members from `impl Struct` to `impl NewTrait for Struct`
/// - Find references to moved members and add trait imports
///
/// `impl Struct { ... }`
/// ⇒
/// ```
/// trait NewTrait { ... }
/// impl NewTrait for Struct { ... }
/// ```
///
///
/// ## `trait Trait`
/// - Create `trait NewTrait`, add super `: NewTrait`
/// - For each `impl Trait for Struct`:
///     - Create `impl NewTrait for Struct`
///     - Move members from `impl Trait for Struct` to `impl NewTrait for Struct`
///     - Find references to moved members and add trait imports
///
/// ```
/// trait OldTrait { ... }
/// impl OldTrait for StructN { ... }
/// ```
/// ⇒
/// ```
/// trait NewTrait { ... }
/// impl NewTrait for StructN { ... }
/// ```
pub struct RsExtractTraitProcessor {
    trait_or_impl: AnyRsTraitOrImpl,
    trait_name: String,
    members: Vec<AnyRsItemElement>,
}

pub(crate) struct MemberUsage {
    pub(crate) reference: Box<dyn RsReference>,
}

pub(crate) struct ImplUsage {
    pub(crate) impl_: PsiNode<RsImplItem>,
}

pub(crate) enum ExtractTraitUsage {
    Member(MemberUsage),
    Impl(ImplUsage),
}

/// The outer and inner attributes copied to a new trait or impl, in the order they are
/// inserted in.
struct Attributes {
    outer: Vec<String>,
    inner: Vec<String>,
}

/// The syntax edits of the refactoring, one editor for every edited tree.
///
/// Items inserted next to the same anchor are placed directly after the anchor, the latest
/// first, like `PsiElement.addAfter` does.
#[derive(Default)]
struct Edits {
    editors: Vec<SyntaxEditor>,
    after: Vec<(SyntaxNode, Vec<SyntaxElement>)>,
    deleted_first_items: Vec<SyntaxNode>,
    deleted_items: Vec<SyntaxNode>,
}

impl Edits {
    fn editor(&mut self, node: &SyntaxNode) -> &mut SyntaxEditor {
        let index = match self
            .editors
            .iter()
            .position(|editor| editor.root().is_in_same_tree(node))
        {
            Some(index) => index,
            None => {
                self.editors.push(SyntaxEditor::new(node.clone()));
                self.editors.len() - 1
            }
        };
        &mut self.editors[index]
    }

    fn insert_after(&mut self, anchor: &SyntaxNode, new: Vec<SyntaxElement>) {
        self.editor(anchor);
        match self.after.iter_mut().find(|(node, _)| node == anchor) {
            Some((_, elements)) => {
                elements.splice(0..0, new);
            }
            None => self.after.push((anchor.clone(), new)),
        }
    }

    fn delete_with_previous_whitespace(&mut self, node: &SyntaxNode) {
        let editor = self.editor(node);
        delete_with_previous_whitespace(editor, node);
    }

    /// Deletes an item together with the whitespace before it.
    fn delete_item(&mut self, item: &SyntaxNode) {
        if item.prev_sibling_or_token().is_none() {
            self.deleted_first_items.push(item.clone());
        }
        self.deleted_items.push(item.clone());
        self.delete_with_previous_whitespace(item);
    }

    /// Deletes `deleted` members of `members` together with the whitespace before them, and the
    /// whitespace before the closing brace if no members remain.
    fn delete_members(&mut self, members: &SyntaxNode, deleted: &[SyntaxNode]) {
        for member in deleted {
            self.delete_with_previous_whitespace(member);
        }
        let remaining = members.children_with_tokens().any(|child| {
            let is_deleted = child.as_node().is_some_and(|node| deleted.contains(node));
            let is_trivia = [
                SyntaxKind::WHITE_SPACE,
                SyntaxKind::LBRACE,
                SyntaxKind::RBRACE,
            ]
            .iter()
            .any(|kind| child.kind() == kind.raw());
            !is_deleted && !is_trivia
        });
        if remaining {
            return;
        }
        let rbrace = members
            .last_child_or_token()
            .filter(|child| child.kind() == SyntaxKind::RBRACE.raw());
        if let Some(whitespace) = rbrace.and_then(|rbrace| previous_whitespace(&rbrace)) {
            self.editor(members).delete(whitespace);
        }
    }

    /// The editors with the queued insertions applied.
    fn into_editors(mut self) -> Vec<SyntaxEditor> {
        for (anchor, mut elements) in std::mem::take(&mut self.after) {
            if self.deleted_first_items.contains(&anchor) && !elements.is_empty() {
                elements.remove(0);
            }
            if let Some((whitespace, separator)) = self.separator_after(&anchor) {
                self.editor(&anchor)
                    .replace(whitespace, RsPsiFactory::new().create_whitespace(&separator));
            }
            self.editor(&anchor)
                .insert_all_after(anchor.clone(), elements);
        }
        self.editors
    }

    /// The whitespace after `anchor`, before which new items are inserted, and its replacement
    /// separating the new items from the next top-level item by a blank line, if it lacks one.
    fn separator_after(&self, anchor: &SyntaxNode) -> Option<(SyntaxToken, String)> {
        let whitespace = anchor
            .next_sibling_or_token()?
            .into_token()
            .filter(|token| token.kind() == SyntaxKind::WHITE_SPACE.raw())?;
        let next = whitespace.next_sibling_or_token()?;
        let is_deleted = next
            .as_node()
            .is_some_and(|node| self.deleted_items.contains(node));
        if is_deleted || !next.is_top_level_item() {
            return None;
        }
        let text = whitespace.text();
        if text.matches('\n').count() >= 2 {
            return None;
        }
        let indent = text.rsplit_once('\n').map_or(text, |(_, indent)| indent);
        let separator = format!("\n\n{indent}");
        Some((whitespace, separator))
    }

    /// The text edits of all edited files, or `None` if an edit is invalid.
    fn finish(self) -> Option<Vec<(FileId, TextEdit)>> {
        let mut result = Vec::new();
        for editor in self.into_editors() {
            let file_id = editor.root().file_id()?;
            match editor.finish() {
                Ok(edit) => result.push((file_id, edit.text_edit)),
                Err(error) => {
                    tracing::error!("cannot extract trait: {error}");
                    return None;
                }
            }
        }
        Some(result)
    }
}

impl RsExtractTraitProcessor {
    pub fn new(
        trait_or_impl: AnyRsTraitOrImpl,
        trait_name: String,
        members: Vec<AnyRsItemElement>,
    ) -> RsExtractTraitProcessor {
        RsExtractTraitProcessor {
            trait_or_impl,
            trait_name,
            members,
        }
    }

    pub fn trait_or_impl(&self) -> &AnyRsTraitOrImpl {
        &self.trait_or_impl
    }

    pub fn trait_name(&self) -> &str {
        &self.trait_name
    }

    pub fn members(&self) -> &[AnyRsItemElement] {
        &self.members
    }

    pub fn command_name() -> String {
        RsBundle::message("command.name.extract.trait", &[])
    }

    /// The elements shown as the subject of the refactoring: the trait or impl and the usages.
    pub(crate) fn usage_view_elements(&self, usages: &[ExtractTraitUsage]) -> Vec<AnyRsElement> {
        let mut elements: Vec<AnyRsElement> = AnyRsElement::from_psi_node(self.trait_or_impl.psi())
            .into_iter()
            .collect();
        for usage in usages {
            match usage {
                ExtractTraitUsage::Member(usage) => elements.push(usage.reference.element()),
                ExtractTraitUsage::Impl(usage) => {
                    elements.extend(AnyRsElement::from_psi_node(usage.impl_.psi()));
                }
            }
        }
        elements
    }

    /// Finds the impls of the trait and the references to the members, then performs the
    /// refactoring, adding its edits to the transaction of `ctx`.
    pub fn run(&self, ctx: &mut RefactoringContext<'_>) {
        let usages = self.find_usages(ctx.db);
        self.perform_refactoring(ctx, &usages);
    }

    pub(crate) fn find_usages(&self, db: &RoverDb) -> Vec<ExtractTraitUsage> {
        let impls = match &self.trait_or_impl {
            AnyRsTraitOrImpl::TraitItem(trait_) => trait_.search_for_implementations(db),
            AnyRsTraitOrImpl::ImplItem(_) => Vec::new(),
        };
        let members_names = self.members_names(db);
        let members_in_impls = impls
            .iter()
            .flat_map(|impl_| get_members_with_names(db, impl_, &members_names));

        let members_all: Vec<AnyRsItemElement> = self
            .members
            .iter()
            .cloned()
            .chain(members_in_impls)
            .collect();
        let member_usages = members_all
            .iter()
            .flat_map(|member| member.search_references(db, None))
            .map(|reference| ExtractTraitUsage::Member(MemberUsage { reference }));

        let impl_usages = impls
            .into_iter()
            .map(|impl_| ExtractTraitUsage::Impl(ImplUsage { impl_ }));
        impl_usages.chain(member_usages).collect()
    }

    pub(crate) fn perform_refactoring(
        &self,
        ctx: &mut RefactoringContext<'_>,
        usages: &[ExtractTraitUsage],
    ) {
        let db = ctx.db;
        let psi_factory = RsPsiFactory::new();
        if !is_physical(&self.trait_or_impl.syntax(db)) {
            return;
        }
        let mut edits = Edits::default();

        let new_trait_constraints = self.create_new_trait_constraints(db);
        let Some(new_trait_text) =
            self.create_new_trait(db, &psi_factory, &mut edits, &new_trait_constraints)
        else {
            return;
        };
        if let AnyRsTraitOrImpl::TraitItem(trait_) = &self.trait_or_impl {
            self.add_derived_bound(db, &psi_factory, &mut edits, trait_);
        }

        let mut import_mods: IndexSet<AnyRsMod> = usages
            .iter()
            .filter_map(|usage| match usage {
                ExtractTraitUsage::Member(usage) => usage.reference.element().containing_mod(db),
                ExtractTraitUsage::Impl(_) => None,
            })
            .collect();

        let trait_mod = self.trait_or_impl.containing_mod(db);
        let mut impls: Vec<PsiNode<RsImplItem>> = usages
            .iter()
            .filter_map(|usage| match usage {
                ExtractTraitUsage::Impl(usage) => Some(usage.impl_.clone()),
                ExtractTraitUsage::Member(_) => None,
            })
            .collect();
        if let AnyRsTraitOrImpl::ImplItem(impl_) = &self.trait_or_impl {
            impls.push(impl_.clone());
        }
        for impl_ in &impls {
            let impl_syntax = impl_.syntax(db);
            if !is_physical(&impl_syntax) {
                continue;
            }
            if !self.create_new_impl(db, &psi_factory, &mut edits, impl_, &new_trait_constraints) {
                continue;
            }
            if let Some(impl_mod) = impl_.containing_mod(db)
                && Some(&impl_mod) != trait_mod.as_ref()
            {
                import_mods.insert(impl_mod);
            }

            let is_inherent = impl_.syntax_node(db).trait_ref().is_none();
            if is_inherent && self.is_empty_after_extraction(db, impl_) {
                edits.delete_item(&impl_syntax);
            }
        }

        let Some(text_edits) = self.commit_edits(ctx, edits) else {
            return;
        };
        if import_mods.is_empty() {
            return;
        }
        let Some(new_trait) = self.find_new_trait(db, &new_trait_text) else {
            return;
        };
        let mut import_edits = Edits::default();
        self.add_trait_imports(db, &mut import_edits, &text_edits, &import_mods, &new_trait);
        self.commit_edits(ctx, import_edits);
    }

    /// Adds `edits` to the transaction and commits it, returning the edits per file.
    fn commit_edits(
        &self,
        ctx: &mut RefactoringContext<'_>,
        edits: Edits,
    ) -> Option<FxHashMap<FileId, TextEdit>> {
        let file_edits = edits.finish()?;
        let mut text_edits = FxHashMap::default();
        for (file_id, edit) in file_edits {
            if let Err(error) = ctx.transaction.add_file_edit(file_id, edit.clone()) {
                tracing::error!("cannot extract trait: {error}");
                return None;
            }
            text_edits.insert(file_id, edit);
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot extract trait: {error}");
            return None;
        }
        Some(text_edits)
    }

    fn members_names(&self, db: &RoverDb) -> FxHashSet<SmolStr> {
        self.members
            .iter()
            .filter_map(|member| item_name(db, member))
            .collect()
    }

    fn create_new_trait_constraints(&self, db: &RoverDb) -> GenericConstraints {
        let types_inside_members: Vec<PsiNode<RsTypeReference>> = self
            .members
            .iter()
            .filter_map(|member| match member {
                AnyRsItemElement::Function(function) => Some(function.syntax_node(db)),
                _ => None,
            })
            .flat_map(|function| {
                let roots = [
                    function.ret_type().map(|it| it.syntax().clone()),
                    function
                        .value_parameter_list()
                        .map(|it| it.syntax().clone()),
                ];
                roots.into_iter().flatten().flat_map(|root| {
                    root.descendants()
                        .filter_map(RsTypeReference::cast)
                        .map(PsiNode::new)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        GenericConstraints::create(db, &self.trait_or_impl)
            .filter_by_type_references(db, &types_inside_members)
    }

    /// Queues the insertion of the new trait and returns its text.
    fn create_new_trait(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        edits: &mut Edits,
        constraints: &GenericConstraints,
    ) -> Option<String> {
        let type_parameters = constraints.build_type_parameters(db);
        let where_clause = constraints.build_where_clause(db);

        let source = self.trait_or_impl.syntax(db);
        let members: Vec<SyntaxNode> = self.members.iter().map(|it| it.syntax(db)).collect();
        let members_text: Vec<String> = match &self.trait_or_impl {
            AnyRsTraitOrImpl::ImplItem(_) => members
                .iter()
                .map(|member| abstract_member_text(db, psi_factory, member))
                .collect(),
            AnyRsTraitOrImpl::TraitItem(_) => members.iter().map(|it| it.text()).collect(),
        };

        let visibility = self.get_trait_visibility(db);
        let indent = indent_of(&source);
        let attributes = self.copy_attributes(db, &self.trait_or_impl);
        let header = format!(
            "{visibility}trait {}{type_parameters}{where_clause} ",
            self.trait_name
        );
        let text = render_item(&indent, &attributes, &header, &members_text);
        let trait_ = psi_factory.try_create_trait_item(&text)?;

        if let AnyRsTraitOrImpl::TraitItem(trait_item) = &self.trait_or_impl
            && let Some(old_members) = trait_item.syntax_node(db).members()
        {
            edits.delete_members(old_members.syntax(), &members);
        }
        let trait_syntax = trait_.syntax().clone();
        let new_trait_text = trait_syntax.text();
        edits.insert_after(&source, new_item(psi_factory, &indent, trait_syntax));
        Some(new_trait_text)
    }

    /// Queues the insertion of an impl of the new trait after `impl_`, which is either an
    /// inherent impl or an impl of an existing derived trait, and the removal of the moved
    /// members from `impl_`. Returns `false` if the impl can't be created.
    fn create_new_impl(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        edits: &mut Edits,
        impl_: &PsiNode<RsImplItem>,
        trait_constraints: &GenericConstraints,
    ) -> bool {
        let impl_node = impl_.syntax_node(db);
        let Some(type_text) = impl_node.type_reference().map(|it| it.syntax().text()) else {
            return false;
        };
        let type_parameters_struct = impl_node
            .type_parameter_list()
            .map(|it| it.syntax().text())
            .unwrap_or_default();
        let where_clause_struct = impl_node
            .where_clause()
            .map(|it| format!(" {}", it.syntax().text()))
            .unwrap_or_default();
        let type_arguments_trait = trait_constraints.build_type_arguments(db);

        let members_to_move = self.members_to_move(db, impl_);
        let members_text: Vec<String> = members_to_move
            .iter()
            .map(|member| text_without_visibility(member))
            .collect();
        let impl_syntax = impl_node.syntax().clone();
        let indent = indent_of(&impl_syntax);
        let attributes = self.copy_attributes(db, &self.trait_or_impl);
        let header = format!(
            "impl{type_parameters_struct} {}{type_arguments_trait} for {type_text}{where_clause_struct} ",
            self.trait_name
        );
        let text = render_item(&indent, &attributes, &header, &members_text);
        let Some(new_impl) = psi_factory.try_create_impl_item(&text) else {
            return false;
        };

        self.extract_members_from_old_impl(edits, &impl_node, &members_to_move);
        edits.insert_after(
            &impl_syntax,
            new_item(psi_factory, &indent, new_impl.syntax().clone()),
        );
        true
    }

    fn get_trait_visibility(&self, db: &RoverDb) -> String {
        let united_visibility = match &self.trait_or_impl {
            AnyRsTraitOrImpl::TraitItem(_) => self.trait_or_impl.visibility(db),
            AnyRsTraitOrImpl::ImplItem(_) => self
                .members
                .iter()
                .map(|member| member.visibility(db))
                .reduce(|united, visibility| united.unite(db, &visibility))
                .unwrap_or(RsVisibility::Private),
        };
        united_visibility.format(db)
    }

    /// The members of `impl_` that the new impl takes over.
    fn members_to_move(&self, db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> Vec<SyntaxNode> {
        get_members_with_names(db, impl_, &self.members_names(db))
            .iter()
            .map(|member| member.syntax(db))
            .collect()
    }

    fn extract_members_from_old_impl(
        &self,
        edits: &mut Edits,
        impl_: &RsImplItem,
        members_to_move: &[SyntaxNode],
    ) {
        if let Some(members) = impl_.members() {
            edits.delete_members(members.syntax(), members_to_move);
        }
    }

    /// Whether `impl_` has no members left after the extraction.
    fn is_empty_after_extraction(&self, db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> bool {
        let moved: FxHashSet<_> = get_members_with_names(db, impl_, &self.members_names(db))
            .iter()
            .map(|member| member.node_key())
            .collect();
        impl_
            .explicit_members(db)
            .iter()
            .all(|member| moved.contains(&member.node_key()))
    }

    /// The attributes of `source` except for docs, in the order they get after being inserted
    /// one by one in front of the existing ones.
    fn copy_attributes(&self, db: &RoverDb, source: &AnyRsTraitOrImpl) -> Attributes {
        let is_copied = |meta_item: Option<PsiNode<rover_syntax::generated::nodes::RsMetaItem>>| {
            meta_item.and_then(|it| it.name(db)).as_deref() != Some("doc")
        };
        let outer = source
            .outer_attr_list(db)
            .iter()
            .rev()
            .filter(|attr| is_copied(RsAttr::meta_item(*attr, db)))
            .map(|attr| attr.text(db))
            .collect();
        let inner = source
            .inner_attr_list(db)
            .iter()
            .rev()
            .filter(|attr| is_copied(RsAttr::meta_item(*attr, db)))
            .map(|attr| attr.text(db))
            .collect();
        Attributes { outer, inner }
    }

    fn add_derived_bound(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        edits: &mut Edits,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let trait_node = trait_.syntax_node(db);
        match trait_node.type_param_bounds() {
            None => {
                let anchor = trait_node
                    .type_parameter_list()
                    .map(|it| SyntaxElement::from(it.syntax().clone()))
                    .or_else(|| trait_node.identifier().map(SyntaxElement::from));
                let Some(anchor) = anchor else {
                    return;
                };
                let bounds = psi_factory.create_type_param_bounds(&self.trait_name);
                edits
                    .editor(trait_node.syntax())
                    .insert_after(anchor, bounds.syntax().clone());
            }
            Some(type_param_bounds) => {
                let Some(colon) = type_param_bounds.colon() else {
                    return;
                };
                let polybound = psi_factory.create_polybound(&self.trait_name);
                edits.editor(trait_node.syntax()).insert_all_after(
                    colon,
                    vec![
                        psi_factory.create_whitespace(" ").into(),
                        polybound.syntax().clone().into(),
                        psi_factory.create_whitespace(" ").into(),
                        psi_factory.create_plus().into(),
                    ],
                );
            }
        }
    }

    /// The new trait in the current version of the file of the trait or impl.
    fn find_new_trait(&self, db: &RoverDb, text: &str) -> Option<PsiNode<RsTraitItem>> {
        let file_id = self.trait_or_impl.psi().file_id()?;
        let root = db.rust_syntax(file_id)?;
        let node = root.descendants().find(|node| {
            node.kind() == SyntaxKind::TRAIT_ITEM.raw()
                && usize::from(node.text_range().len()) == text.len()
                && node.text() == text
        })?;
        PsiNode::from_file_ptr(db, file_id, SyntaxNodePtr::new(&node))
    }

    /// Imports `trait_` into each of `mods`, whose positions in the files are given in terms
    /// of the files before `text_edits`.
    fn add_trait_imports(
        &self,
        db: &RoverDb,
        edits: &mut Edits,
        text_edits: &FxHashMap<FileId, TextEdit>,
        mods: &IndexSet<AnyRsMod>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let Some(trait_element) = AnyRsQualifiedNamedElement::from_psi_node(trait_.psi()) else {
            return;
        };
        for mod_ in mods {
            let Some(mod_syntax) =
                relocate(db, &mod_.psi(), text_edits).and_then(|mod_| mod_.try_syntax(db))
            else {
                continue;
            };
            let Some(first_child) = mod_syntax.first_child() else {
                continue;
            };
            let context = PsiNode::new(RsNode::from(first_child.clone()));
            RsImportHelper::import_element(
                db,
                &context,
                trait_element.clone(),
                &mut |candidate: &ImportCandidate| {
                    candidate.import(db, edits.editor(&first_child), &context);
                },
            );
        }
    }
}

fn get_members_with_names(
    db: &RoverDb,
    impl_: &PsiNode<RsImplItem>,
    names: &FxHashSet<SmolStr>,
) -> Vec<AnyRsItemElement> {
    let Some(members) = RsTraitOrImpl::members(impl_, db) else {
        return Vec::new();
    };
    members
        .children_of_type::<AnyRsItemElement>(db)
        .into_iter()
        .filter(|member| item_name(db, member).is_some_and(|name| names.contains(&name)))
        .collect()
}

fn item_name(db: &RoverDb, item: &AnyRsItemElement) -> Option<SmolStr> {
    AnyRsNamedElement::from_psi_node(item.psi())?.name(db)
}

fn is_physical(node: &SyntaxNode) -> bool {
    matches!(node.origin(), TreeOrigin::Physical(_))
}

/// The node `node` of the version of its file before `text_edits` in the current version.
fn relocate(
    db: &RoverDb,
    node: &PsiNode<RsNode>,
    text_edits: &FxHashMap<FileId, TextEdit>,
) -> Option<PsiNode<RsNode>> {
    let file_id = node.file_id()?;
    let ptr = if node.kind() == SyntaxKind::FILE {
        SyntaxNodePtr::new(&db.rust_syntax(file_id)?)
    } else {
        let range = match text_edits.get(&file_id) {
            Some(edit) => edit.apply_to_range(node.text_range())?,
            None => node.text_range(),
        };
        SyntaxNodePtr {
            raw_kind: node.ptr().raw_kind,
            range,
        }
    };
    PsiNode::from_file_ptr(db, file_id, ptr)
}

/// The indentation of the line `node` starts at, if it is the first thing on it.
fn indent_of(node: &SyntaxNode) -> String {
    node.prev_sibling_or_token()
        .and_then(SyntaxElement::into_token)
        .filter(|token| token.kind() == SyntaxKind::WHITE_SPACE.raw())
        .and_then(|whitespace| {
            let (_, indent) = whitespace.text().rsplit_once('\n')?;
            Some(indent.to_owned())
        })
        .unwrap_or_default()
}

/// The elements inserted after an item at `indent`: a blank line and the new `item`.
fn new_item(psi_factory: &RsPsiFactory, indent: &str, item: SyntaxNode) -> Vec<SyntaxElement> {
    vec![
        psi_factory
            .create_whitespace(&format!("\n\n{indent}"))
            .into(),
        item.into(),
    ]
}

/// The text of a trait or an impl at `indent`; its first line is not indented.
fn render_item(indent: &str, attributes: &Attributes, header: &str, members: &[String]) -> String {
    let mut text = String::new();
    for attribute in &attributes.outer {
        text.push_str(attribute);
        text.push('\n');
        text.push_str(indent);
    }
    text.push_str(header);
    text.push('{');
    let body = attributes.inner.iter().chain(members).collect::<Vec<_>>();
    if body.is_empty() {
        text.push('}');
        return text;
    }
    for line in body {
        text.push('\n');
        text.push_str(indent);
        text.push_str("    ");
        text.push_str(line);
    }
    text.push('\n');
    text.push_str(indent);
    text.push('}');
    text
}

fn previous_whitespace(element: &SyntaxElement) -> Option<SyntaxElement> {
    element
        .prev_sibling_or_token()
        .filter(|previous| previous.kind() == SyntaxKind::WHITE_SPACE.raw())
}

fn delete_with_previous_whitespace(editor: &mut SyntaxEditor, node: &SyntaxNode) {
    let element = SyntaxElement::from(node.clone());
    match previous_whitespace(&element) {
        Some(whitespace) => editor.delete_all(whitespace..=element),
        None => editor.delete(element),
    }
}

/// Deletes the visibility modifier with the whitespace after it.
fn delete_visibility(editor: &mut SyntaxEditor, vis: &RsVis) {
    let element = SyntaxElement::from(vis.syntax().clone());
    match element
        .next_sibling_or_token()
        .filter(|next| next.kind() == SyntaxKind::WHITE_SPACE.raw())
    {
        Some(whitespace) => editor.delete_all(element..=whitespace),
        None => editor.delete(element),
    }
}

/// Deletes the elements from `first` to `last` with the whitespace before `first`.
fn delete_range_with_previous_whitespace(
    editor: &mut SyntaxEditor,
    first: SyntaxElement,
    last: SyntaxElement,
) {
    let first = previous_whitespace(&first).unwrap_or(first);
    editor.delete_all(first..=last);
}

/// The text of `member` after `edit` modified a detached copy of it.
fn edited_copy_text(
    member: &SyntaxNode,
    edit: impl FnOnce(&SyntaxNode, &mut SyntaxEditor),
) -> String {
    let copy = SyntaxNode::new_detached(member.green().clone());
    let mut editor = SyntaxEditor::new(copy.clone());
    edit(&copy, &mut editor);
    match editor.finish() {
        Ok(edit) => edit.new_root.text(),
        Err(error) => {
            tracing::error!("cannot copy {member:?}: {error}");
            member.text()
        }
    }
}

fn abstract_member_text(db: &RoverDb, psi_factory: &RsPsiFactory, member: &SyntaxNode) -> String {
    edited_copy_text(member, |copy, editor| {
        make_abstract(db, copy, psi_factory, editor)
    })
}

fn text_without_visibility(member: &SyntaxNode) -> String {
    edited_copy_text(member, |copy, editor| {
        if let Some(vis) = support::child::<RsVis>(copy) {
            delete_visibility(editor, &vis);
        }
    })
}

/// Turns `element`, a copy of a member of an impl or a trait, into a member declaration of a
/// trait: removes the visibility, the body of a function, the value of a constant and the type
/// of a type alias.
pub fn make_abstract(
    _db: &RoverDb,
    element: &SyntaxNode,
    psi_factory: &RsPsiFactory,
    editor: &mut SyntaxEditor,
) {
    if let Some(vis) = support::child::<RsVis>(element) {
        delete_visibility(editor, &vis);
    }
    if let Some(function) = RsFunction::cast(element.clone()) {
        if let Some(block) = support::child::<RsBlock>(element) {
            delete_with_previous_whitespace(editor, block.syntax());
        }
        if function.semicolon().is_none() {
            editor.append_child(element, psi_factory.create_semicolon());
        }
    } else if let Some(constant) = RsConstant::cast(element.clone()) {
        let eq = constant.eq().map(SyntaxElement::from);
        let expr = constant
            .expr()
            .map(|it| SyntaxElement::from(it.syntax().clone()));
        delete_assignment(editor, eq, expr);
    } else if let Some(type_alias) = RsTypeAlias::cast(element.clone()) {
        let eq = type_alias.eq().map(SyntaxElement::from);
        let type_reference = type_alias
            .type_reference()
            .map(|it| SyntaxElement::from(it.syntax().clone()));
        delete_assignment(editor, eq, type_reference);
    }
}

/// Deletes `= value` of a constant or a type alias.
fn delete_assignment(
    editor: &mut SyntaxEditor,
    eq: Option<SyntaxElement>,
    value: Option<SyntaxElement>,
) {
    match (eq, value) {
        (Some(eq), Some(value)) => delete_range_with_previous_whitespace(editor, eq, value),
        (Some(element), None) | (None, Some(element)) => {
            delete_range_with_previous_whitespace(editor, element.clone(), element);
        }
        (None, None) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members_of(factory: &RsPsiFactory, text: &str) -> (SyntaxNode, Vec<SyntaxNode>) {
        let file = factory.create_file(text);
        let impl_ = file
            .syntax(&RoverDb::new())
            .descendants()
            .find_map(RsImplItem::cast)
            .expect("test code has an impl");
        let members = impl_.members().expect("test impl has a body");
        let nodes = members
            .syntax()
            .children()
            .filter(|node| {
                [
                    SyntaxKind::FUNCTION,
                    SyntaxKind::CONSTANT,
                    SyntaxKind::TYPE_ALIAS,
                ]
                .iter()
                .any(|kind| node.kind() == kind.raw())
            })
            .collect();
        (members.syntax().clone(), nodes)
    }

    #[test]
    fn makes_members_abstract() {
        let db = RoverDb::new();
        let factory = RsPsiFactory::new();
        let (_, members) = members_of(
            &factory,
            "impl S {\n    /// doc\n    pub fn a(&self) -> u8 where Self: Sized { 1 }\n    pub(crate) const C: i32 = 0;\n    type T = i32;\n    fn b();\n}",
        );
        let texts: Vec<_> = members
            .iter()
            .map(|member| abstract_member_text(&db, &factory, member))
            .collect();
        assert_eq!(
            texts,
            [
                "/// doc\n    fn a(&self) -> u8 where Self: Sized;",
                "const C: i32;",
                "type T;",
                "fn b();",
            ]
        );
    }

    #[test]
    fn strips_visibility() {
        let factory = RsPsiFactory::new();
        let (_, members) = members_of(&factory, "impl S {\n    pub fn a(&self) {}\n}");
        assert_eq!(text_without_visibility(&members[0]), "fn a(&self) {}");
    }

    #[test]
    fn renders_items() {
        let attributes = Attributes {
            outer: vec!["#[b]".to_owned(), "#[a]".to_owned()],
            inner: vec!["#![c]".to_owned()],
        };
        let members = ["fn a();".to_owned()];
        assert_eq!(
            render_item("  ", &attributes, "trait T ", &members),
            "#[b]\n  #[a]\n  trait T {\n      #![c]\n      fn a();\n  }"
        );
        let none = Attributes {
            outer: Vec::new(),
            inner: Vec::new(),
        };
        assert_eq!(render_item("", &none, "trait T ", &[]), "trait T {}");
    }

    #[test]
    fn deletes_members() {
        let factory = RsPsiFactory::new();
        let text = "impl S {\n    fn a() {}\n    fn b() {}\n}";
        let (members, nodes) = members_of(&factory, text);
        let apply = |deleted: &[SyntaxNode]| {
            let mut edits = Edits::default();
            edits.delete_members(&members, deleted);
            let editor = edits.editors.pop().expect("members are edited");
            editor.finish().expect("edit is valid").new_root.text()
        };
        assert_eq!(apply(&nodes[1..]), "impl S {\n    fn a() {}\n}");
        assert_eq!(apply(&nodes[..1]), "impl S {\n    fn b() {}\n}");
        assert_eq!(apply(&nodes), "impl S {}");
    }

    #[test]
    fn inserts_latest_item_first() {
        let factory = RsPsiFactory::new();
        let db = RoverDb::new();
        let file = factory.create_file("struct S;\nimpl S {}\n");
        let impl_ = file
            .syntax(&db)
            .descendants()
            .find(|node| node.kind() == SyntaxKind::IMPL_ITEM.raw())
            .expect("test code has an impl");
        let new = |text: &str| {
            let node = factory.try_create_trait_item(text).expect("valid trait");
            new_item(&factory, "", node.syntax().clone())
        };
        let mut edits = Edits::default();
        edits.insert_after(&impl_, new("trait A {}"));
        edits.insert_after(&impl_, new("trait B {}"));
        edits.delete_item(&impl_);
        let editors = edits.into_editors();
        let [editor] = <[_; 1]>::try_from(editors).expect("one tree is edited");
        let edit = editor.finish().expect("edit is valid").text_edit;
        assert_eq!(
            edit.apply(&file.syntax(&db).text()),
            "struct S;\n\ntrait B {}\n\ntrait A {}\n"
        );
    }
}
