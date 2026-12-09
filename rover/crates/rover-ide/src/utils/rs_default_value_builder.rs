//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsDefaultValueBuilder.kt

use std::cell::OnceCell;

use rover_core::psi::element::{AnyRsMod, PsiNode};
use rover_core::psi::ext::{
    AnyRsFieldDecl, RsFieldDecl, RsFieldDeclEscapedNameExt, RsFieldsOwnerExt,
    RsGenericDeclarationExt, RsNamedElement, RsStructItemExt, RsStructKind, RsTupleFieldDeclExt,
};
use rover_core::psi::psi_modification_utils::ensure_trailing_comma;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::{ImplLookup, KnownItems};
use rover_core::types::extensions::{
    ExtensionsRsElementExt, ExtensionsRsPatBindingExt, ExtensionsRsTypeReferenceExt,
};
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, Mutability, Ty, TyAdt, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsExpr, RsPatBinding, RsStructLiteral, RsStructLiteralBody, RsStructLiteralField,
};
use rover_syntax::literal::unescape_identifier;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

/// Builds default value expressions for types, e.g. to fill in missing struct fields or
/// function arguments. With `recursive`, the fields of structs are filled in as well.
pub struct RsDefaultValueBuilder<'db> {
    db: &'db RoverDb,
    items: KnownItems,
    mod_: AnyRsMod,
    psi_factory: RsPsiFactory,
    recursive: bool,
    impl_lookup: OnceCell<ImplLookup<'db>>,
}

impl<'db> RsDefaultValueBuilder<'db> {
    pub fn new(
        db: &'db RoverDb,
        items: KnownItems,
        mod_: AnyRsMod,
        psi_factory: RsPsiFactory,
        recursive: bool,
    ) -> RsDefaultValueBuilder<'db> {
        RsDefaultValueBuilder {
            db,
            items,
            mod_,
            psi_factory,
            recursive,
            impl_lookup: OnceCell::new(),
        }
    }

    fn default_value(&self) -> RsExpr {
        self.psi_factory.create_expression("()")
    }

    fn impl_lookup(&self) -> &ImplLookup<'db> {
        self.impl_lookup
            .get_or_init(|| self.mod_.impl_lookup(self.db))
    }

    fn is_smart_pointer(&self, item: &AnyRsStructOrEnumItemElement) -> bool {
        let db = self.db;
        [
            self.items.box_(db),
            self.items.rc(db),
            self.items.arc(db),
            self.items.cell(db),
            self.items.ref_cell(db),
            self.items.unsafe_cell(db),
            self.items.mutex(db),
        ]
        .iter()
        .any(|it| it.as_ref() == Some(item))
    }

    fn build_for_smart_ptr(
        &self,
        ty: &TyAdt,
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> RsExpr {
        let db = self.db;
        let item = &ty.item;
        let parameter = item.type_parameters(db).first().and_then(|parameter| {
            ty.type_parameter_values(db)
                .get_rs_type_parameter(db, parameter)
                .cloned()
        });
        let (Some(name), Some(parameter)) = (item.name(db), parameter) else {
            return self.default_value();
        };
        let argument = self.build_for(&parameter, bindings);
        RsExpr::CallExpr(self.psi_factory.create_assoc_function_call(
            &name,
            "new",
            std::iter::once(&argument),
        ))
    }

    /// A default value of type `ty`. Local variables in `bindings` are used for struct fields
    /// of the same name and a matching type.
    pub fn build_for(
        &self,
        ty: &Ty,
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> RsExpr {
        let factory = &self.psi_factory;
        match ty.kind() {
            TyKind::Bool(_) => factory.create_expression("false"),
            TyKind::Integer(..) => factory.create_expression("0"),
            TyKind::Float(..) => factory.create_expression("0.0"),
            TyKind::Char(_) => factory.create_expression("''"),
            TyKind::Reference(reference) => match reference.referenced.kind() {
                TyKind::Str(_) => factory.create_expression("\"\""),
                _ => self.create_ref_expr(
                    &self.build_for(&reference.referenced, bindings),
                    &[reference.mutability],
                ),
            },
            TyKind::Adt(adt) => self.build_for_adt(ty, adt, bindings),
            TyKind::Slice(_) | TyKind::Array(_) => factory.create_expression("[]"),
            TyKind::Tuple(tuple) => {
                let elements = tuple
                    .types
                    .iter()
                    .map(|element| self.build_for(element, bindings).syntax().text())
                    .collect::<Vec<_>>()
                    .join(", ");
                factory.create_expression(&format!("({elements})"))
            }
            _ => self.default_value(),
        }
    }

    fn build_for_adt(
        &self,
        ty: &Ty,
        adt: &TyAdt,
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> RsExpr {
        let db = self.db;
        let factory = &self.psi_factory;
        let item = &adt.item;
        if self.is_smart_pointer(item) {
            return self.build_for_smart_ptr(adt, bindings);
        }

        let impl_lookup = self.impl_lookup();
        let is_default = impl_lookup.is_default(ty).is_true();
        let default = if is_default {
            RsExpr::CallExpr(factory.create_assoc_function_call("Default", "default", []))
        } else {
            self.default_value()
        };

        let Some(name) = item.name(db) else {
            return default;
        };
        if self.items.option(db).as_ref() == Some(item) {
            return factory.create_expression("None");
        }
        if self.items.string(db).as_ref() == Some(item) {
            return factory.create_expression("\"\".to_string()");
        }
        if self.items.vec(db).as_ref() == Some(item) {
            return factory.create_expression("vec![]");
        }

        match item {
            AnyRsStructOrEnumItemElement::StructItem(item) => {
                if item.struct_kind(db) != RsStructKind::Struct
                    || !item.can_be_instantiated_in(db, &self.mod_)
                {
                    return default;
                }
                if is_default {
                    return default;
                }

                if item.block_fields(db).is_some() {
                    let literal = factory.create_struct_literal(&name);
                    if !self.recursive {
                        return RsExpr::StructLiteral(literal);
                    }
                    let fields = item
                        .named_fields(db)
                        .into_iter()
                        .map(AnyRsFieldDecl::from)
                        .collect::<Vec<_>>();
                    RsExpr::StructLiteral(self.fill_struct_literal(literal, &fields, bindings))
                } else if item.tuple_fields(db).is_some() {
                    let arguments = if self.recursive {
                        item.positional_fields(db)
                            .iter()
                            .map(|field| {
                                field.type_reference(db).map_or_else(Ty::unknown, |it| {
                                    it.norm_type_impl_lookup(db, impl_lookup)
                                })
                            })
                            .map(|ty| self.build_for(&ty, bindings))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    RsExpr::CallExpr(factory.create_function_call_iterable(&name, &arguments))
                } else {
                    factory.create_expression(&name)
                }
            }
            AnyRsStructOrEnumItemElement::EnumItem(item) => {
                if is_default {
                    return default;
                }
                let variant_without_fields = item
                    .enum_body(db)
                    .map(|body| body.enum_variant_list(db))
                    .unwrap_or_default()
                    .into_iter()
                    .find(|variant| variant.is_fieldless(db))
                    .and_then(|variant| variant.name(db));
                match variant_without_fields {
                    Some(variant) => factory.create_expression(&format!("{name}::{variant}")),
                    None => default,
                }
            }
        }
    }

    /// Fills the body of `literal` with every field of `fields`, returning the filled literal.
    fn fill_struct_literal(
        &self,
        literal: RsStructLiteral,
        fields: &[AnyRsFieldDecl],
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> RsStructLiteral {
        let Some(body) = literal.struct_literal_body() else {
            return literal;
        };
        let mut editor = SyntaxEditor::new(literal.syntax().clone());
        self.fill_struct(&mut editor, &body, fields, fields, bindings);
        match editor.finish() {
            Ok(edit) => edit
                .new_root
                .descendants()
                .find_map(RsStructLiteral::cast)
                .unwrap_or(literal),
            Err(error) => {
                tracing::error!("invalid syntax edit: {error}");
                literal
            }
        }
    }

    /// Adds `fields_to_add` to `struct_literal` with `editor`, placing every field next to the
    /// fields it is declared next to among `declared_fields` where possible. Returns the added
    /// fields.
    pub fn fill_struct(
        &self,
        editor: &mut SyntaxEditor,
        struct_literal: &RsStructLiteralBody,
        declared_fields: &[AnyRsFieldDecl],
        fields_to_add: &[AnyRsFieldDecl],
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> Vec<RsStructLiteralField> {
        let factory = &self.psi_factory;
        let mut fields: Vec<RsStructLiteralField> =
            struct_literal.struct_literal_field_list().collect();
        let force_multi_line = fields.is_empty() && fields_to_add.len() > 2;
        let is_multi_line = force_multi_line || struct_literal.syntax().text().contains('\n');

        let mut added_fields: Vec<RsStructLiteralField> = Vec::new();
        for (index, field_decl) in fields_to_add.iter().enumerate() {
            let Some(field) = self
                .find_local_binding(field_decl, bindings)
                .or_else(|| self.specialized_create_struct_literal_field(field_decl, bindings))
            else {
                continue;
            };
            match self.find_place_to_add(&field, &fields, declared_fields) {
                None => {
                    match fields.last() {
                        Some(last) if added_fields.contains(last) => {
                            editor.insert_after(last.syntax().clone(), factory.create_comma());
                        }
                        Some(last) => {
                            ensure_trailing_comma(self.db, editor, &[PsiNode::new(last.clone())])
                        }
                        None => {}
                    }
                    match struct_literal.rbrace() {
                        Some(rbrace) => editor.insert_before(rbrace, field.syntax().clone()),
                        None => {
                            editor.append_child(struct_literal.syntax(), field.syntax().clone())
                        }
                    }
                    if is_multi_line && index == fields_to_add.len() - 1 {
                        editor.insert_after(field.syntax().clone(), factory.create_comma());
                    }
                    fields.push(field.clone());
                }
                Some(add_before) => {
                    editor.insert_all_before(
                        add_before.syntax().clone(),
                        vec![field.syntax().clone().into(), factory.create_comma().into()],
                    );
                    let position = fields
                        .iter()
                        .position(|it| *it == add_before)
                        .unwrap_or(fields.len());
                    fields.insert(position, field.clone());
                }
            }
            added_fields.push(field);
        }

        if force_multi_line && let Some(lbrace) = struct_literal.lbrace() {
            editor.insert_after(lbrace, factory.create_newline());
        }

        added_fields
    }

    fn find_local_binding(
        &self,
        field_decl: &AnyRsFieldDecl,
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> Option<RsStructLiteralField> {
        let db = self.db;
        let name = field_name(db, field_decl)?;
        let ty = field_decl.type_reference(db)?.norm_type(db);

        let binding = bindings.get(name.as_str())?;
        let escaped_name = field_decl.escaped_name(db)?;
        let binding_ty = binding.type_(db);
        if ty.is_equivalent_to(Some(&binding_ty)) {
            Some(self.create_shorthand_struct_literal_field(&escaped_name))
        } else if self.is_ref_container(&ty, &binding_ty) {
            let expr = self.build_reference(&ty, self.psi_factory.create_expression(&escaped_name));
            Some(
                self.psi_factory
                    .create_struct_literal_field_rs_expr(&escaped_name, Some(&expr)),
            )
        } else {
            None
        }
    }

    fn create_shorthand_struct_literal_field(&self, name: &str) -> RsStructLiteralField {
        let literal = self
            .psi_factory
            .create_expression(&format!("S {{ {name} }}"));
        match literal {
            RsExpr::StructLiteral(literal) => literal
                .struct_literal_body()
                .and_then(|body| body.struct_literal_field_list().next()),
            _ => None,
        }
        .unwrap_or_else(|| {
            self.psi_factory
                .create_struct_literal_field_string(name, name)
        })
    }

    /// Whether `container` is `type_` behind zero or more references.
    fn is_ref_container(&self, container: &Ty, type_: &Ty) -> bool {
        if container == type_ {
            return true;
        }
        match container.kind() {
            TyKind::Reference(reference) => self.is_ref_container(&reference.referenced, type_),
            _ => false,
        }
    }

    /// `expr` behind the references of `type_`.
    fn build_reference(&self, type_: &Ty, expr: RsExpr) -> RsExpr {
        match type_.kind() {
            TyKind::Reference(reference) => self.create_ref_expr(
                &self.build_reference(&reference.referenced, expr),
                &[reference.mutability],
            ),
            _ => expr,
        }
    }

    fn create_ref_expr(&self, expr: &RsExpr, mutabilities: &[Mutability]) -> RsExpr {
        if mutabilities.is_empty() {
            return expr.clone();
        }
        let refs: String = mutabilities
            .iter()
            .map(|it| if it.is_mut() { "&mut " } else { "&" })
            .collect();
        let text = expr.syntax().text();
        match expr {
            RsExpr::BinaryExpr(_) | RsExpr::CastExpr(_) => self
                .psi_factory
                .create_expression(&format!("{refs}({text})")),
            _ => self.psi_factory.create_expression(&format!("{refs}{text}")),
        }
    }

    /// The existing field to add `field_to_add` before, or `None` to add it last.
    fn find_place_to_add(
        &self,
        field_to_add: &RsStructLiteralField,
        existing_fields: &[RsStructLiteralField],
        declared_fields: &[AnyRsFieldDecl],
    ) -> Option<RsStructLiteralField> {
        let db = self.db;
        let name = reference_name(field_to_add);
        let declared_name =
            |field: Option<&AnyRsFieldDecl>| field.and_then(|it| field_name(db, it));

        // If `field_to_add` is first in the original declaration, add it first
        if name == declared_name(declared_fields.first()) {
            return existing_fields.first().cloned();
        }

        // If it was last, add last
        if name == declared_name(declared_fields.last()) {
            return None;
        }

        let Some(pos) = declared_fields
            .iter()
            .position(|it| field_name(db, it) == name)
        else {
            tracing::error!("the field to add is not declared: {name:?}");
            return None;
        };
        let prev = declared_name(declared_fields.get(pos.checked_sub(1)?));
        let next = declared_name(declared_fields.get(pos + 1));
        let index_of = |declared: &Option<SmolStr>| {
            existing_fields
                .iter()
                .position(|it| reference_name(it) == *declared)
        };
        let prev_idx = index_of(&prev);
        let next_idx = index_of(&next);

        // Fit between two existing fields in the same order
        if let (Some(prev_idx), Some(next_idx)) = (prev_idx, next_idx)
            && prev_idx + 1 == next_idx
        {
            return Some(existing_fields[next_idx].clone());
        }
        // We have next field, but the order is different.
        // It's impossible to guess the best position, so
        // let's add to the end
        if next_idx.is_some() {
            return None;
        }

        prev_idx.and_then(|prev_idx| existing_fields.get(prev_idx + 1).cloned())
    }

    fn specialized_create_struct_literal_field(
        &self,
        field_decl: &AnyRsFieldDecl,
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> Option<RsStructLiteralField> {
        let db = self.db;
        let field_name = field_decl.escaped_name(db)?;
        let field_type = field_decl.type_reference(db)?.norm_type(db);
        let field_literal = self.build_for(&field_type, bindings);
        Some(
            self.psi_factory
                .create_struct_literal_field_rs_expr(&field_name, Some(&field_literal)),
        )
    }
}

fn field_name(db: &RoverDb, field: &AnyRsFieldDecl) -> Option<SmolStr> {
    match field {
        AnyRsFieldDecl::NamedFieldDecl(it) => RsNamedElement::name(it, db),
        AnyRsFieldDecl::TupleFieldDecl(it) => RsTupleFieldDeclExt::name(it, db),
    }
}

fn reference_name(field: &RsStructLiteralField) -> Option<SmolStr> {
    let name_element = field.identifier().or_else(|| field.integer_literal())?;
    Some(SmolStr::new(unescape_identifier(name_element.text())))
}
