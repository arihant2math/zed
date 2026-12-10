//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/folding/RsFoldingBuilder.kt

use std::sync::atomic::{AtomicU32, Ordering};

use rover_base::text::{TextRange, TextSize};
use rover_core::injected::RsDoctestLanguageInjector;
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockFields, RsEnumBody, RsExternCrateItem, RsForeignModItem, RsFunction,
    RsImplItem, RsMacro2, RsMacroArgument, RsMacroBody, RsMacroExpansion, RsMatchBody, RsMembers,
    RsModDeclItem, RsModItem, RsStructItem, RsStructLiteralBody, RsUseGroup, RsUseItem,
    RsValueParameterList, RsWhereClause,
};
use rover_syntax::generated::syntax_kind::SyntaxKind;
use rover_syntax::literal::unescaped_text;
use rover_syntax::parser::RsFile;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, WalkEvent};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_COMMENTS, RS_DOC_COMMENTS, token_set_of};
use smol_str::SmolStr;
use std::iter;

use crate::folding::custom_folding::CustomFoldingBuilder;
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
        let mut visitor = FoldingVisitor::new(document, code_style.right_margin);
        for event in root.syntax().preorder_with_tokens() {
            if let WalkEvent::Enter(element) = event {
                visitor.visit_element(element);
            }
        }
        visitor.descriptors
    }

    /// The folding regions of `root`, custom regions first, with resolved placeholder texts and
    /// initial states.
    pub fn build_fold_regions(
        db: &RoverDb,
        root: &RsFile,
        document: &mut Document,
        quick: bool,
        code_style: &CommonCodeStyleSettings,
        code_folding_settings: &CodeFoldingSettings,
    ) -> Vec<FoldingDescriptor> {
        let mut custom = CustomFoldingBuilder::new();
        let custom_regions = custom
            .build_custom_regions(root.syntax(), RsFoldingBuilder::is_custom_folding_root)
            .into_iter()
            .map(|(start, range)| RsFoldingRegion::new(start.into(), range));
        let regions: Vec<RsFoldingRegion> = custom_regions
            .chain(RsFoldingBuilder::build_language_fold_regions(
                root, document, quick, code_style,
            ))
            .collect();
        regions
            .into_iter()
            .map(|region| FoldingDescriptor {
                placeholder_text: region.placeholder_text.unwrap_or_else(|| {
                    custom
                        .custom_placeholder_text(&region.element)
                        .unwrap_or_else(|| {
                            RsFoldingBuilder::get_language_placeholder_text(
                                &region.element,
                                region.range,
                            )
                        })
                }),
                collapsed_by_default: custom
                    .custom_region_collapsed_by_default(
                        &region.element,
                        code_folding_settings.collapse_custom_folding_regions,
                    )
                    .unwrap_or_else(|| {
                        RsFoldingBuilder::is_region_collapsed_by_default(
                            db,
                            &region.element,
                            code_folding_settings,
                        )
                    }),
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

impl RepeatingItems {
    fn node_kind(self) -> SyntaxKind {
        match self {
            RepeatingItems::Use => SyntaxKind::USE_ITEM,
            RepeatingItems::ModDecl => SyntaxKind::MOD_DECL_ITEM,
            RepeatingItems::ExternCrate => SyntaxKind::EXTERN_CRATE_ITEM,
        }
    }

    fn group_name(self) -> &'static str {
        match self {
            RepeatingItems::Use => "RsUseItem",
            RepeatingItems::ModDecl => "RsModDeclItem",
            RepeatingItems::ExternCrate => "RsExternCrateItem",
        }
    }
}

struct FoldingVisitor<'a> {
    document: &'a mut Document,
    descriptors: Vec<RsFoldingRegion>,
    uses_ranges: Vec<TextRange>,
    mods_ranges: Vec<TextRange>,
    crates_ranges: Vec<TextRange>,
    right_margin: u32,
}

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

    fn visit_element(&mut self, element: SyntaxElement) {
        let Some(kind) = SyntaxKind::from_raw(element.kind()) else {
            return;
        };
        let node = match &element {
            SyntaxElement::Node(node) => node.clone(),
            SyntaxElement::Token(token) => {
                if RS_COMMENTS.contains(kind.raw()) {
                    self.visit_comment(token);
                }
                return;
            }
        };
        macro_rules! dispatch {
            ($($kind:ident => $visit:ident($ty:ident)),+ $(,)?) => {
                match kind {
                    $(SyntaxKind::$kind => {
                        if let Some(node) = $ty::cast(node) {
                            self.$visit(&node);
                        }
                    })+
                    _ => {}
                }
            };
        }
        dispatch! {
            MACRO_BODY => visit_macro_body(RsMacroBody),
            MACRO_EXPANSION => visit_macro_expansion(RsMacroExpansion),
            MACRO_2 => visit_macro2(RsMacro2),
            STRUCT_LITERAL_BODY => visit_struct_literal_body(RsStructLiteralBody),
            ENUM_BODY => visit_enum_body(RsEnumBody),
            BLOCK_FIELDS => visit_block_fields(RsBlockFields),
            BLOCK => visit_block(RsBlock),
            MATCH_BODY => visit_match_body(RsMatchBody),
            USE_GROUP => visit_use_group(RsUseGroup),
            WHERE_CLAUSE => visit_where_clause(RsWhereClause),
            MEMBERS => visit_members(RsMembers),
            MOD_ITEM => visit_mod_item(RsModItem),
            FOREIGN_MOD_ITEM => visit_foreign_mod_item(RsForeignModItem),
            MACRO_ARGUMENT => visit_macro_argument(RsMacroArgument),
            VALUE_PARAMETER_LIST => visit_value_parameter_list(RsValueParameterList),
            STRUCT_ITEM => visit_struct_item(RsStructItem),
            USE_ITEM => visit_use_item(RsUseItem),
            MOD_DECL_ITEM => visit_mod_decl_item(RsModDeclItem),
            EXTERN_CRATE_ITEM => visit_extern_crate_item(RsExternCrateItem),
        }
    }

    fn visit_macro_body(&mut self, o: &RsMacroBody) {
        self.fold(o.syntax().clone().into());
    }

    fn visit_macro_expansion(&mut self, o: &RsMacroExpansion) {
        self.fold(o.syntax().clone().into());
    }

    fn visit_macro2(&mut self, o: &RsMacro2) {
        self.fold_between(
            o.syntax(),
            o.lparen().map(SyntaxElement::from),
            o.rparen().map(SyntaxElement::from),
        );
        self.fold_between(
            o.syntax(),
            o.lbrace().map(SyntaxElement::from),
            o.rbrace().map(SyntaxElement::from),
        );
    }

    fn visit_struct_literal_body(&mut self, o: &RsStructLiteralBody) {
        self.fold(o.syntax().clone().into());
    }

    fn visit_enum_body(&mut self, o: &RsEnumBody) {
        self.fold(o.syntax().clone().into());
    }

    fn visit_block_fields(&mut self, o: &RsBlockFields) {
        self.fold(o.syntax().clone().into());
    }

    fn visit_block(&mut self, o: &RsBlock) {
        if self.try_fold_block_whitespaces(o) {
            return;
        }
        let is_injected_main = o
            .syntax()
            .parent()
            .and_then(RsFunction::cast)
            .and_then(|function| function.identifier())
            .is_some_and(|name| {
                unescaped_text(&name.into()) == RsDoctestLanguageInjector::INJECTED_MAIN_NAME
            });
        if !is_injected_main {
            self.fold(o.syntax().clone().into());
        }
    }

    fn visit_match_body(&mut self, o: &RsMatchBody) {
        self.fold(o.syntax().clone().into());
    }

    fn visit_use_group(&mut self, o: &RsUseGroup) {
        self.fold(o.syntax().clone().into());
    }

    fn visit_where_clause(&mut self, clause: &RsWhereClause) {
        let Some(where_) = clause.where_() else {
            return;
        };
        let start = TextSize::new(fold_region_start(&where_.into()));
        let Some(last_child) = clause.syntax().last_child_or_token() else {
            return;
        };
        let end = last_child.text_range().end();
        if end > start {
            self.descriptors.push(RsFoldingRegion::new(
                clause.syntax().clone().into(),
                TextRange::new(start, end),
            ));
        }
    }

    fn visit_members(&mut self, o: &RsMembers) {
        self.fold_between(
            o.syntax(),
            o.lbrace().map(SyntaxElement::from),
            o.rbrace().map(SyntaxElement::from),
        );
    }

    fn visit_mod_item(&mut self, o: &RsModItem) {
        self.fold_between(
            o.syntax(),
            o.lbrace().map(SyntaxElement::from),
            o.rbrace().map(SyntaxElement::from),
        );
    }

    fn visit_foreign_mod_item(&mut self, o: &RsForeignModItem) {
        self.fold_between(
            o.syntax(),
            o.lbrace().map(SyntaxElement::from),
            o.rbrace().map(SyntaxElement::from),
        );
    }

    fn visit_macro_argument(&mut self, o: &RsMacroArgument) {
        let is_macro_call = o
            .syntax()
            .parent()
            .is_some_and(|parent| parent.kind() == SyntaxKind::MACRO_CALL.raw());
        let has_braces = o
            .syntax()
            .first_child_or_token()
            .is_some_and(|first| first.kind() == SyntaxKind::LBRACE.raw());
        if is_macro_call && has_braces {
            self.fold_between(
                o.syntax(),
                o.lbrace().map(SyntaxElement::from),
                o.rbrace().map(SyntaxElement::from),
            );
        }
    }

    fn visit_value_parameter_list(&mut self, o: &RsValueParameterList) {
        if o.value_parameter_list().next().is_none() {
            return;
        }
        self.fold_between(
            o.syntax(),
            o.syntax().first_child_or_token(),
            o.syntax().last_child_or_token(),
        );
    }

    fn visit_comment(&mut self, comment: &SyntaxToken) {
        let kind = comment.kind();
        if RS_COMMENTS.contains(kind) && kind != SyntaxKind::EOL_COMMENT.raw() {
            self.fold(comment.clone().into());
        }
    }

    fn visit_struct_item(&mut self, o: &RsStructItem) {
        if let Some(block_fields) = o.block_fields() {
            self.fold(block_fields.syntax().clone().into());
        }
    }

    fn visit_use_item(&mut self, o: &RsUseItem) {
        if let Some(use_) = o.use_() {
            self.fold_repeating_items(RepeatingItems::Use, o.syntax(), &use_, &use_);
        }
    }

    fn visit_mod_decl_item(&mut self, o: &RsModDeclItem) {
        if let Some(mod_) = o.mod_() {
            self.fold_repeating_items(RepeatingItems::ModDecl, o.syntax(), &mod_, &mod_);
        }
    }

    fn visit_extern_crate_item(&mut self, o: &RsExternCrateItem) {
        if let (Some(extern_), Some(crate_)) = (o.extern_(), o.crate_()) {
            self.fold_repeating_items(RepeatingItems::ExternCrate, o.syntax(), &extern_, &crate_);
        }
    }

    fn fold(&mut self, element: SyntaxElement) {
        let range = element.text_range();
        self.descriptors.push(RsFoldingRegion::new(element, range));
    }

    fn fold_between(
        &mut self,
        element: &SyntaxNode,
        left: Option<SyntaxElement>,
        right: Option<SyntaxElement>,
    ) {
        if let (Some(left), Some(right)) = (left, right)
            && !right.text_range().is_empty()
        {
            let range = TextRange::new(text_offset(&left), text_offset(&right) + TextSize::new(1));
            self.descriptors
                .push(RsFoldingRegion::new(element.clone().into(), range));
        }
    }

    fn try_fold_block_whitespaces(&mut self, block: &RsBlock) -> bool {
        let block_element = SyntaxElement::from(block.syntax().clone());
        if !block
            .syntax()
            .parent()
            .is_some_and(|parent| parent.kind() == SyntaxKind::FUNCTION.raw())
        {
            return false;
        }

        let offset_in_line = i64::from(get_offset_in_line(&block_element, self.document));
        let max_length = i64::from(self.right_margin)
            - offset_in_line
            - i64::from(ONE_LINER_PLACEHOLDERS_EXTRA_LENGTH);
        let Ok(max_length) = u32::try_from(max_length) else {
            return false;
        };
        if !is_single_line(block, self.document, max_length) {
            return false;
        }

        let (Some(lbrace), Some(rbrace)) = (block.lbrace(), block.rbrace()) else {
            return false;
        };
        let lbrace_element = SyntaxElement::from(lbrace.clone());
        let rbrace_element = SyntaxElement::from(rbrace.clone());

        let Some(content) = lbrace_element.get_next_non_comment_sibling() else {
            return false;
        };
        if Some(&content) != rbrace_element.get_prev_non_comment_sibling().as_ref() {
            return false;
        }
        if content.text().contains('\n') {
            return false;
        }
        if !(are_on_adjacent_lines(self.document, &lbrace_element, &content)
            && are_on_adjacent_lines(self.document, &content, &rbrace_element))
        {
            return false;
        }

        let Some(leading_space) = lbrace.next_sibling_or_token().filter(is_whitespace) else {
            return false;
        };
        let Some(trailing_space) = rbrace.prev_sibling_or_token().filter(is_whitespace) else {
            return false;
        };

        let left_element = block_element
            .prev_sibling_or_token()
            .filter(is_whitespace)
            .unwrap_or_else(|| lbrace_element.clone());
        let range1 = TextRange::new(text_offset(&left_element), leading_space.text_range().end());
        let range2 = TextRange::new(text_offset(&trailing_space), rbrace.text_range().end());
        let group = FoldingGroup::new_group("one-liner");
        self.descriptors
            .push(RsFoldingRegion::new(lbrace_element, range1).with_group(group.clone()));
        self.descriptors
            .push(RsFoldingRegion::new(rbrace_element, range2).with_group(group));
        true
    }

    fn fold_repeating_items(
        &mut self,
        items: RepeatingItems,
        start_node: &SyntaxNode,
        start_keyword: &SyntaxToken,
        end_keyword: &SyntaxToken,
    ) {
        let start_element = SyntaxElement::from(start_node.clone());
        let ranges = match items {
            RepeatingItems::Use => &self.uses_ranges,
            RepeatingItems::ModDecl => &self.mods_ranges,
            RepeatingItems::ExternCrate => &self.crates_ranges,
        };
        if Self::is_in_ranges_already(ranges, Some(&start_element)) {
            return;
        }

        let item_kind = items.node_kind().raw();
        let Some(last_node) = iter::successors(
            start_node.next_sibling_or_token(),
            SyntaxElement::next_sibling_or_token,
        )
        .filter(|it| !is_whitespace(it) && !RS_COMMENTS.contains(it.kind()))
        .take_while(|it| it.kind() == item_kind)
        .last()
        .and_then(SyntaxElement::into_node) else {
            return;
        };

        let trailing_semicolon = support::token(&last_node, SyntaxKind::SEMICOLON.raw());

        let fold_start_offset = TextSize::new(fold_region_start(&end_keyword.clone().into()));
        let fold_end_offset = trailing_semicolon.map_or_else(
            || last_node.text_range().end(),
            |it| it.text_range().start(),
        );

        // This condition may be false when only the leading keyword is present, but the node is malformed.
        // We don't collapse such nodes (even though they may have attributes).
        if fold_start_offset < fold_end_offset {
            let node_start = start_node.text_range().start();
            let total_range = TextRange::new(node_start, last_node.text_range().end());
            match items {
                RepeatingItems::Use => self.uses_ranges.push(total_range),
                RepeatingItems::ModDecl => self.mods_ranges.push(total_range),
                RepeatingItems::ExternCrate => self.crates_ranges.push(total_range),
            }

            let group = FoldingGroup::new_group(items.group_name());
            let primary_fold_range = TextRange::new(fold_start_offset, fold_end_offset);
            self.descriptors.push(
                RsFoldingRegion::new(start_element.clone(), primary_fold_range)
                    .with_group(group.clone()),
            );

            let keyword_start = start_keyword.text_range().start();
            if node_start < keyword_start {
                // Hide leading attributes and doc comments
                let attr_range = TextRange::new(node_start, keyword_start);
                self.descriptors.push(
                    RsFoldingRegion::new(start_element, attr_range)
                        .with_group(group)
                        .with_placeholder_text(""),
                );
            }
        }
    }

    fn is_in_ranges_already(ranges: &[TextRange], element: Option<&SyntaxElement>) -> bool {
        let Some(element) = element else {
            return false;
        };
        let offset = text_offset(element);
        ranges.iter().any(|range| range.contains(offset))
    }
}

fn is_whitespace(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw()
}

/// The offset IntelliJ reports as the text offset of an element: the name identifier of named
/// items, the start of the element otherwise.
fn text_offset(element: &SyntaxElement) -> TextSize {
    let start = element.text_range().start();
    let SyntaxElement::Node(node) = element else {
        return start;
    };
    let Some(kind) = SyntaxKind::from_raw(node.kind()) else {
        return start;
    };
    let name_identifier = match kind {
        SyntaxKind::FUNCTION
        | SyntaxKind::CONSTANT
        | SyntaxKind::TYPE_ALIAS
        | SyntaxKind::STRUCT_ITEM
        | SyntaxKind::ENUM_ITEM
        | SyntaxKind::TRAIT_ITEM
        | SyntaxKind::TRAIT_ALIAS
        | SyntaxKind::MOD_ITEM
        | SyntaxKind::MOD_DECL_ITEM
        | SyntaxKind::EXTERN_CRATE_ITEM
        | SyntaxKind::NAMED_FIELD_DECL
        | SyntaxKind::ENUM_VARIANT
        | SyntaxKind::TYPE_PARAMETER
        | SyntaxKind::CONST_PARAMETER
        | SyntaxKind::PAT_BINDING => support::token(node, SyntaxKind::IDENTIFIER.raw()),
        SyntaxKind::MACRO => node
            .children_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .filter(|token| token.kind() == SyntaxKind::IDENTIFIER.raw())
            .nth(1),
        SyntaxKind::IMPL_ITEM => {
            return RsImplItem::cast(node.clone())
                .and_then(|item| item.type_reference())
                .map(|type_reference| type_reference.syntax().text_range().start())
                .or_else(|| {
                    RsImplItem::cast(node.clone())
                        .and_then(|item| item.impl_())
                        .map(|impl_| impl_.text_range().start())
                })
                .unwrap_or(start);
        }
        _ => None,
    };
    name_identifier.map_or(start, |it| it.text_range().start())
}

fn line_number(document: &mut Document, offset: TextSize) -> Option<u32> {
    document.line_number(offset)
}

fn are_on_adjacent_lines(
    document: &mut Document,
    first: &SyntaxElement,
    second: &SyntaxElement,
) -> bool {
    match (
        line_number(document, first.text_range().end()),
        line_number(document, second.text_range().start()),
    ) {
        (Some(first_line), Some(second_line)) => first_line + 1 == second_line,
        _ => false,
    }
}

fn is_single_line(block: &RsBlock, document: &mut Document, max_length: u32) -> bool {
    let (Some(lbrace), Some(rbrace)) = (block.lbrace(), block.rbrace()) else {
        return false;
    };
    // remove all leading and trailing spaces before counting lines
    let Some(start_contents) = iter::successors(
        lbrace.next_sibling_or_token(),
        SyntaxElement::next_sibling_or_token,
    )
    .find(|it| !is_whitespace(it)) else {
        return false;
    };
    if start_contents.kind() == SyntaxKind::RBRACE.raw() {
        return false;
    }
    let Some(end_contents) = iter::successors(
        rbrace.prev_sibling_or_token(),
        SyntaxElement::prev_sibling_or_token,
    )
    .find(|it| !is_whitespace(it)) else {
        return false;
    };
    let start = text_offset(&start_contents);
    let end = end_contents.text_range().end();
    if i64::from(u32::from(end)) - i64::from(u32::from(start)) > i64::from(max_length) {
        return false;
    }

    match (line_number(document, start), line_number(document, end)) {
        (Some(start_line), Some(end_line)) => start_line == end_line,
        _ => false,
    }
}

fn get_offset_in_line(element: &SyntaxElement, document: &mut Document) -> u32 {
    let Some(block_line) = line_number(document, element.text_range().start()) else {
        return 0;
    };
    let first_left_leaf = match element {
        SyntaxElement::Node(node) => node.first_token().and_then(|it| it.prev_token()),
        SyntaxElement::Token(token) => token.prev_token(),
    };
    iter::successors(first_left_leaf, SyntaxToken::prev_token)
        .take_while(|leaf| line_number(document, leaf.text_range().end()) == Some(block_line))
        .map(|leaf| {
            let text = leaf.text();
            let after_last_newline = text.rfind('\n').map_or(text, |index| &text[index + 1..]);
            after_last_newline.encode_utf16().count() as u32
        })
        .sum()
}

fn fold_region_start(element: &SyntaxElement) -> u32 {
    let end = u32::from(element.text_range().end());
    match element.next_token() {
        Some(leaf) if leaf.text().starts_with(' ') => end + 1,
        _ => end,
    }
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_syntax::parser::parse_file;

    use super::*;

    fn regions(text: &str) -> Vec<(String, Option<String>)> {
        let root = parse_file(text, FileId(0)).tree();
        let mut document = Document::new(FileId(0), text);
        RsFoldingBuilder::build_language_fold_regions(
            &root,
            &mut document,
            false,
            &CommonCodeStyleSettings::default(),
        )
        .into_iter()
        .map(|region| {
            let range = usize::from(region.range.start())..usize::from(region.range.end());
            (text[range].to_owned(), region.placeholder_text)
        })
        .collect()
    }

    #[test]
    fn folds_repeating_uses() {
        let regions = regions("use a;\nuse b;\n\nfn main() {}\n");
        assert_eq!(regions[0].0, "a;\nuse b");
    }

    #[test]
    fn single_use_is_not_folded() {
        assert!(regions("use a;\n").is_empty());
    }

    #[test]
    fn folds_one_liner_function_whitespace() {
        let regions = regions("fn f() {\n    1\n}\n");
        assert!(regions.iter().any(|it| it.0 == " {\n    "), "{regions:?}");
        assert!(regions.iter().any(|it| it.0 == "\n}"), "{regions:?}");
    }

    #[test]
    fn folds_value_parameters_only_when_present() {
        assert!(regions("fn f() {}").iter().all(|it| it.0 != "(...)"));
        assert!(
            regions("fn f(a: u32) {}")
                .iter()
                .any(|it| it.0 == "(a: u32)")
        );
    }

    #[test]
    fn hides_attributes_of_folded_items() {
        let regions = regions("#[cfg(a)]\nmod a;\nmod b;\n");
        assert!(regions.iter().any(|it| it.1.as_deref() == Some("")));
    }
}
