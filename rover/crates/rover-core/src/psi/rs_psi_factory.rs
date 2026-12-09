//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsPsiFactory.kt
//!
//! Builds Rust syntax snippets by parsing small synthetic files and extracting the requested
//! node. The returned nodes belong to detached synthetic trees and are meant to be inserted
//! into other trees with a `SyntaxEditor`.

use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsBlock, RsBlockExpr, RsBlockFields, RsCallExpr, RsCastExpr, RsConstant,
    RsDotExpr, RsEnumItem, RsEnumVariant, RsExpr, RsExprStmt, RsExternCrateItem, RsFormatMacroArg,
    RsFunction, RsIfExpr, RsImplItem, RsInnerAttr, RsLabel, RsLabelDecl, RsLambdaExpr, RsLetDecl,
    RsLifetime, RsLifetimeParameter, RsLoopExpr, RsMacroBody, RsMacroCall, RsMembers, RsMetaItem,
    RsMetaVarIdentifier, RsModDeclItem, RsModItem, RsNamedFieldDecl, RsOuterAttr, RsPat,
    RsPatBinding, RsPatField, RsPatFieldFull, RsPatRest, RsPatStruct, RsPatTup, RsPatTupleStruct,
    RsPath, RsPathExpr, RsPolybound, RsRangeExpr, RsRetExpr, RsRetType, RsSelfParameter, RsStmt,
    RsStructItem, RsStructLiteral, RsStructLiteralField, RsTraitItem, RsTraitType, RsTryExpr,
    RsTupleFields, RsTypeArgumentList, RsTypeParamBounds, RsTypeParameter, RsTypeParameterList,
    RsTypeReference, RsUseItem, RsUseSpeck, RsValueArgumentList, RsValueParameter,
    RsValueParameterList, RsVis, RsVisRestriction, RsWhereClause,
};
use rover_syntax::literal::{MacroBraces, escape_identifier_if_needed, unescape_identifier};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::parser::{MacroExpansionContext, parse_file_with_origin};
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, TreeOrigin};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_type::RS_COMMENTS;

use crate::psi::element::PsiNode;
use crate::psi::rs_file::RsFile;

/// Creates Rust syntax snippets. The `create_*` methods panic when the text they are given
/// does not parse into the requested node, the `try_create_*` methods return `None`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsPsiFactory;

impl RsPsiFactory {
    pub fn new() -> RsPsiFactory {
        RsPsiFactory
    }

    /// Parses `text` as a synthetic Rust file.
    pub fn create_file(&self, text: &str) -> RsFile {
        let root = parse_file_with_origin(text, TreeOrigin::synthetic()).syntax_node();
        RsFile::new(PsiNode::new(
            AstNode::cast(root).expect("invariant: a parsed file has a file root"),
        ))
    }

    fn file_root(&self, text: &str) -> SyntaxNode {
        parse_file_with_origin(text, TreeOrigin::synthetic()).syntax_node()
    }

    /// The first strict descendant of type `T` of the file `code`.
    fn create_from_text<T: AstNode>(&self, code: &str) -> Option<T> {
        self.file_root(code).descendants().skip(1).find_map(T::cast)
    }

    fn create_token(&self, code: &str, kind: SyntaxKind) -> Option<SyntaxToken> {
        self.file_root(code)
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .find(|token| token.kind() == kind.raw())
    }

    pub fn create_macro_body(&self, text: &str) -> Option<RsMacroBody> {
        self.create_from_text(&format!("macro_rules! m {text}"))
    }

    pub fn create_macro_call_with_arguments(
        &self,
        context: MacroExpansionContext,
        braces: MacroBraces,
        macro_name: &str,
        arguments: &[&str],
    ) -> RsMacroCall {
        self.create_macro_call(context, braces, macro_name, &arguments.join(", "))
    }

    pub fn create_macro_call(
        &self,
        context: MacroExpansionContext,
        braces: MacroBraces,
        macro_name: &str,
        argument: &str,
    ) -> RsMacroCall {
        let append_semicolon = matches!(
            context,
            MacroExpansionContext::Item | MacroExpansionContext::Stmt
        ) && braces.needs_semicolon();
        let semicolon = if append_semicolon { ";" } else { "" };
        let text = format!("{macro_name}!{}{semicolon}", braces.wrap(argument));
        self.create_from_text(&context.prepare_expanded_text_for_parsing(&text))
            .expect("Failed to create macro call")
    }

    pub fn create_format_macro_arg(&self, argument: &str) -> RsFormatMacroArg {
        self.create_from_text(&format!("print!({argument})"))
            .expect("Failed to create format macro argument")
    }

    fn create_self_parameter(&self, text: &str) -> RsSelfParameter {
        self.create_from_text::<RsFunction>(text)
            .and_then(|function| function.value_parameter_list()?.self_parameter())
            .expect("Failed to create self element")
    }

    pub fn create_self(&self, mutable: bool) -> RsSelfParameter {
        let mut_ = if mutable { "mut " } else { "" };
        self.create_self_parameter(&format!("fn main({mut_}self){{}}"))
    }

    pub fn create_self_reference(&self, mutable: bool) -> RsSelfParameter {
        let mut_ = if mutable { "mut " } else { "" };
        self.create_self_parameter(&format!("fn main(&{mut_}self){{}}"))
    }

    pub fn create_self_with_type(&self, text: &str) -> RsSelfParameter {
        self.create_self_parameter(&format!("fn main(self: {text}){{}}"))
    }

    pub fn create_identifier(&self, text: &str) -> SyntaxToken {
        self.create_from_text::<RsModDeclItem>(&format!(
            "mod {};",
            escape_identifier_if_needed(text)
        ))
        .and_then(|item| item.identifier())
        .unwrap_or_else(|| panic!("Failed to create identifier: `{text}`"))
    }

    pub fn create_quote_identifier(&self, text: &str) -> SyntaxToken {
        self.create_from_text::<RsLifetimeParameter>(&format!("fn foo<{text}>(_: &{text} u8) {{}}"))
            .and_then(|parameter| parameter.quote_identifier())
            .unwrap_or_else(|| panic!("Failed to create quote identifier: `{text}`"))
    }

    pub fn create_metavar_identifier(&self, text: &str) -> RsMetaVarIdentifier {
        self.create_from_text(&format!("macro m {{ ($ {text}) => () }}"))
            .unwrap_or_else(|| panic!("Failed to create metavar identifier: `{text}`"))
    }

    pub fn create_expression(&self, text: &str) -> RsExpr {
        self.try_create_expression(text)
            .unwrap_or_else(|| panic!("Failed to create expression from text: `{text}`"))
    }

    pub fn try_create_expression(&self, text: &str) -> Option<RsExpr> {
        self.create_from_text(&format!("fn main() {{ let _ = {text}; }}"))
    }

    pub fn try_create_expr_stmt_with_semicolon(&self, text: &str) -> Option<RsExprStmt> {
        self.create_from_text::<RsExprStmt>(&format!("fn main() {{ {text}; }}"))
            .filter(|stmt| text_len(stmt) == text.len() + 1)
    }

    pub fn try_create_expr_stmt_without_semicolon(&self, text: &str) -> Option<RsExprStmt> {
        self.create_from_text::<RsExprStmt>(&format!("fn main() {{ {text} }}"))
            .filter(|stmt| text_len(stmt) == text.len())
    }

    pub fn create_try_expression(&self, expr: &RsExpr) -> RsTryExpr {
        let new_element = self.create_expression_of_type::<RsTryExpr>("a?");
        let old_expr = new_element.expr().expect("invariant: `a?` has an operand");
        edit_node(&new_element, |editor| {
            editor.replace(old_expr.syntax().clone(), expr.syntax().clone());
        })
    }

    pub fn create_if_expression(&self, condition: &RsExpr, then_branch: &RsExpr) -> RsIfExpr {
        let result = self.create_expression_of_type::<RsIfExpr>(&format!(
            "if {} {{ () }}",
            condition.syntax().text()
        ));
        let block = result
            .block()
            .expect("invariant: the if expression has a block");
        edit_node(&result, |editor| match then_branch {
            RsExpr::BlockExpr(block_expr) => {
                let then_block = block_expr
                    .block()
                    .expect("invariant: block expressions have blocks");
                editor.replace(block.syntax().clone(), then_block.syntax().clone());
            }
            _ => {
                let tail = syntax_tail_expr(&block).expect("invariant: `{ () }` has a tail");
                editor.replace(tail.syntax().clone(), then_branch.syntax().clone());
            }
        })
    }

    pub fn create_if_else_expression(
        &self,
        condition: &RsExpr,
        then_block: &RsBlock,
        else_block: &RsBlock,
    ) -> RsIfExpr {
        let result = self.create_expression_of_type::<RsIfExpr>(&format!(
            "if {} {{ () }} else {{ () }}",
            condition.syntax().text()
        ));
        let block = result
            .block()
            .expect("invariant: the if expression has a block");
        let else_branch_block = result
            .else_branch()
            .and_then(|branch| branch.block())
            .expect("invariant: the if expression has an else block");
        edit_node(&result, |editor| {
            editor.replace(block.syntax().clone(), then_block.syntax().clone());
            editor.replace(
                else_branch_block.syntax().clone(),
                else_block.syntax().clone(),
            );
        })
    }

    pub fn create_block_expr(&self, body: &str) -> RsBlockExpr {
        self.create_expression_of_type(&format!("{{ {body} }}"))
    }

    /// Wraps an expression into an unsafe block expression, or a statement into an expression
    /// statement holding an unsafe block.
    pub fn create_unsafe_block_expr_or_stmt(&self, body: &SyntaxNode) -> SyntaxNode {
        let text = body.text();
        if RsExpr::can_cast(body.kind()) {
            self.create_expression_of_type::<RsBlockExpr>(&format!("unsafe {{ {text} }}"))
                .syntax()
                .clone()
        } else if RsStmt::can_cast(body.kind()) {
            self.create_from_text::<RsExprStmt>(&format!("fn f() {{ unsafe {{ {text} }} }}"))
                .expect("Failed to create unsafe block statement")
                .syntax()
                .clone()
        } else {
            panic!("Unsupported element type: {body:?}")
        }
    }

    pub fn create_ret_expr(&self, expr: &str) -> RsRetExpr {
        self.create_expression_of_type(&format!("return {expr}"))
    }

    pub fn try_create_path(&self, text: &str, ns: PathParsingMode) -> Option<RsPath> {
        let path = match ns {
            PathParsingMode::Type => {
                self.create_from_text::<RsPath>(&format!("fn foo(t: {text}) {{}}"))
            }
            PathParsingMode::Value => self
                .create_from_text::<RsPathExpr>(&format!("fn main() {{ {text}; }}"))
                .and_then(|expr| expr.path()),
            PathParsingMode::NoTypeArgs => {
                panic!("NoTypeArgs mode is not supported; use Type")
            }
        }?;
        (path.syntax().text() == text).then_some(path)
    }

    pub fn create_struct_literal(&self, name: &str) -> RsStructLiteral {
        self.create_expression_of_type(&format!("{name} {{ }}"))
    }

    pub fn create_struct_literal_with_fields(&self, name: &str, fields: &str) -> RsStructLiteral {
        self.create_expression_of_type(&format!("{name} {fields}"))
    }

    fn first_struct_literal_field(literal: &RsStructLiteral) -> RsStructLiteralField {
        literal
            .struct_literal_body()
            .and_then(|body| body.struct_literal_field_list().next())
            .expect("invariant: the struct literal has a field")
    }

    pub fn create_struct_literal_field_string(
        &self,
        name: &str,
        value: &str,
    ) -> RsStructLiteralField {
        let literal =
            self.create_expression_of_type::<RsStructLiteral>(&format!("S {{ {name}: {value} }}"));
        RsPsiFactory::first_struct_literal_field(&literal)
    }

    pub fn create_struct_literal_field_rs_expr(
        &self,
        name: &str,
        value: Option<&RsExpr>,
    ) -> RsStructLiteralField {
        let literal =
            self.create_expression_of_type::<RsStructLiteral>(&format!("S {{ {name}: () }}"));
        let field = RsPsiFactory::first_struct_literal_field(&literal);
        let (Some(value), Some(expr)) = (value, field.expr()) else {
            return field;
        };
        edit_node(&field, |editor| {
            editor.replace(expr.syntax().clone(), value.syntax().clone());
        })
    }

    pub fn create_struct_named_field(&self, text: &str) -> RsNamedFieldDecl {
        self.create_from_text(&format!("struct S {{ {text} }}"))
            .expect("Failed to create block fields")
    }

    fn create_enum(&self, text: &str) -> RsEnumItem {
        self.create_from_text(text)
            .unwrap_or_else(|| panic!("Failed to create enum from text: `{text}`"))
    }

    pub fn create_enum_variant(&self, text: &str) -> RsEnumVariant {
        let enum_ = self.create_enum(&format!("enum E {{ {text} }}"));
        let mut variants = enum_
            .enum_body()
            .map(|body| body.enum_variant_list().collect::<Vec<_>>())
            .unwrap_or_default();
        match variants.len() {
            1 => variants.remove(0),
            _ => panic!("Failed to create enum from text: `{text}`"),
        }
    }

    pub fn create_struct(&self, text: &str) -> RsStructItem {
        self.try_create_struct(text)
            .unwrap_or_else(|| panic!("Failed to create struct from text: `{text}`"))
    }

    pub fn try_create_struct(&self, text: &str) -> Option<RsStructItem> {
        self.create_from_text(text)
    }

    pub fn create_statement(&self, text: &str) -> RsStmt {
        self.create_from_text(&format!("fn main() {{ {text} 92; }}"))
            .unwrap_or_else(|| panic!("Failed to create statement from text: `{text}`"))
    }

    pub fn create_let_declaration(
        &self,
        name: &str,
        expr: Option<&RsExpr>,
        mutable: bool,
        type_: Option<&RsTypeReference>,
    ) -> RsLetDecl {
        let type_text = type_.map_or(String::new(), |type_| {
            format!(": {}", type_.syntax().text())
        });
        let expr_text = expr.map_or(String::new(), |expr| format!("= {}", expr.syntax().text()));
        let text = format!("let {}{name}{type_text} {expr_text};", iff("mut", mutable));
        match self.create_statement(&text) {
            RsStmt::LetDecl(decl) => decl,
            _ => panic!("Failed to create let declaration from text: `{text}`"),
        }
    }

    pub fn create_type(&self, text: &str) -> RsTypeReference {
        self.try_create_type(text)
            .unwrap_or_else(|| panic!("Failed to create type from text: `{text}`"))
    }

    pub fn try_create_type(&self, text: &str) -> Option<RsTypeReference> {
        self.create_from_text(&format!("fn main() {{ let a : {text}; }}"))
    }

    /// A parameter of a method: the self parameter or the first value parameter of `fn
    /// foo(text);`.
    pub fn create_method_param(&self, text: &str) -> SyntaxNode {
        let function = self.create_trait_method_member(&format!("fn foo({text});"));
        let parameters = function.value_parameter_list();
        parameters
            .as_ref()
            .and_then(|list| list.self_parameter())
            .map(|it| it.syntax().clone())
            .or_else(|| {
                parameters
                    .as_ref()
                    .and_then(|list| list.value_parameter_list().next())
                    .map(|it| it.syntax().clone())
            })
            .unwrap_or_else(|| panic!("Failed to create method param from text: `{text}`"))
    }

    pub fn create_mod_decl_item(&self, mod_name: &str) -> RsModDeclItem {
        self.try_create_mod_decl_item(mod_name)
            .unwrap_or_else(|| panic!("Failed to create mod decl with name: `{mod_name}`"))
    }

    pub fn try_create_mod_decl_item(&self, mod_name: &str) -> Option<RsModDeclItem> {
        self.create_from_text(&format!("mod {};", escape_identifier_if_needed(mod_name)))
    }

    pub fn create_use_item(&self, text: &str, visibility: &str, alias: Option<&str>) -> RsUseItem {
        let alias_text = match alias {
            Some(alias) if !alias.is_empty() => format!(" as {alias}"),
            _ => String::new(),
        };
        self.create_from_text(&format!("{visibility} use {text}{alias_text};"))
            .unwrap_or_else(|| panic!("Failed to create use item from text: `{text}`"))
    }

    pub fn create_use_speck(&self, text: &str) -> RsUseSpeck {
        self.create_from_text(&format!("use {text};"))
            .unwrap_or_else(|| panic!("Failed to create use speck from text: `{text}`"))
    }

    pub fn create_extern_crate_item(&self, crate_name: &str) -> RsExternCrateItem {
        self.create_from_text(&format!("extern crate {crate_name};"))
            .unwrap_or_else(|| {
                panic!("Failed to create extern crate item from text: `{crate_name}`")
            })
    }

    pub fn create_mod_item(&self, mod_name: &str, mod_text: &str) -> RsModItem {
        let text = format!(
            "
            mod {mod_name} {{
                {mod_text}
            }}"
        );
        self.create_from_text(&text).unwrap_or_else(|| {
            panic!("Failed to create mod item with name: `{mod_name}` from text: `{mod_text}`")
        })
    }

    pub fn create_trait_method_member(&self, text: &str) -> RsFunction {
        self.create_from_text(&format!("trait Foo {{ {text} }}"))
            .unwrap_or_else(|| panic!("Failed to create a method member from text: `{text}`"))
    }

    pub fn create_members(&self, text: &str) -> RsMembers {
        self.create_from_text(&format!("impl T for S {{{text}}}"))
            .unwrap_or_else(|| panic!("Failed to create members from text: `{text}`"))
    }

    pub fn try_create_impl_item(&self, text: &str) -> Option<RsImplItem> {
        self.create_from_text(text)
    }

    pub fn try_create_trait_item(&self, text: &str) -> Option<RsTraitItem> {
        self.create_from_text(text)
    }

    pub fn create_inherent_impl_item(
        &self,
        name: &str,
        type_parameter_list: Option<&RsTypeParameterList>,
        where_clause: Option<&RsWhereClause>,
    ) -> RsImplItem {
        self.create_impl_template(name, type_parameter_list, where_clause)
    }

    pub fn create_trait_impl_item(
        &self,
        type_: &str,
        trait_: &str,
        type_parameter_list: Option<&RsTypeParameterList>,
        where_clause: Option<&RsWhereClause>,
    ) -> RsImplItem {
        self.create_impl_template(
            &format!("{trait_} for {type_}"),
            type_parameter_list,
            where_clause,
        )
    }

    fn create_impl_template(
        &self,
        text: &str,
        type_parameter_list: Option<&RsTypeParameterList>,
        where_clause: Option<&RsWhereClause>,
    ) -> RsImplItem {
        let where_text = where_clause.map_or(String::new(), |it| it.syntax().text());
        let type_parameter_list_text =
            type_parameter_list.map_or(String::new(), |it| it.syntax().text());
        let type_argument_list_text = type_parameter_list
            .map(|list| {
                let arguments: Vec<String> = generic_parameters(list)
                    .iter()
                    .filter_map(|parameter| {
                        if let Some(lifetime) = RsLifetimeParameter::cast(parameter.clone()) {
                            lifetime.quote_identifier().map(|it| it.text().to_owned())
                        } else {
                            support::token(parameter, SyntaxKind::IDENTIFIER.raw())
                                .map(|it| unescape_identifier(it.text()).to_owned())
                        }
                    })
                    .collect();
                format!("<{}>", arguments.join(", "))
            })
            .unwrap_or_default();
        self.create_from_text(&format!(
            "impl{type_parameter_list_text} {text} {type_argument_list_text} {where_text} {{  }}"
        ))
        .unwrap_or_else(|| panic!("Failed to create an trait impl with text: `{text}`"))
    }

    pub fn create_where_clause(
        &self,
        lifetime_bounds: &[RsLifetimeParameter],
        type_bounds: &[RsTypeParameter],
    ) -> RsWhereClause {
        let lifetime_constraints = lifetime_bounds
            .iter()
            .filter(|it| it.lifetime_param_bounds().is_some())
            .map(|it| it.syntax().text());
        let type_constraints = type_bounds
            .iter()
            .filter(|it| it.type_param_bounds().is_some())
            .map(|it| {
                // ignore default type parameter
                let text = it.syntax().text();
                match it.eq() {
                    Some(eq) => {
                        let end = eq.text_range().start() - it.syntax().text_range().start();
                        text[..usize::from(end)].to_owned()
                    }
                    None => text,
                }
            });
        let where_clause_constraints: Vec<String> =
            lifetime_constraints.chain(type_constraints).collect();
        let text = format!("where {}", where_clause_constraints.join(", "));
        self.create_from_text(&format!("fn main() {text} {{}}"))
            .unwrap_or_else(|| panic!("Failed to create a where clause from text: `{text}`"))
    }

    pub fn create_type_parameter_list_iterable<S: AsRef<str>>(
        &self,
        params: impl IntoIterator<Item = S>,
    ) -> RsTypeParameterList {
        let text = format!("<{}>", join(params, ", "));
        self.create_from_text::<RsFunction>(&format!("fn foo{text}() {{}}"))
            .and_then(|function| function.type_parameter_list())
            .unwrap_or_else(|| panic!("Failed to create type from text: `{text}`"))
    }

    pub fn create_type_parameter_list_string(&self, params: &str) -> RsTypeParameterList {
        self.create_from_text::<RsFunction>(&format!("fn foo<{params}>() {{}}"))
            .and_then(|function| function.type_parameter_list())
            .unwrap_or_else(|| panic!("Failed to create type parameters from text: `<{params}`>"))
    }

    pub fn create_type_argument_list<S: AsRef<str>>(
        &self,
        params: impl IntoIterator<Item = S>,
    ) -> RsTypeArgumentList {
        let text = format!("<{}>", join(params, ", "));
        self.create_from_text(&format!("type T = a{text}"))
            .unwrap_or_else(|| panic!("Failed to create type argument from text: `{text}`"))
    }

    pub fn create_type_param_bounds(&self, bounds: &str) -> RsTypeParamBounds {
        self.create_from_text::<RsTraitItem>(&format!("trait T : {bounds} {{}}"))
            .and_then(|trait_| support::child(trait_.syntax()))
            .unwrap_or_else(|| panic!("Failed to create type bounds from text: `{bounds}`"))
    }

    pub fn create_polybound(&self, bound: &str) -> RsPolybound {
        let mut polybounds: Vec<RsPolybound> = self
            .create_type_param_bounds(bound)
            .polybound_list()
            .collect();
        match polybounds.len() {
            1 => polybounds.remove(0),
            _ => panic!("Failed to create polybound from text: `{bound}`"),
        }
    }

    pub fn create_outer_attr(&self, text: &str) -> RsOuterAttr {
        self.create_from_text(&format!("#[{text}] struct Dummy;"))
            .unwrap_or_else(|| panic!("Failed to create an outer attribute from text: `{text}`"))
    }

    pub fn create_inner_attr(&self, text: &str) -> RsInnerAttr {
        self.create_from_text(&format!("#![{text}]"))
            .unwrap_or_else(|| panic!("Failed to create an inner attribute from text: `{text}`"))
    }

    pub fn create_meta_item(&self, text: &str) -> RsMetaItem {
        self.create_from_text(&format!("#[{text}] fn f(){{}}"))
            .unwrap_or_else(|| panic!("Failed to create a meta item from text: `{text}`"))
    }

    pub fn create_pub(&self) -> RsVis {
        self.create_from_text("pub fn f() {}")
            .expect("Failed to create `pub` element")
    }

    pub fn create_pub_crate_restricted(&self) -> RsVis {
        self.create_from_text("pub(crate) fn f() {}")
            .expect("Failed to create `pub(crate)` element")
    }

    fn create_comment(&self, text: &str) -> SyntaxToken {
        self.file_root(text)
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .find(|token| RS_COMMENTS.contains(token.kind()))
            .unwrap_or_else(|| panic!("Failed to create comment from text: `{text}`"))
    }

    pub fn create_block_comment(&self, text: &str) -> SyntaxToken {
        self.create_comment(&format!("/*{text}*/"))
    }

    pub fn create_line_comment(&self, text: &str) -> SyntaxToken {
        self.create_comment(&format!("//{text}"))
    }

    pub fn create_comma(&self) -> SyntaxToken {
        self.create_from_text::<RsValueParameter>("fn f(_ : (), )")
            .and_then(|parameter| parameter.syntax().next_sibling_or_token()?.into_token())
            .expect("invariant: the value parameter is followed by a comma")
    }

    fn create_constant_token(
        &self,
        token: impl FnOnce(&RsConstant) -> Option<SyntaxToken>,
    ) -> SyntaxToken {
        self.create_from_text::<RsConstant>("const C: () = ();")
            .and_then(|constant| token(&constant))
            .expect("invariant: the constant has the token")
    }

    pub fn create_semicolon(&self) -> SyntaxToken {
        self.create_constant_token(RsConstant::semicolon)
    }

    pub fn create_colon(&self) -> SyntaxToken {
        self.create_constant_token(RsConstant::colon)
    }

    pub fn create_eq(&self) -> SyntaxToken {
        self.create_constant_token(RsConstant::eq)
    }

    pub fn create_dot_dot_eq(&self) -> SyntaxToken {
        self.create_from_text::<RsRangeExpr>("fn main() { for i in 1..=2 {}}")
            .and_then(|range| range.dotdoteq())
            .expect("invariant: the range expression has `..=`")
    }

    pub fn create_colon_colon(&self) -> SyntaxToken {
        self.try_create_path("::x", PathParsingMode::Type)
            .and_then(|path| path.coloncolon())
            .expect("invariant: the path has `::`")
    }

    pub fn create_plus(&self) -> SyntaxToken {
        self.create_from_text::<RsConstant>("const C = 1 + 1;")
            .and_then(|constant| match constant.expr()? {
                RsExpr::BinaryExpr(binary) => binary.binary_op()?.plus(),
                _ => None,
            })
            .expect("invariant: the binary expression has `+`")
    }

    pub fn create_in(&self) -> SyntaxToken {
        self.create_from_text::<RsConstant>("pub(in self) const C: () = ();")
            .and_then(|constant| support::child::<RsVis>(constant.syntax()))
            .and_then(|vis| vis.vis_restriction()?.in_())
            .expect("Failed to create `in` element")
    }

    pub fn create_newline(&self) -> SyntaxToken {
        self.create_whitespace("\n")
    }

    pub fn create_whitespace(&self, ws: &str) -> SyntaxToken {
        self.create_token(ws, SyntaxKind::WHITE_SPACE)
            .unwrap_or_else(|| panic!("Failed to create whitespace from text: `{ws:?}`"))
    }

    pub fn create_unsafe_keyword(&self) -> SyntaxToken {
        self.create_from_text::<RsFunction>("unsafe fn foo(){}")
            .and_then(|function| function.unsafe_())
            .expect("Failed to create unsafe element")
    }

    pub fn create_async_keyword(&self) -> SyntaxToken {
        self.create_from_text::<RsFunction>("async fn foo(){}")
            .and_then(|function| support::token(function.syntax(), SyntaxKind::ASYNC.raw()))
            .expect("Failed to create async element")
    }

    pub fn create_function(&self, text: &str) -> RsFunction {
        self.create_from_text(text)
            .unwrap_or_else(|| panic!("Failed to create function element: {text}"))
    }

    pub fn create_lambda(&self, text: &str) -> RsLambdaExpr {
        self.create_from_text(&format!("fn main() {{ let _ = {text} }}"))
            .unwrap_or_else(|| panic!("Failed to create lambda element: {text}"))
    }

    pub fn create_label_declaration(&self, name: &str) -> RsLabelDecl {
        self.create_from_text(&format!("fn main() {{ '{name}: while true {{}} }}"))
            .unwrap_or_else(|| panic!("Failed to create label declaration: {name}"))
    }

    pub fn create_label(&self, name: &str) -> RsLabel {
        self.create_from_text(&format!("fn main() {{ break '{name}; }}"))
            .unwrap_or_else(|| panic!("Failed to create label: {name}"))
    }

    pub fn create_loop(&self, block_text: &str, label_name: Option<&str>) -> RsLoopExpr {
        let label_text = label_name.map_or(String::new(), |label| format!("{label}:"));
        self.create_from_text(&format!("fn main() {{ {label_text} loop {block_text} }}"))
            .unwrap_or_else(|| panic!("Failed to create loop: {block_text}"))
    }

    pub fn create_box(&self, expr_text: &str) -> RsCallExpr {
        self.create_from_text(&format!("fn main() {{ Box::new({expr_text}); }}"))
            .unwrap_or_else(|| panic!("Failed to create box: {expr_text}"))
    }

    pub fn create_ret_type(&self, ty: &str) -> RsRetType {
        self.create_from_text(&format!("fn foo() -> {ty} {{}}"))
            .unwrap_or_else(|| panic!("Failed to create function return type: {ty}"))
    }

    pub fn create_simple_value_parameter_list(
        &self,
        name: &str,
        type_: &RsTypeReference,
    ) -> RsValueParameterList {
        self.create_from_text::<RsFunction>(&format!(
            "fn main({name}: {}){{}}",
            type_.syntax().text()
        ))
        .and_then(|function| function.value_parameter_list())
        .expect("Failed to create parameter element")
    }

    pub fn create_value_parameter(
        &self,
        name: &str,
        type_: &RsTypeReference,
        mutable: bool,
        reference: bool,
        lifetime: Option<&RsLifetime>,
    ) -> RsValueParameter {
        self.try_create_value_parameter(name, type_, mutable, reference, lifetime)
            .expect("Failed to create parameter element")
    }

    pub fn try_create_value_parameter(
        &self,
        name: &str,
        type_: &RsTypeReference,
        mutable: bool,
        reference: bool,
        lifetime: Option<&RsLifetime>,
    ) -> Option<RsValueParameter> {
        let reference_text = if reference { "&" } else { "" };
        let lifetime_text = lifetime.map_or(String::new(), |it| format!("{} ", it.syntax().text()));
        let mut_text = if mutable { "mut " } else { "" };
        self.create_from_text::<RsFunction>(&format!(
            "fn main({name}: {reference_text}{lifetime_text}{mut_text}{}){{}}",
            type_.syntax().text()
        ))?
        .value_parameter_list()?
        .value_parameter_list()
        .next()
    }

    pub fn create_pat_field_full(&self, name: &str, value: &str) -> RsPatFieldFull {
        self.create_from_text(&format!("fn f(A{{{name}: {value}}}: ()) {{}}"))
            .expect("Failed to create full field pattern")
    }

    pub fn create_pat_binding(&self, name: &str, mutable: bool, ref_: bool) -> RsPatBinding {
        let text = format!(
            "let {}{}{name} = 10;",
            iff("ref ", ref_),
            iff("mut ", mutable)
        );
        let RsStmt::LetDecl(decl) = self.create_statement(&text) else {
            panic!("Failed to create pat element");
        };
        decl.pat()
            .and_then(|pat| pat.syntax().first_child())
            .and_then(RsPatBinding::cast)
            .expect("Failed to create pat element")
    }

    pub fn create_pat_field(&self, name: &str) -> RsPatField {
        self.create_from_text(&format!(
            "
            struct Foo {{ bar: i32 }}
            fn baz(foo: Foo) {{
                let Foo {{ {name} }} = foo;
            }}
        "
        ))
        .expect("Failed to create pat field")
    }

    pub fn create_pat_struct_string(
        &self,
        name: &str,
        pats: &[RsPatField],
        pat_rest: Option<&RsPatRest>,
    ) -> RsPatStruct {
        let pad = if pats.is_empty() { "" } else { " " };
        let items: Vec<String> = pats
            .iter()
            .map(|it| it.syntax().text())
            .chain(pat_rest.map(|it| it.syntax().text()))
            .collect();
        let body = format!(" {{{pad}{}{pad}}}", items.join(", "));
        self.create_from_text(&format!("fn f({name}{body}: {name}) {{}}"))
            .expect("Failed to create pat struct")
    }

    pub fn create_pat_struct_rs_struct_item(
        &self,
        struct_: &RsStructItem,
        name: Option<&str>,
    ) -> RsPatStruct {
        let struct_name = name
            .map(str::to_owned)
            .or_else(|| element_name(struct_.syntax()))
            .expect("Failed to create pat struct");
        let named_fields: Vec<RsNamedFieldDecl> = struct_
            .block_fields()
            .map(|fields| RsBlockFields::named_field_decl_list(&fields).collect())
            .unwrap_or_default();
        let pad = if named_fields.is_empty() { "" } else { " " };
        let names: Vec<String> = named_fields
            .iter()
            .map(|field| element_name(field.syntax()).unwrap_or_else(|| "_".to_owned()))
            .collect();
        let body = format!(" {{{pad}{}{pad}}}", names.join(", "));
        self.create_from_text(&format!("fn f({struct_name}{body}: {struct_name}) {{}}"))
            .expect("Failed to create pat struct")
    }

    pub fn create_pat_tuple_struct_rs_struct_item(
        &self,
        struct_: &RsStructItem,
        name: Option<&str>,
    ) -> RsPatTupleStruct {
        let struct_name = name
            .map(str::to_owned)
            .or_else(|| element_name(struct_.syntax()))
            .expect("Failed to create pat tuple struct");
        let positional_fields = struct_.tuple_fields().map_or(0, |fields| {
            RsTupleFields::tuple_field_decl_list(&fields).count()
        });
        let body: Vec<String> = (0..positional_fields)
            .map(|index| format!("_{index}"))
            .collect();
        self.create_from_text(&format!(
            "fn f({struct_name}({}): {struct_name}) {{}}",
            body.join(", ")
        ))
        .expect("Failed to create pat tuple struct")
    }

    pub fn create_pat_tuple_struct_string(&self, name: &str, pats: &[RsPat]) -> RsPatTupleStruct {
        let pats_text = join(pats.iter().map(|it| it.syntax().text()), ", ");
        self.create_from_text(&format!("fn f({name}({pats_text}): {name}) {{}}"))
            .expect("Failed to create pat tuple struct")
    }

    pub fn create_pat_tuple(&self, field_num: usize) -> RsPatTup {
        let tuple = join((0..field_num).map(|index| format!("_{index}")), ", ");
        self.create_from_text(&format!("fn f() {{ let ({tuple}) = x; }}"))
            .expect("Failed to create pat tuple")
    }

    pub fn create_pat_rest(&self) -> RsPatRest {
        self.create_from_text("fn f(S {..}: S) {}")
            .expect("Failed to create pat rest")
    }

    pub fn create_cast_expr(&self, expr: &RsExpr, type_text: &str) -> RsCastExpr {
        let text = expr.syntax().text();
        match expr {
            RsExpr::BinaryExpr(_) => {
                self.create_expression_of_type(&format!("({text}) as {type_text}"))
            }
            _ => self.create_expression_of_type(&format!("{text} as {type_text}")),
        }
    }

    pub fn create_function_call_iterable<'a>(
        &self,
        function_name: &str,
        arguments: impl IntoIterator<Item = &'a RsExpr>,
    ) -> RsCallExpr {
        let arguments = join(arguments.into_iter().map(|it| it.syntax().text()), ", ");
        self.create_expression_of_type(&format!("{function_name}({arguments})"))
    }

    pub fn create_function_call_string(&self, function_name: &str, arguments: &str) -> RsCallExpr {
        self.create_expression_of_type(&format!("{function_name}({arguments})"))
    }

    pub fn create_assoc_function_call<'a>(
        &self,
        type_text: &str,
        method_name_text: &str,
        arguments: impl IntoIterator<Item = &'a RsExpr>,
    ) -> RsCallExpr {
        let is_correct_type_path = self
            .try_create_path(type_text, PathParsingMode::Type)
            .is_some();
        let type_path = if is_correct_type_path {
            type_text.to_owned()
        } else {
            format!("<{type_text}>")
        };
        let arguments = join(arguments.into_iter().map(|it| it.syntax().text()), ", ");
        self.create_expression_of_type(&format!("{type_path}::{method_name_text}({arguments})"))
    }

    pub fn create_no_args_method_call(&self, expr: &RsExpr, method_name_text: &str) -> RsDotExpr {
        let text = expr.syntax().text();
        match expr {
            RsExpr::BinaryExpr(_) | RsExpr::UnaryExpr(_) | RsExpr::CastExpr(_) => {
                self.create_expression_of_type(&format!("({text}).{method_name_text}()"))
            }
            _ => self.create_expression_of_type(&format!("{text}.{method_name_text}()")),
        }
    }

    pub fn try_create_method_call(
        &self,
        receiver: &RsExpr,
        method_name_text: &str,
        arguments: &[RsExpr],
    ) -> Option<RsDotExpr> {
        let arguments = join(arguments.iter().map(|it| it.syntax().text()), ", ");
        self.try_create_expression_of_type(&format!(
            "{}.{method_name_text}({arguments})",
            receiver.syntax().text()
        ))
    }

    pub fn try_create_value_argument_list(
        &self,
        arguments: &[RsExpr],
    ) -> Option<RsValueArgumentList> {
        let arguments = join(arguments.iter().map(|it| it.syntax().text()), ", ");
        self.create_from_text(&format!("fn bar() {{ foo({arguments}); }}"))
    }

    pub fn create_deref_expr(&self, expr: &RsExpr, n_of_derefs: usize) -> RsExpr {
        if n_of_derefs == 0 {
            return expr.clone();
        }
        let stars = "*".repeat(n_of_derefs);
        let text = expr.syntax().text();
        match expr {
            RsExpr::BinaryExpr(_) | RsExpr::CastExpr(_) => {
                self.create_expression_of_type(&format!("{stars}({text})"))
            }
            _ => self.create_expression_of_type(&format!("{stars}{text}")),
        }
    }

    pub fn create_vis_restriction(&self, path_text: &str) -> RsVisRestriction {
        let in_prefix = match path_text {
            "crate" | "super" | "self" => "",
            _ => "in ",
        };
        self.create_from_text::<RsFunction>(&format!("pub({in_prefix}{path_text}) fn foo() {{}}"))
            .and_then(|function| support::child::<RsVis>(function.syntax()))
            .and_then(|vis| vis.vis_restriction())
            .expect("Failed to create vis restriction element")
    }

    pub fn try_create_vis(&self, text: &str) -> Option<RsVis> {
        self.create_from_text(&format!("{text} fn foo() {{}}"))
    }

    pub fn create_vis(&self, text: &str) -> RsVis {
        self.try_create_vis(text).expect("Failed to create vis")
    }

    fn create_expression_of_type<E: AstNode>(&self, text: &str) -> E {
        self.try_create_expression_of_type(text).unwrap_or_else(|| {
            panic!(
                "Failed to create {} from `{text}`",
                std::any::type_name::<E>()
            )
        })
    }

    fn try_create_expression_of_type<E: AstNode>(&self, text: &str) -> Option<E> {
        E::cast(self.create_expression(text).syntax().clone())
    }

    pub fn create_dyn_trait_type(&self, path_text: &str) -> RsTraitType {
        self.create_from_text(&format!("type T = &dyn {path_text};}}"))
            .expect("Failed to create trait type")
    }

    pub fn create_pat(&self, pat_text: &str) -> RsPat {
        self.try_create_pat(pat_text)
            .expect("Failed to create pat element")
    }

    pub fn try_create_pat(&self, pat_text: &str) -> Option<RsPat> {
        match self.create_statement(&format!("let {pat_text};")) {
            RsStmt::LetDecl(decl) => decl.pat(),
            _ => None,
        }
    }

    pub fn create_assoc_type_binding(&self, name: &str, type_: &str) -> RsAssocTypeBinding {
        self.create_from_text(&format!("type T = &dyn Trait<{name}={type_}>;"))
            .expect("Failed to created assoc type binding")
    }
}

/// `"$text "` if `cond`, `" "` otherwise.
fn iff(text: &str, cond: bool) -> String {
    if cond {
        format!("{text} ")
    } else {
        " ".to_owned()
    }
}

fn join<S: AsRef<str>>(items: impl IntoIterator<Item = S>, separator: &str) -> String {
    let items: Vec<S> = items.into_iter().collect();
    let items: Vec<&str> = items.iter().map(AsRef::as_ref).collect();
    items.join(separator)
}

fn text_len(node: &impl AstNode) -> usize {
    usize::from(node.syntax().text_range().len())
}

/// The name of a named element, the unescaped text of its identifier.
fn element_name(node: &SyntaxNode) -> Option<String> {
    support::token(node, SyntaxKind::IDENTIFIER.raw())
        .map(|identifier| unescape_identifier(identifier.text()).to_owned())
}

/// The generic parameters of a list in source order, `RsTypeParameterList.getGenericParameters`.
fn generic_parameters(list: &RsTypeParameterList) -> Vec<SyntaxNode> {
    list.syntax()
        .children()
        .filter(|child| {
            matches!(
                SyntaxKind::from_raw(child.kind()),
                Some(
                    SyntaxKind::LIFETIME_PARAMETER
                        | SyntaxKind::TYPE_PARAMETER
                        | SyntaxKind::CONST_PARAMETER
                )
            )
        })
        .collect()
}

/// The tail expression of a block: the expression of its last statement if that statement
/// has no semicolon, `RsBlock.syntaxTailStmt.expr`.
fn syntax_tail_expr(block: &RsBlock) -> Option<RsExpr> {
    let stmt = block
        .syntax()
        .children()
        .filter(|child| RsStmt::can_cast(child.kind()))
        .last()?;
    let stmt = RsExprStmt::cast(stmt)?;
    if stmt.semicolon().is_some() {
        return None;
    }
    stmt.expr()
}

/// Applies the edits recorded by `edit` to the tree of `node` and returns the edited `node`.
fn edit_node<T: AstNode>(node: &T, edit: impl FnOnce(&mut SyntaxEditor)) -> T {
    let mut editor = SyntaxEditor::new(node.syntax().clone());
    edit(&mut editor);
    let result = editor
        .finish()
        .expect("invariant: replacing nodes of a synthetic tree is a valid edit");
    let range = result
        .text_edit
        .apply_to_range(node.syntax().text_range())
        .expect("invariant: the edits are inside the edited node");
    let ptr = SyntaxNodePtr {
        raw_kind: node.syntax().kind(),
        range,
    };
    ptr.to_node(&result.new_root)
        .and_then(T::cast)
        .expect("invariant: the edited node keeps its kind")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(node: &impl AstNode) -> String {
        node.syntax().text()
    }

    #[test]
    fn creates_expressions_and_items() {
        let factory = RsPsiFactory::new();
        let expr = factory.create_expression("a + b * c");
        assert!(matches!(expr, RsExpr::BinaryExpr(_)));
        assert_eq!(text(&expr), "a + b * c");
        assert_eq!(
            text(&factory.create_function("fn foo() -> i32 { 92 }")),
            "fn foo() -> i32 { 92 }"
        );
        assert_eq!(
            text(&factory.create_struct("struct S { a: i32 }")),
            "struct S { a: i32 }"
        );
        assert_eq!(text(&factory.create_enum_variant("A(i32)")), "A(i32)");
        assert_eq!(text(&factory.create_type("Vec<i32>")), "Vec<i32>");
        assert_eq!(
            text(&factory.create_use_item("foo::bar", "pub", Some("baz"))),
            "pub use foo::bar as baz;"
        );
        assert_eq!(
            text(&factory.create_outer_attr("derive(Debug)")),
            "#[derive(Debug)]"
        );
        assert_eq!(
            text(&factory.create_inner_attr("allow(dead_code)")),
            "#![allow(dead_code)]"
        );
        assert_eq!(text(&factory.create_meta_item("cfg(test)")), "cfg(test)");
        assert_eq!(text(&factory.create_pub_crate_restricted()), "pub(crate)");
        assert_eq!(
            text(&factory.create_vis_restriction("crate::foo")),
            "(in crate::foo)"
        );
        assert_eq!(text(&factory.create_vis_restriction("super")), "(super)");
        assert_eq!(text(&factory.create_ret_type("u8")), "-> u8");
        assert_eq!(text(&factory.create_mod_decl_item("type")), "mod r#type;");
        assert_eq!(text(&factory.create_pat("(a, mut b)")), "(a, mut b)");
        assert_eq!(
            text(&factory.create_pat_binding("x", true, true)),
            "ref  mut  x"
        );
        assert_eq!(text(&factory.create_pat_tuple(2)), "(_0, _1)");
        assert_eq!(text(&factory.create_label("a")), "'a");
        assert_eq!(text(&factory.create_lambda("|x| x + 1")), "|x| x + 1");
        assert_eq!(text(&factory.create_box("1")), "Box::new(1)");
        assert_eq!(
            text(&factory.create_assoc_type_binding("Item", "u8")),
            "Item=u8"
        );
        assert_eq!(
            text(&factory.create_type_param_bounds("Clone + Send")),
            ": Clone + Send"
        );
        assert_eq!(text(&factory.create_polybound("Clone")), "Clone");
        assert_eq!(
            text(&factory.create_type_parameter_list_iterable(["T", "U: Clone"])),
            "<T, U: Clone>"
        );
        assert_eq!(
            text(&factory.create_type_argument_list(["i32", "u8"])),
            "<i32, u8>"
        );
        assert_eq!(
            text(&factory.create_let_declaration(
                "x",
                Some(&factory.create_expression("1")),
                true,
                None
            )),
            "let mut x = 1;"
        );
        assert_eq!(
            text(&factory.create_macro_call(
                MacroExpansionContext::Item,
                MacroBraces::Parens,
                "foo",
                "a"
            )),
            "foo!(a);"
        );
        assert_eq!(
            text(&factory.create_macro_call_with_arguments(
                MacroExpansionContext::Expr,
                MacroBraces::Bracks,
                "vec",
                &["1", "2"]
            )),
            "vec![1, 2]"
        );
        assert!(
            factory
                .try_create_path("a::b<c>", PathParsingMode::Type)
                .is_some()
        );
        assert!(
            factory
                .try_create_path("a b", PathParsingMode::Value)
                .is_none()
        );
        let struct_ = factory.create_struct("struct S { a: i32, r#b: u8 }");
        assert_eq!(
            text(&factory.create_pat_struct_rs_struct_item(&struct_, None)),
            "S { a, b }"
        );
        let tuple = factory.create_struct("struct T(i32, u8);");
        assert_eq!(
            text(&factory.create_pat_tuple_struct_rs_struct_item(&tuple, None)),
            "T(_0, _1)"
        );
        let a = factory.create_expression("a");
        let b = factory.create_expression("b");
        assert_eq!(
            text(&factory.create_function_call_iterable("f", [&a, &b])),
            "f(a, b)"
        );
        assert_eq!(
            text(&factory.create_assoc_function_call("Foo", "new", [])),
            "Foo::new()"
        );
        assert_eq!(
            text(&factory.create_assoc_function_call("[u8]", "len", [&a])),
            "<[u8]>::len(a)"
        );
        let sum = factory.create_expression("a + b");
        assert_eq!(
            text(&factory.create_no_args_method_call(&sum, "abs")),
            "(a + b).abs()"
        );
        assert_eq!(text(&factory.create_deref_expr(&sum, 2)), "**(a + b)");
        assert_eq!(text(&factory.create_cast_expr(&a, "u8")), "a as u8");
        assert_eq!(
            text(&factory.create_inherent_impl_item(
                "Foo",
                Some(&factory.create_type_parameter_list_string("'a, T: Clone")),
                None
            )),
            "impl<'a, T: Clone> Foo <'a, T>  {  }"
        );
        let parameters = factory.create_type_parameter_list_string("'a: 'b, T: Clone = u8, U");
        let lifetimes: Vec<RsLifetimeParameter> = parameters.lifetime_parameter_list().collect();
        let types: Vec<RsTypeParameter> = parameters.type_parameter_list().collect();
        assert_eq!(
            text(&factory.create_where_clause(&lifetimes, &types)),
            "where 'a: 'b, T: Clone"
        );
    }

    #[test]
    fn creates_tokens() {
        let factory = RsPsiFactory::new();
        assert_eq!(factory.create_identifier("foo").text(), "foo");
        assert_eq!(factory.create_identifier("match").text(), "r#match");
        assert_eq!(factory.create_quote_identifier("'a").text(), "'a");
        assert_eq!(factory.create_comma().text(), ",");
        assert_eq!(factory.create_semicolon().text(), ";");
        assert_eq!(factory.create_colon().text(), ":");
        assert_eq!(factory.create_eq().text(), "=");
        assert_eq!(factory.create_dot_dot_eq().text(), "..=");
        assert_eq!(factory.create_colon_colon().text(), "::");
        assert_eq!(factory.create_plus().text(), "+");
        assert_eq!(factory.create_in().text(), "in");
        assert_eq!(factory.create_newline().text(), "\n");
        assert_eq!(factory.create_whitespace("  ").text(), "  ");
        assert_eq!(factory.create_unsafe_keyword().text(), "unsafe");
        assert_eq!(factory.create_async_keyword().text(), "async");
        assert_eq!(factory.create_line_comment(" hi").text(), "// hi");
        assert_eq!(factory.create_block_comment(" hi ").text(), "/* hi */");
    }

    #[test]
    fn creates_by_replacing_nodes() {
        let factory = RsPsiFactory::new();
        let sum = factory.create_expression("a + b");
        let try_ = factory.create_try_expression(&sum);
        assert_eq!(text(&try_), "a + b?");
        assert!(matches!(try_.expr(), Some(RsExpr::BinaryExpr(_))));

        let condition = factory.create_expression("x > 0");
        let then_expr = factory.create_expression("foo()");
        assert_eq!(
            text(&factory.create_if_expression(&condition, &then_expr)),
            "if x > 0 { foo() }"
        );
        let block_expr = factory.create_expression("{ bar(); 1 }");
        assert_eq!(
            text(&factory.create_if_expression(&condition, &block_expr)),
            "if x > 0 { bar(); 1 }"
        );
        let RsExpr::BlockExpr(then_block) = factory.create_expression("{ 1 }") else {
            panic!()
        };
        let RsExpr::BlockExpr(else_block) = factory.create_expression("{ 2 }") else {
            panic!()
        };
        assert_eq!(
            text(&factory.create_if_else_expression(
                &condition,
                &then_block.block().unwrap(),
                &else_block.block().unwrap()
            )),
            "if x > 0 { 1 } else { 2 }"
        );
        let field = factory.create_struct_literal_field_rs_expr("a", Some(&sum));
        assert_eq!(text(&field), "a: a + b");
        assert_eq!(
            text(&factory.create_struct_literal_field_rs_expr("a", None)),
            "a: ()"
        );
        assert_eq!(
            text(&factory.create_struct_literal_field_string("a", "1")),
            "a: 1"
        );
        let unsafe_block = factory.create_unsafe_block_expr_or_stmt(sum.syntax());
        assert_eq!(unsafe_block.text(), "unsafe { a + b }");
    }

    #[test]
    fn creates_files_and_statements() {
        let factory = RsPsiFactory::new();
        let file = factory.create_file("fn main() {}");
        assert!(file.file_id().is_none());
        assert!(matches!(
            file.psi_node().as_ast().unwrap().syntax().origin(),
            TreeOrigin::Synthetic { .. }
        ));
        assert_eq!(text(&factory.create_statement("let x = 1;")), "let x = 1;");
        assert!(
            factory
                .try_create_expr_stmt_with_semicolon("foo()")
                .is_some()
        );
        assert!(
            factory
                .try_create_expr_stmt_without_semicolon("foo()")
                .is_some()
        );
        assert!(
            factory
                .try_create_expr_stmt_with_semicolon("let x = 1")
                .is_none()
        );
        assert_eq!(factory.create_method_param("&self").text(), "&self");
        assert_eq!(factory.create_method_param("x: i32").text(), "x: i32");
        assert_eq!(
            text(&factory.create_format_macro_arg("\"{}\", a")),
            "\"{}\""
        );
        assert!(factory.create_macro_body("{ () => {} }").is_some());
    }
}
