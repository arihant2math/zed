//! Inference of macro call expressions.

use super::*;

impl<'a, 'db> RsTypeInferenceWalker<'a, 'db> {
    pub(super) fn infer_macro_expr_type(
        &mut self,
        macro_expr: &PsiNode<RsMacroExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let items = self.items();
        let Some(macro_call) = macro_expr.macro_call(db) else {
            return Ty::unknown();
        };

        let definition = macro_call.resolve_to_macro(db);
        if definition.is_some_and(|it| it.containing_crate(db).origin() != PackageOrigin::Stdlib) {
            self.infer_child_exprs_recursively(&macro_call.upcast());
            return self.infer_macro_as_expr(&macro_call, expected);
        }

        let name = macro_call.macro_name(db);
        let syntax = macro_call.syntax_node(db);
        if let Some(expr_argument) = syntax.expr_macro_argument() {
            let Some(argument) = expr_argument.expr() else {
                return Ty::unknown();
            };
            let ty = self.infer_type(&PsiNode::new(argument));
            return if name == "dbg" { ty } else { Ty::unknown() };
        }

        if let Some(vec_argument) = syntax.vec_macro_argument() {
            let vec = items.vec(db);
            let expected_elem_ty =
                expected
                    .ty_as_nullable(self.ctx)
                    .and_then(|ty| match ty.kind() {
                        TyKind::Adt(adt) if vec.as_ref() == Some(&adt.item) => {
                            adt.type_arguments.first().cloned()
                        }
                        _ => None,
                    });
            let exprs: Vec<PsiNode<RsExpr>> = vec_argument.expr_list().map(PsiNode::new).collect();
            let element_type = if vec_argument.semicolon().is_some() {
                // vec![value; repeat]
                match exprs.first() {
                    Some(value_expr) => {
                        if let Some(repeat_expr) = exprs.get(1) {
                            self.infer_type_coercable_to(
                                repeat_expr,
                                Ty::integer(TyInteger::USize),
                            );
                        }
                        match &expected_elem_ty {
                            Some(expected_elem_ty) => {
                                self.infer_type_coercable_to(value_expr, expected_elem_ty.clone())
                            }
                            None => self.infer_type(value_expr),
                        }
                    }
                    None => Ty::unknown(),
                }
            } else {
                // vec![value1, value2, value3]
                let element_types: Vec<Ty> = exprs
                    .iter()
                    .map(|it| self.infer_expr_type_expected_ty(it, expected_elem_ty.clone()))
                    .collect();
                let element_type = if element_types.is_empty() {
                    TyInfer::ty_var(None)
                } else {
                    self.get_more_complete_type(&element_types)
                };

                match expected_elem_ty {
                    Some(expected_elem_ty)
                        if self
                            .ctx
                            .try_coerce(self.lookup, &element_type, &expected_elem_ty)
                            .is_ok() =>
                    {
                        expected_elem_ty
                    }
                    _ => element_type,
                }
            };
            return find_vec_for_element_ty(db, items, element_type);
        }

        self.infer_child_exprs_recursively(&macro_call.upcast());
        if syntax.assert_macro_argument().is_some() {
            return Ty::unit();
        }
        if syntax.format_macro_argument().is_some() {
            return self.infer_format_macro(&macro_call, expected);
        }
        if syntax.include_macro_argument().is_some() {
            return self.infer_include_macro(&macro_call);
        }
        let str_ref = || Ty::from(TyReference::new(Ty::str(), Mutability::Immutable));
        match name.as_str() {
            "env" | "concat" | "file" | "stringify" | "module_path" => str_ref(),
            "option_env" => find_option_for_element_ty(db, items, str_ref()),
            "line" | "column" => Ty::integer(TyInteger::U32),
            "cfg" => Ty::bool(),
            "offset_of" => {
                self.infer_macro_as_expr(&macro_call, Expectation::NoExpectation);
                Ty::integer(TyInteger::USize)
            }
            _ => self.infer_macro_as_expr(&macro_call, expected),
        }
    }

    fn infer_include_macro(&self, macro_call: &PsiNode<RsMacroCall>) -> Ty {
        match macro_call.macro_name(self.db()).as_str() {
            "include_str" => Ty::from(TyReference::new(Ty::str(), Mutability::Immutable)),
            "include_bytes" => Ty::from(TyReference::new(
                Ty::from(TyArray::new(Ty::integer(TyInteger::U8), Const::unknown())),
                Mutability::Immutable,
            )),
            _ => Ty::unknown(),
        }
    }

    fn infer_macro_as_expr(
        &mut self,
        macro_call: &PsiNode<RsMacroCall>,
        expected: Expectation,
    ) -> Ty {
        match macro_call.expansion(self.db()) {
            Some(MacroExpansion {
                kind: MacroExpansionKind::Expr { expr },
                ..
            }) => self.infer_expr_type(&expr, expected, Needs::None),
            _ => Ty::unknown(),
        }
    }

    fn infer_format_macro(
        &mut self,
        macro_call: &PsiNode<RsMacroCall>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let inferred_ty = self.infer_macro_as_expr(macro_call, expected);
        let name = macro_call.macro_name(db);
        match name.as_str() {
            _ if name.contains("print") => Ty::unit(),
            "format" => declared_type_of(db, self.items().string(db)),
            "format_args" => declared_type_of(db, self.items().arguments(db)),
            "unimplemented" | "unreachable" | "panic" => Ty::never(),
            _ => inferred_ty,
        }
    }

    fn infer_child_exprs_recursively(&mut self, psi: &PsiNode<RsNode>) {
        if let Some(expr) = psi.cast::<RsExpr>() {
            self.infer_type(&expr);
            return;
        }
        for child in psi.syntax(self.db()).children() {
            self.infer_child_exprs_recursively(&PsiNode::new(RsNode::from(child)));
        }
    }
}
