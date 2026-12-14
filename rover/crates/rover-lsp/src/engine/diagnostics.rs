//! The problems and highlights of a file: syntax errors, annotators, inspections, and the
//! annotations of macro expansions mapped back to the macro calls.

use std::cell::OnceCell;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock};

use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::injected::{
    InjectedFile, MultiHostInjector, RsDoctestLanguageInjector, injected_files,
};
use rover_db::{CacheKey, CacheNs, Deps, Relocate, RoverDb, TreeRelocation};
use rover_ide::annotator::{
    ALL_ANNOTATORS, AnnotatorBase, DIAGNOSTIC_ANNOTATORS, RsAttrErrorAnnotator, RsDoctestAnnotator,
    RsErrorAnnotator, RsExpressionAnnotator, RsLiteralAnnotator, RsMacroExpansionHighlightingPass,
    RsSyntaxErrorsAnnotator, attribute_macro_member_problems, is_attribute_macro_call,
    macro_expansion_problems,
};
use rover_ide::framework::{
    Annotation, AnnotationSession, Annotator, FusedPass, HighlightSeverity, LocalInspection,
    ProblemHighlightType, ProblemsHolder, ToolAnnotations, annotator_colors, finish_annotations,
    inspect_tree,
};
use rover_ide::inspections::ALL_INSPECTIONS;
use rover_ide::inspections::lints::RsUnusedImportInspection;
use rover_ide::inspections::rs_local_inspection_tool::RsMacroExpansionMapper;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::doc_syntax::rs_doc_comment_element_type::RsDocCommentElementType;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_type::RS_ITEMS;
use rustc_hash::FxHasher;
use smol_str::SmolStr;

use crate::engine::analysis::{is_rust_file, rust_root};
use crate::engine::guarded;
use crate::engine::hover::html_to_text;

/// Which passes run over a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Passes {
    pub annotators: bool,
    pub inspections: bool,
}

impl Passes {
    pub const ALL: Passes = Passes {
        annotators: true,
        inspections: true,
    };
}

/// The annotations of a file that can report problems, restricted to `range` if given. The
/// annotators that only color code don't run.
///
/// The annotations of all passes over a whole Rust file are the diagnostics of the file: they
/// are computed incrementally (see [`cached_rust_annotations`]), carry no fixes, and leave out
/// silent annotations. Fixes are computed for a range only.
pub fn annotations(
    db: &RoverDb,
    file_id: FileId,
    passes: Passes,
    range: Option<TextRange>,
) -> Vec<Annotation> {
    let mut annotations = if is_rust_file(db, file_id) {
        rust_annotations(db, file_id, passes, range.is_none())
    } else if is_cargo_toml(db, file_id) {
        toml_annotations(db, file_id, passes)
    } else {
        Vec::new()
    };
    if let Some(range) = range {
        annotations.retain(|annotation| annotation.range.intersect(range).is_some());
    }
    for annotation in &mut annotations {
        normalize_message(annotation);
    }
    annotations
}

/// The colors the annotators give to a Rust file and the colors of the macro calls of the file
/// highlighted by their expansions, both recomputed only for the items changed since the
/// previous request (see [`annotator_colors`] and
/// [`RsMacroExpansionHighlightingPass::highlighting_colors`]).
pub fn highlighting_colors(
    db: &RoverDb,
    file_id: FileId,
    root: &SyntaxNode,
) -> Vec<(TextRange, RsColor)> {
    let mut colors = annotator_colors(db, file_id, root, &COLOR_ANNOTATORS);
    let expansions = guarded("RsMacroExpansionHighlightingPass", || {
        RsMacroExpansionHighlightingPass::highlighting_colors(db, file_id, root, root.text_range())
    });
    colors.extend(expansions.into_iter().flatten());
    colors
}

/// The annotators of [`ALL_ANNOTATORS`] that can color code, in the same order. The annotations
/// of the others never have colors.
static COLOR_ANNOTATORS: LazyLock<Vec<(&str, &dyn Annotator)>> = LazyLock::new(|| {
    let problems_only = [
        RsDoctestAnnotator::NAME,
        RsAttrErrorAnnotator::NAME,
        RsSyntaxErrorsAnnotator::NAME,
        RsLiteralAnnotator::NAME,
        RsExpressionAnnotator::NAME,
        RsErrorAnnotator::NAME,
    ];
    ALL_ANNOTATORS
        .iter()
        .copied()
        .filter(|(name, _)| !problems_only.contains(name))
        .collect()
});

/// Turns HTML messages into plain text and moves a trailing `[E0123]` error code into the
/// error code of the annotation.
fn normalize_message(annotation: &mut Annotation) {
    let Some(message) = &annotation.message else {
        return;
    };
    let mut text = if message.starts_with("<html>") {
        html_to_text(message)
    } else {
        message.clone()
    };
    if let Some(start) = text.find(" [E")
        && let Some(length) = text[start + 2..].find(']')
    {
        let code = &text[start + 2..start + 2 + length];
        if code.len() == 5 && code[1..].bytes().all(|it| it.is_ascii_digit()) {
            if annotation.error_code.is_none() {
                annotation.error_code = Some(code.into());
            }
            text.replace_range(start..start + 3 + length, "");
        }
    }
    annotation.message = Some(text);
}

fn is_cargo_toml(db: &RoverDb, file_id: FileId) -> bool {
    db.file_path(file_id)
        .is_some_and(|path| path.name() == "Cargo.toml")
}

/// The annotations of the macro calls of `range` highlighted by their expansions, `None` if
/// the pass failed.
fn expansion_annotations(
    db: &RoverDb,
    file_id: FileId,
    range: TextRange,
) -> Option<Vec<Annotation>> {
    guarded("RsMacroExpansionHighlightingPass", || {
        let mut pass = RsMacroExpansionHighlightingPass::new(file_id, range);
        pass.do_collect_information(db);
        pass.into_results()
    })
}

/// The syntax errors of a Rust file as annotations.
fn syntax_error_annotations(db: &RoverDb, file_id: FileId) -> Vec<Annotation> {
    let Some(parse) = db.parse_rust_file(file_id) else {
        return Vec::new();
    };
    parse
        .syntax_errors()
        .iter()
        .map(|error| {
            Annotation::new(
                error.range,
                HighlightSeverity::Error,
                Some(error.message.clone()),
            )
        })
        .collect()
}

/// The annotators and the enabled inspections producing the annotations of Rust files.
struct Tools {
    annotators: &'static [(&'static str, &'static dyn Annotator)],
    /// The inspections whose problems in an item depend only on the item and on the Rust
    /// structure of the project, so that they can be reused while other items are edited.
    /// Inspections of the file as a whole only act on its root, which is checked on every
    /// request.
    item_inspections: Vec<&'static dyn LocalInspection>,
    /// The inspections whose problems in an item depend on the code of other items, which
    /// check the whole file on every request.
    file_inspections: Vec<&'static dyn LocalInspection>,
    /// For every enabled inspection, in the order of [`ALL_INSPECTIONS`]: whether it is a file
    /// inspection, and its index among the item or file inspections.
    order: Vec<(bool, usize)>,
}

impl Tools {
    fn new(passes: Passes) -> Tools {
        let mut tools = Tools {
            annotators: if passes.annotators {
                DIAGNOSTIC_ANNOTATORS
            } else {
                &[]
            },
            item_inspections: Vec::new(),
            file_inspections: Vec::new(),
            order: Vec::new(),
        };
        if !passes.inspections {
            return tools;
        }
        for &inspection in ALL_INSPECTIONS {
            if !inspection.is_enabled_by_default() {
                continue;
            }
            // Whether an import is used depends on the paths of the whole module
            let is_file_inspection =
                inspection.short_name() == RsUnusedImportInspection::SHORT_NAME;
            let inspections = if is_file_inspection {
                &mut tools.file_inspections
            } else {
                &mut tools.item_inspections
            };
            tools.order.push((is_file_inspection, inspections.len()));
            inspections.push(inspection);
        }
        tools
    }

    /// The number of tools run on items: the annotators and the item inspections.
    fn item_tool_count(&self) -> usize {
        self.annotators.len() + self.item_inspections.len()
    }

    /// Identifies the item tools in cache keys.
    fn item_tools_hash(&self) -> u64 {
        let mut hasher = FxHasher::default();
        for (name, _) in self.annotators {
            name.hash(&mut hasher);
        }
        for inspection in &self.item_inspections {
            inspection.short_name().hash(&mut hasher);
        }
        hasher.finish()
    }

    /// The annotations of the file in the order of running the tools one after another over
    /// the whole file: those of every annotator, then those of macro expansions, then those
    /// of every inspection. The annotations of a tool that failed anywhere are left out, as
    /// are the expansions if `expansions` is `None`.
    fn collect(
        &self,
        item_results: Vec<ToolAnnotations>,
        mut file_results: Vec<ToolAnnotations>,
        expansions: Option<Vec<Annotation>>,
        annotations: &mut Vec<Annotation>,
    ) {
        let mut item_results = item_results.into_iter();
        for tool in item_results.by_ref().take(self.annotators.len()) {
            if !tool.failed {
                let mut found = tool.tree;
                found.extend(tool.injected);
                annotations.extend(finish_annotations(found));
            }
        }
        annotations.extend(expansions.into_iter().flatten());
        let mut item_results: Vec<ToolAnnotations> = item_results.collect();
        for &(is_file_inspection, index) in &self.order {
            let results = if is_file_inspection {
                &mut file_results
            } else {
                &mut item_results
            };
            let tool = std::mem::take(&mut results[index]);
            if !tool.failed {
                annotations.extend(tool.tree);
                annotations.extend(tool.injected);
            }
        }
    }
}

fn rust_annotations(
    db: &RoverDb,
    file_id: FileId,
    passes: Passes,
    whole_file: bool,
) -> Vec<Annotation> {
    let Some(root) = rust_root(db, file_id) else {
        return Vec::new();
    };
    let tools = Tools::new(passes);
    let session = session_factory(file_id, &root);
    if whole_file && passes == Passes::ALL {
        return cached_rust_annotations(db, file_id, &root, &tools, &session);
    }
    let mut annotations = Vec::new();
    if passes.annotators {
        annotations = syntax_error_annotations(db, file_id);
    }
    uncached_rust_annotations(db, file_id, &root, &tools, &session, &mut annotations);
    annotations
}

/// Makes the sessions of the tools run on the tree `root` of `file_id`.
fn session_factory(file_id: FileId, root: &SyntaxNode) -> impl Fn() -> AnnotationSession {
    // One mapper for all tools, so that whether the file is enabled by cfg is computed once
    let mapper = Arc::new(RsMacroExpansionMapper::new(file_id));
    let tree_id = root.tree_id();
    move || AnnotationSession {
        tree_id,
        ..AnnotationSession::new(file_id).with_expansion_mapper(mapper.clone())
    }
}

/// The diagnostics of the items of a Rust file that intersect `ranges`, together with the
/// ranges of these items, `None` if the file is not a Rust file.
///
/// These are the diagnostics [`annotations`] finds in the items, i.e. in the smallest parts
/// of the file it checks one by one, except those of the file inspections and those reported
/// on enclosing items. They come first after an edit: checking the edited items is enough
/// to show the problems of the edit, while the whole file may take long to check after a
/// change of the Rust structure.
pub fn edited_item_annotations(
    db: &RoverDb,
    file_id: FileId,
    ranges: &[TextRange],
) -> Option<(Vec<TextRange>, Vec<Annotation>)> {
    if !is_rust_file(db, file_id) {
        return None;
    }
    let root = rust_root(db, file_id)?;
    let tools = Tools::new(Passes::ALL);
    let session = session_factory(file_id, &root);
    let mut walk = ItemWalk::new(db, file_id, &root, &tools, &session, Some(ranges));
    walk.visit_items(&root);
    let (found, covered) = walk.finish();
    let file_results = tools
        .file_inspections
        .iter()
        .map(|_| ToolAnnotations::default())
        .collect();
    let mut annotations = found.annotations(&tools, file_results);
    for annotation in &mut annotations {
        normalize_message(annotation);
    }
    Some((covered, annotations))
}

/// Runs all tools over the whole file in one traversal.
fn uncached_rust_annotations(
    db: &RoverDb,
    file_id: FileId,
    root: &SyntaxNode,
    tools: &Tools,
    session: &dyn Fn() -> AnnotationSession,
    annotations: &mut Vec<Annotation>,
) {
    let inspections: Vec<&dyn LocalInspection> = tools
        .item_inspections
        .iter()
        .chain(&tools.file_inspections)
        .copied()
        .collect();
    let mut pass = FusedPass::new(db, tools.annotators, &inspections, session);
    Injections::new(db, root).visit_subtree(&mut pass, root, None);
    let mut item_results = pass.take();
    let file_results = item_results.split_off(tools.item_tool_count());
    let expansions = if tools.annotators.is_empty() {
        None
    } else {
        expansion_annotations(db, file_id, root.text_range())
    };
    tools.collect(item_results, file_results, expansions, annotations);
}

/// The files injected into the tree of a file, found once a part of the tree that hosts some
/// is visited.
struct Injections<'a> {
    db: &'a RoverDb,
    root: &'a SyntaxNode,
    files: OnceCell<Vec<InjectedFile>>,
    host_text: OnceCell<String>,
}

impl<'a> Injections<'a> {
    fn new(db: &'a RoverDb, root: &'a SyntaxNode) -> Injections<'a> {
        Injections {
            db,
            root,
            files: OnceCell::new(),
            host_text: OnceCell::new(),
        }
    }

    /// Visits `node`, its descendants, and the files injected into them. Within the tree of
    /// the file, only the elements of `kinds` are visited if given.
    fn visit_subtree(
        &self,
        pass: &mut FusedPass<'_>,
        node: &SyntaxNode,
        kinds: Option<&[SyntaxKind]>,
    ) {
        let mut hosts_injected_files = false;
        for element in node.descendants_with_tokens() {
            let kind = element.kind();
            hosts_injected_files |= RsDoctestLanguageInjector
                .elements_to_inject_in()
                .iter()
                .any(|it| it.raw() == kind);
            if kinds.is_none_or(|kinds| kinds.iter().any(|it| it.raw() == kind)) {
                pass.visit(&element);
            }
        }
        if !hosts_injected_files {
            return;
        }
        let range = node.text_range();
        let files = self
            .files
            .get_or_init(|| injected_files(self.db, self.root));
        for file in files {
            if range.contains_range(file.host().text_range()) {
                let host_text = self.host_text.get_or_init(|| self.root.text());
                pass.visit_injected(file, host_text);
            }
        }
    }
}

/// The elements the file inspections inspect: [`RsUnusedImportInspection`] only visits use
/// items, and checks nothing at the root of the file.
const FILE_INSPECTION_KINDS: &[SyntaxKind] = &[SyntaxKind::USE_ITEM];

const ITEM_DIAGNOSTICS: CacheNs = CacheNs::new("org.rust.lsp.diagnostics.ITEM_DIAGNOSTICS");

/// The diagnostics of a Rust file: its syntax errors and the annotations
/// [`uncached_rust_annotations`] finds, without fixes and without silent annotations.
///
/// The file is checked item by item, i.e. node by node of the children of its root, and the
/// annotations of every item are cached until the Rust structure or the Cargo project changes
/// or an edit touches the item: typing in a function body checks only that function again,
/// the root with the tokens between the items, and the whole file with the file inspections.
/// Inline modules, impls, traits and extern blocks are checked member by member in the same
/// way, so that typing in a method checks only the method and the impl without its members.
fn cached_rust_annotations(
    db: &RoverDb,
    file_id: FileId,
    root: &SyntaxNode,
    tools: &Tools,
    session: &dyn Fn() -> AnnotationSession,
) -> Vec<Annotation> {
    // The file inspections run first, as in a traversal of the whole file, where the unused
    // import inspection walks the whole module at its first `use` item
    let mut file_results = Vec::new();
    if !tools.file_inspections.is_empty() {
        let mut pass = FusedPass::new(db, &[], &tools.file_inspections, session);
        Injections::new(db, root).visit_subtree(&mut pass, root, Some(FILE_INSPECTION_KINDS));
        file_results = pass.take();
    }
    let mut walk = ItemWalk::new(db, file_id, root, tools, session, None);
    walk.pass.visit(&SyntaxElement::Node(root.clone()));
    walk.visit_items(root);
    let (found, _) = walk.finish();
    found.annotations(tools, file_results)
}

/// The traversal of a file by [`cached_rust_annotations`], in the order of a traversal of the
/// whole file, or of the items intersecting some ranges by [`edited_item_annotations`].
struct ItemWalk<'a> {
    db: &'a RoverDb,
    file_id: FileId,
    root: &'a SyntaxNode,
    tools: &'a Tools,
    tools_hash: u64,
    injections: Injections<'a>,
    pass: FusedPass<'a>,
    found: FileDiagnostics,
    /// The ranges of the items to check, all if `None`.
    only: Option<&'a [TextRange]>,
    /// The ranges of the checked items and of the checked elements between them, if `only`
    /// is given.
    covered: Vec<TextRange>,
    /// The item expanded by an attribute macro whose members are visited, see
    /// [`ItemWalk::members`].
    attr_macro_owner: Option<SyntaxNode>,
}

/// How the members of an item are checked, see [`ItemWalk::members`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Members {
    Plain,
    OfAttributeMacroCall,
}

impl<'a> ItemWalk<'a> {
    fn new(
        db: &'a RoverDb,
        file_id: FileId,
        root: &'a SyntaxNode,
        tools: &'a Tools,
        session: &dyn Fn() -> AnnotationSession,
        only: Option<&'a [TextRange]>,
    ) -> ItemWalk<'a> {
        ItemWalk {
            db,
            file_id,
            root,
            tools,
            tools_hash: tools.item_tools_hash(),
            injections: Injections::new(db, root),
            pass: FusedPass::new(db, tools.annotators, &tools.item_inspections, session),
            found: FileDiagnostics::new(tools.item_tool_count()),
            only,
            covered: Vec::new(),
            attr_macro_owner: None,
        }
    }

    fn finish(mut self) -> (FileDiagnostics, Vec<TextRange>) {
        self.found.merge(self.pass.take());
        (self.found, self.covered)
    }

    /// Whether the element of `range` is checked.
    fn includes(&self, range: TextRange) -> bool {
        self.only
            .is_none_or(|only| only.iter().any(|it| it.intersect(range).is_some()))
    }

    fn cover(&mut self, range: TextRange) {
        if self.only.is_some() {
            self.covered.push(range);
        }
    }

    /// Visits the children of `parent`, the root of the file or an item whose members are
    /// checked one by one.
    fn visit_items(&mut self, parent: &SyntaxNode) {
        for child in parent.children_with_tokens() {
            if !self.includes(child.text_range()) {
                continue;
            }
            let node = match child {
                SyntaxElement::Node(node) => node,
                // The traversal replaces doc comments with their contents
                SyntaxElement::Token(token) => {
                    self.cover(token.text_range());
                    match RsDocCommentElementType::contents(&token) {
                        Some(contents) => {
                            self.injections
                                .visit_subtree(&mut self.pass, &contents, None)
                        }
                        None => self.pass.visit(&SyntaxElement::Token(token)),
                    }
                    continue;
                }
            };
            if let Some(members) = self.members(&node) {
                if self.only.is_none() {
                    self.pass.visit(&SyntaxElement::Node(node.clone()));
                }
                let outer_owner = self.attr_macro_owner.clone();
                if members == Members::OfAttributeMacroCall && outer_owner.is_none() {
                    self.attr_macro_owner = Some(node.clone());
                }
                self.visit_items(&node);
                self.attr_macro_owner = outer_owner;
                continue;
            }
            self.cover(node.text_range());
            if self.attr_macro_owner.is_none() && (parent == self.root || is_member(&node)) {
                self.visit_item(&node);
            } else {
                // The attributes and the header of the item, checked on every request
                self.found.merge(self.pass.take());
                let item = self.check(&node);
                self.found.add(&item);
            }
        }
    }

    /// Whether the members of `node` are checked one by one: those of the inline modules, the
    /// extern blocks, and the member lists of impls and traits. If an attribute macro expands
    /// the item, its members depend on each other, and they are checked one by one only for
    /// an edit, together with the part of the expansion expanded from them, until the whole
    /// file is checked again.
    fn members(&self, node: &SyntaxNode) -> Option<Members> {
        let kind = node.kind();
        if kind == SyntaxKind::MEMBERS.raw() {
            return Some(Members::Plain);
        }
        let is_container = [
            SyntaxKind::MOD_ITEM,
            SyntaxKind::FOREIGN_MOD_ITEM,
            SyntaxKind::IMPL_ITEM,
            SyntaxKind::TRAIT_ITEM,
        ]
        .iter()
        .any(|it| it.raw() == kind);
        if !is_container {
            None
        } else if !is_attribute_macro_call(self.db, node) {
            Some(Members::Plain)
        } else if self.only.is_some() {
            Some(Members::OfAttributeMacroCall)
        } else {
            None
        }
    }

    /// Adds the diagnostics of `node`, cached for the node.
    fn visit_item(&mut self, node: &SyntaxNode) {
        self.found.merge(self.pass.take());
        let key =
            CacheKey::new(ITEM_DIAGNOSTICS, node.node_key()).with_discriminator(self.tools_hash);
        let db = self.db;
        let item =
            db.cached_relocatable(key, Deps::RUST_STRUCTURE | Deps::CARGO, || self.check(node));
        self.found.add(&item);
    }

    /// Runs the item tools over the subtree of `node`.
    fn check(&mut self, node: &SyntaxNode) -> ItemDiagnostics {
        self.injections.visit_subtree(&mut self.pass, node, None);
        let expansions = if self.tools.annotators.is_empty() {
            Some(Vec::new())
        } else {
            guarded("RsMacroExpansionHighlightingPass", || {
                let mut problems = macro_expansion_problems(self.db, self.file_id, self.root, node);
                if let Some(owner) = &self.attr_macro_owner {
                    problems.extend(attribute_macro_member_problems(
                        self.db,
                        self.file_id,
                        self.root,
                        owner,
                        node,
                    ));
                }
                problems
            })
        };
        ItemDiagnostics::new(syntax_errors(node), self.pass.take(), expansions)
    }
}

/// Whether `node`, a child of an item whose members are checked one by one, is a member.
fn is_member(node: &SyntaxNode) -> bool {
    let kind = node.kind();
    RS_ITEMS.contains(kind)
        || kind == SyntaxKind::MACRO_CALL.raw()
        || kind == SyntaxKind::MACRO.raw()
}

/// The syntax errors of the nodes of the subtree of `node`.
fn syntax_errors(node: &SyntaxNode) -> Vec<Annotation> {
    node.descendants()
        .filter(|node| node.kind() == SyntaxKind::ERROR.raw())
        .map(|node| {
            Annotation::new(
                node.text_range(),
                HighlightSeverity::Error,
                Some(node.error_message().unwrap_or_default().to_owned()),
            )
        })
        .collect()
}

/// The annotations of the items of a file, collected item by item.
struct FileDiagnostics {
    syntax_errors: Vec<Annotation>,
    /// What every item tool reported, in the order of [`Tools::collect`].
    tools: Vec<ToolAnnotations>,
    /// The annotations of the macro calls of every item, `None` if the pass failed.
    expansions: Option<Vec<Vec<Annotation>>>,
}

impl FileDiagnostics {
    /// The diagnostics found, followed by those of the file inspections, `file_results`.
    fn annotations(self, tools: &Tools, file_results: Vec<ToolAnnotations>) -> Vec<Annotation> {
        let mut annotations = self.syntax_errors;
        // The macro calls of a file are highlighted from the last one
        let expansions = self
            .expansions
            .map(|items| items.into_iter().rev().flatten().collect());
        tools.collect(self.tools, file_results, expansions, &mut annotations);
        annotations.retain(is_kept);
        annotations
    }

    fn new(tool_count: usize) -> FileDiagnostics {
        FileDiagnostics {
            syntax_errors: Vec::new(),
            tools: (0..tool_count)
                .map(|_| ToolAnnotations::default())
                .collect(),
            expansions: Some(Vec::new()),
        }
    }

    /// Adds what the tools reported on a part of the file.
    fn merge(&mut self, part: Vec<ToolAnnotations>) {
        for (tool, part) in self.tools.iter_mut().zip(part) {
            tool.tree.extend(part.tree);
            tool.injected.extend(part.injected);
            tool.failed |= part.failed;
        }
    }

    /// Adds the diagnostics of an item.
    fn add(&mut self, item: &ItemDiagnostics) {
        let item = &*item.0;
        self.syntax_errors.extend(
            item.syntax_errors
                .iter()
                .map(CachedAnnotation::to_annotation),
        );
        for found in &item.annotations {
            let tool = &mut self.tools[found.tool];
            let annotations = if found.injected {
                &mut tool.injected
            } else {
                &mut tool.tree
            };
            annotations.push(found.annotation.to_annotation());
        }
        for &tool in &item.failed_tools {
            self.tools[tool].failed = true;
        }
        match (&item.expansions, self.expansions.as_mut()) {
            (Some(found), Some(expansions)) => {
                expansions.push(found.iter().map(CachedAnnotation::to_annotation).collect())
            }
            _ => self.expansions = None,
        }
    }
}

/// An annotation without its fixes.
#[derive(Clone)]
struct CachedAnnotation {
    range: TextRange,
    severity: HighlightSeverity,
    message: Option<String>,
    tooltip: Option<String>,
    highlight_kind: Option<ProblemHighlightType>,
    text_attributes: Option<RsColor>,
    error_code: Option<SmolStr>,
    after_end_of_line: bool,
    needs_update_on_typing: bool,
}

impl CachedAnnotation {
    fn new(annotation: Annotation) -> CachedAnnotation {
        CachedAnnotation {
            range: annotation.range,
            severity: annotation.severity,
            message: annotation.message,
            tooltip: annotation.tooltip,
            highlight_kind: annotation.highlight_kind,
            text_attributes: annotation.text_attributes,
            error_code: annotation.error_code,
            after_end_of_line: annotation.after_end_of_line,
            needs_update_on_typing: annotation.needs_update_on_typing,
        }
    }

    fn to_annotation(&self) -> Annotation {
        let mut annotation = Annotation::new(self.range, self.severity, self.message.clone());
        annotation.tooltip = self.tooltip.clone();
        annotation.highlight_kind = self.highlight_kind;
        annotation.text_attributes = self.text_attributes;
        annotation.error_code = self.error_code.clone();
        annotation.after_end_of_line = self.after_end_of_line;
        annotation.needs_update_on_typing = self.needs_update_on_typing;
        annotation
    }
}

impl Relocate for CachedAnnotation {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<CachedAnnotation> {
        Some(CachedAnnotation {
            range: relocation.relocate_text_range(self.range)?,
            ..self.clone()
        })
    }
}

/// An annotation of a tool, of the tree (`false`) or of an injected file (`true`).
#[derive(Clone)]
struct ToolAnnotation {
    tool: usize,
    injected: bool,
    annotation: CachedAnnotation,
}

impl Relocate for ToolAnnotation {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<ToolAnnotation> {
        Some(ToolAnnotation {
            annotation: self.annotation.relocate(relocation)?,
            ..*self
        })
    }
}

/// Whether an annotation is kept in the cache: whether it is a diagnostic or may hide other
/// annotations of its annotator, i.e. all but silent annotations that are not errors.
fn is_kept(annotation: &Annotation) -> bool {
    annotation.message.is_some() || annotation.severity == HighlightSeverity::Error
}

/// What was found in an item, a node among the children of the root of a file.
#[derive(Clone)]
struct ItemDiagnostics(Arc<ItemDiagnosticsData>);

struct ItemDiagnosticsData {
    syntax_errors: Vec<CachedAnnotation>,
    /// What the item tools reported, by the index of the tool.
    annotations: Vec<ToolAnnotation>,
    failed_tools: Vec<usize>,
    /// The annotations of the macro calls of the item, `None` if the pass failed.
    expansions: Option<Vec<CachedAnnotation>>,
}

impl ItemDiagnostics {
    fn new(
        syntax_errors: Vec<Annotation>,
        tools: Vec<ToolAnnotations>,
        expansions: Option<Vec<Annotation>>,
    ) -> ItemDiagnostics {
        let mut annotations = Vec::new();
        let mut failed_tools = Vec::new();
        for (tool, found) in tools.into_iter().enumerate() {
            if found.failed {
                failed_tools.push(tool);
                continue;
            }
            let tree = found.tree.into_iter().map(|it| (false, it));
            let injected = found.injected.into_iter().map(|it| (true, it));
            annotations.extend(tree.chain(injected).filter(|(_, it)| is_kept(it)).map(
                |(injected, annotation)| ToolAnnotation {
                    tool,
                    injected,
                    annotation: CachedAnnotation::new(annotation),
                },
            ));
        }
        ItemDiagnostics(Arc::new(ItemDiagnosticsData {
            syntax_errors: syntax_errors
                .into_iter()
                .map(CachedAnnotation::new)
                .collect(),
            annotations,
            failed_tools,
            expansions: expansions.map(|found| {
                found
                    .into_iter()
                    .filter(is_kept)
                    .map(CachedAnnotation::new)
                    .collect()
            }),
        }))
    }
}

impl Relocate for ItemDiagnostics {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<ItemDiagnostics> {
        Some(ItemDiagnostics(Arc::new(ItemDiagnosticsData {
            syntax_errors: self.0.syntax_errors.relocate(relocation)?,
            annotations: self.0.annotations.relocate(relocation)?,
            failed_tools: self.0.failed_tools.clone(),
            expansions: self.0.expansions.relocate(relocation)?,
        })))
    }
}

fn toml_annotations(db: &RoverDb, file_id: FileId, passes: Passes) -> Vec<Annotation> {
    let Some(file) = db.parse_toml_file(file_id) else {
        return Vec::new();
    };
    let mut annotations: Vec<Annotation> = file
        .syntax_errors()
        .into_iter()
        .map(|error| {
            Annotation::new(
                error.range,
                HighlightSeverity::Error,
                Some(error.message.to_string()),
            )
        })
        .collect();
    if passes.inspections {
        let root = file.syntax().clone();
        for inspection in rover_toml::inspections::ALL_INSPECTIONS {
            annotations.extend(inspect(db, file_id, &root, *inspection));
        }
    }
    annotations
}

/// The problems `inspection` reports in a file, as annotations.
fn inspect(
    db: &RoverDb,
    file_id: FileId,
    root: &SyntaxNode,
    inspection: &dyn LocalInspection,
) -> Vec<Annotation> {
    if !inspection.is_enabled_by_default() {
        return Vec::new();
    }
    let problems = guarded(inspection.short_name(), || {
        let mut holder = ProblemsHolder::new(AnnotationSession::new(file_id));
        inspect_tree(db, root, inspection, &mut holder);
        holder.into_problems()
    });
    let default_severity = inspection.default_severity();
    problems
        .into_iter()
        .flatten()
        .map(|problem| problem.into_annotation(default_severity))
        .collect()
}

#[cfg(test)]
mod tests {
    use rover_base::text::TextSize;
    use rover_base::vfs::VfsPath;
    use rover_cargo::project::settings::RustProjectSettingsService;
    use rover_core::crate_::CrateGraphService;
    use rover_core::crate_::impl_::crate_graph_service_impl::CrateGraphServiceImpl;
    use rover_core::psi::rs_psi_manager::RsPsiManager;
    use rover_core::stubs::stub_indexing::register_stub_indexing;
    use rover_db::Change;
    use rover_syntax::text_edit::TextEdit;

    use super::*;

    const TEXT: &str = "\
//! A file.
//!
//! ```
//! let a = 1u99;
//! ```
use std::fmt::Debug;

struct Duplicate;
struct Duplicate;

macro_rules! id {
    ($($t:tt)*) => { $($t)* };
}

fn negations() -> i32 {
    let x = 1;
    --x
}

/// Docs.
///
/// ```
/// let b = 0x;
/// ```
fn literals() {
    let a = 1u99;
    if true {} else if false {}
    id!(println!(\"{}\"));
}

fn edited() -> i32 {
    let y = 2;
    y
}

fn broken( {}

fn after() {
    let b = 0x;
    let c = --2;
}

mod inner {
    struct Twice;
    struct Twice;

    fn in_module() -> i32 {
        let m = 1;
        --m
    }
}

struct S;

/// Impl docs.
///
/// ```
/// let d = 1u99;
/// ```
impl S {
    /// Method docs.
    ///
    /// ```
    /// let e = 0x;
    /// ```
    fn method(&self) -> i32 {
        let z = 3;
        --z
    }

    fn other(&self) {
        let q = 1u99;
        id!(println!(\"{}\"));
    }
}

trait T {
    fn provided() -> i32 {
        let t = 3;
        --t
    }
}
";

    fn setup(text: &str) -> (Arc<RoverDb>, FileId) {
        let db = Arc::new(RoverDb::new());
        register_stub_indexing(&db);
        RsPsiManager::install(&db);
        let crate_graph: Arc<dyn CrateGraphService> = Arc::new(CrateGraphServiceImpl::new(&db));
        db.register_service(crate_graph);
        db.register_service(Arc::new(RustProjectSettingsService::default()));
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file = db.vfs().file_id(&path).unwrap();
        (db, file)
    }

    fn edit(db: &RoverDb, file: FileId, from: &str, to: &str) -> bool {
        let text = db.file_text(file).unwrap();
        let start = text.find(from).unwrap() as u32;
        let range = TextRange::at(TextSize::new(start), TextSize::of(from));
        let change = Change::new()
            .edit_file(file, TextEdit::replace(range, to))
            .clone();
        db.apply_change(change).unwrap().rust_structure_changed
    }

    type Summary = (
        TextRange,
        HighlightSeverity,
        Option<String>,
        Option<SmolStr>,
    );

    fn summary(annotations: &[Annotation]) -> Vec<Summary> {
        annotations
            .iter()
            .map(|it| {
                (
                    it.range,
                    it.severity,
                    it.message.clone(),
                    it.error_code.clone(),
                )
            })
            .collect()
    }

    /// The diagnostics, checked against the annotations of a whole-file pass without caches.
    fn diagnostics(db: &RoverDb, file: FileId) -> Vec<Summary> {
        let cached = annotations(db, file, Passes::ALL, None);
        let whole_file = TextRange::up_to(TextSize::of(&db.file_text(file).unwrap()));
        let mut uncached = annotations(db, file, Passes::ALL, Some(whole_file));
        uncached.retain(is_kept);
        assert_eq!(summary(&cached), summary(&uncached));
        summary(&cached)
    }

    /// Whether the diagnostics of the smallest item containing `prefix` are cached.
    fn is_cached(db: &RoverDb, file: FileId, prefix: &str) -> bool {
        let root = db.rust_syntax(file).unwrap();
        let item = root
            .descendants()
            .filter(|node| node.parent().is_some() && is_member(node))
            .filter(|node| node.text().to_string().contains(prefix))
            .min_by_key(|node| node.text_range().len())
            .unwrap();
        let tools_hash = Tools::new(Passes::ALL).item_tools_hash();
        let key = CacheKey::new(ITEM_DIAGNOSTICS, item.node_key()).with_discriminator(tools_hash);
        db.caches()
            .get::<ItemDiagnostics>(db.revisions(), &key)
            .is_some()
    }

    fn messages(diagnostics: &[Summary]) -> Vec<&str> {
        diagnostics
            .iter()
            .filter_map(|(_, _, message, _)| message.as_deref())
            .collect()
    }

    #[test]
    fn diagnostics_are_those_of_a_whole_file_pass() {
        let (db, file) = setup(TEXT);
        let found = diagnostics(&db, file);
        let messages = messages(&found);
        for expected in ["Duplicate", "u99", "pre-decrement", "expected"] {
            assert!(
                messages.iter().any(|it| it.contains(expected)),
                "{expected}: {messages:?}"
            );
        }
    }

    #[test]
    fn body_edits_recheck_only_the_edited_item() {
        let (db, file) = setup(TEXT);
        let before = diagnostics(&db, file);
        let items = [
            "fn negations",
            "fn literals",
            "fn edited",
            "fn after",
            "struct",
        ];
        for item in items {
            assert!(is_cached(&db, file, item), "{item}");
        }

        assert!(!edit(&db, file, "let y = 2;", "let y = 2 + 40;"));
        assert!(!is_cached(&db, file, "fn edited"));
        for item in ["fn negations", "fn literals", "fn after", "struct"] {
            assert!(is_cached(&db, file, item), "{item}");
        }
        let after = diagnostics(&db, file);
        assert_eq!(messages(&before), messages(&after));
        let shift = TextSize::of(" + 40");
        let moved = |found: &[Summary]| {
            let start = TextSize::of(&TEXT[..TEXT.find("fn broken").unwrap()]);
            found
                .iter()
                .filter(|(range, ..)| range.start() >= start)
                .map(|(range, ..)| *range)
                .collect::<Vec<_>>()
        };
        let expected: Vec<TextRange> = moved(&before).into_iter().map(|it| it + shift).collect();
        assert!(!expected.is_empty());
        assert_eq!(moved(&after)[..], expected[..]);

        assert!(!edit(&db, file, "let c = --2;", "let c = 2;"));
        let fixed = diagnostics(&db, file);
        assert!(fixed.len() < after.len());
    }

    #[test]
    fn member_edits_recheck_only_the_edited_member() {
        let (db, file) = setup(TEXT);
        let before = diagnostics(&db, file);
        let messages_before = messages(&before);
        for expected in ["Twice", "pre-decrement", "u99", "expected"] {
            assert!(
                messages_before.iter().any(|it| it.contains(expected)),
                "{expected}: {messages_before:?}"
            );
        }
        let members = [
            "fn in_module",
            "fn method",
            "fn other",
            "fn provided",
            "struct Twice",
        ];
        for member in members {
            assert!(is_cached(&db, file, member), "{member}");
        }

        assert!(!edit(&db, file, "let z = 3;", "let z = 3 + 4;"));
        assert!(!is_cached(&db, file, "fn method"));
        for member in ["fn in_module", "fn other", "fn provided", "struct Twice"] {
            assert!(is_cached(&db, file, member), "{member}");
        }
        let after = diagnostics(&db, file);
        assert_eq!(messages(&before), messages(&after));

        assert!(!edit(&db, file, "let m = 1;", "let m = 1u99;"));
        assert!(!is_cached(&db, file, "fn in_module"));
        assert!(is_cached(&db, file, "fn method"));
        let invalid = diagnostics(&db, file);
        assert_eq!(invalid.len(), after.len() + 1);

        assert!(!edit(&db, file, "let q = 1u99;", "let q = 1;"));
        let fixed = diagnostics(&db, file);
        assert_eq!(fixed.len(), after.len());
    }

    #[test]
    fn edited_items_have_the_diagnostics_of_the_file_in_them() {
        let (db, file) = setup(TEXT);
        diagnostics(&db, file);
        let edits = [
            ("let z = 3;", "let z = 3u99;"),
            ("struct Twice;\n\n", "struct Twice;\n    struct Twice;\n\n"),
            ("let b = 0x;", "let b = 0x1;"),
        ];
        for (from, to) in edits {
            edit(&db, file, from, to);
            let text = db.file_text(file).unwrap();
            let offset = TextSize::new(text.find(to).unwrap() as u32);
            let edited = [TextRange::at(offset, TextSize::of(to))];
            let (checked, found) = edited_item_annotations(&db, file, &edited).unwrap();
            assert!(checked.iter().all(|it| it.intersect(edited[0]).is_some()));
            let start = checked.iter().map(|it| it.start()).min().unwrap();
            let end = checked.iter().map(|it| it.end()).max().unwrap();
            assert!(TextRange::new(start, end).contains_range(edited[0]));
            let expected: Vec<Summary> = diagnostics(&db, file)
                .into_iter()
                .filter(|(range, ..)| checked.iter().any(|it| it.contains_range(*range)))
                .collect();
            assert!(!expected.is_empty(), "{to}");
            assert_eq!(summary(&found), expected, "{to}");
        }
    }

    #[test]
    fn structural_edits_recheck_every_item() {
        let (db, file) = setup(TEXT);
        diagnostics(&db, file);
        assert!(edit(
            &db,
            file,
            "struct Duplicate;\n\n",
            "struct Unique;\n\n"
        ));
        assert!(!is_cached(&db, file, "fn negations"));
        let found = diagnostics(&db, file);
        let messages = messages(&found);
        assert!(
            !messages.iter().any(|it| it.contains("Duplicate")),
            "{messages:?}"
        );
    }
}
