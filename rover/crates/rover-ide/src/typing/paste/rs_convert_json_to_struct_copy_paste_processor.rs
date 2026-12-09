//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/paste/RsConvertJsonToStructCopyPasteProcessor.kt

use std::cell::Cell;
use std::fmt;
use std::sync::{Arc, LazyLock};

use indexmap::{IndexMap, IndexSet};
use parking_lot::RwLock;
use regex::Regex;
use rover_base::bundle::RsBundle;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::RsImportHelper;
use rover_core::psi::element::{AnyRsMod, FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsQualifiedNamedElement, RsElementExt};
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::resolve2::FacadeMetaInfoRsModExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsInferType, RsNamedFieldDecl, RsPathType, RsStructItem};
use rover_syntax::literal::escape_identifier_if_needed;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::find_element_at;
use crate::framework::editor::{InlineTemplate, TemplateExpression, TemplateSegment};
use crate::framework::{CommonCodeStyleSettings, Editor, RangeMarkerId, format_ranges};
use crate::inspections::lints::RsNamingInspectionStringExt;
use crate::typing::paste::{
    CopyPastePostProcessor, DataType, DataTypeVisitor, Struct, Transferable,
    extract_structs_from_json,
};
use crate::utils::import::ImportUtilsImportCandidateExt;

pub const CONVERT_JSON_TO_STRUCT_SETTING_KEY: &str = "org.rust.convert.json.to.struct";

thread_local! {
    static CONVERT_JSON_SERDE_PRESENT: Cell<bool> = const { Cell::new(false) };
}

static NON_IDENTIFIER_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("[^a-zA-Z_0-9]").expect("invariant: valid regex"));

/// Converts a JSON object pasted at the top level of a module into Rust struct definitions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsConvertJsonToStructCopyPasteProcessor;

impl CopyPastePostProcessor for RsConvertJsonToStructCopyPasteProcessor {
    type Data = PotentialJsonTransferableData;

    fn collect_transferable_data(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _start_offsets: &[TextSize],
        _end_offsets: &[TextSize],
    ) -> Vec<PotentialJsonTransferableData> {
        Vec::new()
    }

    fn extract_transferable_data(
        &self,
        content: &Transferable,
    ) -> Vec<PotentialJsonTransferableData> {
        content
            .text()
            .map(|text| PotentialJsonTransferableData::new(text.to_owned()))
            .into_iter()
            .collect()
    }

    fn process_transferable_data(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        bounds: RangeMarkerId,
        caret_offset: TextSize,
        _indented: &mut bool,
        values: &[PotentialJsonTransferableData],
    ) {
        let file_id = editor.file_id();
        let Some(file) = RsFile::from_file_id(db, file_id) else {
            return;
        };
        let Some(data) = values.first() else {
            return;
        };
        let Some(bounds_range) = editor.marker_range(bounds) else {
            return;
        };
        let caret_offset = offset_without_range(bounds_range, caret_offset);

        let remaining = TextEdit::delete(bounds_range).apply(editor.text());
        let remaining_file = RsPsiFactory::new().create_file(&remaining);
        let remaining_root = remaining_file.syntax_node(db).syntax().clone();
        if let Some(element_at_caret) = element_at_offset(&remaining_root, caret_offset)
            && !element_at_caret
                .parent()
                .is_some_and(|parent| is_mod(&parent))
        {
            return;
        }

        let Some(structs) = extract_structs_from_json(&data.text) else {
            return;
        };
        if !should_convert_json(db) {
            return;
        }

        if let Err(error) = editor.delete_string(bounds_range) {
            tracing::error!("cannot delete the pasted text: {error}");
            return;
        }
        if let Err(error) = editor.commit(db) {
            tracing::error!("cannot commit the document: {error}");
            return;
        }
        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };

        let factory = RsPsiFactory::new();
        let element = element_at_offset(&root, caret_offset);
        // The only time `element` could be `None` is if we are pasting into an empty file
        let parent_mod = element
            .as_ref()
            .and_then(SyntaxToken::parent)
            .unwrap_or_else(|| root.clone());
        let existing_names = AnyRsMod::from_psi_node(PsiNode::new(RsNode::from(parent_mod)))
            .map(|mod_| mod_.all_scope_item_names(db))
            .unwrap_or_default();
        let name_map = generate_struct_names(&structs, &existing_names);

        let has_serde_dependency = has_serde_dependency(db, &file);
        let mut inserted_items = Vec::new();
        let mut anchor = element.map(SyntaxElement::Token);
        for struct_ in &structs {
            let Some(root) = db.rust_syntax(file_id) else {
                break;
            };
            let parent = anchor
                .as_ref()
                .and_then(SyntaxElement::parent)
                .unwrap_or(root);
            let Some(inserted) = create_and_insert_struct(
                db,
                editor,
                &factory,
                anchor.as_ref(),
                &parent,
                struct_,
                &name_map,
                has_serde_dependency,
            ) else {
                continue;
            };
            anchor = Some(SyntaxElement::Node(inserted.syntax(db)));
            inserted_items.push(editor.create_range_marker(inserted.text_range()));
        }

        if !inserted_items.is_empty() {
            replace_placeholders(db, editor, &inserted_items, &name_map, &file);
        }
        for marker in inserted_items {
            editor.dispose_range_marker(marker);
        }
    }
}

/// Runs `action` as if the pasted-into crate depended on `serde`.
pub fn convert_json_with_serde_present<R>(has_serde: bool, action: impl FnOnce() -> R) -> R {
    struct Restore(bool);

    impl Drop for Restore {
        fn drop(&mut self) {
            CONVERT_JSON_SERDE_PRESENT.set(self.0);
        }
    }

    let _restore = Restore(CONVERT_JSON_SERDE_PRESENT.replace(has_serde));
    action()
}

fn has_serde_dependency(db: &RoverDb, file: &RsFile) -> bool {
    if is_unit_test_mode() && CONVERT_JSON_SERDE_PRESENT.get() {
        return true;
    }
    file.containing_cargo_package(db).is_some_and(|package| {
        package
            .dependencies()
            .any(|dependency| dependency.name() == "serde")
    })
}

fn is_mod(node: &SyntaxNode) -> bool {
    [SyntaxKind::FILE, SyntaxKind::MOD_ITEM]
        .iter()
        .any(|kind| node.kind() == kind.raw())
}

/// The leaf at `offset`, `None` if `offset` is out of the tree.
fn element_at_offset(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    if offset > root.text_range().end() {
        return None;
    }
    find_element_at(root, offset)
}

/// The offset in the text after the deletion of `range` that `offset` is moved to.
fn offset_without_range(range: TextRange, offset: TextSize) -> TextSize {
    if offset >= range.end() {
        offset - range.len()
    } else if offset > range.start() {
        range.start()
    } else {
        offset
    }
}

/// Whether pasted JSON is converted to structs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StoredPreference {
    Yes,
    No,
    #[default]
    AskEveryTime,
}

impl fmt::Display for StoredPreference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            StoredPreference::Yes => "Yes",
            StoredPreference::No => "No",
            StoredPreference::AskEveryTime => "Ask every time",
        })
    }
}

/// The [`CONVERT_JSON_TO_STRUCT_SETTING_KEY`] setting.
pub fn convert_json_to_struct_preference(db: &RoverDb) -> StoredPreference {
    *preference_service(db).read()
}

pub fn set_convert_json_to_struct_preference(db: &RoverDb, value: StoredPreference) {
    *preference_service(db).write() = value;
}

fn preference_service(db: &RoverDb) -> Arc<RwLock<StoredPreference>> {
    db.service_or_register(|| Arc::new(RwLock::new(StoredPreference::default())))
}

/// The answer to the question whether to convert pasted JSON to structs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConvertJsonToStructAnswer {
    pub convert: bool,
    /// Whether the user asked to not be asked again, storing the answer as the preference.
    pub remember: bool,
}

/// Asks the user whether to convert pasted JSON to structs, registered on `RoverDb` as a
/// `dyn ConvertJsonToStructUi` service by clients able to ask. Without it, JSON is not converted
/// while the preference is [`StoredPreference::AskEveryTime`].
pub trait ConvertJsonToStructUi: Send + Sync {
    fn ask_convert_json_to_struct(&self, title: &str, message: &str) -> ConvertJsonToStructAnswer;
}

fn should_convert_json(db: &RoverDb) -> bool {
    if is_unit_test_mode() {
        return true;
    }
    match convert_json_to_struct_preference(db) {
        StoredPreference::Yes => true,
        StoredPreference::No => false,
        StoredPreference::AskEveryTime => {
            let Some(ui) = db.try_service::<dyn ConvertJsonToStructUi>() else {
                return false;
            };
            let title = RsBundle::message("copy.paste.convert.json.to.struct.dialog.title", &[]);
            let message = RsBundle::message("copy.paste.convert.json.to.struct.dialog.text", &[]);
            let answer = ui.ask_convert_json_to_struct(&title, &message);
            if answer.remember {
                set_convert_json_to_struct_preference(
                    db,
                    if answer.convert {
                        StoredPreference::Yes
                    } else {
                        StoredPreference::No
                    },
                );
            }
            answer.convert
        }
    }
}

fn generate_struct_names(
    structs: &[Struct],
    existing_names: &FxHashSet<SmolStr>,
) -> IndexMap<Struct, String> {
    let mut map = IndexMap::new();
    let Some(root) = structs.last() else {
        return map;
    };

    let mut assigned_names = existing_names.clone();
    assign_name(&mut map, &mut assigned_names, root, "Root");

    // Maps structs to fields under which they are embedded
    let mut visitor = EmbeddedFieldsVisitor::default();
    visitor.visit(&DataType::StructRef(root.clone()));

    for struct_ in structs.iter().rev() {
        if !map.contains_key(struct_) {
            match visitor.struct_embedded_fields.get(struct_) {
                Some(fields) if fields.len() == 1 => {
                    assign_name(&mut map, &mut assigned_names, struct_, &fields[0]);
                }
                _ => assign_name(&mut map, &mut assigned_names, struct_, "Struct"),
            }
        }
    }
    map
}

fn assign_name(
    map: &mut IndexMap<Struct, String>,
    assigned_names: &mut FxHashSet<SmolStr>,
    struct_: &Struct,
    name: &str,
) {
    let normalized_name = normalize_struct_name(name);
    let actual_name = if assigned_names.contains(normalized_name.as_str()) {
        (1u32..)
            .map(|index| format!("{normalized_name}{index}"))
            .find(|candidate| !assigned_names.contains(candidate.as_str()))
            .expect("invariant: the sequence of candidates is infinite")
    } else {
        normalized_name
    };
    assigned_names.insert(SmolStr::from(actual_name.as_str()));
    map.insert(struct_.clone(), actual_name);
}

/// Collects the fields under which structs are embedded into other structs.
#[derive(Default)]
struct EmbeddedFieldsVisitor {
    struct_embedded_fields: IndexMap<Struct, IndexSet<String>>,
}

impl DataTypeVisitor for EmbeddedFieldsVisitor {
    fn visit_struct(&mut self, struct_: &Struct) {
        for (field, type_) in &struct_.fields {
            if let DataType::StructRef(inner) = type_.unwrap() {
                self.struct_embedded_fields
                    .entry(inner.clone())
                    .or_default()
                    .insert(field.clone());
            }
        }
        self.super_visit_struct(struct_);
    }
}

/// Creates a struct item from the given [`Struct`] description and inserts it after `anchor`,
/// or as the last child of `parent` when there is no anchor.
#[allow(clippy::too_many_arguments)]
fn create_and_insert_struct(
    db: &RoverDb,
    editor: &mut Editor,
    factory: &RsPsiFactory,
    anchor: Option<&SyntaxElement>,
    parent: &SyntaxNode,
    struct_: &Struct,
    name_map: &IndexMap<Struct, String>,
    has_serde_dependency: bool,
) -> Option<PsiNode<RsStructItem>> {
    let struct_psi = generate_struct(factory, struct_, name_map, has_serde_dependency)?;

    let mut syntax_editor = SyntaxEditor::new(parent.clone());
    let new_element = struct_psi.syntax().clone();
    match anchor {
        Some(anchor) => syntax_editor.insert_after(anchor.clone(), new_element),
        None => syntax_editor.append_child(parent, new_element),
    }
    let edit = match syntax_editor.finish() {
        Ok(edit) => edit.text_edit,
        Err(error) => {
            tracing::error!("cannot insert a struct: {error}");
            return None;
        }
    };
    let indel = edit.iter().next()?;
    let range = TextRange::at(indel.delete.start(), TextSize::of(&indel.insert));
    if !apply_and_commit(db, editor, &edit) {
        return None;
    }

    let marker = editor.create_range_marker(range);
    let inserted = insert_struct_and_import_serde(db, editor, marker, has_serde_dependency);
    editor.dispose_range_marker(marker);
    inserted
}

/// Reformats the struct at `marker` inserted into the document and imports the `serde`
/// traits it derives.
fn insert_struct_and_import_serde(
    db: &RoverDb,
    editor: &mut Editor,
    marker: RangeMarkerId,
    has_serde_dependency: bool,
) -> Option<PsiNode<RsStructItem>> {
    reformat_range(db, editor, editor.marker_range(marker)?);
    let mut inserted = struct_item_at_marker(db, editor, marker)?;

    if has_serde_dependency {
        let known_items = inserted.known_items(db);
        let traits: Vec<AnyRsQualifiedNamedElement> = ["serde::Serialize", "serde::Deserialize"]
            .into_iter()
            .filter_map(|path| known_items.find_item(db, path, false))
            .collect();
        for trait_ in traits {
            let mut syntax_editor = SyntaxEditor::new(db.rust_syntax(editor.file_id())?);
            RsImportHelper::import_element(db, &inserted, trait_, &mut |candidate| {
                candidate.import(db, &mut syntax_editor, &inserted)
            });
            let edit = syntax_editor.finish_text_edit();
            if !apply_and_commit(db, editor, &edit) {
                return None;
            }
            inserted = struct_item_at_marker(db, editor, marker)?;
        }
    }

    Some(inserted)
}

fn apply_and_commit(db: &RoverDb, editor: &mut Editor, edit: &TextEdit) -> bool {
    if let Err(error) = editor.apply_edit(edit) {
        tracing::error!("cannot apply an edit: {error}");
        return false;
    }
    if let Err(error) = editor.commit(db) {
        tracing::error!("cannot commit the document: {error}");
        return false;
    }
    true
}

/// Reformats the whitespace touching `range` of the committed document.
fn reformat_range(db: &RoverDb, editor: &mut Editor, range: TextRange) {
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return;
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, editor.text(), &[range], settings.common_settings());
    apply_and_commit(db, editor, &edit);
}

/// The struct covering exactly the range of `marker` in the committed document.
fn struct_item_at_marker(
    db: &RoverDb,
    editor: &Editor,
    marker: RangeMarkerId,
) -> Option<PsiNode<RsStructItem>> {
    let range = editor.marker_range(marker)?;
    let root = db.rust_syntax(editor.file_id())?;
    let node = match root.covering_element(range) {
        SyntaxElement::Node(node) => node,
        SyntaxElement::Token(token) => token.parent()?,
    };
    node.ancestors()
        .find_map(RsStructItem::cast)
        .filter(|item| item.syntax().text_range() == range)
        .map(PsiNode::new)
}

fn write_struct_field(
    out: &mut String,
    field: &str,
    type_: &DataType,
    struct_name_map: &IndexMap<Struct, String>,
    generated_field_names: &mut FxHashSet<String>,
    has_serde_dependency: bool,
) {
    let normalized_name = create_field_name(field, generated_field_names);
    let serde_type = get_serde_type(type_, struct_name_map);
    if has_serde_dependency && field != normalized_name {
        // Escape quotes
        let raw_field = field.replace('"', "\\\"");
        out.push_str(&format!("#[serde(rename = \"{raw_field}\")]\n"));
    }

    out.push_str(&format!("pub {normalized_name}: {serde_type},\n"));
    generated_field_names.insert(normalized_name);
}

fn generate_struct(
    factory: &RsPsiFactory,
    struct_: &Struct,
    name_map: &IndexMap<Struct, String>,
    has_serde_dependency: bool,
) -> Option<RsStructItem> {
    let mut struct_string = String::new();
    if has_serde_dependency {
        struct_string.push_str("#[derive(Serialize, Deserialize)]\n");
    }
    struct_string.push_str(&format!("struct {} {{\n", name_map.get(struct_)?));

    let mut names = FxHashSet::default();
    for (field, type_) in &struct_.fields {
        write_struct_field(
            &mut struct_string,
            field,
            type_,
            name_map,
            &mut names,
            has_serde_dependency,
        );
    }

    struct_string.push('}');
    factory.try_create_struct(&struct_string)
}

fn normalize_name(
    name: &str,
    placeholder: &str,
    case_conversion: impl Fn(&str) -> String,
) -> String {
    // A character outside of the BMP stands for two UTF-16 code units.
    let mut normalized = NON_IDENTIFIER_REGEX
        .replace_all(name, |captures: &regex::Captures<'_>| {
            "_".repeat(captures[0].chars().map(char::len_utf16).sum())
        })
        .into_owned();
    normalized = case_conversion(&normalized);

    if normalized
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
    {
        normalized.insert(0, '_');
    }

    if normalized.chars().all(|c| c == '_') {
        normalized.push_str(placeholder);
    }

    escape_identifier_if_needed(&normalized).into_owned()
}

fn normalize_field_name(field: &str) -> String {
    normalize_name(field, "field", |it| it.to_snake_case(false))
}

fn normalize_struct_name(struct_: &str) -> String {
    normalize_name(struct_, "Struct", |it| it.to_camel_case())
}

fn create_field_name(field: &str, generated_field_names: &FxHashSet<String>) -> String {
    let normalized_name = normalize_field_name(field);
    if !generated_field_names.contains(&normalized_name) {
        return normalized_name;
    }

    (0u32..)
        .map(|index| format!("{normalized_name}_{index}"))
        .find(|candidate| !generated_field_names.contains(candidate))
        .expect("invariant: the sequence of candidates is infinite")
}

fn get_serde_type(type_: &DataType, name_map: &IndexMap<Struct, String>) -> String {
    match type_ {
        DataType::Boolean => "bool".to_owned(),
        DataType::String => "String".to_owned(),
        DataType::Integer => "i64".to_owned(),
        DataType::Float => "f64".to_owned(),
        DataType::Nullable(type_) => format!("Option<{}>", get_serde_type(type_, name_map)),
        DataType::StructRef(struct_) => name_map
            .get(struct_)
            .cloned()
            .unwrap_or_else(|| "_".to_owned()),
        DataType::Array(type_) => format!("Vec<{}>", get_serde_type(type_, name_map)),
        DataType::Unknown => "_".to_owned(),
    }
}

/// Turns the generated struct names and `_` types of the inserted structs into template
/// variables, the usages of a struct name in fields linked to its declaration.
fn replace_placeholders(
    db: &RoverDb,
    editor: &mut Editor,
    inserted_items: &[RangeMarkerId],
    name_map: &IndexMap<Struct, String>,
    file: &RsFile,
) {
    let Some(file_id) = file.file_id() else {
        return;
    };
    if db.file_text(file_id).is_none() || editor.commit(db).is_err() {
        return;
    }
    let Some(root) = db.rust_syntax(file_id) else {
        return;
    };

    // Gather usages of structs in fields
    let struct_names = name_map.values().cloned().collect();
    let mut visitor = StructFieldVisitor::new(struct_names);

    let items: Vec<RsStructItem> = inserted_items
        .iter()
        .filter_map(|&marker| struct_item_at_marker(db, editor, marker))
        .map(|item| item.syntax_node(db))
        .collect();
    for item in &items {
        visitor.visit_element(&SyntaxElement::Node(item.syntax().clone()));
    }
    let name_usages = visitor.usages();

    // Gather struct names, references to struct names and _ placeholders
    let mut segments = Vec::new();
    let mut variable_counter = 0u32;
    let mut next_variable = |prefix: &str| {
        variable_counter += 1;
        SmolStr::from(format!("{prefix}{variable_counter}"))
    };
    for item in &items {
        if let Some(identifier) = item.identifier() {
            let variable = next_variable("variable");
            segments.push(TemplateSegment {
                range: identifier.text_range(),
                variable: variable.clone(),
                expression: TemplateExpression::Constant(identifier.text().to_owned()),
                always_stop_at: true,
            });
            for (index, usage) in name_usages
                .get(identifier.text())
                .into_iter()
                .flatten()
                .enumerate()
            {
                segments.push(TemplateSegment {
                    range: usage.text_range(),
                    variable: SmolStr::from(format!("{variable}_{index}")),
                    expression: TemplateExpression::Variable(variable.clone()),
                    always_stop_at: false,
                });
            }
        }

        let mut underscore_visitor = InferTypeVisitor::default();
        underscore_visitor.visit_element(&SyntaxElement::Node(item.syntax().clone()));
        for wildcard in underscore_visitor.types() {
            let wildcard = wildcard.syntax_node(db);
            segments.push(TemplateSegment {
                range: wildcard.syntax().text_range(),
                variable: next_variable("placeholder"),
                expression: TemplateExpression::Constant(wildcard.syntax().text()),
                always_stop_at: true,
            });
        }
    }

    run_inline_template(editor, &root, segments);
}

/// Replaces `segments` with an inline template run in the smallest element containing all of
/// them.
fn run_inline_template(editor: &mut Editor, root: &SyntaxNode, mut segments: Vec<TemplateSegment>) {
    let Some(common_range) = segments
        .iter()
        .map(|segment| segment.range)
        .reduce(TextRange::cover)
    else {
        return;
    };
    let Some(start_element) = element_at_offset(root, common_range.start()) else {
        return;
    };
    let host_range = std::iter::once(start_element.text_range())
        .chain(
            start_element
                .parent_ancestors()
                .map(|node| node.text_range()),
        )
        .find(|range| range.contains_range(common_range));
    let Some(host_range) = host_range else {
        return;
    };

    segments.sort_by_key(|segment| segment.range.start());
    editor.move_caret_to_offset(host_range.start());
    let template = InlineTemplate {
        range: host_range,
        segments,
    };
    if let Err(error) = editor.run_template(template, Vec::new()) {
        tracing::error!("cannot run the template: {error}");
    }
}

/// Looks for underscore (`_`) types.
#[derive(Default)]
struct InferTypeVisitor {
    types: IndexSet<PsiNode<RsInferType>>,
}

impl InferTypeVisitor {
    fn types(&self) -> &IndexSet<PsiNode<RsInferType>> {
        &self.types
    }
}

impl RsRecursiveVisitor for InferTypeVisitor {
    fn visit_element(&mut self, element: &SyntaxElement) {
        if let SyntaxElement::Node(node) = element
            && let Some(infer_type) = RsInferType::cast(node.clone())
        {
            self.types.insert(PsiNode::new(infer_type));
        }
        self.visit_children(element);
    }
}

/// Looks for path types in field declarations naming one of `struct_names`, grouping them by
/// name.
struct StructFieldVisitor {
    struct_names: FxHashSet<String>,
    usages: IndexMap<String, Vec<SyntaxNode>>,
}

impl StructFieldVisitor {
    fn new(struct_names: FxHashSet<String>) -> StructFieldVisitor {
        StructFieldVisitor {
            struct_names,
            usages: IndexMap::new(),
        }
    }

    fn usages(&self) -> &IndexMap<String, Vec<SyntaxNode>> {
        &self.usages
    }
}

impl RsRecursiveVisitor for StructFieldVisitor {
    fn visit_element(&mut self, element: &SyntaxElement) {
        if let SyntaxElement::Node(node) = element
            && RsPathType::can_cast(node.kind())
        {
            let path = node.text();
            if node
                .ancestors()
                .skip(1)
                .any(|it| RsNamedFieldDecl::can_cast(it.kind()))
                && self.struct_names.contains(&path)
            {
                self.usages.entry(path).or_default().push(node.clone());
            }
        }
        self.visit_children(element);
    }
}

/// Clipboard text that may be a JSON object.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PotentialJsonTransferableData {
    pub text: String,
}

impl PotentialJsonTransferableData {
    pub fn new(text: String) -> PotentialJsonTransferableData {
        PotentialJsonTransferableData { text }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    #[test]
    fn normalizes_field_names() {
        assert_eq!(normalize_field_name("type"), "r#type");
        assert_eq!(normalize_field_name("$oi/d"), "_oi_d");
        assert_eq!(normalize_field_name("1"), "_1");
        assert_eq!(normalize_field_name("myLongField"), "my_long_field");
        assert_eq!(normalize_field_name(""), "field");
        assert_eq!(normalize_field_name("$"), "_field");
    }

    #[test]
    fn normalizes_struct_names() {
        assert_eq!(normalize_struct_name("my_field"), "MyField");
        assert_eq!(normalize_struct_name("1_"), "_1");
        assert_eq!(normalize_struct_name("-"), "Struct");
    }

    #[test]
    fn creates_unique_field_names() {
        let mut names = FxHashSet::default();
        for expected in ["my_field", "my_field_0", "my_field_1"] {
            let name = create_field_name("my-field", &names);
            assert_eq!(name, expected);
            names.insert(name);
        }
    }

    #[test]
    fn generates_struct_names() {
        let inner = Struct::new(IndexMap::from([("foo".to_owned(), DataType::Integer)]));
        let other = Struct::new(IndexMap::from([("bar".to_owned(), DataType::Integer)]));
        let root = Struct::new(IndexMap::from([
            ("a".to_owned(), DataType::StructRef(inner.clone())),
            (
                "b".to_owned(),
                DataType::Nullable(Box::new(DataType::StructRef(other.clone()))),
            ),
            ("c".to_owned(), DataType::StructRef(other.clone())),
        ]));
        let existing = FxHashSet::from_iter([SmolStr::new("Root")]);
        let names = generate_struct_names(&[inner.clone(), other.clone(), root.clone()], &existing);
        assert_eq!(names[&root], "Root1");
        assert_eq!(names[&inner], "A");
        assert_eq!(names[&other], "Struct");
    }

    #[test]
    fn maps_offsets_after_deletion() {
        let deleted = range(5, 10);
        assert_eq!(
            offset_without_range(deleted, TextSize::new(3)),
            TextSize::new(3)
        );
        assert_eq!(
            offset_without_range(deleted, TextSize::new(5)),
            TextSize::new(5)
        );
        assert_eq!(
            offset_without_range(deleted, TextSize::new(7)),
            TextSize::new(5)
        );
        assert_eq!(
            offset_without_range(deleted, TextSize::new(12)),
            TextSize::new(7)
        );
    }
}
