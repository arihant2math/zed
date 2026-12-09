//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/paste/RsConvertJsonToStructCopyPasteProcessor.kt

use std::cell::Cell;
use std::fmt;
use std::sync::{Arc, LazyLock};

use indexmap::{IndexMap, IndexSet};
use parking_lot::RwLock;
use regex::Regex;
use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsInferType, RsStructItem};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use crate::framework::{Editor, RangeMarkerId};
use crate::typing::paste::{CopyPastePostProcessor, DataType, Struct, Transferable};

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
        indented: &mut bool,
        values: &[PotentialJsonTransferableData],
    ) {
        todo!()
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
    todo!()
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
    todo!()
}

fn generate_struct_names(
    structs: &[Struct],
    existing_names: &FxHashSet<SmolStr>,
) -> IndexMap<Struct, String> {
    todo!()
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
    todo!()
}

fn write_struct_field(
    out: &mut String,
    field: &str,
    type_: &DataType,
    struct_name_map: &IndexMap<Struct, String>,
    generated_field_names: &mut FxHashSet<String>,
    has_serde_dependency: bool,
) {
    todo!()
}

fn generate_struct(
    factory: &RsPsiFactory,
    struct_: &Struct,
    name_map: &IndexMap<Struct, String>,
    has_serde_dependency: bool,
) -> Option<RsStructItem> {
    todo!()
}

fn normalize_name(
    name: &str,
    placeholder: &str,
    case_conversion: impl Fn(&str) -> String,
) -> String {
    todo!()
}

fn normalize_field_name(field: &str) -> String {
    todo!()
}

fn normalize_struct_name(struct_: &str) -> String {
    todo!()
}

fn create_field_name(field: &str, generated_field_names: &FxHashSet<String>) -> String {
    todo!()
}

fn get_serde_type(type_: &DataType, name_map: &IndexMap<Struct, String>) -> String {
    todo!()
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
    todo!()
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
        todo!()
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
        todo!()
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
