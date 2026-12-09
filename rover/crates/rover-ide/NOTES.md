# rover-ide integration notes

Naming and placement decisions made while integrating the package skeletons.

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

## Shims for missing upstream items
- `annotator::format::format_parser` (private): stands in for
  `rover_core::macros::builtin::format_parser` (format string parsing types and
  `parse_parameters` / `build_parameters` / `check_syntax_errors`, `RsFormatMacroArg::name`).
- `runconfig::completion::cargo_command_completion_provider::CARGO_ICON` uses `RsIcons::RUST`
  until `rover_base::icons` gains a Cargo icon.
