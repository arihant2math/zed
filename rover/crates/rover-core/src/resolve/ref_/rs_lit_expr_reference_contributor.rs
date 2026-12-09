//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsLitExprReferenceContributor.kt

use std::sync::{Arc, LazyLock};

use regex::Regex;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_cargo::project::workspace::PackageOrigin;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::escapes::{LiteralTextEscaper, parse_rust_string_characters};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsFunction, RsLitExpr, RsMetaItem, RsMetaItemArgs, RsMethodCall, RsModDeclItem,
    RsPathExpr, RsTraitItem, RsValueArgumentList, RsValueParameter,
};
use rover_syntax::literal::{RsLitExprExt as _, RsLiteralKind, RsLiteralKindKind};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_RAW_LITERALS;
use smol_str::SmolStr;

use crate::injected::rs_string_literal_escaper::escaper_for_literal;
use crate::lang_core::rs_psi_pattern::RsPsiPattern;
use crate::psi::element::{AnyRsElement, PsiElement, PsiNode, RsElement};
use crate::psi::ext::{
    AnyRsMod, RsAbstractableExt, RsAbstractableOwner, RsElementExt, RsFunctionExt, RsMetaItemExt,
    RsMetaItemRsMetaItemPsiOrStubExt, RsMod, RsNamedElement, RsReferenceElement,
};
use crate::psi::rs_file::is_rust_file;
use crate::resolve::{ImplLookup, KnownItems};
use crate::types::bound_element::BoundElement;
use crate::types::extensions::{ExtensionsRsElementExt, ExtensionsRsTypeReferenceExt};
use crate::types::ty::ty::TyKind;

/// Contributes references to string literals: file references of paths (in `include!`-like
/// macros, `#[path]` attributes and arguments of `AsRef<Path>` parameters) and web
/// references of URLs.
#[derive(Debug, Clone, Copy)]
pub struct RsLitExprReferenceContributor;

impl RsLitExprReferenceContributor {
    /// The references of `element` from all reference providers: file references of path
    /// literals, GitHub issue references, and, with a lower priority (so that other references
    /// can override them), general URL references.
    pub fn get_references(db: &RoverDb, element: &PsiNode<RsLitExpr>) -> Vec<RsLitExprReference> {
        let mut references = Vec::new();
        if is_file_reference_literal(db, element) {
            references.extend(
                RsFileReferenceProvider::get_references_by_element(db, element)
                    .into_iter()
                    .map(RsLitExprReference::File),
            );
        }
        references.extend(
            RsLiteralGitHubIssueProvider
                .get_references_by_element(db, element)
                .into_iter()
                .map(RsLitExprReference::Web),
        );

        let lower_priority: Vec<_> = RsLiteralGeneralUrlProvider
            .get_references_by_element(db, element)
            .into_iter()
            .map(RsLitExprReference::Web)
            .collect();
        let overridden = lower_priority.iter().any(|lower| {
            references.iter().any(|higher| {
                higher
                    .range_in_element()
                    .contains_range(lower.range_in_element())
            })
        });
        if !overridden {
            references.extend(lower_priority);
        }
        references
    }
}

/// A reference contributed to a string literal by [`RsLitExprReferenceContributor`].
#[derive(Debug, Clone)]
pub enum RsLitExprReference {
    File(FileReference),
    Web(WebReference),
}

impl RsLitExprReference {
    fn range_in_element(&self) -> TextRange {
        match self {
            RsLitExprReference::File(reference) => reference.range_in_element,
            RsLitExprReference::Web(reference) => reference.range_in_element,
        }
    }
}

/// A reference of a part of a string literal to a URL, IntelliJ's `WebReference`. It doesn't
/// point to any element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WebReference {
    pub element: PsiNode<RsLitExpr>,
    pub range_in_element: TextRange,
    pub url: String,
}

impl WebReference {
    pub fn new(
        element: PsiNode<RsLitExpr>,
        range_in_element: TextRange,
        url: String,
    ) -> WebReference {
        WebReference {
            element,
            range_in_element,
            url,
        }
    }
}

/// A reference of a segment of a file path in a string literal to a file or a directory,
/// IntelliJ's `FileReference`.
#[derive(Debug, Clone)]
pub struct FileReference {
    set: Arc<RsLiteralFileReferenceSet>,
    /// The position of the segment in the path.
    pub index: usize,
    pub range_in_element: TextRange,
    pub text: SmolStr,
}

impl FileReference {
    pub fn element(&self) -> &PsiNode<RsLitExpr> {
        &self.set.element
    }

    pub fn file_reference_set(&self) -> &Arc<RsLiteralFileReferenceSet> {
        &self.set
    }

    /// The files and directories the segment resolves to, relative to the resolve results of
    /// the previous segment or to the default contexts of the set for the first segment.
    pub fn multi_resolve(&self, db: &RoverDb) -> Vec<VfsPath> {
        let contexts = self.contexts(db);
        self.resolve_in_contexts(db, &contexts)
    }

    pub fn resolve(&self, db: &RoverDb) -> Option<VfsPath> {
        let mut resolved = self.multi_resolve(db);
        if resolved.len() == 1 {
            resolved.pop()
        } else {
            None
        }
    }

    /// The completion variants of the segment: the children of its contexts accepted by
    /// [`RsLiteralFileReferenceSet::reference_completion_filter`].
    pub fn variants(&self, db: &RoverDb) -> Vec<VfsPath> {
        if self.text == "/" {
            return Vec::new();
        }
        let mut variants: Vec<VfsPath> = Vec::new();
        for context in self.contexts(db) {
            for child in children(db, &context) {
                if self.set.reference_completion_filter(db, &child)
                    && !variants.iter().any(|it| it.name() == child.name())
                {
                    variants.push(child);
                }
            }
        }
        variants
    }

    /// The items the segment is resolved relative to: the results of the previous segment, or
    /// the default contexts of the set for the first one.
    fn contexts(&self, db: &RoverDb) -> Vec<VfsPath> {
        let mut contexts = self.set.default_contexts(db);
        if self.index > 0 {
            for reference in self.set.all_references(db).iter().take(self.index) {
                contexts = reference.resolve_in_contexts(db, &contexts);
            }
        }
        contexts
    }

    fn resolve_in_contexts(&self, db: &RoverDb, contexts: &[VfsPath]) -> Vec<VfsPath> {
        if self.text.is_empty() && self.index == 0 {
            return self.set.containing_file_path(db).into_iter().collect();
        }
        let mut result = Vec::new();
        for context in contexts {
            self.resolve_in_context(
                db,
                &self.text,
                context,
                &mut result,
                self.set.is_case_sensitive,
            );
        }
        let mut unique = Vec::with_capacity(result.len());
        for item in result {
            if !unique.contains(&item) {
                unique.push(item);
            }
        }
        unique
    }

    fn resolve_in_context(
        &self,
        db: &RoverDb,
        text: &str,
        context: &VfsPath,
        result: &mut Vec<VfsPath>,
        case_sensitive: bool,
    ) {
        if text == "." || text == "/" {
            result.push(context.clone());
        } else if text == ".." {
            result.extend(context.parent());
        } else if let Some(separator_index) = text.find('/') {
            let mut resolved_contexts = Vec::new();
            if separator_index == 0 && item_name(context) == "/" {
                resolved_contexts.push(context.clone());
            } else {
                self.resolve_in_context(
                    db,
                    &text[..separator_index],
                    context,
                    &mut resolved_contexts,
                    case_sensitive,
                );
            }
            let rest_of_text = &text[separator_index + 1..];
            for item in &resolved_contexts {
                self.resolve_in_context(db, rest_of_text, item, result, case_sensitive);
            }
        } else {
            let decoded = decode(text);
            let names_match = |name: &str| {
                if case_sensitive {
                    decoded == name
                } else {
                    decoded.to_lowercase() == name.to_lowercase()
                }
            };
            if context.parent().is_none() && names_match(item_name(context)) {
                result.push(context.clone());
                return;
            }
            let vfs = db.vfs();
            let Some(directory) = vfs.find_file(context) else {
                return;
            };
            if case_sensitive {
                result.extend(directory.find_child(decoded).map(|child| child.path()));
            } else {
                result.extend(
                    directory
                        .children()
                        .into_iter()
                        .filter(|child| names_match(&child.name()))
                        .map(|child| child.path()),
                );
            }
        }
    }
}

/// The name of a file system item, `/` for the root.
fn item_name(item: &VfsPath) -> &str {
    match item.name() {
        "" => item.as_str(),
        name => name,
    }
}

/// Strips the HTTP GET parameters of a path segment.
fn decode(text: &str) -> &str {
    text.rfind('?').map_or(text, |index| &text[..index])
}

fn children(db: &RoverDb, directory: &VfsPath) -> Vec<VfsPath> {
    db.vfs()
        .find_file(directory)
        .map(|directory| {
            directory
                .children()
                .into_iter()
                .map(|child| child.path())
                .collect()
        })
        .unwrap_or_default()
}

fn is_directory(db: &RoverDb, path: &VfsPath) -> bool {
    db.vfs()
        .find_file(path)
        .is_some_and(|file| file.is_directory())
}

/// The file references of the segments of a path in a string literal, IntelliJ's
/// `FileReferenceSet`.
#[derive(Debug, Clone)]
pub struct RsLiteralFileReferenceSet {
    path_string_non_trimmed: String,
    path_string: String,
    element: PsiNode<RsLitExpr>,
    start_offset: TextSize,
    is_case_sensitive: bool,
}

impl RsLiteralFileReferenceSet {
    pub fn new(
        path_string: String,
        element: PsiNode<RsLitExpr>,
        start_offset: TextSize,
        is_case_sensitive: bool,
    ) -> Arc<RsLiteralFileReferenceSet> {
        Arc::new(RsLiteralFileReferenceSet {
            path_string: path_string.trim_matches(|c| c <= ' ').to_owned(),
            path_string_non_trimmed: path_string,
            element,
            start_offset,
            is_case_sensitive,
        })
    }

    pub fn path_string(&self) -> &str {
        &self.path_string
    }

    pub fn element(&self) -> &PsiNode<RsLitExpr> {
        &self.element
    }

    pub fn start_offset(&self) -> TextSize {
        self.start_offset
    }

    pub fn is_case_sensitive(&self) -> bool {
        self.is_case_sensitive
    }

    pub fn all_references(self: &Arc<Self>, db: &RoverDb) -> Vec<FileReference> {
        let start_in_element = usize::from(self.start_offset);
        let path = self.path_string_non_trimmed.as_str();
        let element_text = self.element.text(db);
        let value_range = string_value_range(db, &self.element);

        let mut escaper: Option<Box<dyn LiteralTextEscaper>> = None;
        let mut ws_head = 0;
        let decoded: String;
        let value_range = match value_range {
            Some(value_range)
                if !element_text
                    .get(start_in_element..)
                    .is_some_and(|text| text.starts_with(path)) =>
            {
                let mut text_escaper = escaper_for_literal(db, &self.element);
                let mut sb = String::new();
                text_escaper.decode(&element_text, value_range, &mut sb);
                decoded = sb;
                escaper = Some(text_escaper);
                ws_head += start_in_element.saturating_sub(value_range.start().raw() as usize);
                value_range
            }
            _ => {
                decoded = path.to_owned();
                TextRange::at(self.start_offset, TextSize::of(path))
            }
        };

        let host_offset = |offset: usize| match &escaper {
            None => Some(offset + value_range.start().raw() as usize),
            Some(escaper) => escaper.get_offset_in_host(offset, value_range),
        };
        let reference = |range: Option<TextRange>, index: usize, text: &str| {
            let Some(range) = range else {
                tracing::error!("invalid file reference range in {:?}", self.element);
                return None;
            };
            Some(FileReference {
                set: self.clone(),
                index,
                range_in_element: range,
                text: SmolStr::new(text),
            })
        };

        let mut references = Vec::new();
        let ws_tail = decoded
            .chars()
            .rev()
            .take_while(|&c| is_java_whitespace(c))
            .map(char::len_utf8)
            .sum::<usize>();
        ws_head += decoded[ws_head.min(decoded.len())..]
            .chars()
            .take_while(|&c| is_java_whitespace(c))
            .map(char::len_utf8)
            .sum::<usize>();

        let find_separator = |from: usize| {
            decoded
                .get(from..)
                .and_then(|rest| rest.find('/'))
                .map(|offset| offset + from)
        };

        let mut index = 0;
        let first_separator = find_separator(ws_head);
        let separator_len = usize::from(first_separator.is_some());
        if let Some(separator) = first_separator
            && decoded.len() == ws_head + separator_len + ws_tail
        {
            let end = host_offset(separator + separator_len.saturating_sub(1)).map(|end| end + 1);
            let range = end.and_then(|end| text_range(start_in_element, end));
            references.extend(reference(
                range,
                index,
                &decoded[separator..separator + separator_len],
            ));
            index += 1;
        }

        let mut current = Some(if first_separator == Some(ws_head) {
            ws_head + separator_len
        } else {
            ws_head
        });
        let mut separator_len = 0;
        while let Some(current_separator) = current {
            let start = current_separator + separator_len;
            let next_separator = find_separator(start);
            let end_trimmed =
                next_separator.unwrap_or_else(|| start.max(decoded.len().saturating_sub(ws_tail)));
            let ref_text = if index == 0 && next_separator.is_none() && !decoded.contains(path) {
                path
            } else {
                decoded.get(start..end_trimmed).unwrap_or_default()
            };
            let range = host_offset(start)
                .zip(host_offset(end_trimmed))
                .and_then(|(start, end)| text_range(start, end));
            references.extend(reference(range, index, ref_text));
            index += 1;
            current = next_separator;
            separator_len = usize::from(next_separator.is_some());
        }
        references
    }

    /// The directories the path is relative to: the directory owned by the module of a
    /// `#[path]` attribute, the directory of the file of an `include!`-like macro call, and
    /// the workspace root otherwise.
    pub fn default_contexts(&self, db: &RoverDb) -> Vec<VfsPath> {
        let parent = self.element.parent(db);
        let directories = if let Some(meta_item) = parent
            .as_ref()
            .and_then(|parent| parent.cast::<RsMetaItem>())
        {
            let item = meta_item
                .ancestor_strict::<PsiNode<RsModDeclItem>>(db)
                .map(|item| item.psi())
                .or_else(|| {
                    meta_item
                        .ancestor_strict::<AnyRsMod>(db)
                        .map(|module| module.psi())
                });
            item.and_then(|item| item.containing_mod(db))
                .and_then(|module| module.get_owned_directory(db, false))
                .into_iter()
                .collect()
        } else if parent.is_some_and(|parent| parent.kind() == SyntaxKind::INCLUDE_MACRO_ARGUMENT) {
            self.containing_file_path(db)
                .and_then(|path| path.parent())
                .into_iter()
                .collect()
        } else {
            self.element
                .containing_cargo_package(db)
                .and_then(|package| package.workspace().workspace_root())
                .into_iter()
                .collect::<Vec<_>>()
        };
        directories
            .into_iter()
            .filter(|directory| is_directory(db, directory))
            .collect()
    }

    /// Whether `item` is a completion variant: only directories and Rust files in `#[path]`
    /// attributes, any item otherwise.
    pub fn reference_completion_filter(&self, db: &RoverDb, item: &VfsPath) -> bool {
        match self.element.parent(db) {
            Some(parent) if parent.kind() == SyntaxKind::META_ITEM => {
                is_directory(db, item) || is_rust_file(item)
            }
            _ => true,
        }
    }

    /// The path of the original file containing the literal.
    fn containing_file_path(&self, db: &RoverDb) -> Option<VfsPath> {
        let file = self.element.containing_file(db)?.original_file(db);
        file.as_file()?.path(db)
    }
}

/// The range of the value of a string literal in the literal.
fn string_value_range(db: &RoverDb, element: &PsiNode<RsLitExpr>) -> Option<TextRange> {
    let kind = element.syntax_node(db).kind()?;
    match kind.kind {
        RsLiteralKindKind::String { .. } => kind.offsets()?.value,
        _ => None,
    }
}

fn text_range(start: usize, end: usize) -> Option<TextRange> {
    TextRange::try_new(
        TextSize::try_from(start).ok()?,
        TextSize::try_from(end).ok()?,
    )
}

/// Java's `Character.isWhitespace`.
fn is_java_whitespace(c: char) -> bool {
    (c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}'))
        || ('\u{1c}'..='\u{1f}').contains(&c)
}

struct RsFileReferenceProvider;

impl RsFileReferenceProvider {
    fn get_references_by_element(db: &RoverDb, element: &PsiNode<RsLitExpr>) -> Vec<FileReference> {
        let Some(string_literal) = element.syntax_node(db).kind() else {
            return Vec::new();
        };
        let RsLiteralKindKind::String { is_byte, is_c_str } = string_literal.kind else {
            return Vec::new();
        };
        if is_byte || is_c_str {
            return Vec::new();
        }
        let Some(start_offset) = string_literal
            .offsets()
            .and_then(|offsets| offsets.value)
            .map(TextRange::start)
        else {
            return Vec::new();
        };
        let Some(path) = element
            .containing_file(db)
            .and_then(|file| file.original_file(db).as_file()?.path(db))
        else {
            return Vec::new();
        };
        let value = string_literal.text_value().unwrap_or_default();
        RsLiteralFileReferenceSet::new(
            value,
            element.clone(),
            start_offset,
            is_case_sensitive(&path),
        )
        .all_references(db)
    }
}

/// Whether the file system of `path` distinguishes file names by case.
fn is_case_sensitive(path: &VfsPath) -> bool {
    !path.is_local() || !cfg!(any(windows, target_os = "macos"))
}

/// `include!`-like macro literals, `#[path]` attribute literals and path value literals.
fn is_file_reference_literal(db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> bool {
    let element = SyntaxElement::Node(expr.syntax(db));
    RsPsiPattern::include_macro_literal().accepts(&element)
        || RsPsiPattern::path_attr_literal().accepts(&element)
        || is_path_value_literal(db, expr)
}

/// A string literal passed as a path: `Path::new("...")`, `PathBuf::from("...")` or an
/// argument of an `AsRef<Path>` parameter.
fn is_path_value_literal(db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> bool {
    expr.syntax_node(db)
        .kind()
        .is_some_and(|kind| matches!(kind.kind, RsLiteralKindKind::String { .. }))
        && is_path_lit_expr(db, expr)
}

fn is_path_lit_expr(db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> bool {
    let Some((function, arguments)) = get_function_and_arguments(db, expr) else {
        return false;
    };
    let owner = match function.owner(db) {
        RsAbstractableOwner::Impl { impl_, is_inherent } => Some((impl_, is_inherent)),
        _ => None,
    };
    let owner_type = owner
        .as_ref()
        .and_then(|(impl_, _)| impl_.type_reference(db))
        .and_then(|type_reference| match type_reference.norm_type(db).kind() {
            TyKind::Adt(adt) => Some(adt.item.clone()),
            _ => None,
        });
    let (implementation_lookup, known_items) = function.impl_lookup_and_known_items(db);
    let is_call_expr = arguments
        .parent(db)
        .is_some_and(|parent| parent.kind() == SyntaxKind::CALL_EXPR);
    let name = function.name(db);

    // Path::new(<literal>)
    if name.as_deref() == Some("new")
        && owner.as_ref().is_some_and(|(_, is_inherent)| *is_inherent)
        && owner_type == known_items.path(db)
    {
        return true;
    }
    // PathBuf::from(<literal>)
    if name.as_deref() == Some("from") && owner_type == known_items.path_buf(db) {
        let implemented_trait = owner
            .as_ref()
            .and_then(|(impl_, _)| impl_.trait_ref(db))
            .and_then(|trait_ref| trait_ref.path(db))
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.resolve(db))
            .map(|element| element.node_key());
        if implemented_trait == known_items.from(db).map(|from| from.node_key()) {
            return true;
        }
    }
    // fn foo<P: AsRef<Path>>(p: P) -> foo(<literal>)
    // or fn foo(p: impl AsRef<Path>) -> foo(<literal>)
    let expr_syntax = expr.syntax(db);
    let mut argument_index = arguments
        .syntax_node(db)
        .expr_list()
        .position(|argument| *argument.syntax() == expr_syntax)
        .map_or(-1, |index| index as isize);

    // UFCS of a method
    if function.has_self_parameters(db) && is_call_expr {
        argument_index -= 1;
    }

    let Ok(argument_index) = usize::try_from(argument_index) else {
        return false;
    };
    let Some(parameter) = function
        .value_parameters(db)
        .into_iter()
        .nth(argument_index)
    else {
        return false;
    };
    is_as_ref_path_generic(db, &implementation_lookup, &known_items, &parameter)
        || is_impl_as_ref_path(db, &known_items, &parameter)
}

/// `fn foo<P: AsRef<Path>>(p: P)`
fn is_as_ref_path_generic(
    db: &RoverDb,
    lookup: &ImplLookup,
    known_items: &KnownItems,
    parameter: &PsiNode<RsValueParameter>,
) -> bool {
    let Some(ty) = parameter
        .type_reference(db)
        .map(|type_reference| type_reference.raw_type(db))
    else {
        return false;
    };
    if !matches!(ty.kind(), TyKind::TypeParameter(_)) {
        return false;
    }
    lookup
        .get_env_bound_transitively_for(&ty)
        .iter()
        .any(|bound| is_as_ref_path(db, known_items, bound))
}

/// `fn foo(p: impl AsRef<Path>)`
fn is_impl_as_ref_path(
    db: &RoverDb,
    known_items: &KnownItems,
    parameter: &PsiNode<RsValueParameter>,
) -> bool {
    let Some(ty) = parameter
        .type_reference(db)
        .map(|type_reference| type_reference.raw_type(db))
    else {
        return false;
    };
    let TyKind::Anon(anon) = ty.kind() else {
        return false;
    };
    anon.traits
        .iter()
        .any(|trait_| is_as_ref_path(db, known_items, trait_))
}

fn is_as_ref_path(
    db: &RoverDb,
    known_items: &KnownItems,
    trait_: &BoundElement<PsiNode<RsTraitItem>>,
) -> bool {
    let first_type_argument_item =
        trait_
            .positional_type_arguments(db)
            .first()
            .and_then(|ty| match ty.kind() {
                TyKind::Adt(adt) => Some(adt.item.clone()),
                _ => None,
            });
    known_items.as_ref(db).as_ref() == Some(&trait_.element)
        && first_type_argument_item == known_items.path(db)
}

fn get_function_and_arguments(
    db: &RoverDb,
    expr: &PsiNode<RsLitExpr>,
) -> Option<(PsiNode<RsFunction>, PsiNode<RsValueArgumentList>)> {
    let grand_parent = expr.context(db)?.context(db)?;
    let (resolved, arguments) = match grand_parent.kind() {
        SyntaxKind::CALL_EXPR => {
            let call = grand_parent.cast::<RsCallExpr>()?;
            let path = call.expr(db)?.cast::<RsPathExpr>()?.path(db)?;
            let resolved = path.reference(db)?.resolve(db)?;
            (resolved, call.syntax_node(db).value_argument_list()?)
        }
        SyntaxKind::METHOD_CALL => {
            let call = grand_parent.cast::<RsMethodCall>()?;
            let resolved = call.reference(db)?.resolve(db)?;
            (resolved, call.syntax_node(db).value_argument_list()?)
        }
        _ => return None,
    };
    let function = resolved.cast::<PsiNode<RsFunction>>()?;
    Some((function, PsiNode::new(arguments)))
}

trait RsLiteralWebReferenceProviderBase {
    /// Web references do not point to any real element.
    fn accepts_target(&self, _target: &AnyRsElement) -> bool {
        false
    }

    fn get_references_by_element(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsLitExpr>,
    ) -> Vec<WebReference> {
        match element.syntax_node(db).kind() {
            Some(literal) if matches!(literal.kind, RsLiteralKindKind::String { .. }) => {
                self.get_references_by_string_literal(db, element, &literal)
            }
            _ => Vec::new(),
        }
    }

    fn get_references_by_string_literal(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsLitExpr>,
        literal: &RsLiteralKind,
    ) -> Vec<WebReference>;
}

/// References of the whitespace separated words of a string literal that are URLs.
struct RsLiteralGeneralUrlProvider;

/// Java's `\s`, which matches only ASCII whitespace.
static SPACE_SPLITTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[ \t\n\x0B\x0C\r]").expect("invariant: valid regex"));

impl RsLiteralWebReferenceProviderBase for RsLiteralGeneralUrlProvider {
    fn get_references_by_string_literal(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsLitExpr>,
        literal: &RsLiteralKind,
    ) -> Vec<WebReference> {
        // Url should contain `:` symbol.
        if !expr.text(db).contains(':') {
            return Vec::new();
        }

        let Some(value_range) = literal.offsets().and_then(|offsets| offsets.value) else {
            return Vec::new();
        };
        let Some(raw_value) = literal.raw_value() else {
            return Vec::new();
        };
        let (content, indices) = if RS_RAW_LITERALS.contains(literal.element_type.raw()) {
            let indices = (0..=raw_value.len()).collect();
            (raw_value.to_owned(), indices)
        } else {
            let (content, indices, _) = parse_rust_string_characters(raw_value);
            (content, indices)
        };
        let offset_in_element = |index: usize| {
            let offset = *indices.get(index)? + value_range.start().raw() as usize;
            TextSize::try_from(offset).ok()
        };

        let mut references = Vec::new();
        let mut index = 0;
        for word in SPACE_SPLITTER.split(&content) {
            if !word.is_empty()
                && is_web_reference_url(word)
                && let Some(start) = offset_in_element(index)
                && let Some(end) = offset_in_element(index + word.len())
            {
                references.push(WebReference::new(
                    expr.clone(),
                    TextRange::new(start, end),
                    word.to_owned(),
                ));
            }
            index += word.len() + 1;
        }
        references
    }
}

/// References of `issue` values of `#[unstable]` and `#[rustc_const_unstable]` attributes of
/// the standard library to their rust-lang/rust GitHub issues.
struct RsLiteralGitHubIssueProvider;

impl RsLiteralGitHubIssueProvider {
    const RUST_ISSUE_ATTR_NAMES: &[&str] = &["unstable", "rustc_const_unstable"];
}

impl RsLiteralWebReferenceProviderBase for RsLiteralGitHubIssueProvider {
    fn get_references_by_string_literal(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsLitExpr>,
        literal: &RsLiteralKind,
    ) -> Vec<WebReference> {
        if expr.containing_crate(db).origin() != PackageOrigin::Stdlib {
            return Vec::new();
        }

        let Some(expr_meta_item) = expr
            .parent(db)
            .and_then(|parent| parent.cast::<RsMetaItem>())
        else {
            return Vec::new();
        };
        if expr_meta_item.name(db).as_deref() != Some("issue") {
            return Vec::new();
        }

        let Some(issue_number) = literal
            .text_value()
            .and_then(|value| value.parse::<i64>().ok())
        else {
            return Vec::new();
        };
        let Some(meta_item) = expr_meta_item
            .parent(db)
            .and_then(|parent| parent.cast::<RsMetaItemArgs>())
            .and_then(|args| args.parent(db))
            .and_then(|parent| parent.cast::<RsMetaItem>())
        else {
            return Vec::new();
        };
        let Some(value_range) = literal.offsets().and_then(|offsets| offsets.value) else {
            return Vec::new();
        };

        if meta_item.is_root_meta_item(db, None)
            && meta_item
                .name(db)
                .is_some_and(|name| Self::RUST_ISSUE_ATTR_NAMES.contains(&name.as_str()))
        {
            vec![WebReference::new(
                expr.clone(),
                value_range,
                format!("https://github.com/rust-lang/rust/issues/{issue_number}"),
            )]
        } else {
            Vec::new()
        }
    }
}

/// IntelliJ's `GlobalPathReferenceProvider.isWebReferenceUrl`.
fn is_web_reference_url(url: &str) -> bool {
    ["http://", "https://", "about:", "jetbrains://", "mailto:"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psi::element::test_utils::*;

    fn literal(db: &RoverDb, text: &str) -> PsiNode<RsLitExpr> {
        let file_id = add_file(db, "/src/main.rs", &format!("fn main() {{ {text}; }}\n"));
        first_ast::<RsLitExpr>(db, file_id)
    }

    fn file_references(db: &RoverDb, text: &str) -> Vec<(String, std::ops::Range<usize>, usize)> {
        let lit = literal(db, text);
        let kind = lit.syntax_node(db).kind().unwrap();
        let start = kind.offsets().unwrap().value.unwrap().start();
        let set =
            RsLiteralFileReferenceSet::new(kind.text_value().unwrap(), lit.clone(), start, true);
        set.all_references(db)
            .into_iter()
            .map(|it| {
                let range = it.range_in_element;
                (
                    it.text.to_string(),
                    usize::from(range.start())..usize::from(range.end()),
                    it.index,
                )
            })
            .collect()
    }

    #[test]
    fn splits_path_into_segments() {
        let db = db_with_stubs();
        assert_eq!(
            file_references(&db, r#""foo/bar.rs""#),
            [("foo".into(), 1..4, 0), ("bar.rs".into(), 5..11, 1)]
        );
    }

    #[test]
    fn leading_and_trailing_separators() {
        let db = db_with_stubs();
        assert_eq!(
            file_references(&db, r#""/a/""#),
            [("a".into(), 2..3, 0), ("".into(), 4..4, 1)]
        );
        assert_eq!(
            file_references(&db, r#""/""#),
            [("/".into(), 1..2, 0), ("".into(), 2..2, 1)]
        );
        assert_eq!(file_references(&db, r#""""#), [("".into(), 1..1, 0)]);
    }

    #[test]
    fn escaped_literal_maps_offsets_back() {
        let db = db_with_stubs();
        assert_eq!(
            file_references(&db, r#""a\\b/c""#),
            [("a\\b".into(), 1..5, 0), ("c".into(), 6..7, 1)]
        );
    }

    #[test]
    fn url_references_skip_escapes() {
        let db = db_with_stubs();
        let lit = literal(&db, r#""see\n https://a.b/c x""#);
        let references = RsLiteralGeneralUrlProvider.get_references_by_element(&db, &lit);
        assert_eq!(references.len(), 1);
        assert_eq!(references[0].url, "https://a.b/c");
        assert_eq!(
            (
                usize::from(references[0].range_in_element.start()),
                usize::from(references[0].range_in_element.end())
            ),
            (7, 20)
        );
    }

    #[test]
    fn web_urls() {
        assert!(is_web_reference_url("https://rust-lang.org"));
        assert!(!is_web_reference_url("ftp://rust-lang.org"));
    }
}
