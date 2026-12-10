//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/IfLetToMatchIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{RsEnumItemExt, RsPatExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlock, RsElseBranch, RsEnumItem, RsExpr, RsIfExpr, RsPat};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

use crate::fixes::add_remaining_arms_fix::{commit_syntax_edit, reformat_ranges};
use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Converts a chain of `if let ... else if let ...` matching the same expression into a `match`.
#[derive(Debug, Clone, Copy, Default)]
pub struct IfLetToMatchIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IfLetToMatchIntentionContext {
    pub if_stmt: PsiNode<RsIfExpr>,
    pub target: PsiNode<RsExpr>,
    pub match_arms: Vec<MatchArm>,
    pub else_body: Option<PsiNode<RsBlock>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MatchArm {
    pub pat: PsiNode<RsPat>,
    pub body: PsiNode<RsBlock>,
}

impl RsElementBaseIntentionAction for IfLetToMatchIntention {
    type Ctx = IfLetToMatchIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.if.let.statement.to.match", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<IfLetToMatchIntentionContext> {
        let mut if_stmt = element.parent_ancestors().find_map(RsIfExpr::cast)?;
        let let_expr = if_stmt
            .condition()
            .and_then(|condition| condition.expr())
            .and_then(|expr| match expr {
                RsExpr::LetExpr(let_expr) => Some(let_expr),
                _ => None,
            });

        // if let Some(value) = x {}
        // ~~~~~~             ~
        // ^ available here   ^ and here
        let is_available_at = |token: Option<SyntaxToken>| token.as_ref() == Some(element);
        if !is_available_at(if_stmt.if_())
            && !is_available_at(let_expr.as_ref().and_then(|it| it.let_()))
            && !is_available_at(let_expr.as_ref().and_then(|it| it.eq()))
        {
            return None;
        }

        // `... else if let Some(value) = x { ... }`: select the upper most `if`
        while let Some(else_branch) = if_stmt.syntax().parent().and_then(RsElseBranch::cast) {
            if_stmt = else_branch.syntax().parent().and_then(RsIfExpr::cast)?;
        }

        Self::extract_if_let_statement_if_any(db, &PsiNode::new(if_stmt), None)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: IfLetToMatchIntentionContext) {
        let db = ctx.db;
        let IfLetToMatchIntentionContext {
            if_stmt,
            target,
            match_arms,
            else_body,
        } = applicable;
        let item = match target.type_(db).kind() {
            TyKind::Adt(adt) => match &adt.item {
                AnyRsStructOrEnumItemElement::EnumItem(item) => Some(item.clone()),
                AnyRsStructOrEnumItemElement::StructItem(_) => None,
            },
            _ => None,
        };
        let option_or_result_pats: Vec<_> = match_arms
            .iter()
            .map(|arm| arm.pat.clone())
            .filter(|pat| is_possible_option_or_result_variant(db, pat))
            .collect();
        let is_irrefutable = match_arms.iter().all(|arm| arm.pat.is_irrefutable(db));

        let mut generated_code = String::from("match ");
        generated_code.push_str(&target.text(db));
        generated_code.push_str(" {");
        for arm in &match_arms {
            generated_code.push('\n');
            generated_code.push_str(&arm.pat.text(db));
            generated_code.push_str(" => ");
            generated_code.push_str(&arm.body.text(db));
        }
        if else_body.is_some()
            || (!is_irrefutable
                && !Self::all_option_or_result_variants_covered(
                    db,
                    item.as_ref(),
                    &option_or_result_pats,
                ))
        {
            generated_code.push('\n');
            generated_code.push_str(&Self::missing_branch(
                db,
                item.as_ref(),
                &option_or_result_pats,
            ));
            generated_code.push_str(" => ");
            match &else_body {
                Some(body) => generated_code.push_str(&body.text(db)),
                None => generated_code.push_str("{}"),
            }
        }
        generated_code.push('}');

        let Some(match_expression) = RsPsiFactory::new().try_create_expression(&generated_code)
        else {
            tracing::error!("cannot create a match expression from `{generated_code}`");
            return;
        };
        let RsExpr::MatchExpr(match_expression) = match_expression else {
            tracing::error!("`{generated_code}` is not a match expression");
            return;
        };
        let old = if_stmt.syntax(db);
        let range = TextRange::at(
            old.text_range().start(),
            match_expression.syntax().text_range().len(),
        );
        let mut editor = SyntaxEditor::new(old.clone());
        editor.replace(old, match_expression.syntax().clone());
        let result = commit_syntax_edit(ctx, editor)
            .and_then(|committed| reformat_ranges(ctx, committed.file_id, &[range]));
        if let Err(error) = result {
            tracing::error!("cannot convert `if let` to `match`: {error}");
        }
    }
}

impl IfLetToMatchIntention {
    /// The pattern of the arm covering everything `pats` don't: the remaining variant of
    /// `Option` or `Result`, `_` otherwise.
    fn missing_branch(
        db: &RoverDb,
        item: Option<&PsiNode<RsEnumItem>>,
        pats: &[PsiNode<RsPat>],
    ) -> String {
        if !item.is_some_and(|item| item.is_std_option_or_result(db)) {
            return "_".to_owned();
        }
        let [pat] = pats else {
            return "_".to_owned();
        };
        match pat_name(db, pat).as_str() {
            "Some" => "None",
            "Ok" => "Err(..)",
            "Err" => "Ok(..)",
            "None" => "Some(..)",
            _ => "_",
        }
        .to_owned()
    }

    /// Extends `ctx` (or starts a new context) with the arm of `iflet` and of the `if let`s
    /// chained to it by `else`.
    fn extract_if_let_statement_if_any(
        db: &RoverDb,
        iflet: &PsiNode<RsIfExpr>,
        ctx: Option<IfLetToMatchIntentionContext>,
    ) -> Option<IfLetToMatchIntentionContext> {
        let if_syntax = iflet.syntax_node(db);
        let RsExpr::LetExpr(let_expr) = if_syntax.condition()?.expr()? else {
            return None;
        };

        let pat = PsiNode::new(let_expr.pat()?);
        let target = PsiNode::new(let_expr.expr()?);
        let if_body = PsiNode::new(if_syntax.block()?);
        let match_arm = MatchArm { pat, body: if_body };

        let mut context = match ctx {
            Some(mut context) => {
                // `if let Some(value) = x { ... } else if let Other(value) = x { ... }`
                if context.target.text(db) != target.text(db) {
                    return None;
                }
                context.match_arms.push(match_arm);
                context
            }
            None => IfLetToMatchIntentionContext {
                if_stmt: iflet.clone(),
                target,
                match_arms: vec![match_arm],
                else_body: None,
            },
        };

        if let Some(else_branch) = if_syntax.else_branch() {
            if let Some(else_if) = else_branch.if_expr() {
                context = Self::extract_if_let_statement_if_any(
                    db,
                    &PsiNode::new(else_if),
                    Some(context),
                )?;
            } else if let Some(block) = else_branch.block() {
                context.else_body = Some(PsiNode::new(block));
            }
        }

        let if_stmt = SyntaxElement::Node(context.if_stmt.syntax(db));
        if !PsiModificationUtil::can_replace(db, &if_stmt) {
            return None;
        }

        Some(context)
    }

    fn all_option_or_result_variants_covered(
        db: &RoverDb,
        item: Option<&PsiNode<RsEnumItem>>,
        pats: &[PsiNode<RsPat>],
    ) -> bool {
        let Some(item) = item.filter(|item| item.is_std_option_or_result(db)) else {
            return false;
        };
        if pats.len() < 2 {
            return false;
        }
        let pat_names: FxHashSet<String> = pats.iter().map(|pat| pat_name(db, pat)).collect();
        let is_option = item
            .known_items(db)
            .option(db)
            .is_some_and(|option| option.node_key() == item.node_key());
        let all_variant_names: [&str; 2] = if is_option {
            ["Some", "None"]
        } else {
            ["Ok", "Err"]
        };
        pat_names.len() == all_variant_names.len()
            && all_variant_names
                .iter()
                .all(|name| pat_names.contains(*name))
    }
}

/// The name of the variant `pat` matches: its text up to the first `(`.
fn pat_name(db: &RoverDb, pat: &PsiNode<RsPat>) -> String {
    let text = pat.skip_unnecessary_tup_down(db).text(db);
    match text.split_once('(') {
        Some((name, _)) => name.to_owned(),
        None => text,
    }
}

fn is_possible_option_or_result_variant(db: &RoverDb, pat: &PsiNode<RsPat>) -> bool {
    pat_name(db, pat) == "None"
        || pat
            .descendant_of_type_strict::<PsiNode<RsPat>>(db)
            .is_some_and(|inner| inner.is_irrefutable(db))
}
