//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractStructFields/RsExtractStructFieldsProcessor.kt

use std::mem;

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::RsImportHelper;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsElement};
use rover_core::psi::ext::{
    AnyRsFieldDecl, AnyRsMod, AnyRsQualifiedNamedElement, RsElementExt, RsFieldDecl, RsMod,
    RsNamedElement, RsQualifiedNamedElementExt, RsTypeDeclarationElement, RsVisibility,
    RsVisibilityOwner, RsVisibilityRsVisExt, common_parent_mod,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::Namespaces;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsDotExpr, RsExpr, RsFieldLookup, RsNamedFieldDecl, RsPatField, RsPatStruct, RsPath, RsStmt,
    RsStructItem, RsStructLiteral, RsVis,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::literal::escape_identifier_if_needed;
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rover_syntax::token_type::RS_COMMENTS;
use rustc_hash::FxHashSet;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::editor::{InlineTemplate, TemplateExpression, TemplateSegment};
use crate::framework::refactoring::RefactoringContext;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::inspections::lints::rs_naming_inspection::RsNamingInspectionStringExt;
use crate::refactoring::extract_struct_fields::RsExtractStructFieldsContext;
use crate::refactoring::extract_subset_utils::find_transitive_attributes;
use crate::refactoring::generate::StructMember;
use crate::refactoring::rs_name_suggestions::RsNameSuggestionsRsExprExt;
use crate::utils::extract_utils::GenericConstraints;
use crate::utils::import::ImportUtilsImportCandidateExt;

const TRANSITIVE_ATTRIBUTES: &[&str] = &["derive", "repr"];

const INDENT_UNIT: &str = "    ";

#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RsStructUsage {
    LiteralUsage {
        literal: PsiNode<RsStructLiteral>,
    },
    PatUsage {
        pat: PsiNode<RsPatStruct>,
    },
    FieldUsage {
        field_lookup: PsiNode<RsFieldLookup>,
    },
}

#[derive(Debug, Clone)]
pub struct RsExtractStructFieldsProcessor {
    ctx: RsExtractStructFieldsContext,
}

impl RsExtractStructFieldsProcessor {
    pub fn new(ctx: RsExtractStructFieldsContext) -> RsExtractStructFieldsProcessor {
        RsExtractStructFieldsProcessor { ctx }
    }

    pub fn run(&self, rcx: &mut RefactoringContext<'_>) {
        let usages = self.find_usages(rcx.db);
        self.perform_refactoring(rcx, &usages);
    }

    pub fn command_name(&self) -> String {
        RsBundle::message("action.Rust.RsExtractStructFields.command.name", &[])
    }

    pub fn refactoring_id(&self) -> &'static str {
        "refactoring.extractStructFields"
    }

    fn find_usages(&self, db: &RoverDb) -> Vec<RsStructUsage> {
        let struct_usages = self
            .ctx
            .struct_
            .search_references(db, None)
            .into_iter()
            .filter_map(|reference| {
                let parent = reference.element().parent(db)?;
                match parent.kind() {
                    SyntaxKind::STRUCT_LITERAL => Some(RsStructUsage::LiteralUsage {
                        literal: parent.cast()?,
                    }),
                    SyntaxKind::PAT_STRUCT => Some(RsStructUsage::PatUsage {
                        pat: parent.cast()?,
                    }),
                    _ => None,
                }
            });
        let field_usages = self.ctx.fields.iter().flat_map(|member| {
            member
                .field
                .search_references(db, None)
                .into_iter()
                .filter_map(|reference| {
                    let field_lookup = reference.element().cast::<PsiNode<RsFieldLookup>>()?;
                    Some(RsStructUsage::FieldUsage { field_lookup })
                })
        });
        struct_usages.chain(field_usages).collect()
    }

    fn perform_refactoring(&self, rcx: &mut RefactoringContext<'_>, usages: &[RsStructUsage]) {
        let db = rcx.db;
        let ctx = &self.ctx;
        let Some(file_id) = ctx.struct_.file_id() else {
            return;
        };

        let new_struct = create_struct(db, ctx);
        let new_struct_node = new_struct.syntax(db);
        let separator = format!("\n\n{}", line_indent(db, &ctx.struct_));
        let struct_range = ctx.struct_.text_range();
        let inserted_len = TextSize::of(&new_struct_node.text());
        let shift = Shift {
            file_id,
            at: struct_range.start(),
            delta: inserted_len + TextSize::of(&separator),
        };

        let factory = RsPsiFactory::new();
        let struct_node = ctx.struct_.syntax(db);
        let mut editor = SyntaxEditor::new(struct_node.clone());
        editor.insert_all_before(
            struct_node,
            vec![
                new_struct_node.clone().into(),
                factory.create_whitespace(&separator).into(),
            ],
        );
        if !commit_editors(rcx, vec![(file_id, editor)]) {
            return;
        }
        let inserted_range = db.file_text(file_id).map(|text| {
            let start = TextSize::of(text[..usize::from(struct_range.start())].trim_end());
            TextRange::new(start, shift.at + shift.delta)
        });

        let inserted_ptr = SyntaxNodePtr {
            raw_kind: new_struct_node.kind(),
            range: TextRange::at(struct_range.start(), inserted_len),
        };
        let Some(inserted) = PsiNode::<RsStructItem>::from_file_ptr(db, file_id, inserted_ptr)
        else {
            return;
        };
        let Some(struct_) = shift.relocate(db, &ctx.struct_) else {
            return;
        };
        let Some(fields) = ctx
            .fields
            .iter()
            .map(|member| {
                let field = shift.relocate_any(db, &member.field)?;
                Some(StructMember {
                    field,
                    ..member.clone()
                })
            })
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let usages: Vec<RsStructUsage> = usages
            .iter()
            .filter_map(|usage| match usage {
                RsStructUsage::LiteralUsage { literal } => Some(RsStructUsage::LiteralUsage {
                    literal: shift.relocate(db, literal)?,
                }),
                RsStructUsage::PatUsage { pat } => Some(RsStructUsage::PatUsage {
                    pat: shift.relocate(db, pat)?,
                }),
                RsStructUsage::FieldUsage { field_lookup } => Some(RsStructUsage::FieldUsage {
                    field_lookup: shift.relocate(db, field_lookup)?,
                }),
            })
            .collect();

        let ty = inserted.declared_type(db);
        let mut editors: Vec<(FileId, SyntaxEditor)> = Vec::new();
        let Some(editor) = editor_for(&mut editors, &struct_.syntax(db)) else {
            return;
        };
        let Some(new_field_name) = replace_fields(db, editor, &ctx.name, &struct_, &fields, &ty)
        else {
            return;
        };

        let field_map: IndexMap<String, PsiNode<RsNamedFieldDecl>> = fields
            .iter()
            .filter_map(|member| {
                let AnyRsFieldDecl::NamedFieldDecl(field) = &member.field else {
                    return None;
                };
                Some((field.name(db)?.to_string(), field.clone()))
            })
            .collect();

        let mut imported_mods: Vec<AnyRsMod> = Vec::new();
        for usage in &usages {
            let Some(occurrence) = replace_usage(
                db,
                &mut editors,
                usage,
                &new_field_name,
                &ctx.name,
                &field_map,
            ) else {
                continue;
            };
            let name_is_resolved = occurrence
                .find_in_scope(db, &ctx.name, Namespaces::TYPES)
                .is_some();
            if name_is_resolved {
                continue;
            }
            let module = occurrence.containing_mod(db);
            if let Some(module) = &module {
                if imported_mods.contains(module) {
                    continue;
                }
                imported_mods.push(module.clone());
            }
            import_struct(db, &mut editors, &occurrence, &inserted);
        }

        let edits = finish_editors(editors);
        let mut formatting_ranges: Vec<(FileId, Vec<TextRange>)> = edits
            .iter()
            .map(|(file_id, edit)| {
                let mut ranges = changed_ranges(edit);
                if let (true, Some(range)) = (*file_id == shift.file_id, inserted_range) {
                    ranges.push(map_range(edit, range));
                }
                (*file_id, ranges)
            })
            .collect();
        if let (Some(range), false) = (
            inserted_range,
            formatting_ranges.iter().any(|(id, _)| *id == file_id),
        ) {
            formatting_ranges.push((file_id, vec![range]));
        }
        if !commit_edits(rcx, edits) {
            return;
        }
        reformat(rcx, &formatting_ranges);

        start_field_renaming(rcx, file_id, &ctx.struct_, &ctx.name, &new_field_name);
    }
}

/// The relocation of nodes of the file of the struct after the new struct was inserted before it.
struct Shift {
    file_id: FileId,
    at: TextSize,
    delta: TextSize,
}

impl Shift {
    fn relocate<N: AstNode>(&self, db: &RoverDb, node: &PsiNode<N>) -> Option<PsiNode<N>> {
        let file_id = node.file_id()?;
        let mut ptr = node.ptr();
        if file_id == self.file_id {
            let range = ptr.range;
            if range.start() >= self.at {
                ptr.range = TextRange::new(range.start() + self.delta, range.end() + self.delta);
            } else if range.end() > self.at {
                ptr.range = TextRange::new(range.start(), range.end() + self.delta);
            }
        }
        PsiNode::from_file_ptr(db, file_id, ptr)
    }

    fn relocate_any(&self, db: &RoverDb, field: &AnyRsFieldDecl) -> Option<AnyRsFieldDecl> {
        let psi = self.relocate(db, &field.psi())?;
        AnyRsFieldDecl::from_psi_node(psi)
    }
}

/// The editor of the tree of `node`, `None` for trees that are not files.
fn editor_for<'a>(
    editors: &'a mut Vec<(FileId, SyntaxEditor)>,
    node: &SyntaxNode,
) -> Option<&'a mut SyntaxEditor> {
    let root = node.root();
    let file_id = root.file_id()?;
    let index = match editors.iter().position(|(id, _)| *id == file_id) {
        Some(index) => index,
        None => {
            editors.push((file_id, SyntaxEditor::new(root)));
            editors.len() - 1
        }
    };
    Some(&mut editors[index].1)
}

fn finish_editors(editors: Vec<(FileId, SyntaxEditor)>) -> Vec<(FileId, TextEdit)> {
    editors
        .into_iter()
        .filter_map(|(file_id, editor)| match editor.finish() {
            Ok(edit) => Some((file_id, edit.text_edit)),
            Err(error) => {
                tracing::error!("cannot extract struct fields: {error}");
                None
            }
        })
        .collect()
}

fn commit_editors(rcx: &mut RefactoringContext<'_>, editors: Vec<(FileId, SyntaxEditor)>) -> bool {
    commit_edits(rcx, finish_editors(editors))
}

fn commit_edits(rcx: &mut RefactoringContext<'_>, edits: Vec<(FileId, TextEdit)>) -> bool {
    for (file_id, edit) in edits {
        if let Err(error) = rcx.transaction.add_file_edit(file_id, edit) {
            tracing::error!("cannot extract struct fields: {error}");
            return false;
        }
    }
    if let Err(error) = rcx.commit() {
        tracing::error!("cannot extract struct fields: {error}");
        return false;
    }
    true
}

/// The ranges of the text after `edit` that were inserted by it.
fn changed_ranges(edit: &TextEdit) -> Vec<TextRange> {
    let mut shift: i64 = 0;
    let mut ranges = Vec::new();
    for indel in edit.iter() {
        let start = i64::from(u32::from(indel.delete.start())) + shift;
        let len = i64::try_from(indel.insert.len()).unwrap_or(0);
        if let (Ok(start), Ok(len)) = (u32::try_from(start), u32::try_from(len)) {
            ranges.push(TextRange::at(TextSize::new(start), TextSize::new(len)));
        }
        shift += len - i64::from(u32::from(indel.delete.len()));
    }
    ranges
}

/// The range `range` of the text before `edit` as a range of the text after it.
fn map_range(edit: &TextEdit, range: TextRange) -> TextRange {
    let map = |offset: TextSize| {
        let shift: i64 = edit
            .iter()
            .filter(|indel| indel.delete.end() <= offset)
            .map(|indel| indel.insert.len() as i64 - i64::from(u32::from(indel.delete.len())))
            .sum();
        TextSize::new(u32::try_from(i64::from(u32::from(offset)) + shift).unwrap_or(0))
    };
    TextRange::new(map(range.start()), map(range.end()))
}

/// Reformats the changed ranges of the files, IntelliJ's reformatting of modified PSI.
fn reformat(rcx: &mut RefactoringContext<'_>, files: &[(FileId, Vec<TextRange>)]) {
    let db = rcx.db;
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let mut edits = Vec::new();
    for (file_id, ranges) in files {
        let (Some(root), Some(text)) = (db.rust_syntax(*file_id), db.file_text(*file_id)) else {
            continue;
        };
        let model = RsFormattingModelBuilder.create_model(&root, &settings);
        let edit = format_ranges(&*model, &text, ranges, settings.common_settings());
        if !edit.is_empty() {
            edits.push((*file_id, edit));
        }
    }
    if !edits.is_empty() {
        commit_edits(rcx, edits);
    }
}

/// Moves the caret to the new field and lets the user rename it together with its usages.
fn start_field_renaming(
    rcx: &mut RefactoringContext<'_>,
    struct_file_id: FileId,
    struct_: &PsiNode<RsStructItem>,
    new_struct_name: &str,
    field_name: &str,
) {
    let db = rcx.db;
    let file_id = rcx.editor.file_id();
    if file_id != struct_file_id {
        return;
    }
    let Some(root) = db.rust_syntax(file_id) else {
        return;
    };
    let struct_name = struct_.name(db);
    let candidates: Vec<(RsStructItem, RsNamedFieldDecl)> = root
        .descendants()
        .filter_map(RsStructItem::cast)
        .filter(|item| {
            item.identifier()
                .is_some_and(|name| Some(name.text()) == struct_name.as_deref())
        })
        .filter_map(|item| {
            let field = item
                .block_fields()?
                .named_field_decl_list()
                .find(|field| field.identifier().is_some_and(|it| it.text() == field_name))?;
            Some((item, field))
        })
        .collect();
    let follows_new_struct = |item: &RsStructItem| {
        item.syntax()
            .siblings(Direction::Prev)
            .nth(1)
            .and_then(RsStructItem::cast)
            .and_then(|previous| previous.identifier())
            .is_some_and(|name| name.text() == new_struct_name)
    };
    let Some((_, field)) = candidates
        .iter()
        .find(|(item, _)| follows_new_struct(item))
        .or(candidates.first())
    else {
        return;
    };
    let Some(identifier) = field.identifier() else {
        return;
    };
    let name_range = identifier.text_range();

    let mut segments = vec![TemplateSegment {
        range: name_range,
        variable: "NAME".into(),
        expression: TemplateExpression::Original,
        always_stop_at: true,
    }];
    if let Some(field) =
        PsiNode::<RsNamedFieldDecl>::from_file_ptr(db, file_id, SyntaxNodePtr::new(field.syntax()))
    {
        let mut ranges = vec![name_range];
        for reference in field.search_references(db, None) {
            let element = reference.element();
            if element.tree_id() != field.tree_id() {
                continue;
            }
            let start = element.text_range().start() + reference.range_in_element(db).start();
            let range = TextRange::at(start, reference.range_in_element(db).len());
            if ranges.contains(&range) {
                continue;
            }
            segments.push(TemplateSegment {
                range,
                variable: format!("NAME_{}", ranges.len()).into(),
                expression: TemplateExpression::Variable("NAME".into()),
                always_stop_at: false,
            });
            ranges.push(range);
        }
    }

    rcx.editor.move_caret_to_offset(name_range.start());
    let template = InlineTemplate {
        range: name_range,
        segments,
    };
    if let Err(error) = rcx.editor.run_template(template, Vec::new()) {
        tracing::error!("cannot rename the new field: {error}");
    }
}

/// The whitespace at the start of the line `element` starts on.
fn line_indent(db: &RoverDb, element: &impl PsiElement) -> String {
    let Some(text) = element.psi().file_id().and_then(|id| db.file_text(id)) else {
        return String::new();
    };
    let start = usize::from(element.text_range().start());
    let line_start = text[..start].rfind('\n').map_or(0, |index| index + 1);
    text[line_start..]
        .chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect()
}

/// Moves the lines of `text` indented by `from` to the indentation `to`; the first line is
/// expected to have no indentation.
fn reindent(text: &str, from: &str, to: &str) -> String {
    text.split('\n')
        .enumerate()
        .map(|(index, line)| {
            if index == 0 {
                line.to_owned()
            } else {
                format!(
                    "{to}{}",
                    line.strip_prefix(from).unwrap_or(line.trim_start())
                )
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Records in `editor` the replacement of `replaced_fields` of `struct_` by a field of type `ty`.
/// Returns the name of the new field.
fn replace_fields(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    name: &str,
    struct_: &PsiNode<RsStructItem>,
    replaced_fields: &[StructMember],
    ty: &Ty,
) -> Option<String> {
    let factory = RsPsiFactory::new();
    let visibility = get_broadest_visibility(db, replaced_fields);
    let visibility_text = match &visibility {
        Some(visibility) => format!("{} ", visibility.syntax().text()),
        None => String::new(),
    };
    let field_name = generate_name(db, struct_, name);
    let type_text = ty.render_insertion_safe(
        db,
        None,
        usize::MAX,
        &FxHashSet::default(),
        true,
        true,
        true,
        true,
    );
    let text = format!(
        "{visibility_text}{}: {type_text}",
        escape_identifier_if_needed(&field_name)
    );
    let new_field = factory.create_struct_named_field(&text);

    let first_field = replaced_fields.first()?.field.syntax(db);
    let parent = first_field.parent()?;
    let mut list = SiblingList::new(&parent);
    let inserted = list.insert_before(&first_field.into(), new_field.syntax().clone().into());
    list.insert_after_new(inserted, factory.create_comma().into());
    for member in replaced_fields {
        list.delete_with_surrounding_comma_and_whitespace(&member.field.syntax(db).into());
    }
    list.apply(editor);
    Some(field_name)
}

fn generate_name(db: &RoverDb, struct_: &PsiNode<RsStructItem>, struct_name: &str) -> String {
    let field_name = struct_name.to_snake_case(false);
    let mut name = field_name.clone();
    let mut index = 0;
    let existing: FxHashSet<String> = struct_
        .syntax_node(db)
        .block_fields()
        .map(|fields| {
            fields
                .named_field_decl_list()
                .filter_map(|field| field.identifier().map(|it| it.text().to_owned()))
                .collect()
        })
        .unwrap_or_default();
    while existing.contains(&name) {
        name = format!("{field_name}{index}");
        index += 1;
    }
    name
}

fn create_struct(db: &RoverDb, ctx: &RsExtractStructFieldsContext) -> PsiNode<RsStructItem> {
    let struct_ = &ctx.struct_;
    let indent = line_indent(db, struct_);
    let field_indent = format!("{indent}{INDENT_UNIT}");
    let formatted_vis = match struct_.vis(db) {
        Some(vis) => format!("{} ", vis.text(db)),
        None => String::new(),
    };
    let fields_text = ctx
        .fields
        .iter()
        .map(|member| {
            let text = member.field.text(db);
            let from = line_indent(db, &member.field);
            format!("{field_indent}{}", reindent(&text, &from, &field_indent))
        })
        .collect::<Vec<_>>()
        .join(",\n");
    let attributes = find_transitive_attributes(db, struct_, TRANSITIVE_ATTRIBUTES);

    let field_type_references: Vec<_> = ctx
        .fields
        .iter()
        .filter_map(|member| RsFieldDecl::type_reference(&member.field, db))
        .collect();
    let generic_constraints = GenericConstraints::create(db, struct_)
        .filter_by_type_references(db, &field_type_references);

    let type_parameters = generic_constraints.build_type_parameters(db);
    let where_clause = generic_constraints.build_where_clause(db);

    let text = format!(
        "{formatted_vis}struct {}{type_parameters}{where_clause} {{\n{fields_text}\n{indent}}}",
        ctx.name
    );
    let attributes_text: String = attributes
        .iter()
        .map(|attribute| format!("{}\n{indent}", attribute.text(db)))
        .collect();
    let new_struct = RsPsiFactory::new().create_struct(&format!("{attributes_text}{text}"));
    PsiNode::new(new_struct)
}

/// Find the visibility for the field containing the newly extracted struct.
/// If any of the extracted fields were pub, use pub.
/// Otherwise, if any of the extracted fields were pub(crate), use pub(crate).
/// Otherwise, find the ancestor module that encompasses all of the extracted fields.
fn get_broadest_visibility(db: &RoverDb, replaced_fields: &[StructMember]) -> Option<RsVis> {
    let factory = RsPsiFactory::new();
    let visibilities: Vec<PsiNode<RsVis>> = replaced_fields
        .iter()
        .filter_map(|member| member.field.vis(db))
        .collect();
    if let Some(pub_vis) = visibilities
        .iter()
        .find(|vis| vis.visibility(db) == RsVisibility::Public)
    {
        return pub_vis.try_syntax_node(db);
    }

    let crate_vis = visibilities.iter().find(|vis| match vis.visibility(db) {
        RsVisibility::Restricted(in_mod) => in_mod.is_crate_root(db),
        _ => false,
    });
    if let Some(crate_vis) = crate_vis {
        return crate_vis.try_syntax_node(db);
    }

    let mut broadest: Option<AnyRsMod> = None;
    for vis in &visibilities {
        if let RsVisibility::Restricted(module) = vis.visibility(db) {
            broadest = match broadest {
                None => Some(module),
                Some(broadest) => match common_parent_mod(db, &broadest, &module) {
                    Some(common) => Some(common),
                    None => return Some(factory.create_vis("pub(crate)")),
                },
            };
        }
    }
    let broadest = broadest?;
    match broadest.qualified_name(db) {
        Some(name) => Some(factory.create_vis(&format!("pub(in {name})"))),
        None => Some(factory.create_vis("pub(crate)")),
    }
}

/// Records the replacement of `usage` in the editor of its tree. Returns the element at which
/// the new struct is named, if the usage names it.
fn replace_usage(
    db: &RoverDb,
    editors: &mut Vec<(FileId, SyntaxEditor)>,
    usage: &RsStructUsage,
    field_name: &str,
    struct_name: &str,
    fields: &IndexMap<String, PsiNode<RsNamedFieldDecl>>,
) -> Option<PsiNode<RsPath>> {
    match usage {
        RsStructUsage::LiteralUsage { literal } => {
            replace_literal_usage(db, editors, literal, field_name, struct_name, fields)
        }
        RsStructUsage::PatUsage { pat } => {
            replace_pat_usage(db, editors, pat, field_name, struct_name, fields)
        }
        RsStructUsage::FieldUsage { field_lookup } => {
            replace_field_usage(db, editors, field_lookup, field_name)
        }
    }
}

fn replace_literal_usage(
    db: &RoverDb,
    editors: &mut Vec<(FileId, SyntaxEditor)>,
    literal: &PsiNode<RsStructLiteral>,
    field_name: &str,
    struct_name: &str,
    fields: &IndexMap<String, PsiNode<RsNamedFieldDecl>>,
) -> Option<PsiNode<RsPath>> {
    let factory = RsPsiFactory::new();
    let literal_node = literal.syntax_node(db);
    let body = literal_node.struct_literal_body()?;
    let editor = editor_for(editors, literal_node.syntax())?;

    let mut found_fields: FxHashSet<String> = FxHashSet::default();
    let mut physical_fields: Vec<SyntaxElement> = Vec::new();
    let mut field_texts: Vec<String> = Vec::new();
    for field in body.struct_literal_field_list() {
        let Some(name) = field.identifier().map(|it| it.text().to_owned()) else {
            continue;
        };
        if fields.contains_key(&name) {
            field_texts.push(field.syntax().text());
            physical_fields.push(field.syntax().clone().into());
            found_fields.insert(name);
        }
    }
    if field_texts.len() < fields.len() {
        // Some fields were not found, try to map them from ..
        if let (Some(expr), Some(_)) = (body.expr(), body.dotdot()) {
            let extracted_expr = extract_dot_dot_expr(db, editor, literal, &expr)?;
            let extracted_text = extracted_expr.syntax().text();
            for key in fields.keys().filter(|key| !found_fields.contains(*key)) {
                // Access the field through the new substruct
                let literal_field = factory.create_struct_literal_field_string(
                    key,
                    &format!("{extracted_text}.{field_name}.{key}"),
                );
                field_texts.push(literal_field.syntax().text());
            }
            if extracted_expr.syntax() != expr.syntax() {
                editor.replace(expr.syntax().clone(), extracted_expr.syntax().clone());
            }
        }
    }

    let fields_text = if field_texts.is_empty() {
        "{ }".to_owned()
    } else {
        format!("{{ {} }}", field_texts.join(", "))
    };
    let new_literal = factory.create_struct_literal_with_fields(struct_name, &fields_text);
    let new_field = factory
        .create_struct_literal_field_rs_expr(field_name, Some(&RsExpr::StructLiteral(new_literal)));

    let anchor: SyntaxElement = physical_fields
        .first()
        .cloned()
        .or_else(|| body.dotdot().map(Into::into))
        .or_else(|| body.expr().map(|expr| expr.syntax().clone().into()))
        .or_else(|| body.rbrace().map(Into::into))?;
    let mut list = SiblingList::new(body.syntax());
    let inserted = list.insert_before(&anchor, new_field.syntax().clone().into());
    for field in &physical_fields {
        list.delete_with_surrounding_comma_and_whitespace(field);
    }
    if list.next_non_comment_kind(inserted) != Some(SyntaxKind::RBRACE.raw()) {
        list.insert_after_new(inserted, factory.create_comma().into());
    }
    list.apply(editor);

    literal.syntax_node(db).path().map(PsiNode::new)
}

fn replace_pat_usage(
    db: &RoverDb,
    editors: &mut Vec<(FileId, SyntaxEditor)>,
    pat: &PsiNode<RsPatStruct>,
    field_name: &str,
    struct_name: &str,
    fields: &IndexMap<String, PsiNode<RsNamedFieldDecl>>,
) -> Option<PsiNode<RsPath>> {
    let factory = RsPsiFactory::new();
    let pat_node = pat.syntax_node(db);
    let editor = editor_for(editors, pat_node.syntax())?;

    let field_pats: Vec<RsPatField> = pat_node
        .pat_field_list()
        .filter(|pat_field| {
            let name = if let Some(full) = pat_field.pat_field_full() {
                full.identifier()
                    .map(|it| it.text().to_owned())
                    .unwrap_or_default()
            } else if let Some(binding) = pat_field.pat_binding() {
                match binding.identifier() {
                    Some(identifier) => identifier.text().to_owned(),
                    None => return false,
                }
            } else {
                return false;
            };
            fields.contains_key(&name)
        })
        .collect();
    let rest = (field_pats.len() < fields.len()).then(|| factory.create_pat_rest());

    let new_struct_pat = factory.create_pat_struct_string(struct_name, &field_pats, rest.as_ref());
    let new_field_pat = factory.create_pat_field_full(field_name, &new_struct_pat.syntax().text());
    let new_field_node = new_field_pat
        .syntax()
        .parent()
        .filter(|parent| RsPatField::can_cast(parent.kind()))
        .unwrap_or_else(|| new_field_pat.syntax().clone());

    let anchor: SyntaxElement = field_pats
        .first()
        .map(|field| field.syntax().clone().into())
        .or_else(|| pat_node.pat_rest().map(|rest| rest.syntax().clone().into()))
        .or_else(|| pat_node.rbrace().map(Into::into))?;
    let mut list = SiblingList::new(pat_node.syntax());
    let inserted = list.insert_before(&anchor, new_field_node.into());
    for field in &field_pats {
        list.delete_with_surrounding_comma_and_whitespace(&field.syntax().clone().into());
    }
    if list.next_non_comment_kind(inserted) != Some(SyntaxKind::RBRACE.raw()) {
        list.insert_after_new(inserted, factory.create_comma().into());
    }
    list.apply(editor);

    pat.syntax_node(db).path().map(PsiNode::new)
}

fn replace_field_usage(
    db: &RoverDb,
    editors: &mut Vec<(FileId, SyntaxEditor)>,
    field_lookup: &PsiNode<RsFieldLookup>,
    field_name: &str,
) -> Option<PsiNode<RsPath>> {
    let dot_expr = field_lookup.syntax_node(db).syntax().parent()?;
    let receiver = RsDotExpr::cast(dot_expr)?.expr()?;
    let editor = editor_for(editors, receiver.syntax())?;
    let new_dot_expr = RsPsiFactory::new()
        .create_expression(&format!("{}.{field_name}", receiver.syntax().text()));
    editor.replace(receiver.syntax().clone(), new_dot_expr.syntax().clone());
    None
}

/// Either return the dotdot expression directly or extract it into a local variable and return a reference to it.
fn extract_dot_dot_expr(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    literal: &PsiNode<RsStructLiteral>,
    expr: &RsExpr,
) -> Option<RsExpr> {
    // Do not create a new variable if the expression already refers to one
    if matches!(expr, RsExpr::PathExpr(_)) {
        return Some(expr.clone());
    }

    let factory = RsPsiFactory::new();
    let name = PsiNode::new(expr.clone()).suggested_names(db).default;
    let variable = factory.create_let_declaration(&name, Some(expr), false, None);

    let anchor = literal
        .ancestor_strict::<PsiNode<RsStmt>>(db)
        .map_or_else(|| literal.syntax(db), |stmt| stmt.syntax(db));
    let separator = match anchor.prev_sibling_or_token() {
        Some(previous) if previous.kind() == SyntaxKind::WHITE_SPACE.raw() => {
            let text = previous.as_token()?.text().to_owned();
            match text.rfind('\n') {
                Some(index) => text[index..].to_owned(),
                None => text,
            }
        }
        _ => " ".to_owned(),
    };
    editor.insert_all_before(
        anchor,
        vec![
            variable.syntax().clone().into(),
            factory.create_whitespace(&separator).into(),
        ],
    );
    Some(factory.create_expression(&name))
}

/// Imports the new struct into the module of `context`.
fn import_struct(
    db: &RoverDb,
    editors: &mut Vec<(FileId, SyntaxEditor)>,
    context: &PsiNode<RsPath>,
    struct_: &PsiNode<RsStructItem>,
) {
    let mut candidates = Vec::new();
    RsImportHelper::import_element(
        db,
        context,
        AnyRsQualifiedNamedElement::from(struct_.clone()),
        &mut |candidate| candidates.push(candidate.clone()),
    );
    let Some(editor) = editor_for(editors, &context.syntax(db)) else {
        return;
    };
    for candidate in candidates {
        candidate.import(db, editor, context);
    }
}

/// The children of a node with the edits of IntelliJ's `addBefore`, `addAfter` and
/// `deleteWithSurroundingCommaAndWhitespace` applied one by one, so that the edits of the
/// siblings depend on one another as they do when the tree is modified in place.
struct SiblingList {
    parent: SyntaxNode,
    slots: Vec<Slot>,
    new: Vec<SyntaxElement>,
    removed: Vec<SyntaxElement>,
}

enum Slot {
    Old(SyntaxElement),
    New(usize),
}

impl SiblingList {
    fn new(parent: &SyntaxNode) -> SiblingList {
        SiblingList {
            parent: parent.clone(),
            slots: parent.children_with_tokens().map(Slot::Old).collect(),
            new: Vec::new(),
            removed: Vec::new(),
        }
    }

    fn kind(&self, slot: &Slot) -> RawSyntaxKind {
        match slot {
            Slot::Old(element) => element.kind(),
            Slot::New(id) => self.new[*id].kind(),
        }
    }

    fn is_whitespace_or_comment(&self, slot: &Slot) -> bool {
        let kind = self.kind(slot);
        kind == SyntaxKind::WHITE_SPACE.raw() || RS_COMMENTS.contains(kind)
    }

    fn position_of_old(&self, element: &SyntaxElement) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| matches!(slot, Slot::Old(old) if old == element))
    }

    fn position_of_new(&self, id: usize) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| matches!(slot, Slot::New(new) if *new == id))
    }

    /// Inserts `element` before `anchor`, returns the id of the inserted element.
    fn insert_before(&mut self, anchor: &SyntaxElement, element: SyntaxElement) -> usize {
        let id = self.new.len();
        self.new.push(element);
        let position = self.position_of_old(anchor).unwrap_or(self.slots.len());
        self.slots.insert(position, Slot::New(id));
        id
    }

    fn insert_after_new(&mut self, after: usize, element: SyntaxElement) -> usize {
        let id = self.new.len();
        self.new.push(element);
        let position = self
            .position_of_new(after)
            .map_or(self.slots.len(), |position| position + 1);
        self.slots.insert(position, Slot::New(id));
        id
    }

    /// The kind of the first sibling after the inserted element `id` that is neither whitespace
    /// nor a comment.
    fn next_non_comment_kind(&self, id: usize) -> Option<RawSyntaxKind> {
        let position = self.position_of_new(id)?;
        self.slots[position + 1..]
            .iter()
            .find(|slot| !self.is_whitespace_or_comment(slot))
            .map(|slot| self.kind(slot))
    }

    fn remove(&mut self, position: usize) {
        if let Slot::Old(element) = self.slots.remove(position) {
            self.removed.push(element);
        }
    }

    fn delete_with_surrounding_comma_and_whitespace(&mut self, element: &SyntaxElement) {
        let Some(mut position) = self.position_of_old(element) else {
            return;
        };
        let right = self.slots[position + 1..]
            .iter()
            .take_while(|slot| self.is_whitespace_or_comment(slot))
            .count();
        let left = self.slots[..position]
            .iter()
            .rev()
            .take_while(|slot| self.is_whitespace_or_comment(slot))
            .count();
        for _ in 0..right {
            self.remove(position + 1);
        }
        for _ in 0..left {
            position -= 1;
            self.remove(position);
        }

        let comma = SyntaxKind::COMMA.raw();
        let following = self.slots[position + 1..]
            .iter()
            .position(|slot| !self.is_whitespace_or_comment(slot))
            .map(|offset| position + 1 + offset)
            .filter(|&index| self.kind(&self.slots[index]) == comma);
        let preceding = self.slots[..position]
            .iter()
            .rposition(|slot| !self.is_whitespace_or_comment(slot))
            .filter(|&index| self.kind(&self.slots[index]) == comma);
        match (following, preceding) {
            (Some(_), _) => self.remove(position + 1),
            (None, Some(index)) => {
                self.remove(index);
                position -= 1;
            }
            (None, None) => {}
        }
        self.remove(position);
    }

    fn apply(mut self, editor: &mut SyntaxEditor) {
        for element in mem::take(&mut self.removed) {
            editor.delete(element);
        }
        let mut run: Vec<SyntaxElement> = Vec::new();
        let mut last_old: Option<SyntaxElement> = None;
        for slot in &self.slots {
            match slot {
                Slot::New(id) => run.push(self.new[*id].clone()),
                Slot::Old(element) => {
                    if !run.is_empty() {
                        editor.insert_all_before(element.clone(), mem::take(&mut run));
                    }
                    last_old = Some(element.clone());
                }
            }
        }
        if run.is_empty() {
            return;
        }
        match last_old {
            Some(element) => editor.insert_all_after(element, run),
            None => {
                for element in run {
                    editor.append_child(&self.parent, element);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replace_fields_text(text: &str, replaced: &[&str]) -> String {
        let factory = RsPsiFactory::new();
        let struct_ = factory.create_struct(text);
        let fields = struct_.block_fields().unwrap();
        let parent = fields.syntax().clone();
        let field = |name: &str| {
            fields
                .named_field_decl_list()
                .find(|field| field.identifier().unwrap().text() == name)
                .unwrap()
        };
        let mut list = SiblingList::new(&parent);
        let inserted = list.insert_before(
            &field(replaced[0]).syntax().clone().into(),
            factory
                .create_struct_named_field("s1: S1")
                .syntax()
                .clone()
                .into(),
        );
        list.insert_after_new(inserted, factory.create_comma().into());
        for name in replaced {
            list.delete_with_surrounding_comma_and_whitespace(&field(name).syntax().clone().into());
        }
        let mut editor = SyntaxEditor::new(struct_.syntax().clone());
        list.apply(&mut editor);
        editor.finish().unwrap().new_root.text()
    }

    #[test]
    fn replaced_fields_keep_the_neighbours() {
        assert_eq!(
            replace_fields_text("struct A { a: u32, b: i32, c: bool, d: u8 }", &["b", "c"]),
            "struct A { a: u32, s1: S1, d: u8 }"
        );
    }

    #[test]
    fn replaced_last_field_drops_the_comma() {
        assert_eq!(
            replace_fields_text("struct A {\n    a: u32\n}", &["a"]),
            "struct A {\n    s1: S1}"
        );
    }

    #[test]
    fn replaced_field_with_trailing_comma_keeps_the_comma() {
        assert_eq!(
            replace_fields_text("struct A { a: u32, }", &["a"]),
            "struct A { s1: S1, }"
        );
    }
}
