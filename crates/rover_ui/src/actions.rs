//! Actions for the Rover panels, modals, refactorings and editor commands.

use gpui::actions;

actions!(
    rover,
    [
        // Cargo panel
        /// Toggles the Cargo workspace and features panel.
        ToggleCargoPanel,
        /// Re-reads all attached Cargo projects.
        RefreshCargoProjects,
        /// Attaches a `Cargo.toml` to the workspace.
        AttachCargoToml,
        /// Detaches the selected Cargo project.
        DetachCargoProject,
        /// Expands all nodes in the Cargo panel.
        ExpandAllCargoNodes,
        /// Collapses all nodes in the Cargo panel.
        CollapseAllCargoNodes,
        /// Enables every feature of the selected package.
        EnableAllFeatures,
        /// Disables every feature of the selected package.
        DisableAllFeatures,
        /// Runs, tests or builds the selected Cargo target.
        RunCargoTarget,
        /// Opens the `Cargo.toml` of the selected Cargo project.
        OpenCargoToml,
        /// Opens the crate root of the selected Cargo target.
        OpenCrateRoot,
        /// Opens the Configure features picker for the current `Cargo.toml`.
        ConfigureCargoFeatures,
        // External linter
        /// Toggles running the external linter while typing.
        ToggleRunExternalLinterOnTheFly,
        /// Switches the external linter to `cargo check`.
        UseCargoCheck,
        /// Switches the external linter to Clippy.
        UseClippy,
        /// Runs the external linter now.
        RunExternalLinter,
        /// Cancels the running external linter.
        CancelExternalLinter,
        /// Clears the diagnostics produced by the external linter.
        ClearLinterDiagnostics,
        /// Opens the settings focused on `lsp.rover`.
        OpenRoverSettings,
        // Macro expansion
        /// Shows the recursive expansion of the macro at the cursor.
        ShowRecursiveMacroExpansion,
        /// Shows the single-step expansion of the macro at the cursor.
        ShowSingleStepMacroExpansion,
        // New crate, file and project
        /// Creates a new Cargo crate in the selected directory.
        NewCargoCrate,
        /// Creates a new Rust project.
        NewRustProject,
        /// Adds a user-defined project template.
        AddUserTemplate,
        /// Creates a new Rust file next to the current one.
        NewRustFile,
        // REPL
        /// Toggles the Rust REPL panel.
        ToggleRustReplPanel,
        /// Starts a Rust REPL session.
        StartRustRepl,
        /// Executes the code in the REPL input.
        ExecuteRustRepl,
        /// Restarts the Rust REPL session.
        RestartRustRepl,
        /// Stops the Rust REPL session.
        StopRustRepl,
        /// Clears the REPL output.
        ClearRustRepl,
        /// Shows or hides the REPL variables pane.
        ToggleRustReplVariables,
        // Interactive refactorings
        /// Changes the signature of the function at the cursor.
        ChangeSignature,
        /// Extracts the selected code into a function.
        ExtractFunction,
        /// Inlines the function, type alias, variable or constant at the cursor.
        Inline,
        /// Moves top-level items to another file.
        MoveItems,
        /// Moves files or directories to another directory.
        MoveFiles,
        /// Extracts the selected members into a trait.
        ExtractTrait,
        /// Extracts the selected fields into a new struct.
        ExtractStructFields,
        /// Generates a constructor for the struct at the cursor.
        GenerateConstructor,
        /// Generates getters for the fields of the struct at the cursor.
        GenerateGetter,
        /// Generates setters for the fields of the struct at the cursor.
        GenerateSetter,
        /// Implements the missing members of the trait impl at the cursor.
        ImplementMembers,
        /// Introduces a variable for the selected expression.
        IntroduceVariable,
        /// Introduces a constant for the selected expression.
        IntroduceConstant,
        /// Introduces a parameter for the selected expression.
        IntroduceParameter,
        /// Applies the pending suggested refactoring.
        ApplySuggestedRefactoring,
        // Structural search and replace
        /// Opens the structural search and replace modal.
        StructuralSearchReplace,
        // Editor surfaces
        /// Surrounds the selection with a construct chosen from a list.
        SurroundWith,
        /// Shows the type of the expression at the cursor.
        ShowExpressionType,
        /// Joins the selected lines.
        JoinLines,
        /// Moves the statement or element at the cursor up.
        MoveStatementUp,
        /// Moves the statement or element at the cursor down.
        MoveStatementDown,
        /// Moves the element at the cursor left.
        MoveStatementLeft,
        /// Moves the element at the cursor right.
        MoveStatementRight,
        /// Completes the current statement and moves the cursor to the next editing position.
        SmartEnter,
        /// Navigates to the super item of the symbol at the cursor.
        GoToSuper,
        /// Expands the selection to the enclosing syntax node.
        ExpandSelection,
        /// Shrinks the selection to the previous syntax node.
        ShrinkSelection,
        /// Pastes the clipboard JSON as a Rust struct.
        PasteAsRustStruct,
        /// Shares the selection or the current file in the Rust Playground.
        ShareInPlayground,
    ]
);
