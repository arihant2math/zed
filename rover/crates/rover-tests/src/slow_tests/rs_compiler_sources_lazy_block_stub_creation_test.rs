//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/RsCompilerSourcesLazyBlockStubCreationTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/stubs/RsLazyBlockStubCreationTestBase.kt

use super::PortedTest;
use camino::{Utf8Path, Utf8PathBuf};
use rover_base::ids::FileId;
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsAttrProcMacroOwner, RsAttrProcMacroOwner};
use rover_core::psi::proc_macro_attribute::ProcMacroAttribute;
use rover_core::stubs::stub_builder::RsStubBuilder;
use rover_core::stubs::stub_implementations::RsStubPayload;
use rover_syntax::generated::SyntaxKind::{BLOCK, FUNCTION, MACRO, MACRO_2, MACRO_CALL};
use rover_syntax::parser::parse_file;
use rover_syntax::red::SyntaxNode;
use rover_test_harness::fixture::{RsTestBase, TestFixture};
use rover_test_harness::hooks::{TestEngineHooks, expect_hook};
use rover_test_harness::stdlib_cache::test_toolchain;

pub const TESTS: &[PortedTest] = &[PortedTest {
    class: "RsCompilerSourcesLazyBlockStubCreationTest",
    method: "test stdlib source",
    run: stdlib_source,
}];

fn stdlib_source(base: &RsTestBase) {
    base.run(|fixture| {
        let sources = rust_src_dir();
        check_rust_files(
            fixture,
            &sources,
            &["tests", "test", "doc", "etc", "grammar"],
        );
    });
}

/// `WithStdlibRustProjectDescriptor.stdlib`.
fn rust_src_dir() -> Utf8PathBuf {
    test_toolchain()
        .and_then(|it| it.stdlib_src.clone())
        .expect("the stdlib of `WithStdlibRustProjectDescriptor`")
}

/// `RsLazyBlockStubCreationTestBase.checkRustFiles`: function bodies are not parsed while
/// building stubs unless they contain stubbed elements, and stubs are the same after a full
/// reparse.
fn check_rust_files(fixture: &TestFixture, directory: &Utf8Path, ignored: &[&str]) {
    let hooks = fixture.hooks().clone();
    let hooks: &dyn TestEngineHooks = &*hooks;
    let files = collect_rust_files(directory, ignored);

    let mut num_blocks = 0usize;
    let mut num_parsed_blocks = 0usize;
    let mut stubbed_proc_macros = 0usize;

    for file in &files {
        let check = |value: bool, message: &dyn Fn() -> String| {
            assert!(value, "file: {file}\n{}", message());
        };
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let root = parse_file(&text, FileId(0)).syntax_node();
        let blocks = blocks_outside_of_blocks(&root);

        for block in &blocks {
            check(!is_function_body(block) || !is_parsed(block), &|| {
                format!("Expected NOT parsed block: `{}`", block.text())
            });
        }

        let stub1 = RsStubBuilder::build(&root);

        for block in &blocks {
            if !is_function_body(block) {
                continue;
            }
            num_blocks += 1;
            let parent = block
                .parent()
                .expect("invariant: a function body has a parent");
            let skip_child_processing =
                expect_hook(hooks.skip_child_processing_when_building_stubs(&parent, block));
            let block_is_parsed = is_parsed(block);

            check(skip_child_processing == !block_is_parsed, &|| {
                format!(
                    "Sanity check failed; skipChildProcessing = {skip_child_processing}, blockIsParsed = {block_is_parsed}"
                )
            });
            parse_block(block);

            let block_is_stubbed = expect_hook(hooks.should_create_stub(block));

            let mut stubbed_elements = Vec::new();
            for element in block.descendants().skip(1) {
                if expect_hook(hooks.should_create_stub(&element)) {
                    stubbed_elements.push(element);
                }
            }
            let contains_stubbed_elements = !stubbed_elements.is_empty();

            // Macros can contain any tokens, so our heuristic can give false-positives; allow them
            let parsing_allowed = contains_stubbed_elements
                || block.descendants().skip(1).any(|it| {
                    [MACRO_CALL, MACRO, MACRO_2]
                        .iter()
                        .any(|kind| it.kind() == kind.raw())
                });

            if block_is_parsed {
                num_parsed_blocks += 1;
                check(parsing_allowed, &|| {
                    format!(
                        "Expected NOT parsed block after stub tree building: `{}`",
                        block.text()
                    )
                });
                if contains_stubbed_elements {
                    check(block_is_stubbed, &|| {
                        format!(
                            "Expected `block.elementType.shouldCreateStub` returning `true` \
                             (b/c the block contains stubbed elements), got `false` for block: `{}`",
                            block.text()
                        )
                    });
                }
            } else {
                check(!contains_stubbed_elements, &|| {
                    format!(
                        "Expected PARSED block after stub tree building: `{}`\n\
                         Because it contains elements that should be stubbed: {}",
                        block.text(),
                        stubbed_elements
                            .iter()
                            .map(|it| format!("`{}`", it.text()))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                });
                check(!block_is_stubbed, &|| {
                    format!(
                        "Expected `block.elementType.shouldCreateStub` returning `false` \
                         (b/c the block is not parsed), got `true` for block: `{}`",
                        block.text()
                    )
                });
            }
        }

        // Check stubs are the same after full reparse
        let stub2 = RsStubBuilder::build(&root);
        assert_eq!(format!("{stub1:?}"), format!("{stub2:?}"), "file: {file}");

        // Checks for proc macros:

        let file_id = fixture.write_file(
            &format!("lazy_block_stubs/{}", file.file_name().unwrap_or("lib.rs")),
            &text,
        );
        let db = fixture.db();
        if let Some(psi_root) = db.rust_syntax(file_id) {
            for node in psi_root.descendants() {
                let Some(item) = AnyRsAttrProcMacroOwner::from_psi_node(PsiNode::new(
                    RsNode::from(node.clone()),
                )) else {
                    continue;
                };
                check(
                    !matches!(
                        item.proc_macro_attribute(db),
                        Some(ProcMacroAttribute::Attr { .. })
                    ),
                    &|| format!("`{}`", node.text()),
                );
            }
        }

        if let Some(payloads) = stub1.payloads::<RsStubPayload>() {
            for payload in payloads {
                if let Some(info) = payload
                    .as_attr_proc_macro_owner()
                    .and_then(|it| it.proc_macro_info())
                {
                    println!("{}", info.stubbed_text);
                    stubbed_proc_macros += 1;
                }
            }
        }
    }

    if stubbed_proc_macros > 200 {
        panic!(
            "Found too large number of attr proc macros in stdlib: {stubbed_proc_macros}. \
             This likely means that some new built-in attrs should be added to `RS_BUILTIN_ATTRIBUTES` list"
        );
    }

    println!(
        "Blocks: {num_blocks}, parsed: {num_parsed_blocks} ({}%)",
        (num_parsed_blocks * 1000 / num_blocks.max(1)) as f64 / 10.0
    );
    println!("Stubbed proc macros: {stubbed_proc_macros}");
}

fn is_function_body(block: &SyntaxNode) -> bool {
    block
        .parent()
        .is_some_and(|parent| parent.kind() == FUNCTION.raw())
}

/// `(node as LazyParseableElement).isParsed`.
fn is_parsed(block: &SyntaxNode) -> bool {
    !block.green().is_unparsed_lazy()
}

/// `TreeUtil.ensureParsed(block.node)`.
fn parse_block(block: &SyntaxNode) {
    block.descendants().for_each(drop);
}

/// `SyntaxTraverser.psiTraverser(psi).expand { it !is RsBlock }.filterIsInstance<RsBlock>()`:
/// the blocks not nested in other blocks, found without parsing any block.
fn blocks_outside_of_blocks(root: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut blocks = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        if node.kind() == BLOCK.raw() {
            blocks.push(node);
            continue;
        }
        let children: Vec<SyntaxNode> = node.children().collect();
        stack.extend(children.into_iter().rev());
    }
    blocks
}

/// The Rust files below `directory`, skipping directories named in `ignored`.
fn collect_rust_files(directory: &Utf8Path, ignored: &[&str]) -> Vec<Utf8PathBuf> {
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
            && let Ok(path) = Utf8PathBuf::from_path_buf(entry.into_path())
        {
            files.push(path);
        }
    }
    files
}
