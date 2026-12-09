//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/folding/RsFoldingBuilder.kt

use std::sync::atomic::{AtomicU32, Ordering};

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockFields, RsEnumBody, RsExternCrateItem, RsForeignModItem, RsMacro2,
    RsMacroArgument, RsMacroBody, RsMacroExpansion, RsMatchBody, RsMembers, RsModDeclItem,
    RsModItem, RsStructItem, RsStructLiteralBody, RsUseGroup, RsUseItem, RsValueParameterList,
    RsWhereClause,
};
use rover_syntax::generated::syntax_kind::SyntaxKind;
use rover_syntax::parser::RsFile;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_COMMENTS, RS_DOC_COMMENTS, token_set_of};
use smol_str::SmolStr;

use crate::folding::rs_code_folding_settings::RsCodeFoldingSettings;
use crate::framework::{CommonCodeStyleSettings, FoldingDescriptor};

const COLLAPSED_BY_DEFAULT: TokenSet = token_set_of(&[SyntaxKind::LBRACE, SyntaxKind::RBRACE]);
const ONE_LINER_PLACEHOLDERS_EXTRA_LENGTH: u32 = 4;

/// The platform-wide code folding settings, IntelliJ's `CodeFoldingSettings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CodeFoldingSettings {
    pub collapse_imports: bool,
    pub collapse_methods: bool,
    pub collapse_file_header: bool,
    pub collapse_doc_comments: bool,
    pub collapse_custom_folding_regions: bool,
}

impl Default for CodeFoldingSettings {
    fn default() -> CodeFoldingSettings {
        CodeFoldingSettings {
            collapse_imports: true,
            collapse_methods: false,
            collapse_file_header: true,
            collapse_doc_comments: false,
            collapse_custom_folding_regions: false,
        }
    }
}

impl CodeFoldingSettings {
    fn is_default_collapsed_node(&self, node: &SyntaxElement) -> bool {
        let kind = node.kind();
        (self.collapse_doc_comments && RS_DOC_COMMENTS.contains(kind))
            || (self.collapse_imports && kind == SyntaxKind::USE_ITEM.raw())
            || (self.collapse_methods
                && kind == SyntaxKind::BLOCK.raw()
                && node
                    .parent()
                    .is_some_and(|parent| parent.kind() == SyntaxKind::FUNCTION.raw()))
    }
}

/// Regions folded together: they are expanded and collapsed as one, IntelliJ's `FoldingGroup`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FoldingGroup {
    id: u32,
    debug_name: SmolStr,
}

impl FoldingGroup {
    pub fn new_group(debug_name: &str) -> FoldingGroup {
        static NEXT_ID: AtomicU32 = AtomicU32::new(0);
        FoldingGroup {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            debug_name: SmolStr::new(debug_name),
        }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn debug_name(&self) -> &str {
        &self.debug_name
    }
}

/// A region of a file proposed for folding by a language folding builder, before the placeholder
/// text and the initial state are resolved, IntelliJ's `FoldingDescriptor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsFoldingRegion {
    /// The node or token the region belongs to; it determines the default placeholder text and
    /// whether the region is collapsed by default.
    pub element: SyntaxElement,
    pub range: TextRange,
    pub group: Option<FoldingGroup>,
    /// The placeholder text overriding [`RsFoldingBuilder::get_language_placeholder_text`].
    pub placeholder_text: Option<String>,
}

impl RsFoldingRegion {
    pub fn new(element: SyntaxElement, range: TextRange) -> RsFoldingRegion {
        RsFoldingRegion {
            element,
            range,
            group: None,
            placeholder_text: None,
        }
    }

    pub fn with_group(mut self, group: FoldingGroup) -> RsFoldingRegion {
        self.group = Some(group);
        self
    }

    pub fn with_placeholder_text(mut self, placeholder_text: impl Into<String>) -> RsFoldingRegion {
        self.placeholder_text = Some(placeholder_text.into());
        self
    }
}

pub struct RsFoldingBuilder;

impl RsFoldingBuilder {
    pub fn get_language_placeholder_text(node: &SyntaxElement, _range: TextRange) -> String {
        let kind = node.kind();
        if kind == SyntaxKind::LBRACE.raw() {
            return " { ".to_owned();
        }
        if kind == SyntaxKind::RBRACE.raw() {
            return " }".to_owned();
        }
        if kind == SyntaxKind::USE_ITEM.raw() {
            return "...".to_owned();
        }
        let placeholder = if kind == SyntaxKind::MOD_DECL_ITEM.raw()
            || kind == SyntaxKind::EXTERN_CRATE_ITEM.raw()
            || kind == SyntaxKind::WHERE_CLAUSE.raw()
        {
            "..."
        } else if RS_COMMENTS.contains(kind) {
            "/* ... */"
        } else if kind == SyntaxKind::VALUE_PARAMETER_LIST.raw() {
            "(...)"
        } else {
            "{...}"
        };
        placeholder.to_owned()
    }

    pub fn build_language_fold_regions(
        root: &RsFile,
        document: &mut Document,
        _quick: bool,
        code_style: &CommonCodeStyleSettings,
    ) -> Vec<RsFoldingRegion> {
        todo!()
    }

    /// The folding regions of `root` with resolved placeholder texts and initial states.
    pub fn build_fold_regions(
        db: &RoverDb,
        root: &RsFile,
        document: &mut Document,
        quick: bool,
        code_style: &CommonCodeStyleSettings,
        code_folding_settings: &CodeFoldingSettings,
    ) -> Vec<FoldingDescriptor> {
        RsFoldingBuilder::build_language_fold_regions(root, document, quick, code_style)
            .into_iter()
            .map(|region| FoldingDescriptor {
                placeholder_text: region.placeholder_text.unwrap_or_else(|| {
                    RsFoldingBuilder::get_language_placeholder_text(&region.element, region.range)
                }),
                collapsed_by_default: RsFoldingBuilder::is_region_collapsed_by_default(
                    db,
                    &region.element,
                    code_folding_settings,
                ),
                element: region.element.as_node().map(SyntaxNode::node_key),
                range: region.range,
            })
            .collect()
    }

    pub fn is_custom_folding_root(node: &SyntaxElement) -> bool {
        node.kind() == SyntaxKind::BLOCK.raw()
    }

    pub fn is_region_collapsed_by_default(
        db: &RoverDb,
        node: &SyntaxElement,
        code_folding_settings: &CodeFoldingSettings,
    ) -> bool {
        (<dyn RsCodeFoldingSettings>::get_instance(db).collapsible_one_line_methods()
            && COLLAPSED_BY_DEFAULT.contains(node.kind()))
            || code_folding_settings.is_default_collapsed_node(node)
    }
}

/// The kind of consecutive items folded into one region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RepeatingItems {
    Use,
    ModDecl,
    ExternCrate,
}

#[allow(dead_code)]
struct FoldingVisitor<'a> {
    document: &'a mut Document,
    descriptors: Vec<RsFoldingRegion>,
    uses_ranges: Vec<TextRange>,
    mods_ranges: Vec<TextRange>,
    crates_ranges: Vec<TextRange>,
    right_margin: u32,
}

#[allow(dead_code)]
impl<'a> FoldingVisitor<'a> {
    fn new(document: &'a mut Document, right_margin: u32) -> FoldingVisitor<'a> {
        FoldingVisitor {
            document,
            descriptors: Vec::new(),
            uses_ranges: Vec::new(),
            mods_ranges: Vec::new(),
            crates_ranges: Vec::new(),
            right_margin,
        }
    }

    fn visit_macro_body(&mut self, o: &RsMacroBody) {
        todo!()
    }

    fn visit_macro_expansion(&mut self, o: &RsMacroExpansion) {
        todo!()
    }

    fn visit_macro2(&mut self, o: &RsMacro2) {
        todo!()
    }

    fn visit_struct_literal_body(&mut self, o: &RsStructLiteralBody) {
        todo!()
    }

    fn visit_enum_body(&mut self, o: &RsEnumBody) {
        todo!()
    }

    fn visit_block_fields(&mut self, o: &RsBlockFields) {
        todo!()
    }

    fn visit_block(&mut self, o: &RsBlock) {
        todo!()
    }

    fn visit_match_body(&mut self, o: &RsMatchBody) {
        todo!()
    }

    fn visit_use_group(&mut self, o: &RsUseGroup) {
        todo!()
    }

    fn visit_where_clause(&mut self, clause: &RsWhereClause) {
        todo!()
    }

    fn visit_members(&mut self, o: &RsMembers) {
        todo!()
    }

    fn visit_mod_item(&mut self, o: &RsModItem) {
        todo!()
    }

    fn visit_foreign_mod_item(&mut self, o: &RsForeignModItem) {
        todo!()
    }

    fn visit_macro_argument(&mut self, o: &RsMacroArgument) {
        todo!()
    }

    fn visit_value_parameter_list(&mut self, o: &RsValueParameterList) {
        todo!()
    }

    fn visit_comment(&mut self, comment: &SyntaxToken) {
        todo!()
    }

    fn visit_struct_item(&mut self, o: &RsStructItem) {
        todo!()
    }

    fn visit_use_item(&mut self, o: &RsUseItem) {
        todo!()
    }

    fn visit_mod_decl_item(&mut self, o: &RsModDeclItem) {
        todo!()
    }

    fn visit_extern_crate_item(&mut self, o: &RsExternCrateItem) {
        todo!()
    }

    fn fold(&mut self, element: SyntaxElement) {
        todo!()
    }

    fn fold_between(
        &mut self,
        element: &SyntaxNode,
        left: Option<SyntaxElement>,
        right: Option<SyntaxElement>,
    ) {
        todo!()
    }

    fn try_fold_block_whitespaces(&mut self, block: &RsBlock) -> bool {
        todo!()
    }

    fn fold_repeating_items(
        &mut self,
        items: RepeatingItems,
        start_node: &SyntaxNode,
        start_keyword: &SyntaxToken,
        end_keyword: &SyntaxToken,
    ) {
        todo!()
    }

    fn is_in_ranges_already(ranges: &[TextRange], element: Option<&SyntaxElement>) -> bool {
        todo!()
    }
}

#[allow(dead_code)]
fn are_on_adjacent_lines(
    document: &mut Document,
    first: &SyntaxElement,
    second: &SyntaxElement,
) -> bool {
    todo!()
}

#[allow(dead_code)]
fn is_single_line(block: &RsBlock, document: &mut Document, max_length: u32) -> bool {
    todo!()
}

#[allow(dead_code)]
fn get_offset_in_line(element: &SyntaxElement, document: &mut Document) -> u32 {
    todo!()
}

#[allow(dead_code)]
fn fold_region_start(element: &SyntaxElement) -> u32 {
    todo!()
}
