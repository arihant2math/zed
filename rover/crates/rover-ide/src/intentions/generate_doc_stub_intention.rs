//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/GenerateDocStubIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, RsFunctionExt, RsNamedElement, RsValueParameterExt,
};
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsValueParameter};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::intentions::RsElementBaseIntentionAction;

/// Inserts a documentation comment listing the parameters and the return type before a function.
#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateDocStubIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GenerateDocStubIntentionContext {
    pub func: PsiNode<RsFunction>,
    pub params: Vec<PsiNode<RsValueParameter>>,
    pub return_type: Ty,
}

impl RsElementBaseIntentionAction for GenerateDocStubIntention {
    type Ctx = GenerateDocStubIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.generate.documentation.stub", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<GenerateDocStubIntentionContext> {
        let AnyRsGenericDeclaration::Function(func) = PsiNode::new(RsNode::from(element.parent()?))
            .ancestor_or_self::<AnyRsGenericDeclaration>(db)?
        else {
            return None;
        };
        if func.name(db)? != element.text() {
            return None;
        }
        if func.text(db).starts_with("///") {
            return None;
        }
        let params = func.value_parameters(db);
        if params.is_empty() {
            return None;
        }
        let return_type = func.raw_return_type(db);
        Some(GenerateDocStubIntentionContext {
            func,
            params,
            return_type,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: GenerateDocStubIntentionContext) {
        let db = ctx.db;
        let GenerateDocStubIntentionContext {
            func,
            params,
            return_type,
        } = applicable;
        let Some(editor) = ctx.editor() else {
            return;
        };
        let text = editor.text();
        let func_start = usize::from(func.text_range().start());
        let line_start = text[..func_start]
            .rfind('\n')
            .map_or(0, |newline| newline + 1);
        let mut comment_start = func_start;
        if (1..func_start).contains(&line_start) {
            let non_whitespace = text[..comment_start].rfind(|c| c != ' ' && c != '\t');
            comment_start = non_whitespace.map_or(line_start, |offset| offset.max(line_start));
        }
        let indent_offset = text[line_start..func_start].chars().count();
        let indentation = " ".repeat(indent_offset);
        let buffer = format!("{indentation}/// \n");
        let stub = generate_document_stub(db, &indentation, &params, &return_type);

        let caret = func_start + buffer.len() - indent_offset - 1;
        let comment = format!("{buffer}{stub}");
        let Ok(comment_start) = u32::try_from(comment_start).map(TextSize::new) else {
            return;
        };
        if let Err(error) = editor.insert_string(comment_start, &comment) {
            tracing::error!("cannot insert the documentation stub: {error}");
            return;
        }
        if let Ok(caret) = u32::try_from(caret) {
            editor.move_caret_to_offset_with_context(db, &func, TextSize::new(caret));
        }
    }
}

fn generate_document_stub(
    db: &RoverDb,
    indentation: &str,
    params: &[PsiNode<RsValueParameter>],
    return_type: &Ty,
) -> String {
    let mut lines = vec![
        format!("{indentation}/// "),
        format!("{indentation}/// # Arguments "),
        format!("{indentation}/// "),
    ];
    for param in params {
        let pat_text = param.pat_text(db).unwrap_or_default();
        lines.push(format!("{indentation}/// * `{pat_text}`: "));
    }
    lines.push(format!("{indentation}/// "));

    let return_type = return_type.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &Default::default(),
        true,
        false,
        false,
        false,
    );
    lines.push(format!("{indentation}/// returns: {return_type} "));

    lines.push(format!("{indentation}/// "));
    lines.push(format!("{indentation}/// # Examples "));
    lines.push(format!("{indentation}/// "));
    lines.push(format!("{indentation}/// ```"));
    lines.push(format!("{indentation}/// "));
    lines.push(format!("{indentation}/// ```"));
    lines.iter().map(|line| format!("{line}\n")).collect()
}
