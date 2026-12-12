# rover-ide integration notes

Naming and placement decisions that differ from the Kotlin sources.

## Platform APIs added to `framework`
- `framework::surround`: `Surrounder` / `SurroundDescriptor` (IntelliJ `lang.surroundWith`).
  Method names follow the Java methods (`get_template_description`, `get_elements_to_surround`,
  `get_surrounders`). Elements are `SyntaxElement`s (statement ranges include comments and
  whitespace); `is_applicable` takes `db` because expression surrounders check types. The file is
  `RsFile`. Expression surrounders get `Surrounder` from the blanket impl over
  `RsExpressionSurrounderBase`; statement surrounders implement it directly.
- `framework::suggested_refactoring`: headless `com.intellij.refactoring.suggested`
  (`Signature`, `Parameter`, `SuggestedRefactoringState`, `SuggestedRefactoringData` as an enum
  of `SuggestedRenameData` / `SuggestedChangeSignatureData`, the support/availability/execution/
  state-changes traits, `SignaturePresentationBuilder`, `TextFragment`). Kotlin's `Any` parameter
  ids are `ParameterId` (fresh ids from `ParameterId::fresh()`). Not glob re-exported because
  `Parameter`, `Signature` and `Effect` are too generic for `framework::*`.

## Cross-package agreements
- `PostfixTemplateProvider` lives in `template::postfix::rs_postfix_template_provider`.
- `ASTBlock` (in `formatter::rs_formatting_model_builder`) returns `&SyntaxElement`; the three
  formatter blocks implement it.
- `RsAlignmentStrategy` is a trait; strategies are passed as `Box<dyn RsAlignmentStrategy>`.
- `RsCodeFoldingSettings::set_collapsible_one_line_methods` takes `&mut self` (CONVENTIONS §2.1).
- Check-match inspections implement `RsLocalInspectionTool` (not `LocalInspection` directly);
  `RsLintInspection::get_lint` takes no `db`.
- Generate handlers: `BaseGenerateAction::handler` returns `&dyn BaseGenerateHandler`; accessor
  handlers implement only `GenerateAccessorHandler` (with `dialog_title`) and get
  `BaseGenerateHandler` from its blanket impl; `perform_refactoring`/`generate_accessors` take a
  `RefactoringContext`.
- Move processors carry the `'db` lifetime of `RsMoveCommonProcessor<'db>` and report
  `RsMoveError`.
- Runconfig: `PsiElementOrDirectory` is an alias of `command::ContextElement` (variants `Node`,
  `Directory`). `CargoRunConfigurationProducer` methods take no `db` (it is in
  `ConfigurationContext`). The `findCargoProject` overloads are `find_cargo_project_list` /
  `find_cargo_project_string`. Console filters take no `db` on construction, so
  `create_filters(cargo_project)` has no `db` parameter; `create_cargo_command_run_configuration`
  takes `db` (the configuration constructor needs it).
- `runconfig::target::utils` ports only `BuildTarget`; IntelliJ target environments (remote run
  targets, `startProcess`) have no Rover counterpart.

## Format strings
- `annotator::format::format_parser` (private) is the diagnostic parser of format macros: it
  parses every format specifier (`ParseContext`, `FormatParameter`, `parse_parameters`,
  `check_syntax_errors`, `build_parameters`, `RsFormatMacroArg::name`) for
  `RsFormatMacroAnnotator` and its quick fixes.
- `rover_core::macros::builtin::format_parser` is a different, lighter layer: it only scans
  format strings for the names they reference and capture (`scan_format_string`,
  `named_references`, `format_captures`) for name resolution. The two are not duplicates and stay
  separate.
