//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsParsingPerfTest.kt

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::ids::FileId;
use rover_base::stdext::profiling::repeat_benchmark;
use rover_syntax::doc_syntax::RsDocCommentElementType;
use rover_syntax::generated::SyntaxKind::BLOCK;
use rover_syntax::parser::parse_file;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::token_type::RS_DOC_COMMENTS;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::stdlib_cache::test_toolchain;

pub fn register(runner: &mut CorpusRunner) {
    // `@ProjectDescriptor(WithStdlibRustProjectDescriptor::class)`
    runner.register_method("RsParsingPerfTest", "test stdlib source", |ctx| {
        stdlib_source(&ctx.base());
        Ok(())
    });
}

fn stdlib_source(base: &RsTestBase) {
    base.run(|_| {
        let sources = rust_src_dir();
        check_rust_files(&sources, &["tests", "test", "doc", "etc", "grammar"]);
    });
}

/// A lazily parseable element: a code block, a macro body or argument, or a doc comment.
enum LazyNode {
    Node(SyntaxNode),
    DocComment(SyntaxToken),
}

impl LazyNode {
    /// `TreeUtil.ensureParsed(node)`.
    fn ensure_parsed(&self) {
        match self {
            LazyNode::Node(node) => node.descendants().for_each(drop),
            LazyNode::DocComment(token) => {
                if let Some(contents) = RsDocCommentElementType::contents(token) {
                    contents.descendants().for_each(drop);
                }
            }
        }
    }

    fn is_block(&self) -> bool {
        matches!(self, LazyNode::Node(node) if node.kind() == BLOCK.raw())
    }
}

fn check_rust_files(directory: &Utf8Path, ignored: &[&str]) {
    let files = collect_rust_files(directory, ignored);

    repeat_benchmark(10, 10, |timings| {
        for text in &files {
            let root = timings.measure_sum("root", || parse_file(text, FileId(0)).syntax_node());

            let lazy_nodes = lazy_nodes(&root);

            timings.measure_sum("lazy docs", || {
                for node in &lazy_nodes {
                    if matches!(node, LazyNode::DocComment(_)) {
                        node.ensure_parsed();
                    }
                }
            });

            timings.measure_sum("lazy code blocks", || {
                for node in &lazy_nodes {
                    if node.is_block() {
                        node.ensure_parsed();
                    }
                }
            });

            timings.measure_sum("lazy other", || {
                for node in &lazy_nodes {
                    node.ensure_parsed();
                }
            });
        }
    });
}

/// `SyntaxTraverser.psiTraverser(psi).expand { it.elementType !is ILazyParseableElementTypeBase }
/// .filter { it.elementType is ILazyParseableElementTypeBase }`: the lazy elements not nested in
/// other lazy elements, found without parsing any of them.
fn lazy_nodes(root: &SyntaxNode) -> Vec<LazyNode> {
    let mut result = Vec::new();
    let mut stack = vec![SyntaxElement::Node(root.clone())];
    while let Some(element) = stack.pop() {
        match element {
            SyntaxElement::Node(node) => {
                if node.green().lazy().is_some() {
                    result.push(LazyNode::Node(node));
                    continue;
                }
                let children: Vec<SyntaxElement> = node.children_with_tokens().collect();
                stack.extend(children.into_iter().rev());
            }
            SyntaxElement::Token(token) => {
                if RS_DOC_COMMENTS.contains(token.kind()) {
                    result.push(LazyNode::DocComment(token));
                }
            }
        }
    }
    result
}

/// The contents of the Rust files below `directory`, skipping directories named in `ignored`.
fn collect_rust_files(directory: &Utf8Path, ignored: &[&str]) -> Vec<String> {
    let mut files = Vec::new();
    let walker = walkdir::WalkDir::new(directory)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|it| {
            !(it.file_type().is_dir() && ignored.iter().any(|name| it.file_name() == *name))
        });
    for entry in walker.flatten() {
        if entry.file_type().is_file()
            && entry.path().extension().is_some_and(|it| it == "rs")
            && let Ok(text) = std::fs::read_to_string(entry.path())
        {
            files.push(text);
        }
    }
    files
}

/// `WithStdlibRustProjectDescriptor.stdlib`.
fn rust_src_dir() -> Utf8PathBuf {
    test_toolchain()
        .and_then(|it| it.stdlib_src.clone())
        .expect("the stdlib of `WithStdlibRustProjectDescriptor`")
}
