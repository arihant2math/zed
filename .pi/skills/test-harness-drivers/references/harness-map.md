# Harness file map

Read this to find where a `myFixture.*` call, a Kotlin `*TestBase`, or a platform action is emulated.
Generated from each file's module docs; line counts as of wave 13.

Contents: `rover-test-harness/src` (generic harness, no engine dependency beyond hooks) ·
`rover-tests/src/engine` (platform glue implemented with the real engine) · lookup recipes.

Engine-facing seam: `TestEngineHooks` in `rover-test-harness/src/hooks.rs` (about a hundred hook methods, each
defaulting to `HookError::Unwired`). `rover-tests/src/engine.rs` implements them as `RoverEngine` and
delegates to the per-topic files below.

## `rover/crates/rover-test-harness/src/`

- `corpus.rs` (810 lines): The supervised runner of the extracted test corpus: every test method runs in a worker process on a fresh thread, panics are caught, and a supervisor kills workers exceeding the per-test timeout or memory limit, so a...
- `descriptors.rs` (925 lines): ports `RustProjectDescriptors.kt`.
- `editor_highlighter.rs` (196 lines): The lexer-based highlighter of an editor, the platform's `LexerEditorHighlighter`: the highlighting tokens of the document, updated incrementally on document changes by restarting the Rust highlighting lexer at a...
- `file_tree.rs` (673 lines): ports `FileTree.kt`.
- `fixture.rs` (1963 lines): ports `RsTestBase.kt`. `RsTestBase` as a builder of test configurations (the JUnit annotations become builder calls) and [`TestFixture`], the per-test project: a database with an in-memory VFS, a test Cargo project from a...
- `golden.rs` (512 lines): External golden fixtures from `src/test/resources` of intellij-rust and serializers producing the same text as IntelliJ: `DebugUtil.psiToString` for syntax trees, `LexerTestCase.printTokens` for tokens and...
- `harness.rs` (6804 lines): ports many `*TestBase.kt` files (see its header). Typed test bases mirroring the high-volume intellij-rust `*TestBase` classes.
- `hooks.rs` (1671 lines): The seam between the harness and the semantic engine.
- `json_runner.rs` (4293 lines): The data-driven runner of the extracted intellij-rust test corpus in `rover/testdata/intellij/`: literal test methods run directly from JSON through drivers keyed by test base class and callee, with their annotations...
- `kotlin_dsl.rs` (624 lines): A reader of the Kotlin builder DSLs test methods pass as lambdas, like `fileTree { dir("src") { rust("main.rs", """...""") } }`: a block of call chains whose arguments are string literals (with...
- `lib.rs` (30 lines): The intellij-rust test harness: `RsTestBase` fixtures with inline markers and multi-file trees, project descriptors with a prebuilt standard library, golden fixture serializers, the data-driven runner of the...
- `markers.rs` (1075 lines): Inline test markers: carets and selections, `//^` and `//X` element markers, XML highlighting tags, inlay hint and folding markup.
- `mock_server.rs` (229 lines): ports `MockServerFixture.kt`.
- `rainbow.rs` (147 lines): `CodeInsightTestFixture.testRainbow`: rainbow highlighting rendered as `<rainbow>` tags.
- `real_project.rs` (411 lines): ports `RsRealProjectTestBase.kt`. Tests on real-world Cargo projects cloned next to the test data: the project is copied into the directory of a [`ToolchainFixture`] and loaded with Cargo.
- `runconfig.rs` (183 lines): ports `RunConfigurationTestBase.kt`. Running Cargo commands of run configurations in toolchain tests: creating configurations from the context, executing them and inspecting their output and test tree.
- `stdlib_cache.rs` (513 lines): Process-global caches of the expensive parts of project descriptors: the toolchain, the standard library parsed and stub-indexed once per test binary, and the compiled `test-proc-macros` package.
- `suggested_refactoring.rs` (547 lines): ports `RsSuggestedRefactoringTest.kt`.
- `test_wrapping.rs` (343 lines): ports `TestWrapping.kt`.
- `toolchain.rs` (680 lines): ports `RsWithToolchainTestBase.kt`. `RsWithToolchainTestBase`: tests running the real Cargo.
- `undo.rs` (135 lines): The undo history of the test editor: the part of the platform `UndoManager` the tests drive through `$Undo` and `$Redo`.
- `usage_view.rs` (119 lines): `CodeInsightTestFixture.getUsageViewTreeTextRepresentation`: the tree of the usage view of find usages, grouped by usage type and file, rendered one node per line.
- `util.rs` (500 lines): ports `TestCase.kt`. Small helpers shared by the whole harness: Kotlin string functions the fixtures rely on, test data locations, assertions and Cargo project accessors.
- `xml.rs` (375 lines): The XML of IntelliJ's persisted component states: a minimal element tree read and written like JDOM (`elementFromXmlString`, `toXmlString`), and the bean binding of `XmlSerializer` between `<option name=".."...

## `rover/crates/rover-tests/src/engine/`

- `attributes.rs` (90 lines): Attribute owners: `ProcMacroAttributeTest.findItemWithAttrs` and what the test checks of the found item.
- `change_signature.rs` (279 lines): The change signature refactoring as `RsChangeSignatureTest` drives it: the mocked dialog of `withMockChangeFunctionSignature` modifies the `RsChangeFunctionSignatureConfig` directly, then...
- `comment.rs` (566 lines): The `CommentByLineComment` and `CommentByBlockComment` actions, IntelliJ's `CommentByLineCommentHandler` and `CommentByBlockCommentHandler` for one caret, driving the self-managing Rust commenter.
- `completion.rs` (398 lines): Basic completion and lookup item selection, what `CodeCompletionHandlerBase` does: the contributors run on a copy of the file (or of the code fragment) with the dummy identifier inserted at the caret.
- `console.rs` (65 lines): The fold regions of a Rust console, the way `ConsoleViewImpl.updateFoldings` computes them with the `ConsoleFolding` extensions when printed text is flushed to the console editor.
- `dfa.rs` (123 lines): Data flow analysis, as checked by `RsControlFlowGraphTest`, `RsMemoryCategorizationTest` and `RsLivenessTest`.
- `editing.rs` (1664 lines): Editing: formatting, surround-with and refactorings, driven the way the IntelliJ actions drive the Rust extensions.
- `highlight.rs` (845 lines): Highlighting with annotators and inspections, and the quick fixes and intentions available at the caret: what `CodeInsightTestFixture.checkHighlighting`, `getAvailableIntentions` and `launchAction` do.
- `highlight_usages.rs` (124 lines): `HighlightUsagesHandler.invoke`: the highlighting of the usages of the element at the caret by the first `highlightUsagesHandlerFactory` with a handler, of the usages of the symbol at the caret, or of the word at the...
- `incremental.rs` (101 lines): Values cached across edits must not hand out nodes of an earlier version of a file.
- `join_lines.rs` (383 lines): The `EditorJoinLines` action, IntelliJ's `JoinLinesHandler`, driving the Rust raw and non-raw join lines handlers.
- `live_templates.rs` (1042 lines): Live templates expanded by Tab, the way `TemplateManagerImpl` finds the template whose key precedes the caret and `TemplateState` inserts it: variable values, indentation, reformatting and the tab stops of the...
- `local_analysis.rs` (398 lines): Edits inside function bodies stay local to the body: they don't change the Rust structure, and the macro calls of the body are neither expanded nor parsed again.
- `mir_dataflow.rs` (181 lines): ports `MirDataflowTestBase.kt`.
- `mir_pretty_printer.rs` (936 lines): ports `MirPrettyPrinter.kt`.
- `move_element.rs` (164 lines): The `MoveElementLeft` and `MoveElementRight` actions, IntelliJ's `MoveElementLeftRightActionHandler` driving `RsMoveLeftRightHandler`.
- `navigation.rs` (405 lines): Navigation actions: finding the element at the caret the way `TargetElementUtil` does with the Rust target element evaluator, and moving the caret to navigation targets.
- `paste.rs` (185 lines): `EditorCopy` and `EditorPaste`: the platform `CopyHandler` and `PasteHandler` running the Rust copy-paste post-processors.
- `postfix.rs` (225 lines): Postfix templates, the way `PostfixLiveTemplate` drives them: the template key before the caret, the applicability check on a copy of the file without the key and the expansion of the key by Tab.
- `postfix_storage.rs` (493 lines): The custom postfix templates of the application, IntelliJ's `PostfixTemplateStorage`, the templates available to a provider and the round trip of a template through its persisted state.
- `presentation.rs` (682 lines): Presentation: line markers, inlay hints, folding, structure view and documentation, the way the IntelliJ daemon and views collect them from the Rust extensions.
- `project.rs` (442 lines): Project setup: the engine services of a fresh fixture, macro expansion and testmarks.
- `rainbow.rs` (164 lines): Rainbow highlighting: the infos of `RsRainbowVisitor` colored the way `RainbowVisitor.getInfo` picks colors with `UsedColors`.
- `rename.rs` (76 lines): Rename: `myFixture.renameElement(myFixture.elementAtCaret, newName)`, a `RenameProcessor` running the Rust rename processor without a dialog.
- `resolve.rs` (742 lines): Name resolution: `findElementWithDataAndOffsetInEditor<RsReferenceElement>` followed by `reference.resolve()`/`multiResolve()`, and the `//X` targets of resolve tests.
- `run_configurations.rs` (378 lines): The configurations `ConfigurationContext.configurationsFromContext` finds for an element or for selected files, created from the template configuration and written like `RunnerAndConfigurationSettingsImpl.writeScheme`.
- `runconfig.rs` (682 lines): Run configurations: creating them from the context with the producers, and running their Cargo commands the way the IDE does, with the test console for test runs and the build tool window for builds.
- `select_word.rs` (174 lines): The `EditorSelectWord` action, IntelliJ's `SelectWordHandler`: extends the selection to the smallest range of the word selection handlers that strictly contains it.
- `ssr.rs` (850 lines): `SSBasedInspection`: the structural search inspection of the platform, which reports every match of its search configurations.
- `stubs.rs` (115 lines): The stub element types seen node by node: `IStubElementType.shouldCreateStub` and `RsFileStub.Type.builder.skipChildProcessingWhenBuildingStubs`, evaluated for any node of a fully parsed tree instead of during the...
- `suggested_refactoring.rs` (1026 lines): Suggested refactorings, IntelliJ's `SuggestedRefactoringChangeListener`, `SuggestedRefactoringChangeCollector`, `SuggestedRefactoringIntentionContributor` and `performSuggestedRefactoring`: the edits of a test are...
- `tab_out.rs` (187 lines): The tab-out scopes of the editors, IntelliJ's `TabOutScopesTrackerImpl`: the scopes between paired braces and quotes inserted while typing or completing, which the `BraceOrQuoteOut` action moves the caret out of.
- `text_occurrences.rs` (241 lines): The usages of a renamed element in comments and string literals, the ones `RenameUtil .findUsages` adds with `searchInStringsAndComments` through `TextOccurrencesUtilBase .processUsagesInStringsAndComments`.
- `todo.rs` (411 lines): TODO items the way the platform finds them: `PsiTodoSearchHelper.findTodoItemsLight` runs the `IndexPatternSearch` executors, `IndexPatternSearcher` over the comments of the file and [`RsTodoSearcher`] over its...
- `toml_unresolved_reference.rs` (64 lines): The TOML plugin's `TomlUnresolvedReferenceInspection`: unresolved file references in string literals, with the messages of the platform's `FileReference`.
- `types.rs` (399 lines): Type inference, as checked by `RsTypificationTestBase`.
- `typing.rs` (1449 lines): Typing, the way `myFixture.type` drives the IntelliJ platform: `TypedHandler` with its paired brace and quote handling, and `EnterHandler` with the Enter handler delegates and the smart indent, running the Rust typed...
- `web_references.rs` (169 lines): Web references of string literals: the platform's `HyperlinkAnnotator`, which highlights them, the web references of TOML string literals, and `PsiFile.findReferenceAt` for them.

## Lookup recipes

- Which driver runs a class: `grep -rn '"RsFooTestBase"' rover/crates/rover-tests/src rover/crates/rover-test-harness/src`
  (drivers are keyed by the class or any base class in `base_classes` of the fixture JSON).
- Which hook a driver calls: drivers go through `fixture.hooks()`; find the
  implementation with `grep -n 'fn <hook_name>' rover/crates/rover-tests/src/engine.rs rover/crates/rover-tests/src/engine/*.rs`.
- Which Kotlin test base a typed base mirrors: `grep -n 'Ported from' rover/crates/rover-test-harness/src/harness.rs`.
- Hand-written regression tests (not from the corpus) use the same bases with `.hooks(Arc::new(RoverEngine::new()))`,
  e.g. `rover/crates/rover-tests/src/diagnostic_attribute_tests.rs`.
