//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacroCall.kt

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::openapiext::{UtilsVirtualFileExt, is_unit_test_mode};
use rover_base::stdext::HashCode;
use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::Key;
use rover_cargo::project::settings::{RustProjectSettingsService, toolchain};
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::toolchain::suggest;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsLitExpr, RsMacroCall, RsMacroExpr, RsStmt};
use rover_syntax::literal::MacroBraces;
use rover_syntax::ptr::NodeKey;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_set::TokenSet;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::macros::rs_expanded_element::RsExpandedElementPsiElementExt;
use crate::macros::{MacroExpansionContext, MacroExpansionRsMacroCallExt};
use crate::psi::element::{AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    AnyRsMacroDefinitionBase, RsDocAndAttributeOwnerExt, RsElementExt, RsEnvMacroArgumentExt,
    RsLitExprExt, RsModificationTrackerOwner, RsPossibleMacroCallExt, RsReferenceElement,
    RsReferenceElementBase,
};
use crate::psi::rs_file::RsFile;
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::stubs::stub_implementations::{RsLitExprStub, RsStubNode, RsStubPayload};

/// The state of a macro call that outlives the handles to it: its modification tracker and
/// the body hash cached for the value of the tracker.
#[derive(Default)]
struct MacroCallState {
    tracker: Arc<AtomicModificationCounter>,
    body_hash: Mutex<Option<(u64, Option<HashCode>)>>,
}

type MacroCallStates = Mutex<FxHashMap<NodeKey, Arc<MacroCallState>>>;

static MACRO_CALL_STATES: Key<MacroCallStates> = Key::new("MACRO_CALL_STATES");

impl PsiNode<RsMacroCall> {
    /// A macro call whose syntax tree is not loaded has not been modified since its file was
    /// parsed, so it has the default state.
    fn state(&self, db: &RoverDb) -> Arc<MacroCallState> {
        let Some(syntax) = self.loaded_syntax(db) else {
            return Arc::default();
        };
        let states = syntax
            .tree_root()
            .user_data()
            .get_or_insert_with(&MACRO_CALL_STATES, Default::default);
        states.lock().entry(self.node_key()).or_default().clone()
    }
}

impl RsModificationTrackerOwner for PsiNode<RsMacroCall> {
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter> {
        self.state(db).tracker.clone()
    }

    /// Increments the local counter; a change inside an `include!` call is a structure
    /// modification.
    fn inc_modification_count(&self, db: &RoverDb, _element: &PsiNode<RsNode>) -> bool {
        self.modification_tracker(db).increment();
        let is_structure_modification = self
            .ancestors_of_type::<PsiNode<RsMacroCall>>(db)
            .any(|call| call.macro_name(db) == "include");
        !is_structure_modification
    }
}

/// The element types of macro call arguments.
const MACRO_ARGUMENT_TYPES: TokenSet = TokenSet::new(&[
    SyntaxKind::MACRO_ARGUMENT.raw(),
    SyntaxKind::FORMAT_MACRO_ARGUMENT.raw(),
    SyntaxKind::ASSERT_MACRO_ARGUMENT.raw(),
    SyntaxKind::EXPR_MACRO_ARGUMENT.raw(),
    SyntaxKind::VEC_MACRO_ARGUMENT.raw(),
    SyntaxKind::CONCAT_MACRO_ARGUMENT.raw(),
    SyntaxKind::ENV_MACRO_ARGUMENT.raw(),
    SyntaxKind::ASM_MACRO_ARGUMENT.raw(),
]);

pub trait RsMacroCallExt {
    /// The name of the called macro, empty if the path has no name.
    fn macro_name(&self, db: &RoverDb) -> SmolStr;

    /// Whether the call is an item of a module.
    fn is_top_level_expansion(&self, db: &RoverDb) -> bool;

    fn braces_kind(&self, db: &RoverDb) -> Option<MacroBraces>;

    /// The text of the macro argument without the braces.
    fn macro_body(&self, db: &RoverDb) -> Option<String>;

    /// The range of [`RsMacroCallExt::macro_body`] in the file.
    fn body_text_range(&self, db: &RoverDb) -> Option<TextRange>;

    /// The argument of the call, of one of the macro argument element types.
    fn macro_argument_element(&self, db: &RoverDb) -> Option<AnyRsElement>;

    /// The file an `include!` call includes.
    fn find_including_file(&self, db: &RoverDb) -> Option<RsFile>;

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode>;

    fn resolve_to_macro(&self, db: &RoverDb) -> Option<AnyRsMacroDefinitionBase>;

    /// The elements of the expansion, with nested macro calls replaced by their expansions.
    fn expansion_flatten(&self, db: &RoverDb) -> Vec<AnyRsElement>;

    /// Calls `processor` for the elements of the expansion, recursively expanding nested
    /// macro calls that exist after expansion, until it returns `true`.
    fn process_expansion_recursively(
        &self,
        db: &RoverDb,
        processor: &mut dyn FnMut(&AnyRsElement) -> bool,
    ) -> bool;

    /// Replaces an expression or statement macro call by `expr`.
    fn replace_with_expr(&self, db: &RoverDb, editor: &mut SyntaxEditor, expr: &PsiNode<RsExpr>);

    /// Whether the call is the `try!` macro of the standard library.
    fn is_std_try_macro(&self, db: &RoverDb) -> bool;

    /// Whether a language can be injected into the call: it has an argument.
    fn is_valid_host(&self, db: &RoverDb) -> bool;

    /// Replaces the call by a call parsed from `text`.
    fn update_text(&self, db: &RoverDb, editor: &mut SyntaxEditor, text: &str);
}

impl RsMacroCallExt for PsiNode<RsMacroCall> {
    fn macro_name(&self, db: &RoverDb) -> SmolStr {
        self.path(db)
            .and_then(|path| RsReferenceElementBase::reference_name(&path, db))
            .unwrap_or_default()
    }

    fn is_top_level_expansion(&self, db: &RoverDb) -> bool {
        self.parent(db)
            .is_some_and(|parent| AnyRsMod::can_cast(parent.raw_kind()))
    }

    fn braces_kind(&self, db: &RoverDb) -> Option<MacroBraces> {
        let argument = self.macro_argument_element(db)?;
        let first = argument.syntax(db).first_child_or_token()?;
        MacroBraces::from_token(SyntaxKind::from_raw(first.kind())?)
    }

    fn macro_body(&self, db: &RoverDb) -> Option<String> {
        if let Some(stub) = self.stub(db)
            && let Some(RsStubPayload::MacroCall(stub)) = stub.payload::<RsStubPayload>()
        {
            return stub.macro_body.as_deref().map(str::to_owned);
        }
        let text = self.macro_argument_element(db)?.text(db);
        let end = if text.len() == 1 { 1 } else { text.len() - 1 };
        Some(text.get(1..end).unwrap_or_default().to_owned())
    }

    fn body_text_range(&self, db: &RoverDb) -> Option<TextRange> {
        if let Some(stub) = self.stub(db)
            && let Some(RsStubPayload::MacroCall(stub)) = stub.payload::<RsStubPayload>()
        {
            return stub.body_text_range();
        }
        let range = self.macro_argument_element(db)?.text_range();
        let end_trim = if range.len() == TextSize::new(1) {
            0
        } else {
            1
        };
        Some(TextRange::new(
            range.start() + TextSize::new(1),
            range.end() - TextSize::new(end_trim),
        ))
    }

    fn macro_argument_element(&self, db: &RoverDb) -> Option<AnyRsElement> {
        self.syntax(db)
            .children()
            .find(|child| MACRO_ARGUMENT_TYPES.contains(child.kind()))
            .and_then(|child| AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(child))))
    }

    fn find_including_file(&self, db: &RoverDb) -> Option<RsFile> {
        if self.macro_name(db) != "include" {
            return None;
        }
        let path = self.include_macro_argument(db)?.expr(db)?.value(db)?;
        let call = self
            .find_macro_call_expanded_from(db)
            .map_or_else(|| self.psi(), |call| call.psi());
        let file_id = call
            .containing_file(db)?
            .original_file(db)
            .as_file()?
            .file_id()?;
        let vfs = db.vfs();
        let included = vfs
            .file(file_id)?
            .parent()?
            .find_file_by_maybe_relative_path(&path)?;
        RsFile::from_file_id(db, included.file_id())
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        if let Some(stub) = self.stub(db)
            && let Some(RsStubPayload::MacroCall(stub)) = stub.payload::<RsStubPayload>()
        {
            return stub.body_hash;
        }
        let state = self.state(db);
        let count = state.tracker.get();
        if let Some((cached_count, hash)) = *state.body_hash.lock()
            && cached_count == count
        {
            return hash;
        }
        let hash = self.macro_body(db).map(|body| HashCode::compute(&body));
        *state.body_hash.lock() = Some((count, hash));
        hash
    }

    fn resolve_to_macro(&self, db: &RoverDb) -> Option<AnyRsMacroDefinitionBase> {
        let path = self.path(db)?;
        path.reference(db)?.resolve(db)?.cast()
    }

    fn expansion_flatten(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let mut list = Vec::new();
        self.process_expansion_recursively(db, &mut |it| {
            list.push(it.clone());
            false
        });
        list
    }

    fn process_expansion_recursively(
        &self,
        db: &RoverDb,
        processor: &mut dyn FnMut(&AnyRsElement) -> bool,
    ) -> bool {
        let Some(expansion) = RsPossibleMacroCallExt::expansion(self, db) else {
            return false;
        };
        expansion
            .elements()
            .into_iter()
            .any(|element| process_recursively(db, &element.into(), processor))
    }

    fn replace_with_expr(&self, db: &RoverDb, editor: &mut SyntaxEditor, expr: &PsiNode<RsExpr>) {
        match self.expansion_context(db) {
            MacroExpansionContext::Expr => {
                if let Some(parent) = self.parent(db) {
                    editor.replace(parent.syntax(db), expr.syntax(db));
                }
            }
            MacroExpansionContext::Stmt => {
                let RsStmt::ExprStmt(expr_stmt) = RsPsiFactory::new().create_statement("();")
                else {
                    tracing::error!("`();` is not an expression statement");
                    return;
                };
                let Some(unit) = expr_stmt.expr() else {
                    tracing::error!("`();` has no expression");
                    return;
                };
                editor.replace(unit.syntax().clone(), expr.syntax(db));
                editor.replace(self.syntax(db), expr_stmt.syntax().clone());
            }
            context => {
                tracing::error!(
                    "`replace_with_expr` can only be used for expr or stmt context macros; got {context:?} context"
                );
            }
        }
    }

    fn is_std_try_macro(&self, db: &RoverDb) -> bool {
        self.macro_name(db) == "try"
            && self
                .resolve_to_macro(db)
                .and_then(|definition| definition.containing_cargo_package(db))
                .is_some_and(|package| package.origin() == PackageOrigin::Stdlib)
    }

    fn is_valid_host(&self, db: &RoverDb) -> bool {
        self.macro_argument_element(db).is_some()
    }

    fn update_text(&self, db: &RoverDb, editor: &mut SyntaxEditor, text: &str) {
        let file = RsPsiFactory::new().create_file(text);
        let new_call = file
            .syntax(db)
            .first_child_or_token()
            .and_then(|first| first.as_node().cloned())
            .and_then(RsMacroCall::cast);
        match new_call {
            Some(new_call) => editor.replace(self.syntax(db), new_call.syntax().clone()),
            None => tracing::error!("`{text}` is not a macro call"),
        }
    }
}

/// Calls `processor` for `element`, or for the expansion of `element` if it is a macro call
/// that exists after expansion.
fn process_recursively(
    db: &RoverDb,
    element: &AnyRsElement,
    processor: &mut dyn FnMut(&AnyRsElement) -> bool,
) -> bool {
    match element.cast::<PsiNode<RsMacroCall>>() {
        Some(call) => {
            call.exists_after_expansion_self(db)
                && call.process_expansion_recursively(db, processor)
        }
        None => processor(element),
    }
}

pub trait RsMacroCallRsExprExt {
    /// The string value of a string literal or of a `concat!` or `env!` call of string
    /// literals.
    fn value(&self, db: &RoverDb) -> Option<String>;
}

impl RsMacroCallRsExprExt for PsiNode<RsExpr> {
    fn value(&self, db: &RoverDb) -> Option<String> {
        get_value(db, self, None)
    }
}

/// The value of `expr`. `crate_or_null` is passed to avoid triggering resolve.
fn get_value(
    db: &RoverDb,
    expr: &PsiNode<RsExpr>,
    crate_or_null: Option<&CrateRef>,
) -> Option<String> {
    if let Some(literal) = expr.cast::<RsLitExpr>() {
        return literal.string_value(db);
    }
    let call = expr.cast::<RsMacroExpr>()?.macro_call(db)?;
    match call.macro_name(db).as_str() {
        "concat" => {
            let mut value = String::new();
            for expr in call.concat_macro_argument(db)?.expr_list(db) {
                value.push_str(&get_value(db, &expr, crate_or_null)?);
            }
            Some(value)
        }
        "env" => {
            let literal = call
                .env_macro_argument(db)?
                .variable_name_expr(db)?
                .cast::<RsLitExpr>()?;
            let crate_ = crate_or_null
                .cloned()
                .unwrap_or_else(|| literal.containing_crate(db));
            get_env_value(db, &crate_, literal.string_value(db).as_deref())
        }
        _ => None,
    }
}

/// The value of the compile-time environment variable `name` in `crate_`, `env!`.
fn get_env_value(db: &RoverDb, crate_: &CrateRef, name: Option<&str>) -> Option<String> {
    match name {
        Some("OUT_DIR") => {
            let out_dir = db.file_path(crate_.out_dir()?)?;
            Some(out_dir.as_str().to_owned())
        }
        _ => {
            let value = crate_.env().get(name?)?;
            let toolchain = if is_unit_test_mode() {
                suggest()
            } else {
                db.try_service::<RustProjectSettingsService>()
                    .and_then(|settings| toolchain(&settings))
            };
            toolchain.map(|toolchain| toolchain.to_local_path(value))
        }
    }
}

/// Like [`get_value`], for the expression stub `expr`.
fn get_stub_value(db: &RoverDb, expr: &RsStubNode<'_>, crate_: &CrateRef) -> Option<String> {
    match expr.kind() {
        SyntaxKind::LIT_EXPR => stub_string_value(expr),
        SyntaxKind::MACRO_EXPR => {
            let call = expr.find_child_by_kind(SyntaxKind::MACRO_CALL)?;
            let name = call.path()?.path_stub()?.reference_name.as_deref()?;
            match name {
                "concat" => {
                    let argument = call.find_child_by_kind(SyntaxKind::CONCAT_MACRO_ARGUMENT)?;
                    let mut value = String::new();
                    for expr in argument.children().filter(is_expr_stub) {
                        value.push_str(&get_stub_value(db, &expr, crate_)?);
                    }
                    Some(value)
                }
                "env" => {
                    let argument = call.find_child_by_kind(SyntaxKind::ENV_MACRO_ARGUMENT)?;
                    let variable_name = argument.children().find(is_expr_stub)?;
                    if variable_name.kind() != SyntaxKind::LIT_EXPR {
                        return None;
                    }
                    get_env_value(db, crate_, stub_string_value(&variable_name).as_deref())
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn is_expr_stub(stub: &RsStubNode<'_>) -> bool {
    RsExpr::can_cast(stub.kind().raw())
}

fn stub_string_value(literal: &RsStubNode<'_>) -> Option<String> {
    match literal.payload() {
        RsStubPayload::LitExpr(RsLitExprStub { kind: Some(kind) }) => {
            kind.string_value().map(str::to_owned)
        }
        _ => None,
    }
}

pub trait RsMacroCallRsStubNodeExt {
    /// The path an `include!` call stub includes. `crate_` is passed to avoid triggering
    /// resolve.
    fn get_include_macro_argument(&self, db: &RoverDb, crate_: &CrateRef) -> Option<String>;
}

impl RsMacroCallRsStubNodeExt for RsStubNode<'_> {
    fn get_include_macro_argument(&self, db: &RoverDb, crate_: &CrateRef) -> Option<String> {
        let argument = self.find_child_by_kind(SyntaxKind::INCLUDE_MACRO_ARGUMENT)?;
        let expr = argument.children().find(is_expr_stub)?;
        get_stub_value(db, &expr, crate_)
    }
}
