//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractEnumVariant/RsExtractEnumVariantProcessor.kt

use std::cmp::Reverse;

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::RsImportHelper;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsQualifiedNamedElement, RsElementExt, RsEnumVariantExt, RsNameIdentifierOwner,
    RsNamedElement, RsReferenceElement, RsTypeDeclarationElement, RsVisibilityOwner,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlockFields, RsCallExpr, RsEnumVariant, RsNamedFieldDecl, RsPatStruct, RsPatTupleStruct,
    RsPath, RsPathExpr, RsStructItem, RsStructLiteral, RsTupleFieldDecl, RsTupleFields,
    RsTypeReference,
};
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashSet;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::editor::{InlineTemplate, RangeMarker, TemplateExpression, TemplateSegment};
use crate::framework::hints::UsageInfo;
use crate::framework::refactoring::RefactoringContext;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::extract_subset_utils::find_transitive_attributes;
use crate::utils::extract_utils::GenericConstraints;
use crate::utils::import::import_utils::ImportUtilsImportCandidateExt;

const INDENT: &str = "    ";
const STRUCT_NAME_VARIABLE: &str = "STRUCT_NAME";

pub struct RsExtractEnumVariantProcessor {
    pub ctx: PsiNode<RsEnumVariant>,
}

impl RsExtractEnumVariantProcessor {
    pub const TRANSITIVE_ATTRIBUTES: &'static [&'static str] = &["derive", "repr"];

    pub fn new(ctx: PsiNode<RsEnumVariant>) -> RsExtractEnumVariantProcessor {
        RsExtractEnumVariantProcessor { ctx }
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<UsageInfo> {
        self.ctx
            .search_references(db, None)
            .into_iter()
            .filter_map(|reference| {
                let element = reference.element();
                let file_id = element.psi().file_id()?;
                let range = reference.range_in_element(db) + element.text_range().start();
                let mut usage = UsageInfo::new(file_id, range);
                usage.element = Some(element.node_key());
                Some(usage)
            })
            .collect()
    }

    pub fn perform_refactoring(&self, ctx: &mut RefactoringContext<'_>, usages: &[UsageInfo]) {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let Some(element) = create_element(db, &self.ctx, factory) else {
            return;
        };

        let Some(name) = self.ctx.name(db) else {
            return;
        };
        let Some(file_id) = self.ctx.file_id() else {
            return;
        };
        let enum_ = self.ctx.parent_enum(db);
        let type_references: Vec<PsiNode<RsTypeReference>> = element
            .type_references()
            .into_iter()
            .map(PsiNode::new)
            .collect();
        let generic_constraints = GenericConstraints::create(db, &self.ctx)
            .filter_by_type_references(db, &type_references);

        let type_parameters_text = generic_constraints.build_type_parameters(db);
        let where_clause = generic_constraints.build_where_clause(db);
        let attributes: Vec<String> =
            find_transitive_attributes(db, &enum_, Self::TRANSITIVE_ATTRIBUTES)
                .iter()
                .map(|attribute| attribute.text(db))
                .collect();
        let vis = enum_.vis(db).map(|vis| vis.text(db));

        let struct_ = element.create_struct(
            vis.as_deref(),
            &name,
            &type_parameters_text,
            &where_clause,
            &attributes,
        );

        let mut applier = Applier {
            ctx,
            tracker: OffsetTracker::default(),
        };
        let enum_point = applier.tracker.track(file_id, enum_.text_range().start());
        let fields_point = applier
            .tracker
            .track(file_id, element.to_be_replaced.text_range().start());

        let mut sorted_usages: Vec<&UsageInfo> = usages.iter().collect();
        sorted_usages.sort_by_key(|usage| Reverse(usage.range.start()));
        let mut occurrences = Vec::new();
        for usage in sorted_usages {
            let Some(reference) = usage.element else {
                continue;
            };
            let Some(root) = db.rust_syntax(usage.file_id) else {
                continue;
            };
            let Some(usage_element) = reference.ptr.to_node(&root) else {
                continue;
            };
            let Some(replacement) = element.replace_usage(&usage_element, &name) else {
                continue;
            };
            let replaced = inserted_ranges(&replacement.edit);
            if !applier.apply(usage.file_id, replacement.edit) {
                return;
            }
            occurrences.push(applier.tracker.track(usage.file_id, replacement.occurrence));
            if !applier.reformat(usage.file_id, &replaced) {
                return;
            }
        }

        let Some((enum_file, enum_offset)) = applier.tracker.get(enum_point) else {
            return;
        };
        let Some(enum_node) =
            ancestor_of_token_at(db, enum_file, enum_offset, SyntaxKind::ENUM_ITEM, |node| {
                node.text_range().start() == enum_offset
            })
        else {
            return;
        };
        let Some((edit, name_offset)) = struct_insertion(&enum_node, &struct_) else {
            return;
        };
        if !applier.apply(enum_file, edit) {
            return;
        }
        let name_point = applier.tracker.track(enum_file, name_offset);
        let Some(inserted) = applier.inserted_struct(name_point) else {
            return;
        };
        if !applier.reformat(enum_file, &[inserted.text_range()]) {
            return;
        }

        for &occurrence in &occurrences {
            let Some((occurrence_file, offset)) = applier.tracker.get(occurrence) else {
                continue;
            };
            let Some(path) = path_at(db, occurrence_file, offset) else {
                continue;
            };
            if path.reference(db).and_then(|it| it.resolve(db)).is_some() {
                continue;
            }
            let Some(inserted) = applier.inserted_struct(name_point) else {
                return;
            };
            let target = AnyRsQualifiedNamedElement::StructItem(inserted);
            RsImportHelper::import_element(db, &path, target, &mut |candidate| {
                let Some(root) = db.rust_syntax(occurrence_file) else {
                    return;
                };
                let mut editor = SyntaxEditor::new(root);
                candidate.import(db, &mut editor, &path);
                applier.apply(occurrence_file, editor.finish_text_edit());
            });
        }

        let Some(inserted) = applier.inserted_struct(name_point) else {
            return;
        };
        let type_text = inserted.declared_type(db).render_insertion_safe(
            db,
            None,
            usize::MAX,
            &FxHashSet::default(),
            true,
            true,
            true,
            true,
        );
        let Some((fields_file, fields_offset)) = applier.tracker.get(fields_point) else {
            return;
        };
        let Some(fields_node) = ancestor_of_token_at(
            db,
            fields_file,
            fields_offset,
            element.to_be_replaced_kind(),
            |node| node.text_range().start() == fields_offset,
        ) else {
            return;
        };
        let replaced_start = match fields_node.prev_sibling_or_token() {
            Some(previous) if previous.kind() == SyntaxKind::WHITE_SPACE.raw() => {
                previous.text_range().start()
            }
            _ => fields_node.text_range().start(),
        };
        let edit = TextEdit::replace(
            TextRange::new(replaced_start, fields_node.text_range().end()),
            format!("({type_text})"),
        );
        if !applier.apply(fields_file, edit) {
            return;
        }
        occurrences.push(
            applier
                .tracker
                .track(fields_file, replaced_start + TextSize::new(1)),
        );

        let Some(inserted) = applier.inserted_struct(name_point) else {
            return;
        };
        let inserted_key = inserted.node_key();
        let additional_elements_to_rename: Vec<PsiNode<RsNode>> = occurrences
            .iter()
            .filter_map(|&occurrence| {
                let (occurrence_file, offset) = applier.tracker.get(occurrence)?;
                path_at(db, occurrence_file, offset)
            })
            .filter(|path| {
                path.reference(db)
                    .and_then(|it| it.resolve(db))
                    .is_none_or(|resolved| resolved.node_key() != inserted_key)
            })
            .map(|path| path.upcast())
            .collect();
        offer_struct_rename(applier.ctx, &inserted, &additional_elements_to_rename);
    }

    /// Finds the usages of the variant and performs the refactoring without a preview.
    pub fn run(&self, ctx: &mut RefactoringContext<'_>) {
        let usages = self.find_usages(ctx.db);
        self.perform_refactoring(ctx, &usages);
    }

    pub fn command_name(&self, db: &RoverDb) -> String {
        RsBundle::message(
            "command.name.extracting.variant",
            &[&self.ctx.name(db).unwrap_or_default().as_str()],
        )
    }

    pub fn refactoring_id(&self) -> &'static str {
        "refactoring.extractEnumVariant"
    }
}

/// Positions in the texts of files that follow the edits applied to the files.
#[derive(Default)]
struct OffsetTracker {
    points: Vec<Option<(FileId, TextSize)>>,
}

impl OffsetTracker {
    fn track(&mut self, file_id: FileId, offset: TextSize) -> usize {
        self.points.push(Some((file_id, offset)));
        self.points.len() - 1
    }

    fn get(&self, point: usize) -> Option<(FileId, TextSize)> {
        self.points[point]
    }

    fn apply(&mut self, file_id: FileId, edit: &TextEdit) {
        for point in &mut self.points {
            if let Some((point_file, offset)) = *point
                && point_file == file_id
            {
                *point = edit
                    .apply_to_offset(offset)
                    .map(|offset| (point_file, offset));
            }
        }
    }
}

struct Applier<'c, 'a> {
    ctx: &'c mut RefactoringContext<'a>,
    tracker: OffsetTracker,
}

impl Applier<'_, '_> {
    /// Commits `edit` to `file_id`, so that the following steps see its effect.
    fn apply(&mut self, file_id: FileId, edit: TextEdit) -> bool {
        if edit.is_empty() {
            return true;
        }
        if let Err(error) = self.ctx.transaction.add_file_edit(file_id, edit.clone()) {
            tracing::error!("cannot extract enum variant: {error}");
            return false;
        }
        if let Err(error) = self.ctx.commit() {
            tracing::error!("cannot extract enum variant: {error}");
            return false;
        }
        self.tracker.apply(file_id, &edit);
        true
    }

    /// Reformats `ranges` of the current text of `file_id`, as the platform does with the
    /// elements generated by a refactoring.
    fn reformat(&mut self, file_id: FileId, ranges: &[TextRange]) -> bool {
        let db = self.ctx.db;
        let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
            return true;
        };
        let settings = CodeStyleSettings::new(
            CommonCodeStyleSettings::default(),
            RsCodeStyleSettings::default(),
        );
        let model = RsFormattingModelBuilder.create_model(&root, &settings);
        let edit = format_ranges(&*model, &text, ranges, settings.common_settings());
        self.apply(file_id, edit)
    }

    fn inserted_struct(&self, name_point: usize) -> Option<PsiNode<RsStructItem>> {
        let (file_id, offset) = self.tracker.get(name_point)?;
        let node = ancestor_of_token_at(
            self.ctx.db,
            file_id,
            offset,
            SyntaxKind::STRUCT_ITEM,
            |_| true,
        )?;
        PsiNode::from_file_ptr(self.ctx.db, file_id, SyntaxNodePtr::new(&node))
    }
}

/// The nearest ancestor of `kind` accepted by `accept` of the token that starts at `offset`.
fn ancestor_of_token_at(
    db: &RoverDb,
    file_id: FileId,
    offset: TextSize,
    kind: SyntaxKind,
    accept: impl Fn(&SyntaxNode) -> bool,
) -> Option<SyntaxNode> {
    let root = db.rust_syntax(file_id)?;
    let token = root.token_at_offset(offset).right_biased()?;
    token
        .parent_ancestors()
        .find(|node| node.kind() == kind.raw() && accept(node))
}

fn path_at(db: &RoverDb, file_id: FileId, offset: TextSize) -> Option<PsiNode<RsPath>> {
    let node = ancestor_of_token_at(db, file_id, offset, SyntaxKind::PATH, |node| {
        node.text_range().start() == offset
    })?;
    PsiNode::from_file_ptr(db, file_id, SyntaxNodePtr::new(&node))
}

/// The edit inserting `struct_` before `enum_node` and the offset of the name of the struct in
/// the edited text.
fn struct_insertion(
    enum_node: &SyntaxNode,
    struct_: &RsStructItem,
) -> Option<(TextEdit, TextSize)> {
    let struct_text = struct_.syntax().text();
    let name_start =
        struct_.identifier()?.text_range().start() - struct_.syntax().text_range().start();
    let name_in_text = usize::from(name_start);

    let enum_start = enum_node.text_range().start();
    let whitespace = enum_node
        .prev_sibling_or_token()
        .filter(|previous| previous.kind() == SyntaxKind::WHITE_SPACE.raw());
    let whitespace_text = whitespace
        .as_ref()
        .map(SyntaxElement::text)
        .unwrap_or_default();
    let indent = whitespace_text
        .rsplit_once('\n')
        .map_or("", |(_, indent)| indent)
        .to_owned();
    let line_breaks = whitespace_text.matches('\n').count();
    let follows_item = enum_node
        .siblings_with_tokens(Direction::Prev)
        .skip(1)
        .find(|sibling| sibling.kind() != SyntaxKind::WHITE_SPACE.raw())
        .is_some_and(|sibling| sibling.as_node().is_some());

    let indented = struct_text.replace('\n', &format!("\n{indent}"));
    let name_in_indented =
        name_in_text + indent.len() * struct_text[..name_in_text].matches('\n').count();
    let struct_with_gap = format!("{indented}\n\n{indent}");

    if follows_item && line_breaks < 2 {
        let leading = if line_breaks == 0 {
            format!("\n\n{indent}")
        } else {
            format!("\n{whitespace_text}")
        };
        let range = whitespace.map_or_else(|| TextRange::empty(enum_start), |it| it.text_range());
        let name_offset = range.start() + text_size(leading.len() + name_in_indented);
        let edit = TextEdit::replace(range, format!("{leading}{struct_with_gap}"));
        Some((edit, name_offset))
    } else {
        let name_offset = enum_start + text_size(name_in_indented);
        Some((TextEdit::insert(enum_start, struct_with_gap), name_offset))
    }
}

/// The ranges of the edited text that `edit` changed.
fn inserted_ranges(edit: &TextEdit) -> Vec<TextRange> {
    let mut delta = 0i64;
    edit.iter()
        .map(|indel| {
            let inserted = TextSize::of(&indel.insert);
            let start = i64::from(u32::from(indel.delete.start())) + delta;
            delta += i64::from(u32::from(inserted)) - i64::from(u32::from(indel.delete.len()));
            let start = u32::try_from(start).expect("invariant: offsets fit in u32");
            TextRange::at(TextSize::new(start), inserted)
        })
        .collect()
}

fn text_size(len: usize) -> TextSize {
    TextSize::new(u32::try_from(len).expect("invariant: offsets fit in u32"))
}

struct VariantElement {
    to_be_replaced: SyntaxNode,
    factory: RsPsiFactory,
    kind: VariantElementKind,
}

enum VariantElementKind {
    Tuple(RsTupleFields),
    Struct(RsBlockFields),
}

/// The edit replacing a usage of the variant and the offset of the reference to the new struct
/// in the edited text.
struct UsageEdit {
    edit: TextEdit,
    occurrence: TextSize,
}

impl VariantElement {
    fn new(fields: VariantElementKind, factory: RsPsiFactory) -> VariantElement {
        let to_be_replaced = match &fields {
            VariantElementKind::Tuple(fields) => fields.syntax().clone(),
            VariantElementKind::Struct(fields) => fields.syntax().clone(),
        };
        VariantElement {
            to_be_replaced,
            factory,
            kind: fields,
        }
    }

    fn to_be_replaced_kind(&self) -> SyntaxKind {
        match self.kind {
            VariantElementKind::Tuple(_) => SyntaxKind::TUPLE_FIELDS,
            VariantElementKind::Struct(_) => SyntaxKind::BLOCK_FIELDS,
        }
    }

    fn type_references(&self) -> Vec<RsTypeReference> {
        match &self.kind {
            VariantElementKind::Tuple(fields) => fields
                .tuple_field_decl_list()
                .filter_map(|decl| decl.type_reference())
                .collect(),
            VariantElementKind::Struct(fields) => fields
                .named_field_decl_list()
                .filter_map(|decl| decl.type_reference())
                .collect(),
        }
    }

    fn create_struct(
        &self,
        vis: Option<&str>,
        name: &str,
        type_parameters: &str,
        where_clause: &str,
        attributes: &[String],
    ) -> RsStructItem {
        let formatted_vis = vis.map_or_else(String::new, |vis| format!("{vis} "));
        let fields_text = Self::add_pub_to_fields(&self.to_be_replaced);
        let text = match self.kind {
            VariantElementKind::Tuple(_) => {
                format!("{formatted_vis}struct {name}{type_parameters}{fields_text}{where_clause};")
            }
            VariantElementKind::Struct(_) => {
                format!("{formatted_vis}struct {name}{type_parameters}{where_clause} {fields_text}")
            }
        };
        let text_with_attributes = format!("{}\n{text}", attributes.join("\n"));
        self.factory.create_struct(&text_with_attributes)
    }

    fn replace_usage(&self, element: &SyntaxNode, name: &str) -> Option<UsageEdit> {
        match &self.kind {
            VariantElementKind::Tuple(fields) => {
                let parent = element.parent()?;
                if let Some(path_expr) = RsPathExpr::cast(parent.clone()) {
                    let call = path_expr
                        .syntax()
                        .parent()
                        .and_then(RsCallExpr::cast)
                        .filter(|call| {
                            call.expr()
                                .is_some_and(|callee| callee.syntax() == path_expr.syntax())
                        });
                    Some(match call {
                        Some(call) => Self::replace_tuple_call(&call, name)?,
                        None => {
                            let size = fields.tuple_field_decl_list().count();
                            Self::replace_tuple_constructor(&path_expr, name, size)
                        }
                    })
                } else {
                    let pattern = RsPatTupleStruct::cast(parent).filter(|pattern| {
                        pattern.path().is_some_and(|path| path.syntax() == element)
                    })?;
                    Some(Self::replace_tuple_pattern(&pattern, name))
                }
            }
            VariantElementKind::Struct(_) => {
                let parent = element.parent()?;
                if let Some(pattern) = RsPatStruct::cast(parent.clone()) {
                    if pattern.path().is_some_and(|path| path.syntax() == element) {
                        return Some(Self::replace_struct_pattern(&pattern, name));
                    }
                }
                let literal = RsStructLiteral::cast(parent).filter(|literal| {
                    literal.path().is_some_and(|path| path.syntax() == element)
                })?;
                Self::replace_struct_literal(&literal, name)
            }
        }
    }

    /// The text of the fields with `pub` added to the fields without visibility.
    fn add_pub_to_fields(fields: &SyntaxNode) -> String {
        if let Some(fields) = RsBlockFields::cast(fields.clone()) {
            return layout_block_fields(&fields);
        }
        let start = fields.text_range().start();
        let mut edit = TextEdit::builder();
        for decl in fields.children().filter_map(RsTupleFieldDecl::cast) {
            if decl.vis().is_some() {
                continue;
            }
            if let Some(type_reference) = decl.type_reference() {
                edit.insert(type_reference.syntax().text_range().start() - start, "pub ");
            }
        }
        match edit.finish() {
            Ok(edit) => edit.apply(&fields.text()),
            Err(_) => fields.text(),
        }
    }
}

impl VariantElement {
    fn replace_tuple_constructor(element: &RsPathExpr, name: &str, size: usize) -> UsageEdit {
        let arguments = (0..size)
            .map(|index| format!("p{index}"))
            .collect::<Vec<_>>()
            .join(",");
        let path = element
            .path()
            .map(|path| path.syntax().text())
            .unwrap_or_default();
        let prefix = format!("|{arguments}| {path}({name}(");
        let range = element.syntax().text_range();
        UsageEdit {
            occurrence: range.start() + text_size(prefix.len() - name.len() - 1),
            edit: TextEdit::replace(range, format!("{prefix}{arguments}))")),
        }
    }

    fn replace_tuple_pattern(element: &RsPatTupleStruct, name: &str) -> UsageEdit {
        let patterns = element
            .pat_list()
            .map(|pattern| pattern.syntax().text())
            .collect::<Vec<_>>()
            .join(", ");
        let path = element
            .path()
            .map(|path| path.syntax().text())
            .unwrap_or_default();
        let range = element.syntax().text_range();
        UsageEdit {
            occurrence: range.start() + text_size(path.len() + 1),
            edit: TextEdit::replace(range, format!("{path}({name}({patterns}))")),
        }
    }

    fn replace_tuple_call(element: &RsCallExpr, name: &str) -> Option<UsageEdit> {
        let arguments = element.value_argument_list()?;
        let left = arguments.lparen()?.text_range().end();
        let right = arguments.rparen()?.text_range().start();
        let mut edit = TextEdit::builder();
        if left == right {
            edit.insert(left, format!("{name}()"));
        } else {
            edit.insert(left, format!("{name}("));
            edit.insert(right, ")");
        }
        Some(UsageEdit {
            edit: edit.finish().ok()?,
            occurrence: left,
        })
    }

    fn replace_struct_pattern(element: &RsPatStruct, name: &str) -> UsageEdit {
        let patterns: Vec<String> = element
            .pat_field_list()
            .map(|pattern| pattern.syntax().text())
            .collect();
        let pad = if patterns.is_empty() { "" } else { " " };
        let items = patterns
            .into_iter()
            .chain(element.pat_rest().map(|rest| rest.syntax().text()))
            .collect::<Vec<_>>()
            .join(", ");
        let path = element
            .path()
            .map(|path| path.syntax().text())
            .unwrap_or_default();
        let range = element.syntax().text_range();
        UsageEdit {
            occurrence: range.start() + text_size(path.len() + 1),
            edit: TextEdit::replace(range, format!("{path}({name} {{{pad}{items}{pad}}})")),
        }
    }

    fn replace_struct_literal(element: &RsStructLiteral, name: &str) -> Option<UsageEdit> {
        let path = element.path()?.syntax().text_range();
        let body = element.struct_literal_body()?.syntax().text_range();
        let mut edit = TextEdit::builder();
        edit.replace(
            TextRange::new(path.end(), body.start()),
            format!("({name} "),
        );
        edit.insert(body.end(), ")");
        Some(UsageEdit {
            edit: edit.finish().ok()?,
            occurrence: path.end() + TextSize::new(1),
        })
    }
}

/// The block fields with `pub` added to the fields without visibility, one field per line.
fn layout_block_fields(fields: &RsBlockFields) -> String {
    let is_block_comment = |kind| {
        kind == SyntaxKind::BLOCK_COMMENT.raw() || kind == SyntaxKind::OUTER_BLOCK_DOC_COMMENT.raw()
    };
    let is_line_comment = |kind| {
        kind == SyntaxKind::EOL_COMMENT.raw() || kind == SyntaxKind::OUTER_EOL_DOC_COMMENT.raw()
    };

    let children: Vec<SyntaxElement> = fields.syntax().children_with_tokens().collect();
    let mut lines: Vec<String> = Vec::new();
    let mut last_field = None;
    let mut prefix = String::new();
    for (index, child) in children.iter().enumerate() {
        match child {
            SyntaxElement::Node(node) => {
                if let Some(decl) = RsNamedFieldDecl::cast(node.clone()) {
                    lines.push(format!("{prefix}{}", field_text_with_pub(&decl)));
                    last_field = Some(lines.len() - 1);
                    prefix.clear();
                }
            }
            SyntaxElement::Token(token) => {
                let kind = token.kind();
                if kind == SyntaxKind::COMMA.raw() {
                    if let Some(field) = last_field.take() {
                        lines[field].push(',');
                    }
                } else if is_line_comment(kind) {
                    lines.push(format!("{prefix}{}", token.text()));
                    prefix.clear();
                } else if is_block_comment(kind) {
                    prefix.push_str(token.text());
                    let spaced = children.get(index + 1).is_some_and(|next| {
                        next.kind() == SyntaxKind::WHITE_SPACE.raw() && !next.text().contains('\n')
                    });
                    if spaced {
                        prefix.push(' ');
                    }
                }
            }
        }
    }
    if !prefix.is_empty() {
        lines.push(prefix.trim_end().to_owned());
    }

    if lines.is_empty() {
        return "{}".to_owned();
    }
    let body: Vec<String> = lines
        .iter()
        .map(|line| format!("{INDENT}{}", line.replace('\n', &format!("\n{INDENT}"))))
        .collect();
    format!("{{\n{}\n}}", body.join("\n"))
}

fn field_text_with_pub(decl: &RsNamedFieldDecl) -> String {
    let text = decl.syntax().text();
    if decl.vis().is_some() {
        return text;
    }
    let Some(identifier) = decl.identifier() else {
        return text;
    };
    let offset = usize::from(identifier.text_range().start() - decl.syntax().text_range().start());
    format!("{}pub {}", &text[..offset], &text[offset..])
}

fn offer_struct_rename(
    ctx: &mut RefactoringContext<'_>,
    inserted: &PsiNode<RsStructItem>,
    additional_elements_to_rename: &[PsiNode<RsNode>],
) {
    let db = ctx.db;
    let Some(identifier) = inserted.name_identifier(db) else {
        return;
    };
    let range = identifier.text_range();
    ctx.editor.move_caret_to_offset(range.start());
    if inserted.file_id() != Some(ctx.editor.file_id()) {
        return;
    }

    let editor_file = ctx.editor.file_id();
    let mut mirrored: Vec<TextRange> = inserted
        .search_references(db, None)
        .into_iter()
        .filter_map(|reference| {
            let element = reference.element();
            (element.psi().file_id() == Some(editor_file))
                .then(|| reference.range_in_element(db) + element.text_range().start())
        })
        .collect();
    mirrored.extend(
        additional_elements_to_rename
            .iter()
            .filter(|element| element.file_id() == Some(editor_file))
            .map(|element| element.text_range()),
    );
    mirrored.retain(|mirror| *mirror != range);
    mirrored.sort_by_key(|mirror| (mirror.start(), mirror.end()));
    mirrored.dedup_by_key(|mirror| mirror.start());

    let mut segments = vec![TemplateSegment {
        range,
        variable: STRUCT_NAME_VARIABLE.into(),
        expression: TemplateExpression::Original,
        always_stop_at: true,
    }];
    segments.extend(
        mirrored
            .into_iter()
            .enumerate()
            .map(|(index, range)| TemplateSegment {
                range,
                variable: format!("{STRUCT_NAME_VARIABLE}_{index}").into(),
                expression: TemplateExpression::Variable(STRUCT_NAME_VARIABLE.into()),
                always_stop_at: false,
            }),
    );
    let template = InlineTemplate { range, segments };
    let caret = ctx.editor.add_range_marker(
        RangeMarker::new(TextRange::empty(ctx.editor.caret_offset())).greedy(true, true),
    );
    if let Err(error) = ctx.editor.run_template(template, Vec::new()) {
        tracing::error!("cannot start the template renaming the struct: {error}");
    }
    if let Some(caret_range) = ctx.editor.marker_range(caret) {
        ctx.editor.move_caret_to_offset(caret_range.end());
    }
    ctx.editor.dispose_range_marker(caret);
}

fn create_element(
    db: &RoverDb,
    variant: &PsiNode<RsEnumVariant>,
    factory: RsPsiFactory,
) -> Option<VariantElement> {
    let variant = variant.syntax_node(db);
    let kind = match (variant.tuple_fields(), variant.block_fields()) {
        (Some(tuple_fields), _) => VariantElementKind::Tuple(tuple_fields),
        (None, Some(block_fields)) => VariantElementKind::Struct(block_fields),
        (None, None) => return None,
    };
    Some(VariantElement::new(kind, factory))
}

#[cfg(test)]
mod tests {
    use rover_syntax::parser::parse_file_with_origin;
    use rover_syntax::red::TreeOrigin;

    use super::*;

    fn variant(text: &str) -> VariantElement {
        let variant = RsPsiFactory::new().create_enum_variant(text);
        create_element_of(&variant).expect("invariant: the test variant has fields")
    }

    fn create_element_of(variant: &RsEnumVariant) -> Option<VariantElement> {
        let kind = match (variant.tuple_fields(), variant.block_fields()) {
            (Some(tuple_fields), _) => VariantElementKind::Tuple(tuple_fields),
            (None, Some(block_fields)) => VariantElementKind::Struct(block_fields),
            (None, None) => return None,
        };
        Some(VariantElement::new(kind, RsPsiFactory::new()))
    }

    fn parse(text: &str) -> SyntaxNode {
        parse_file_with_origin(text, TreeOrigin::synthetic()).syntax_node()
    }

    fn first_path(text: &str, expected: &str) -> SyntaxNode {
        parse(text)
            .descendants()
            .find(|node| node.kind() == SyntaxKind::PATH.raw() && node.text() == expected)
            .expect("invariant: the test text contains the path")
    }

    #[test]
    fn adds_pub_to_tuple_fields_without_visibility() {
        let element = variant("V(/* c */i32, pub i32, pub(crate) i32)");
        let struct_ = element.create_struct(None, "V", "", "", &[]);
        assert_eq!(
            struct_.syntax().text(),
            "struct V(/* c */pub i32, pub i32, pub(crate) i32);"
        );
    }

    #[test]
    fn lays_out_struct_fields_one_per_line() {
        let element = variant("V { /* c */a: i32, pub b: bool, c: String }");
        let attributes = ["#[derive(Debug)]".to_owned()];
        let struct_ =
            element.create_struct(Some("pub"), "V", "<T>", " where T: Trait", &attributes);
        assert_eq!(
            struct_.syntax().text(),
            "#[derive(Debug)]\npub struct V<T> where T: Trait {\n    /* c */pub a: i32,\n    pub b: bool,\n    pub c: String\n}"
        );
    }

    fn apply(text: &str, edit: &UsageEdit) -> String {
        edit.edit.apply(text)
    }

    #[test]
    fn replaces_tuple_call_keeping_the_arguments() {
        let text = "fn f() { E::V1(1, g(2)); }";
        let element = variant("V1(i32, i32)");
        let usage = element
            .replace_usage(&first_path(text, "E::V1"), "V1")
            .expect("invariant: the call is a usage");
        let replaced = apply(text, &usage);
        assert_eq!(replaced, "fn f() { E::V1(V1(1, g(2))); }");
        let offset = usize::from(usage.occurrence);
        assert_eq!(&replaced[offset..offset + 2], "V1");
    }

    #[test]
    fn replaces_tuple_constructor_reference() {
        let text = "fn f() { let c = E::V1; }";
        let element = variant("V1(i32, i32)");
        let usage = element
            .replace_usage(&first_path(text, "E::V1"), "V1")
            .expect("invariant: the reference is a usage");
        let replaced = apply(text, &usage);
        assert_eq!(replaced, "fn f() { let c = |p0,p1| E::V1(V1(p0,p1)); }");
        let offset = usize::from(usage.occurrence);
        assert_eq!(&replaced[offset..offset + 2], "V1");
    }

    #[test]
    fn replaces_tuple_pattern() {
        let text = "fn f(e: E) { match e { E::V1(ref mut x, ..) => {} } }";
        let element = variant("V1(i32, i32)");
        let usage = element
            .replace_usage(&first_path(text, "E::V1"), "V1")
            .expect("invariant: the pattern is a usage");
        let replaced = apply(text, &usage);
        assert_eq!(
            replaced,
            "fn f(e: E) { match e { E::V1(V1(ref mut x, ..)) => {} } }"
        );
        let offset = usize::from(usage.occurrence);
        assert_eq!(&replaced[offset..offset + 2], "V1");
    }

    #[test]
    fn replaces_struct_pattern_and_literal() {
        let element = variant("V1 { x: i32 }");

        let text = "fn f(e: E) { if let E::V1 { x, .. } = e {} }";
        let usage = element
            .replace_usage(&first_path(text, "E::V1"), "V1")
            .expect("invariant: the pattern is a usage");
        assert_eq!(
            apply(text, &usage),
            "fn f(e: E) { if let E::V1(V1 { x, .. }) = e {} }"
        );

        let text = "fn f() { E::V1{ x: 1 /* c */ }; }";
        let usage = element
            .replace_usage(&first_path(text, "E::V1"), "V1")
            .expect("invariant: the literal is a usage");
        let replaced = apply(text, &usage);
        assert_eq!(replaced, "fn f() { E::V1(V1 { x: 1 /* c */ }); }");
        let offset = usize::from(usage.occurrence);
        assert_eq!(&replaced[offset..offset + 2], "V1");
    }

    #[test]
    fn ignores_other_usages() {
        let element = variant("V1(i32)");
        let text = "use E::V1;";
        assert!(
            element
                .replace_usage(&first_path(text, "E::V1"), "V1")
                .is_none()
        );
    }

    #[test]
    fn inserts_struct_before_nested_enum() {
        let text = "mod a {\n    trait T {}\n    pub enum E { V1(i32) }\n}";
        let enum_node = parse(text)
            .descendants()
            .find(|node| node.kind() == SyntaxKind::ENUM_ITEM.raw())
            .expect("invariant: the text has an enum");
        let struct_ = RsPsiFactory::new().create_struct("pub struct V1 {\n    pub x: i32\n}");
        let (edit, name_offset) =
            struct_insertion(&enum_node, &struct_).expect("invariant: the struct has a name");
        let edited = edit.apply(text);
        assert_eq!(
            edited,
            "mod a {\n    trait T {}\n\n    pub struct V1 {\n        pub x: i32\n    }\n\n    pub enum E { V1(i32) }\n}"
        );
        let offset = usize::from(name_offset);
        assert_eq!(&edited[offset..offset + 2], "V1");
    }

    #[test]
    fn inserts_struct_before_the_attributes_and_docs_of_the_enum() {
        let text = "/// docs\n#[derive(Debug)]\nenum E { V1(i32) }";
        let enum_node = parse(text)
            .descendants()
            .find(|node| node.kind() == SyntaxKind::ENUM_ITEM.raw())
            .expect("invariant: the text has an enum");
        let struct_ = RsPsiFactory::new().create_struct("struct V1(pub i32);");
        let (edit, _) =
            struct_insertion(&enum_node, &struct_).expect("invariant: the struct has a name");
        assert_eq!(
            edit.apply(text),
            "struct V1(pub i32);\n\n/// docs\n#[derive(Debug)]\nenum E { V1(i32) }"
        );
    }
}
