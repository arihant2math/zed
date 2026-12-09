//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/stringBasedPostfixTemplates.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::resolve::impl_lookup::ImplLookup;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

use crate::framework::{ActionContext, TemplateExpression};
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
        todo!()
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
        todo!()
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

pub struct DebugAssertPostfixTemplate(AssertPostfixTemplateBase);

impl DebugAssertPostfixTemplate {
    pub fn new() -> DebugAssertPostfixTemplate {
        DebugAssertPostfixTemplate(AssertPostfixTemplateBase::new("debug_assert"))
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

pub struct NotPostfixTemplate(SimplePostfixTemplate);

impl NotPostfixTemplate {
    pub fn new() -> NotPostfixTemplate {
        NotPostfixTemplate(expr_template("not", "!expr"))
    }
}

pub struct RefExprPostfixTemplate(SimplePostfixTemplate);

impl RefExprPostfixTemplate {
    pub fn new() -> RefExprPostfixTemplate {
        RefExprPostfixTemplate(expr_template("ref", "&expr"))
    }
}

pub struct RefmExprPostfixTemplate(SimplePostfixTemplate);

impl RefmExprPostfixTemplate {
    pub fn new() -> RefmExprPostfixTemplate {
        RefmExprPostfixTemplate(expr_template("refm", "&mut expr"))
    }
}

pub struct RefTypePostfixTemplate(SimplePostfixTemplate);

impl RefTypePostfixTemplate {
    pub fn new() -> RefTypePostfixTemplate {
        RefTypePostfixTemplate(type_template("ref", "&type"))
    }
}

pub struct RefmTypePostfixTemplate(SimplePostfixTemplate);

impl RefmTypePostfixTemplate {
    pub fn new() -> RefmTypePostfixTemplate {
        RefmTypePostfixTemplate(type_template("refm", "&mut type"))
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

pub struct DbgPostfixTemplate(SimplePostfixTemplate);

impl DbgPostfixTemplate {
    pub fn new() -> DbgPostfixTemplate {
        DbgPostfixTemplate(expr_template("dbg", "dbg!(expr)"))
    }
}

pub struct DbgrPostfixTemplate(SimplePostfixTemplate);

impl DbgrPostfixTemplate {
    pub fn new() -> DbgrPostfixTemplate {
        DbgrPostfixTemplate(expr_template("dbgr", "dbg!(&expr)"))
    }
}

pub struct SomePostfixTemplate(SimplePostfixTemplate);

impl SomePostfixTemplate {
    pub fn new() -> SomePostfixTemplate {
        SomePostfixTemplate(expr_template("some", "Some(expr)"))
    }
}

pub struct OkPostfixTemplate(SimplePostfixTemplate);

impl OkPostfixTemplate {
    pub fn new() -> OkPostfixTemplate {
        OkPostfixTemplate(expr_template("ok", "Ok(expr)"))
    }
}

pub struct ErrPostfixTemplate(SimplePostfixTemplate);

impl ErrPostfixTemplate {
    pub fn new() -> ErrPostfixTemplate {
        ErrPostfixTemplate(expr_template("err", "Err(expr)"))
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
        todo!()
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
        todo!()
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
    todo!()
}

/// Whether the type of `expr` is indexable by `Range<usize>`.
fn is_sliceable(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}

fn is_into_iterator(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}

fn implements_deref(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}
