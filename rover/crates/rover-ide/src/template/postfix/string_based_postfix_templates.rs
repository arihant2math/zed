//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/stringBasedPostfixTemplates.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{
    BinaryOperator, BoolOp, EqualityOp, RsExprRsBinaryExprExt, RsExprRsUnaryExprExt,
    RsTypeDeclarationElement, UnaryOperator,
};
use rover_core::resolve::impl_lookup::ImplLookup;
use rover_core::resolve::known_items::KnownItemsRsElementExt;
use rover_core::types::extensions::{ExtensionsRsElementExt, ExtensionsRsExprExt};
use rover_core::types::infer::FoldExt;
use rover_core::types::substitution::{FxIndexMap, TypeSubstExt};
use rover_core::types::ty::{Ty, TyInteger, TyKind};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsExpr, RsUnaryExpr};
use rover_syntax::parser::parse_file;
use rover_syntax::text_edit::{Indel, TextEdit, TextEditError};
use smol_str::{SmolStr, format_smolstr};

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::editor::{Editor, InlineTemplate, RangeMarker, TemplateSegment};
use crate::framework::{ActionContext, CommonCodeStyleSettings, TemplateExpression, format_ranges};
use crate::template::postfix::editable::TemplateImpl;
use crate::template::postfix::{
    PostfixTemplateExpressionSelector, PostfixTemplateWithExpressionSelector,
    RsExprParentsSelector, RsTypeParentsSelector, UtilsExt,
};

/// A postfix template that replaces the element with a live template built from a string,
/// IntelliJ's `StringBasedPostfixTemplate`.
pub trait StringBasedPostfixTemplate: PostfixTemplateWithExpressionSelector {
    /// The variable holding the text of the element.
    const EXPR: &'static str = "expr";

    fn get_template_string(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> String;

    fn set_variables(
        &self,
        _template: &mut TemplateImpl,
        _db: &RoverDb,
        _element: &PsiNode<RsNode>,
    ) {
    }

    fn get_element_to_remove(&self, db: &RoverDb, expr: &PsiNode<RsNode>) -> PsiNode<RsNode> {
        expr.parent(db).unwrap_or_else(|| expr.clone())
    }

    fn should_reformat(&self) -> bool {
        true
    }

    fn create_template(&self, template_string: &str) -> TemplateImpl {
        let mut template = TemplateImpl::new("", template_string, "");
        template.set_to_reformat(self.should_reformat());
        template
    }

    /// Deletes the element to remove and starts the template in its place, with `$expr$` bound
    /// to the text of `expr`.
    fn expand_string_based(&self, ctx: &mut ActionContext<'_>, expr: &PsiNode<RsNode>) {
        let db = ctx.db;
        let Some(editor) = ctx.editor() else {
            return;
        };
        let range_to_remove = self.get_element_to_remove(db, expr).text_range();
        let template_string = self.get_template_string(db, expr);
        let mut template = self.create_template(&template_string);
        template.add_variable(
            Self::EXPR,
            TemplateExpression::Constant(expr.text(db)),
            false,
        );
        self.set_variables(&mut template, db, expr);

        if let Err(err) = editor.delete_string(range_to_remove) {
            tracing::error!("cannot remove the postfix template expression: {err}");
            return;
        }
        if let Err(err) = start_template(editor, range_to_remove.start(), &template) {
            tracing::error!("cannot expand the postfix template: {err}");
        }
    }
}

macro_rules! delegate_postfix_template {
    ($($name:ident),* $(,)?) => {$(
        impl PostfixTemplateWithExpressionSelector for $name {
            fn presentable_name(&self) -> &str {
                PostfixTemplateWithExpressionSelector::presentable_name(&self.0)
            }

            fn example(&self) -> &str {
                PostfixTemplateWithExpressionSelector::example(&self.0)
            }

            fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
                self.0.selector()
            }

            fn expand_for_choose_expression(
                &self,
                ctx: &mut ActionContext<'_>,
                expression: &PsiNode<RsNode>,
            ) {
                self.0.expand_for_choose_expression(ctx, expression)
            }
        }
    )*};
}

/// `assert!(expr)`, or `assert_eq!(left, right)` for an equality comparison.
pub struct AssertPostfixTemplateBase {
    name: String,
    example: String,
    selector: RsExprParentsSelector,
}

impl AssertPostfixTemplateBase {
    pub fn new(name: &str) -> AssertPostfixTemplateBase {
        AssertPostfixTemplateBase {
            name: name.to_owned(),
            example: format!("{name}!(exp);"),
            selector: RsExprParentsSelector::new(|db, expr| expr.is_bool(db)),
        }
    }
}

impl PostfixTemplateWithExpressionSelector for AssertPostfixTemplateBase {
    fn presentable_name(&self) -> &str {
        &self.name
    }

    fn example(&self) -> &str {
        &self.example
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        self.expand_string_based(ctx, expression);
    }
}

impl StringBasedPostfixTemplate for AssertPostfixTemplateBase {
    fn get_template_string(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> String {
        if let Some(binary) = element.cast::<RsBinaryExpr>()
            && binary.operator_type(db) == BinaryOperator::Bool(BoolOp::Equality(EqualityOp::Eq))
        {
            let left = binary.left(db).map(|it| it.text(db)).unwrap_or_default();
            let right = binary
                .right(db)
                .map_or_else(|| "null".to_owned(), |it| it.text(db));
            format!("{}_eq!({left}, {right});$END$", self.name)
        } else {
            format!("{}!({});$END$", self.name, element.text(db))
        }
    }

    fn get_element_to_remove(&self, _db: &RoverDb, expr: &PsiNode<RsNode>) -> PsiNode<RsNode> {
        expr.clone()
    }
}

pub struct AssertPostfixTemplate(AssertPostfixTemplateBase);

impl AssertPostfixTemplate {
    pub fn new() -> AssertPostfixTemplate {
        AssertPostfixTemplate(AssertPostfixTemplateBase::new("assert"))
    }
}

impl Default for AssertPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct DebugAssertPostfixTemplate(AssertPostfixTemplateBase);

impl DebugAssertPostfixTemplate {
    pub fn new() -> DebugAssertPostfixTemplate {
        DebugAssertPostfixTemplate(AssertPostfixTemplateBase::new("debug_assert"))
    }
}

impl Default for DebugAssertPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

delegate_postfix_template!(AssertPostfixTemplate, DebugAssertPostfixTemplate);

/// A postfix template that just adds a prefix and a suffix to the element text: the template
/// text is `example` with `placeholder` replaced by the element text.
pub struct SimplePostfixTemplate {
    name: String,
    example: String,
    selector: Box<dyn PostfixTemplateExpressionSelector>,
    placeholder: String,
}

impl SimplePostfixTemplate {
    pub fn new(
        name: &str,
        example: &str,
        selector: Box<dyn PostfixTemplateExpressionSelector>,
        placeholder: &str,
    ) -> SimplePostfixTemplate {
        debug_assert!(
            example.contains(placeholder),
            "Template example should contain `{placeholder}`"
        );
        SimplePostfixTemplate {
            name: name.to_owned(),
            example: example.to_owned(),
            selector,
            placeholder: placeholder.to_owned(),
        }
    }

    /// IntelliJ-Rust's `SimpleExprPostfixTemplate`: the placeholder is `expr`.
    pub fn for_expr(
        name: &str,
        example: &str,
        selector: Box<dyn PostfixTemplateExpressionSelector>,
    ) -> SimplePostfixTemplate {
        SimplePostfixTemplate::new(name, example, selector, "expr")
    }

    /// IntelliJ-Rust's `SimpleTypePostfixTemplate`: the placeholder is `type`.
    pub fn for_type(
        name: &str,
        example: &str,
        selector: Box<dyn PostfixTemplateExpressionSelector>,
    ) -> SimplePostfixTemplate {
        SimplePostfixTemplate::new(name, example, selector, "type")
    }

    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }
}

impl PostfixTemplateWithExpressionSelector for SimplePostfixTemplate {
    fn presentable_name(&self) -> &str {
        &self.name
    }

    fn example(&self) -> &str {
        &self.example
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        self.selector.as_ref()
    }

    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        self.expand_string_based(ctx, expression);
    }
}

impl StringBasedPostfixTemplate for SimplePostfixTemplate {
    fn get_template_string(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> String {
        self.example.replace(&self.placeholder, &element.text(db))
    }

    fn get_element_to_remove(&self, _db: &RoverDb, expr: &PsiNode<RsNode>) -> PsiNode<RsNode> {
        expr.clone()
    }
}

fn expr_template(name: &str, example: &str) -> SimplePostfixTemplate {
    SimplePostfixTemplate::for_expr(name, example, Box::new(RsExprParentsSelector::default()))
}

fn type_template(name: &str, example: &str) -> SimplePostfixTemplate {
    SimplePostfixTemplate::for_type(name, example, Box::new(RsTypeParentsSelector::new()))
}

pub struct LambdaPostfixTemplate(SimplePostfixTemplate);

impl LambdaPostfixTemplate {
    pub fn new() -> LambdaPostfixTemplate {
        LambdaPostfixTemplate(expr_template("lambda", "|| expr"))
    }
}

impl Default for LambdaPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct NotPostfixTemplate(SimplePostfixTemplate);

impl NotPostfixTemplate {
    pub fn new() -> NotPostfixTemplate {
        NotPostfixTemplate(expr_template("not", "!expr"))
    }
}

impl Default for NotPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct RefExprPostfixTemplate(SimplePostfixTemplate);

impl RefExprPostfixTemplate {
    pub fn new() -> RefExprPostfixTemplate {
        RefExprPostfixTemplate(expr_template("ref", "&expr"))
    }
}

impl Default for RefExprPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct RefmExprPostfixTemplate(SimplePostfixTemplate);

impl RefmExprPostfixTemplate {
    pub fn new() -> RefmExprPostfixTemplate {
        RefmExprPostfixTemplate(expr_template("refm", "&mut expr"))
    }
}

impl Default for RefmExprPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct RefTypePostfixTemplate(SimplePostfixTemplate);

impl RefTypePostfixTemplate {
    pub fn new() -> RefTypePostfixTemplate {
        RefTypePostfixTemplate(type_template("ref", "&type"))
    }
}

impl Default for RefTypePostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct RefmTypePostfixTemplate(SimplePostfixTemplate);

impl RefmTypePostfixTemplate {
    pub fn new() -> RefmTypePostfixTemplate {
        RefmTypePostfixTemplate(type_template("refm", "&mut type"))
    }
}

impl Default for RefmTypePostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

/// `*expr` for references, raw pointers and types implementing `Deref`.
pub struct DerefPostfixTemplate(SimplePostfixTemplate);

impl DerefPostfixTemplate {
    pub fn new() -> DerefPostfixTemplate {
        DerefPostfixTemplate(SimplePostfixTemplate::for_expr(
            "deref",
            "*expr",
            Box::new(RsExprParentsSelector::new(is_dereferenceable)),
        ))
    }
}

impl Default for DerefPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct DbgPostfixTemplate(SimplePostfixTemplate);

impl DbgPostfixTemplate {
    pub fn new() -> DbgPostfixTemplate {
        DbgPostfixTemplate(expr_template("dbg", "dbg!(expr)"))
    }
}

impl Default for DbgPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct DbgrPostfixTemplate(SimplePostfixTemplate);

impl DbgrPostfixTemplate {
    pub fn new() -> DbgrPostfixTemplate {
        DbgrPostfixTemplate(expr_template("dbgr", "dbg!(&expr)"))
    }
}

impl Default for DbgrPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct SomePostfixTemplate(SimplePostfixTemplate);

impl SomePostfixTemplate {
    pub fn new() -> SomePostfixTemplate {
        SomePostfixTemplate(expr_template("some", "Some(expr)"))
    }
}

impl Default for SomePostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct OkPostfixTemplate(SimplePostfixTemplate);

impl OkPostfixTemplate {
    pub fn new() -> OkPostfixTemplate {
        OkPostfixTemplate(expr_template("ok", "Ok(expr)"))
    }
}

impl Default for OkPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ErrPostfixTemplate(SimplePostfixTemplate);

impl ErrPostfixTemplate {
    pub fn new() -> ErrPostfixTemplate {
        ErrPostfixTemplate(expr_template("err", "Err(expr)"))
    }
}

impl Default for ErrPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

delegate_postfix_template!(
    LambdaPostfixTemplate,
    NotPostfixTemplate,
    RefExprPostfixTemplate,
    RefmExprPostfixTemplate,
    RefTypePostfixTemplate,
    RefmTypePostfixTemplate,
    DerefPostfixTemplate,
    DbgPostfixTemplate,
    DbgrPostfixTemplate,
    SomePostfixTemplate,
    OkPostfixTemplate,
    ErrPostfixTemplate,
);

/// `for x in expr { }` for expressions implementing `IntoIterator`.
pub struct IterPostfixTemplate {
    name: String,
    selector: RsExprParentsSelector,
}

impl IterPostfixTemplate {
    pub fn new(name: &str) -> IterPostfixTemplate {
        IterPostfixTemplate {
            name: name.to_owned(),
            selector: RsExprParentsSelector::new(is_into_iterator),
        }
    }
}

impl PostfixTemplateWithExpressionSelector for IterPostfixTemplate {
    fn presentable_name(&self) -> &str {
        &self.name
    }

    fn example(&self) -> &str {
        "for x in expr"
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        self.expand_string_based(ctx, expression);
    }
}

impl StringBasedPostfixTemplate for IterPostfixTemplate {
    fn get_template_string(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> String {
        format!("for $name$ in {} {{\n     $END$\n}}", element.text(db))
    }

    fn set_variables(
        &self,
        template: &mut TemplateImpl,
        _db: &RoverDb,
        _element: &PsiNode<RsNode>,
    ) {
        template.add_variable("name", TemplateExpression::Constant("x".to_owned()), true);
    }

    fn get_element_to_remove(&self, _db: &RoverDb, expr: &PsiNode<RsNode>) -> PsiNode<RsNode> {
        expr.clone()
    }
}

/// `&expr[i..j]` for expressions indexable by `Range<usize>`.
pub struct SlicePostfixTemplate {
    name: String,
    selector: RsExprParentsSelector,
}

impl SlicePostfixTemplate {
    pub fn new(name: &str) -> SlicePostfixTemplate {
        SlicePostfixTemplate {
            name: name.to_owned(),
            selector: RsExprParentsSelector::new(is_sliceable),
        }
    }

    /// Whether `ty`, or the type it references, is `str`, a slice, or indexable by `index_ty`.
    fn pred(ty: &Ty, index_ty: &Ty, impl_lookup: &ImplLookup<'_>) -> bool {
        match ty.kind() {
            TyKind::Str(_) | TyKind::Slice(_) => true,
            TyKind::Reference(reference) => {
                SlicePostfixTemplate::pred(&reference.referenced, index_ty, impl_lookup)
            }
            _ => impl_lookup.is_index(ty, index_ty).is_true(),
        }
    }
}

impl PostfixTemplateWithExpressionSelector for SlicePostfixTemplate {
    fn presentable_name(&self) -> &str {
        &self.name
    }

    fn example(&self) -> &str {
        "&list[i..j]"
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        self.expand_string_based(ctx, expression);
    }
}

impl StringBasedPostfixTemplate for SlicePostfixTemplate {
    /// No `&` is added if the element is already a `&` or `&mut` reference expression.
    fn get_template_string(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> String {
        let is_ref = element.cast::<RsUnaryExpr>().is_some_and(|unary| {
            matches!(
                unary.operator_type(db),
                UnaryOperator::Ref | UnaryOperator::RefMut
            )
        });
        let prefix = if is_ref { "" } else { "&" };
        format!("{prefix}{}[$from$..$to$]$END$", element.text(db))
    }

    fn set_variables(
        &self,
        template: &mut TemplateImpl,
        _db: &RoverDb,
        _element: &PsiNode<RsNode>,
    ) {
        template.add_variable("from", TemplateExpression::Constant("i".to_owned()), true);
        template.add_variable("to", TemplateExpression::Constant("j".to_owned()), true);
    }

    fn get_element_to_remove(&self, _db: &RoverDb, expr: &PsiNode<RsNode>) -> PsiNode<RsNode> {
        expr.clone()
    }
}

/// Whether the type of `expr` is a reference, a raw pointer, or implements `Deref`.
fn is_dereferenceable(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    matches!(
        expr.type_(db).kind(),
        TyKind::Reference(_) | TyKind::Pointer(_)
    ) || implements_deref(db, expr)
}

/// Whether the type of `expr` is indexable by `Range<usize>`.
fn is_sliceable(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    let Some(range_type) = expr
        .known_items(db)
        .range(db)
        .map(|it| it.declared_type(db))
    else {
        return false;
    };
    let Some(idx) = range_type.get_type_parameter(db, "Idx") else {
        return false;
    };
    let subst = FxIndexMap::from_iter([(idx, Ty::integer(TyInteger::USize))]).to_type_subst();
    SlicePostfixTemplate::pred(
        &expr.type_(db),
        &range_type.substitute(&subst),
        &expr.impl_lookup(db),
    )
}

fn is_into_iterator(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    expr.impl_lookup(db)
        .is_into_iterator(&expr.type_(db))
        .is_true()
}

fn implements_deref(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    expr.impl_lookup(db).is_deref(&expr.type_(db)).is_true()
}

/// A live template text split into plain text and variable occurrences.
struct ExpandedTemplate {
    text: String,
    /// The variables with their ranges in `text`, in order of occurrence.
    segments: Vec<(SmolStr, TextRange)>,
    end: Option<TextSize>,
}

fn variable_value(template: &TemplateImpl, name: &str) -> String {
    let mut name = name;
    for _ in 0..=template.variables().len() {
        let Some(variable) = template.variables().iter().find(|it| it.name == name) else {
            return String::new();
        };
        match &variable.default_value {
            TemplateExpression::Constant(value) => return value.clone(),
            TemplateExpression::Original | TemplateExpression::Complete => return String::new(),
            TemplateExpression::Variable(other) => name = other,
        }
    }
    String::new()
}

/// Parses the `$VARIABLE$` segments of the template (`$$` is a literal `$`), substitutes the
/// initial values of the variables and indents the lines after the first one with `indent`.
fn expand_template_text(template: &TemplateImpl, indent: &str) -> ExpandedTemplate {
    let source = template.string_template();
    let mut expanded = ExpandedTemplate {
        text: String::with_capacity(source.len()),
        segments: Vec::new(),
        end: None,
    };
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        if c == '$' {
            if let Some(tail) = rest.strip_prefix("$$") {
                expanded.text.push('$');
                rest = tail;
                continue;
            }
            let name_len = rest[1..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len() - 1);
            if name_len > 0 && rest[1 + name_len..].starts_with('$') {
                let name = &rest[1..1 + name_len];
                let start = TextSize::of(&expanded.text);
                if name == TemplateImpl::END {
                    expanded.end = Some(start);
                } else {
                    let value = variable_value(template, name);
                    expanded.text.push_str(&value);
                    expanded.segments.push((
                        SmolStr::new(name),
                        TextRange::new(start, TextSize::of(&expanded.text)),
                    ));
                }
                rest = &rest[name_len + 2..];
                continue;
            }
        }
        expanded.text.push(c);
        if c == '\n' {
            expanded.text.push_str(indent);
        }
        rest = &rest[c.len_utf8()..];
    }
    expanded
}

/// The indentation of the line containing `offset`, up to the first non-whitespace character.
fn line_indent(text: &str, offset: TextSize) -> &str {
    let before = &text[..usize::from(offset)];
    let line = &before[before.rfind('\n').map_or(0, |i| i + 1)..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// Inserts the template at `offset`, reformats it and runs it in the editor.
fn start_template(
    editor: &mut Editor,
    offset: TextSize,
    template: &TemplateImpl,
) -> Result<(), TextEditError> {
    let indent = line_indent(editor.text(), offset).to_owned();
    let expanded = expand_template_text(template, &indent);
    let len = TextSize::of(&expanded.text);
    editor.insert_string(offset, &expanded.text)?;

    let whole =
        editor.add_range_marker(RangeMarker::new(TextRange::at(offset, len)).greedy(true, true));
    let segment_markers: Vec<_> = expanded
        .segments
        .iter()
        .map(|(_, range)| editor.create_range_marker(*range + offset))
        .collect();
    let end = editor.create_range_marker(TextRange::empty(offset + expanded.end.unwrap_or(len)));

    if template.is_to_reformat()
        && let Some(range) = editor.marker_range(whole)
    {
        reformat(editor, range)?;
    }

    let whole_range = editor.marker_range(whole);
    let end_offset = editor.marker_range(end).map(|range| range.start());
    let segments = expanded
        .segments
        .iter()
        .zip(&segment_markers)
        .filter_map(|((name, _), marker)| Some((name, editor.marker_range(*marker)?)))
        .collect::<Vec<_>>();
    for marker in segment_markers.iter().copied().chain([whole, end]) {
        editor.dispose_range_marker(marker);
    }

    let (Some(whole_range), Some(end_offset)) = (whole_range, end_offset) else {
        return Ok(());
    };
    let mut seen = Vec::<&SmolStr>::new();
    let segments = segments
        .into_iter()
        .map(|(name, range)| {
            let occurrence = seen.iter().filter(|it| **it == name).count();
            seen.push(name);
            let default = template.variables().iter().find(|it| it.name == *name);
            let always_stop_at = default.is_some_and(|it| it.always_stop_at);
            if occurrence == 0 {
                TemplateSegment {
                    range,
                    variable: name.clone(),
                    expression: TemplateExpression::Constant(editor.text()[range].to_owned()),
                    always_stop_at,
                }
            } else {
                TemplateSegment {
                    range,
                    variable: format_smolstr!("{name}_{occurrence}"),
                    expression: TemplateExpression::Variable(name.clone()),
                    always_stop_at: false,
                }
            }
        })
        .collect();
    editor.run_template(
        InlineTemplate {
            range: TextRange::new(whole_range.start(), end_offset.max(whole_range.start())),
            segments,
        },
        Vec::new(),
    )
}

/// Reformats the whitespace touching `range`, applying only the characters that change so that
/// markers inside the whitespace survive.
fn reformat(editor: &mut Editor, range: TextRange) -> Result<(), TextEditError> {
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, editor.text(), &[range], settings.common_settings());
    let text = editor.text();
    let mut builder = TextEdit::builder();
    for indel in edit.iter() {
        let (delete, insert) = minimize_indel(&text[indel.delete], indel);
        builder.replace(delete, insert);
    }
    editor.apply_edit(&builder.finish()?)
}

/// `indel` without the common prefix and suffix of the replaced and the inserted text.
fn minimize_indel(old: &str, indel: &Indel) -> (TextRange, String) {
    let new = indel.insert.as_str();
    let prefix = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let start = indel.delete.start() + TextSize::of(&old[..prefix]);
    let deleted = TextRange::new(
        start,
        start + TextSize::of(&old[prefix..old.len() - suffix]),
    );
    (deleted, new[prefix..new.len() - suffix].to_owned())
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;
    use rover_syntax::ast_traits::AstNode;

    use super::*;

    /// Expands `template` on the first path expression of `text` and returns the text with the
    /// caret marked by `/*caret*/`.
    fn expand(template: &impl StringBasedPostfixTemplate, text: &str) -> String {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let expr = db
            .rust_syntax(file_id)
            .unwrap()
            .descendants()
            .find_map(RsExpr::cast)
            .unwrap();
        let expr = PsiNode::new(expr).upcast();
        let mut editor = Editor::new(file_id, text);
        let mut ctx = ActionContext::new(&db).with_editor(&mut editor);
        template.expand_string_based(&mut ctx, &expr);
        let caret = usize::from(editor.caret_offset());
        let mut result = editor.text().to_owned();
        result.insert_str(caret, "/*caret*/");
        result
    }

    /// Expands without reformatting.
    struct Plain<T>(T);

    impl<T: StringBasedPostfixTemplate> PostfixTemplateWithExpressionSelector for Plain<T> {
        fn presentable_name(&self) -> &str {
            self.0.presentable_name()
        }

        fn example(&self) -> &str {
            self.0.example()
        }

        fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
            self.0.selector()
        }

        fn expand_for_choose_expression(
            &self,
            ctx: &mut ActionContext<'_>,
            expression: &PsiNode<RsNode>,
        ) {
            self.expand_string_based(ctx, expression);
        }
    }

    impl<T: StringBasedPostfixTemplate> StringBasedPostfixTemplate for Plain<T> {
        fn get_template_string(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> String {
            self.0.get_template_string(db, element)
        }

        fn set_variables(
            &self,
            template: &mut TemplateImpl,
            db: &RoverDb,
            element: &PsiNode<RsNode>,
        ) {
            self.0.set_variables(template, db, element);
        }

        fn get_element_to_remove(&self, db: &RoverDb, expr: &PsiNode<RsNode>) -> PsiNode<RsNode> {
            self.0.get_element_to_remove(db, expr)
        }

        fn should_reformat(&self) -> bool {
            false
        }
    }

    #[test]
    fn simple_template() {
        let template = Plain(expr_template("dbg", "dbg!(expr)"));
        assert_eq!(
            expand(&template, "fn main() {\n    let _ = foo;\n}"),
            "fn main() {\n    let _ = dbg!(foo)/*caret*/;\n}"
        );
    }

    #[test]
    fn iter_template() {
        let template = Plain(IterPostfixTemplate::new("for"));
        let result = expand(&template, "fn main() {\n    foo;\n}");
        assert_eq!(
            result,
            "fn main() {\n    for x/*caret*/ in foo {\n         \n    };\n}"
        );
    }

    #[test]
    fn assert_template() {
        let template = Plain(AssertPostfixTemplateBase::new("assert"));
        assert_eq!(
            expand(&template, "fn main() {\n    a == b\n}"),
            "fn main() {\n    assert_eq!(a, b);/*caret*/\n}"
        );
    }

    #[test]
    fn template_text() {
        let mut template = TemplateImpl::new("", "a$$b $x$ $y$$END$ $x$\nz", "");
        template.add_variable("x", TemplateExpression::Constant("1".to_owned()), true);
        let expanded = expand_template_text(&template, "  ");
        assert_eq!(expanded.text, "a$b 1  1\n  z");
        assert_eq!(expanded.end, Some(TextSize::new(6)));
        assert_eq!(expanded.segments.len(), 3);
    }

    #[test]
    fn minimal_indel() {
        let indel = Indel::replace(
            TextRange::new(TextSize::new(3), TextSize::new(9)),
            "\n    \n",
        );
        let (range, text) = minimize_indel("\n     \n", &indel);
        assert_eq!(range, TextRange::new(TextSize::new(8), TextSize::new(9)));
        assert_eq!(text, "");
    }
}
