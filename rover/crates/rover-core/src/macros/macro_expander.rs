//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpander.kt

use std::sync::{Arc, Weak};

use rover_base::notifications::{LoggingNotificationSink, NotificationSink};
use rover_cargo::project::model::impl_::cargo_project_impl::CargoProjectsServiceImpl;
use rover_cargo::project::settings::{RustProjectSettingsService, toolchain};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsDotExpr, RsExpr, RsExprStmt, RsLetDecl, RsStmt};
use rover_syntax::parser::{create_rust_psi_builder, parse_file_with_origin};
use rover_syntax::red::{SyntaxElement, SyntaxNode, TreeOrigin};

use crate::crate_::CrateRef;
use crate::macros::builtin::BuiltinMacroExpander;
use crate::macros::decl::DeclMacroExpander;
use crate::macros::docs_lowering::DocsLoweringExt;
use crate::macros::errors::MacroExpansionError;
use crate::macros::macro_call_body::MacroCallBody;
use crate::macros::proc::{
    ProcMacroApplicationService, ProcMacroExpander, ProcMacroExpansionError, RsProcMacroData,
};
use crate::macros::range_map::{MappedText, MutableMappedText, RangeMap};
use crate::macros::rs_macro_call_data::RsMacroCallData;
use crate::macros::rs_macro_data::RsMacroData;
use crate::psi::element::PsiNode;
use crate::psi::ext::{AnyRsDocAndAttributeOwner, PsiElementSyntaxElementExt, RsStmtRsExprStmtExt};

/// Expands calls of macros defined by `T`, failing with `E`.
pub trait MacroExpander<T, E> {
    /// Expands `call` with the macro `def`, returning the expansion text and the mapping of its
    /// ranges to the call body.
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &T,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), E>;
}

/// Expands calls of macros of any kind by dispatching to the expander of the kind.
pub struct FunctionLikeMacroExpander {
    decl: DeclMacroExpander,
    proc: ProcMacroExpander,
    builtin: BuiltinMacroExpander,
}

impl FunctionLikeMacroExpander {
    pub fn new(
        decl: DeclMacroExpander,
        proc: ProcMacroExpander,
        builtin: BuiltinMacroExpander,
    ) -> FunctionLikeMacroExpander {
        FunctionLikeMacroExpander {
            decl,
            proc,
            builtin,
        }
    }

    /// The expander of macro calls in `crate_`: procedural macros are expanded with the
    /// toolchain of the Cargo project of the crate.
    pub fn for_crate(db: &RoverDb, crate_: &CrateRef) -> FunctionLikeMacroExpander {
        let toolchain = db
            .try_service::<RustProjectSettingsService>()
            .and_then(|settings| toolchain(&settings));
        let cargo_project = crate_.cargo_project();
        let rustc_version = cargo_project
            .as_ref()
            .and_then(|it| it.rustc_info())
            .and_then(|it| it.real_version.as_ref())
            .map(|it| &it.semver);
        let proc_macro_expander_path = cargo_project
            .as_ref()
            .and_then(|it| it.proc_macro_expander_path())
            .map(|it| it.as_std_path());
        FunctionLikeMacroExpander::new(
            DeclMacroExpander::new(),
            ProcMacroExpander::for_cargo_project(
                &ProcMacroApplicationService::get_instance(db),
                toolchain,
                rustc_version,
                proc_macro_expander_path,
            )
            .with_notifications(notification_sink(db)),
            BuiltinMacroExpander::new(Weak::new()).with_crate(crate_.clone()),
        )
    }
}

/// Where notifications about the project are shown to the user.
fn notification_sink(db: &RoverDb) -> Arc<dyn NotificationSink> {
    db.try_service::<dyn NotificationSink>()
        .or_else(|| {
            db.try_service::<CargoProjectsServiceImpl>()
                .map(|it| it.notifications().clone())
        })
        .unwrap_or_else(|| Arc::new(LoggingNotificationSink))
}

impl MacroExpander<RsMacroData, MacroExpansionError> for FunctionLikeMacroExpander {
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &RsMacroData,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), MacroExpansionError> {
        match def {
            RsMacroData::Decl(def) => self
                .decl
                .expand_macro_as_text_with_err(db, def, call)
                .map_err(MacroExpansionError::from),
            RsMacroData::Proc(def) => self
                .proc
                .expand_macro_as_text_with_err(db, def, call)
                .map_err(MacroExpansionError::from),
            RsMacroData::Builtin(def) => self
                .builtin
                .expand_macro_as_text_with_err(db, def, call)
                .map_err(MacroExpansionError::from),
        }
    }
}

/// Lowers doc comments of the call body to `#[doc]` attributes and expands the call with
/// [`ProcMacroExpander::expand_lowered_macro_as_text_with_err`]. Function-like calls fail with
/// [`ProcMacroExpansionError::ProcMacroExpansionIsDisabled`] unless function-like proc macro
/// expansion is enabled; attribute macro items are fixed up first if requested.
impl MacroExpander<RsProcMacroData, ProcMacroExpansionError> for ProcMacroExpander {
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &RsProcMacroData,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), ProcMacroExpansionError> {
        if matches!(call.macro_body, MacroCallBody::FunctionLike { .. })
            && !ProcMacroApplicationService::is_function_like_enabled()
        {
            return Err(ProcMacroExpansionError::ProcMacroExpansionIsDisabled);
        }

        let (macro_call_body_text, attr_text) = match &call.macro_body {
            MacroCallBody::FunctionLike { text } => (MappedText::single(text.clone(), 0), None),
            MacroCallBody::Derive { item } => (item.clone(), None),
            MacroCallBody::Attribute {
                item,
                attr,
                fixup_rust_syntax_errors,
            } => {
                let item = if *fixup_rust_syntax_errors {
                    fixup_rust_syntax_errors_in(db, item)
                } else {
                    item.clone()
                };
                (item, Some(attr))
            }
        };
        let (macro_call_body_lowered, ranges_lowering) =
            create_rust_psi_builder(&macro_call_body_text.text).lower_doc_comments_to_psi_builder();
        let lowered_macro_call_body_ranges = macro_call_body_text.ranges.map_all(&ranges_lowering);
        self.expand_lowered_macro_as_text_with_err(
            def,
            macro_call_body_lowered,
            &lowered_macro_call_body_ranges,
            attr_text,
            &call.env,
        )
    }
}

const FIXUP_PLACEHOLDER: &str = "__ij__fixup";

/// Attribute proc macros usually expect a correct Rust syntax passed as an input, but in an IDE
/// a user usually has invalid syntax, especially during typing.
/// This function tries to fix up the syntax in the input.
fn fixup_rust_syntax_errors_in(db: &RoverDb, macro_call_body_text: &MappedText) -> MappedText {
    let file = parse_file_with_origin(&macro_call_body_text.text, TreeOrigin::synthetic());
    let Some(item) = file
        .syntax_node()
        .first_child_or_token()
        .and_then(SyntaxElement::into_node)
        .filter(|it| AnyRsDocAndAttributeOwner::can_cast(it.kind()))
    else {
        return macro_call_body_text.clone();
    };

    let mut sb = MutableMappedText::new(macro_call_body_text.text.len());
    fixup_node(db, &item, &mut sb);

    if sb.len() == macro_call_body_text.text.len() {
        macro_call_body_text.clone()
    } else {
        let MappedText { text, ranges } = sb.into_mapped_text();
        MappedText::new(text, macro_call_body_text.ranges.map_all(&ranges))
    }
}

fn fixup_element(db: &RoverDb, element: &SyntaxElement, sb: &mut MutableMappedText) {
    match element {
        SyntaxElement::Token(token) => {
            sb.append_mapped(token.text(), token.text_range().start().into());
        }
        SyntaxElement::Node(node) => fixup_node(db, node, sb),
    }
}

fn fixup_children(db: &RoverDb, node: &SyntaxNode, sb: &mut MutableMappedText) {
    for child in node.children_with_tokens() {
        fixup_element(db, &child, sb);
    }
}

fn fixup_node(db: &RoverDb, node: &SyntaxNode, sb: &mut MutableMappedText) {
    let kind = node.kind();
    if kind == SyntaxKind::DOT_EXPR.raw() {
        fixup_children(db, node, sb);
        if let Some(dot_expr) = RsDotExpr::cast(node.clone())
            && dot_expr.field_lookup().is_none()
            && dot_expr.method_call().is_none()
        {
            sb.append_unmapped(FIXUP_PLACEHOLDER);
        }
    } else if RsExpr::can_cast(kind) {
        if has_error_to_handle(&SyntaxElement::Node(node.clone())) {
            sb.append_unmapped(FIXUP_PLACEHOLDER);
        } else {
            fixup_children(db, node, sb);
        }
    } else if kind == SyntaxKind::EXPR_STMT.raw() {
        fixup_children(db, node, sb);
        if let Some(stmt) = RsExprStmt::cast(node.clone())
            && stmt.semicolon().is_none()
            && PsiNode::new(stmt).needs_semicolon(db)
            && SyntaxElement::Node(node.clone())
                .get_next_non_comment_sibling()
                .is_some_and(|it| RsStmt::can_cast(it.kind()))
        {
            sb.append_unmapped(";");
        }
    } else if kind == SyntaxKind::LET_DECL.raw() {
        fixup_children(db, node, sb);
        if RsLetDecl::cast(node.clone()).is_some_and(|it| it.semicolon().is_none()) {
            sb.append_unmapped(";");
        }
    } else {
        fixup_children(db, node, sb);
    }
}

fn has_error_to_handle(element: &SyntaxElement) -> bool {
    let SyntaxElement::Node(node) = element else {
        return false;
    };
    node.kind() != SyntaxKind::DOT_EXPR.raw()
        && node.children_with_tokens().any(|child| {
            child.kind() == SyntaxKind::ERROR.raw()
                || !RsExpr::can_cast(child.kind()) && has_error_to_handle(&child)
        })
}
