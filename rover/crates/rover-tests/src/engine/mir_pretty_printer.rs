//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/mir/MirPrettyPrinter.kt

use std::fmt;

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::mir::MirBuilder;
use rover_core::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};
use rover_core::mir::schemas::{
    AggregateKind, Contents, FakeReadCause, MirAssertKind, MirBasicBlock, MirBinaryOperator,
    MirBody, MirBorrowKind, MirConstValue, MirConstant, MirConstantKind, MirLocal, MirLocation,
    MirOperand, MirPlace, MirProjectionElem, MirRvalue, MirScalar, MirSourceInfo, MirSourceScope,
    MirSpan, MirStatement, MirStatementKind, MirTerminator, MirTerminatorKind,
};
use rover_core::mir::{UtilsTyExt, UtilsTyIntegerExt};
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsFieldsOwner, AnyRsQualifiedNamedElement, ArithmeticOp, ComparisonOp, EqualityOp,
    OverloadableBinaryOperator, PsiElementExt, RsDocAndAttributeOwnerExt, RsEnumVariantExt,
    RsFieldsOwner, RsFieldsOwnerExt, RsNamedElement, UnaryOperator,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::resolve::known_items::KnownItemsRsElementExt;
use rover_core::thir::MirrorRsStructOrEnumItemElementExt;
use rover_core::types::consts::const_::{Const, ConstKind};
use rover_core::types::ty::{Mutability, Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsConstant, RsFunction, RsImplItem, RsSelfParameter};
use rover_test_harness::hooks::{HookError, HookResult};
use rustc_hash::FxHashSet;

const INDENT: &str = "    ";
const ALIGN: usize = 40;

/// `MirBuilder.build(file)` filtered to the function `fn_name`, printed by [`MirPrettyPrinter`].
pub fn mir_dump(db: &RoverDb, file: FileId, fn_name: &str) -> HookResult<String> {
    let body = build_fn_body(db, file, fn_name)?;
    let comments = ScopeCommentSupplier::new(db, "src/");
    Ok(MirPrettyPrinter::new(db, "src/", &body, &comments).print())
}

/// The single MIR body `MirBuilder.build(file)` returns, or the one of the function `fn_name`.
pub fn build_fn_body(db: &RoverDb, file: FileId, fn_name: &str) -> HookResult<MirBodyImpl> {
    let file = RsFile::from_file_id(db, file)
        .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
    let mut bodies = MirBuilder::build_rs_file(db, &file)
        .map_err(|error| HookError::Failed(format!("MIR building failed: {error}")))?;
    if bodies.len() != 1 {
        bodies.retain(|body| {
            body.source_element
                .cast::<PsiNode<RsFunction>>()
                .is_some_and(|function| function.name(db).as_deref() == Some(fn_name))
        });
    }
    match <[MirBodyImpl; 1]>::try_from(bodies) {
        Ok([body]) => Ok(body),
        Err(bodies) => Err(HookError::Failed(format!(
            "expected a single MIR body for `{fn_name}`, found {}",
            bodies.len()
        ))),
    }
}

/// The comments the printer appends to block headers, statements and terminators.
pub trait CommentSupplier {
    fn block_start_comment(&self, _block: &MirBasicBlockImpl) -> Option<String> {
        None
    }

    fn block_end_comment(&self, _block: &MirBasicBlockImpl) -> Option<String> {
        None
    }

    fn statement_comment(&self, _stmt: &MirStatement, _location: &MirLocation) -> Option<String> {
        None
    }

    fn terminator_comment(
        &self,
        _terminator: &MirTerminator,
        _location: &MirLocation,
    ) -> Option<String> {
        None
    }
}

/// Comments with the source scope and location, like `scope 0 at src/main.rs:3:9: 3:12`.
pub struct ScopeCommentSupplier<'a> {
    db: &'a RoverDb,
    filename_prefix: &'a str,
}

impl<'a> ScopeCommentSupplier<'a> {
    pub fn new(db: &'a RoverDb, filename_prefix: &'a str) -> ScopeCommentSupplier<'a> {
        ScopeCommentSupplier {
            db,
            filename_prefix,
        }
    }
}

impl CommentSupplier for ScopeCommentSupplier<'_> {
    fn statement_comment(&self, stmt: &MirStatement, _location: &MirLocation) -> Option<String> {
        Some(create_comment(self.db, self.filename_prefix, &stmt.source))
    }

    fn terminator_comment(
        &self,
        terminator: &MirTerminator,
        _location: &MirLocation,
    ) -> Option<String> {
        Some(create_comment(
            self.db,
            self.filename_prefix,
            &terminator.source,
        ))
    }
}

/// Prints a MIR body the way `rustc -Z dump-mir` does.
pub struct MirPrettyPrinter<'a> {
    db: &'a RoverDb,
    filename_prefix: &'a str,
    mir: &'a MirBodyImpl,
    comment_supplier: &'a dyn CommentSupplier,
    use_qualified_name: FxHashSet<AnyRsQualifiedNamedElement>,
}

impl<'a> MirPrettyPrinter<'a> {
    pub fn new(
        db: &'a RoverDb,
        filename_prefix: &'a str,
        mir: &'a MirBodyImpl,
        comment_supplier: &'a dyn CommentSupplier,
    ) -> MirPrettyPrinter<'a> {
        let known_items = mir.source_element.known_items(db);
        let use_qualified_name = [known_items.range(db), known_items.range_inclusive(db)]
            .into_iter()
            .flatten()
            .filter_map(|item| AnyRsQualifiedNamedElement::from_psi_node(item.psi()))
            .collect();
        MirPrettyPrinter {
            db,
            filename_prefix,
            mir,
            comment_supplier,
            use_qualified_name,
        }
    }

    pub fn print(&self) -> String {
        let mut out = String::new();
        self.print_intro(&mut out);
        for block in self.mir.basic_blocks() {
            out.push('\n');
            self.print_basic_block(&mut out, block);
        }
        out.push('}');
        out
    }

    fn print_basic_block(&self, out: &mut String, block: &MirBasicBlockImpl) {
        let cleanup = if block.unwind() { " (cleanup)" } else { "" };
        let header = format!("{INDENT}bb{}{cleanup}: {{", block.index());
        append_line(
            out,
            with_comment(header, self.comment_supplier.block_start_comment(block)),
        );
        for (index, stmt) in block.statements().iter().enumerate() {
            let statement = match &stmt.kind {
                MirStatementKind::Assign { place, rvalue } => format!(
                    "{INDENT}{INDENT}{} = {};",
                    self.format_place(place),
                    self.format_rvalue(rvalue)
                ),
                MirStatementKind::StorageLive { local } => {
                    format!("{INDENT}{INDENT}StorageLive({});", format_local(local))
                }
                MirStatementKind::StorageDead { local } => {
                    format!("{INDENT}{INDENT}StorageDead({});", format_local(local))
                }
                MirStatementKind::FakeRead { cause, place } => format!(
                    "{INDENT}{INDENT}FakeRead({}, {});",
                    format_fake_read_cause(cause),
                    format_local(&place.local)
                ),
            };
            append_line(
                out,
                with_comment(
                    statement,
                    self.comment_supplier
                        .statement_comment(stmt, &MirLocation::new(block.clone(), index)),
                ),
            );
        }
        let terminator = block.terminator();
        append_line(
            out,
            with_comment(
                self.format_terminator(&terminator),
                self.comment_supplier
                    .terminator_comment(&terminator, &block.terminator_location()),
            ),
        );
        append_line(
            out,
            with_comment(
                format!("{INDENT}}}"),
                self.comment_supplier.block_end_comment(block),
            ),
        );
    }

    fn format_terminator(&self, terminator: &MirTerminator) -> String {
        let mut out = format!(
            "{INDENT}{INDENT}{}",
            self.format_terminator_head(terminator)
        );
        let successors = terminator.successors();
        let labels = format_successor_labels(terminator);
        assert_eq!(successors.len(), labels.len());
        match successors.as_slice() {
            [] => {}
            [successor] => out.push_str(&format!(" -> bb{}", successor.index())),
            _ => {
                let targets = labels
                    .iter()
                    .zip(&successors)
                    .map(|(label, successor)| format!("{label}: bb{}", successor.index()))
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!(" -> [{targets}]"));
            }
        }
        out.push(';');
        out
    }

    fn format_terminator_head(&self, terminator: &MirTerminator) -> String {
        match &terminator.kind {
            MirTerminatorKind::Goto { .. } => "goto".to_owned(),
            MirTerminatorKind::SwitchInt { discriminant, .. } => {
                format!("switchInt({})", self.format_operand(discriminant))
            }
            MirTerminatorKind::Return => "return".to_owned(),
            MirTerminatorKind::Resume => "resume".to_owned(),
            MirTerminatorKind::Unreachable => "unreachable".to_owned(),
            MirTerminatorKind::Drop { place, .. } => format!("drop({})", self.format_place(place)),
            MirTerminatorKind::Call {
                callee,
                args,
                destination,
                ..
            } => {
                let args = args
                    .iter()
                    .map(|it| self.format_operand(it))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "{} = {}({args})",
                    self.format_place(destination),
                    self.format_operand(callee)
                )
            }
            MirTerminatorKind::Assert {
                cond,
                expected,
                msg,
                ..
            } => {
                let neg = if *expected { "" } else { "!" };
                format!(
                    "assert({neg}{}{})",
                    self.format_operand(cond),
                    self.format_assert_kind(msg)
                )
            }
            MirTerminatorKind::FalseEdge { .. } => "falseEdge".to_owned(),
            MirTerminatorKind::FalseUnwind { .. } => "falseUnwind".to_owned(),
        }
    }

    fn format_assert_kind(&self, msg: &MirAssertKind) -> String {
        match msg {
            MirAssertKind::OverflowNeg(arg) => format!(
                ", \"attempt to negate `{{}}`, which would overflow\", {}",
                self.format_operand(arg)
            ),
            MirAssertKind::Overflow { op, left, right } => {
                let left = self.format_operand(left);
                let right = self.format_operand(right);
                match op {
                    ArithmeticOp::Shl => format!(
                        ", \"attempt to shift left by `{{}}`, which would overflow\", {right}"
                    ),
                    ArithmeticOp::Shr => format!(
                        ", \"attempt to shift right by `{{}}`, which would overflow\", {right}"
                    ),
                    ArithmeticOp::Rem => format!(
                        ", \"attempt to compute the remainder of `{{}} % {{}}`, which would overflow\", {left}, {right}"
                    ),
                    ArithmeticOp::BitAnd => panic!("{op:?} can't overflow"),
                    _ => format!(
                        ", \"attempt to compute `{{}} {} {{}}`, which would overflow\", {left}, {right}",
                        op.sign()
                    ),
                }
            }
            MirAssertKind::DivisionByZero(arg) => format!(
                ", \"attempt to divide `{{}}` by zero\", {}",
                self.format_operand(arg)
            ),
            MirAssertKind::ReminderByZero(arg) => format!(
                ", \"attempt to calculate the remainder of `{{}}` with a divisor of zero\", {}",
                self.format_operand(arg)
            ),
            MirAssertKind::BoundsCheck { len, index } => format!(
                ", \"index out of bounds: the length is {{}} but the index is {{}}\", {}, {}",
                self.format_operand(len),
                self.format_operand(index)
            ),
        }
    }

    fn format_rvalue(&self, rvalue: &MirRvalue) -> String {
        match rvalue {
            MirRvalue::BinaryOpUse { op, left, right } => {
                let op_name = match op {
                    MirBinaryOperator::Arithmetic(op) => op.trait_name(),
                    MirBinaryOperator::Equality(EqualityOp::Eq) => "Eq",
                    MirBinaryOperator::Equality(EqualityOp::Excleq) => "Ne",
                    MirBinaryOperator::Comparison(ComparisonOp::Lt) => "Lt",
                    MirBinaryOperator::Comparison(ComparisonOp::Gt) => "Gt",
                    MirBinaryOperator::Comparison(ComparisonOp::Gteq) => "Ge",
                    MirBinaryOperator::Comparison(ComparisonOp::Lteq) => "Le",
                    MirBinaryOperator::Offset => not_implemented("Offset binary operator"),
                };
                format!(
                    "{op_name}({}, {})",
                    self.format_operand(left),
                    self.format_operand(right)
                )
            }
            MirRvalue::UnaryOpUse { op, operand } => {
                let op = match op {
                    UnaryOperator::Minus => "Neg",
                    UnaryOperator::Not => "Not",
                    _ => not_implemented("unary operator"),
                };
                format!("{op}({})", self.format_operand(operand))
            }
            MirRvalue::Discriminant(place) => format!("discriminant({})", self.format_place(place)),
            MirRvalue::NullaryOpUse => not_implemented("NullaryOpUse"),
            MirRvalue::ThreadLocalRef => not_implemented("ThreadLocalRef"),
            MirRvalue::Use(operand) => self.format_operand(operand),
            MirRvalue::CheckedBinaryOpUse { op, left, right } => {
                let MirBinaryOperator::Arithmetic(arithmetic) = op else {
                    panic!("{op:?} can't be checked");
                };
                format!(
                    "Checked{}({}, {})",
                    arithmetic.trait_name(),
                    self.format_operand(left),
                    self.format_operand(right)
                )
            }
            MirRvalue::CopyForDeref => not_implemented("CopyForDeref"),
            MirRvalue::AddressOf => not_implemented("AddressOf"),
            MirRvalue::Repeat { operand, count } => {
                format!(
                    "[{}; {}]",
                    self.format_operand(operand),
                    format_const(self.db, count)
                )
            }
            MirRvalue::Aggregate { operands, kind } => match kind {
                AggregateKind::Array { .. } => format!("[{}]", self.format_operands(operands)),
                AggregateKind::Tuple => match operands.as_slice() {
                    [operand] => format!("({},)", self.format_operand(operand)),
                    _ => format!("({})", self.format_operands(operands)),
                },
                AggregateKind::Adt {
                    definition,
                    variant_index,
                    ty,
                } => self.format_adt(&definition.variant(self.db, *variant_index), ty, operands),
            },
            MirRvalue::Ref { borrow_kind, place } => {
                let mut_ = if *borrow_kind == MirBorrowKind::Shared {
                    ""
                } else {
                    "mut "
                };
                format!("&{mut_}{}", self.format_place(place))
            }
            MirRvalue::Len(place) => format!("Len({})", self.format_place(place)),
            MirRvalue::Cast { operand, ty, .. } => format!(
                "{} as {} (IntToInt)",
                self.format_operand(operand),
                self.format_ty(ty)
            ),
        }
    }

    fn format_adt(
        &self,
        definition: &AnyRsFieldsOwner,
        ty: &Ty,
        operands: &[MirOperand],
    ) -> String {
        let db = self.db;
        let name = match definition {
            AnyRsFieldsOwner::StructItem(struct_item) => {
                let name = struct_item.name(db).expect("struct without a name");
                let lang_attributes = struct_item
                    .get_traversed_raw_attributes(db, false)
                    .lang_attributes(db);
                if lang_attributes
                    .iter()
                    .any(|it| it == "Range" || it == "RangeInclusive")
                {
                    let type_arguments = match ty.kind() {
                        TyKind::Adt(adt) => format!(
                            "::<{}>",
                            adt.type_arguments
                                .iter()
                                .map(|it| ty_to_string(db, it))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        _ => String::new(),
                    };
                    format!("std::ops::{name}{type_arguments}")
                } else {
                    name.to_string()
                }
            }
            AnyRsFieldsOwner::EnumVariant(variant) => format!(
                "{}::{}",
                variant
                    .parent_enum(db)
                    .name(db)
                    .expect("enum without a name"),
                variant.name(db).expect("enum variant without a name")
            ),
        };
        if definition.is_fieldless(db) {
            name
        } else if definition.tuple_fields(db).is_some() {
            format!("{name}({})", self.format_operands(operands))
        } else {
            let fields = definition.named_fields(db);
            assert_eq!(fields.len(), operands.len());
            let fields = fields
                .iter()
                .zip(operands)
                .map(|(field, value)| {
                    format!(
                        "{}: {}",
                        field.name(db).unwrap_or_default(),
                        self.format_operand(value)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("{name} {{ {fields} }}")
        }
    }

    fn format_operands(&self, operands: &[MirOperand]) -> String {
        operands
            .iter()
            .map(|it| self.format_operand(it))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn format_operand(&self, operand: &MirOperand) -> String {
        match operand {
            MirOperand::Constant(constant) => {
                let formatted = self.format_constant(constant);
                let is_fn_value = matches!(constant.kind, MirConstantKind::Value { .. })
                    && matches!(
                        constant.ty().kind(),
                        TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_)
                    );
                if is_fn_value {
                    formatted
                } else {
                    format!("const {formatted}")
                }
            }
            MirOperand::Move(place) => format!("move {}", self.format_place(place)),
            MirOperand::Copy(place) => self.format_place(place),
        }
    }

    fn format_place(&self, place: &MirPlace) -> String {
        let mut out = String::new();
        for projection in place.projections.iter().rev() {
            match projection {
                MirProjectionElem::Downcast { .. } | MirProjectionElem::Field { .. } => {
                    out.push('(')
                }
                MirProjectionElem::Deref => out.push_str("(*"),
                MirProjectionElem::Index(_) | MirProjectionElem::ConstantIndex { .. } => {}
            }
        }
        out.push_str(&format_local(&place.local));
        for projection in &place.projections {
            match projection {
                MirProjectionElem::Downcast {
                    name,
                    variant_index,
                } => match name {
                    Some(name) => out.push_str(&format!(" as {name})")),
                    None => out.push_str(&format!(" as variant#{variant_index})")),
                },
                MirProjectionElem::Field { field_index, elem } => {
                    out.push_str(&format!(".{field_index}: {})", ty_to_string(self.db, elem)))
                }
                MirProjectionElem::Deref => out.push(')'),
                MirProjectionElem::Index(index) => out.push_str(&format!("[_{}]", index.index)),
                MirProjectionElem::ConstantIndex {
                    offset, min_length, ..
                } => out.push_str(&format!("[{offset} of {min_length}]")),
            }
        }
        out
    }

    fn format_constant(&self, constant: &MirConstant) -> String {
        match &constant.kind {
            MirConstantKind::Value { const_value, ty } => self.format_const_value(const_value, ty),
            MirConstantKind::Unevaluated { .. } => "_".to_owned(),
        }
    }

    fn format_const_value(&self, const_value: &MirConstValue, ty: &Ty) -> String {
        match const_value {
            MirConstValue::Scalar(MirScalar::Int(scalar_int)) => {
                let value = scalar_int.data.to_string();
                match ty.kind() {
                    TyKind::Integer(integer, _) => {
                        if ty.is_signed() && integer.min_value().to_string() == value {
                            format!("{}::MIN", integer.name())
                        } else {
                            format!("{value}_{}", integer.name())
                        }
                    }
                    TyKind::Bool(_) => match value.as_str() {
                        "0" => "false".to_owned(),
                        "1" => "true".to_owned(),
                        _ => not_implemented("boolean scalar other than 0 or 1"),
                    },
                    _ => not_implemented("scalar constant of a non-integer, non-boolean type"),
                }
            }
            MirConstValue::ZeroSized => match ty.kind() {
                TyKind::Unit(_) => "()".to_owned(),
                TyKind::FunctionDef(function) => function
                    .def
                    .name(self.db)
                    .map(|it| it.to_string())
                    .unwrap_or_default(),
                _ => not_implemented("zero-sized constant of this type"),
            },
        }
    }

    fn print_intro(&self, out: &mut String) {
        self.print_mir_signature(out);
        append_line(out, "{".to_owned());
        let scope_tree = self.mir.source_scopes_tree();
        self.print_scope_tree(out, &scope_tree, self.mir.outermost_scope(), 1);
    }

    fn print_mir_signature(&self, out: &mut String) {
        let db = self.db;
        let source = &self.mir.source_element;
        if let Some(constant) = source.cast::<PsiNode<RsConstant>>() {
            let node = constant.syntax_node(db);
            let keyword = if node.const_().is_some() {
                "const "
            } else if node.static_().is_some() && node.mut_().is_some() {
                "static mut "
            } else if node.static_().is_some() {
                "static "
            } else {
                panic!("Unexpected RsConstant");
            };
            let name = constant
                .name(db)
                .unwrap_or_else(|| not_implemented("constant without a name"));
            out.push_str(&format!(
                "{keyword}{name}: {} = ",
                self.format_ty(&self.mir.return_local().ty)
            ));
        } else if let Some(function) = source.cast::<PsiNode<RsFunction>>() {
            out.push_str("fn ");
            let impl_item = function
                .parent(db)
                .and_then(|members| members.parent(db))
                .and_then(|it| it.cast::<RsImplItem>());
            if let Some(impl_item) = impl_item {
                let node = impl_item.syntax_node(db);
                let impl_ = node.impl_().expect("impl without an `impl` keyword");
                let type_reference = node
                    .type_reference()
                    .expect("Could not find type reference of impl");
                let file = SourceFile::of(db, &impl_item.psi());
                let location = LocationRange {
                    file_name: format!("{}{}", self.filename_prefix, file.name),
                    start: file.location(impl_.text_range().start()),
                    end: file.location(type_reference.syntax().text_range().end()),
                };
                out.push_str(&format!("<impl at {location}>::"));
            }
            out.push_str(&function.name(db).unwrap_or_default());
            let args = self
                .mir
                .args()
                .iter()
                .map(|arg| format!("{}: {}", format_local(arg), self.format_ty(&arg.ty)))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!(
                "({args}) -> {} ",
                self.format_ty(&self.mir.return_local().ty)
            ));
        } else {
            not_implemented("MIR of an element other than a function or a constant");
        }
    }

    fn format_ty(&self, ty: &Ty) -> String {
        ty.render(
            self.db,
            Some(&self.mir.source_element),
            usize::MAX,
            "<unknown>",
            "<anonymous>",
            "'<unknown>",
            "<unknown>",
            "{integer}",
            "{float}",
            &self.use_qualified_name,
            true,
            false,
            true,
            true,
        )
    }

    fn print_scope_tree(
        &self,
        out: &mut String,
        scope_tree: &indexmap::IndexMap<MirSourceScope, Vec<MirSourceScope>>,
        parent: &MirSourceScope,
        depth: usize,
    ) {
        let indent = INDENT.repeat(depth);
        for var_debug_info in self.mir.var_debug_info() {
            if var_debug_info.source.scope != *parent {
                continue;
            }
            let debug_info = format!(
                "{indent}debug {} => {};",
                var_debug_info.name,
                self.format_debug_info_contents(&var_debug_info.contents)
            );
            let comment = format!("in {}", self.create_comment(&var_debug_info.source));
            append_line(out, with_comment(debug_info, Some(comment)));
        }
        for local in self.mir.local_decls() {
            if (1..=self.mir.arg_count()).contains(&local.index) || local.source.scope != *parent {
                continue;
            }
            let mut_ = match local.mutability {
                Mutability::Mutable => "mut ",
                Mutability::Immutable => "",
            };
            let definition = format!(
                "{indent}let {mut_}{}: {};",
                format_local(local),
                self.format_ty(&local.ty)
            );
            let local_name = if local.index == 0 {
                " return place"
            } else {
                ""
            };
            let comment = self.create_comment(&local.source);
            append_line(
                out,
                with_comment_as_is(definition, &format!(" //{local_name} in {comment}")),
            );
        }
        let Some(children) = scope_tree.get(parent) else {
            return;
        };
        for child in children {
            append_line(out, format!("{indent}scope {} {{", child.index));
            self.print_scope_tree(out, scope_tree, child, depth + 1);
            append_line(out, format!("{indent}}}"));
        }
    }

    fn format_debug_info_contents(&self, contents: &Contents) -> String {
        match contents {
            Contents::Composite { .. } => not_implemented("composite debug info"),
            Contents::Constant(constant) => self.format_constant(constant),
            Contents::Place(place) => self.format_place(place),
        }
    }

    fn create_comment(&self, source: &MirSourceInfo) -> String {
        create_comment(self.db, self.filename_prefix, source)
    }
}

#[track_caller]
fn not_implemented(what: &str) -> ! {
    panic!("not implemented: {what}")
}

fn append_line(out: &mut String, line: String) {
    out.push_str(&line);
    out.push('\n');
}

fn with_comment(line: String, comment: Option<String>) -> String {
    match comment {
        Some(comment) => with_comment_as_is(line, &format!(" // {comment}")),
        None => line,
    }
}

fn with_comment_as_is(line: String, comment: &str) -> String {
    let padding = ALIGN.saturating_sub(line.encode_utf16().count());
    format!("{line}{}{comment}", " ".repeat(padding))
}

fn format_local(local: &MirLocal) -> String {
    format!("_{}", local.index)
}

fn format_fake_read_cause(cause: &FakeReadCause) -> &'static str {
    match cause {
        FakeReadCause::ForMatchedPlace(element) => {
            debug_assert!(element.is_none());
            "ForMatchedPlace(None)"
        }
        FakeReadCause::ForLet(element) => {
            debug_assert!(element.is_none());
            "ForLet(None)"
        }
        FakeReadCause::ForIndex => "ForIndex",
    }
}

fn format_successor_labels(terminator: &MirTerminator) -> Vec<String> {
    let optional = |label: &str, target: bool| target.then(|| label.to_owned());
    match &terminator.kind {
        MirTerminatorKind::Return | MirTerminatorKind::Resume | MirTerminatorKind::Unreachable => {
            Vec::new()
        }
        MirTerminatorKind::Goto { .. } => vec![String::new()],
        MirTerminatorKind::SwitchInt { targets, .. } => targets
            .values()
            .iter()
            .map(|it| it.to_string())
            .chain(["otherwise".to_owned()])
            .collect(),
        MirTerminatorKind::Call { target, unwind, .. } => [
            optional("return", target.is_some()),
            optional("unwind", unwind.is_some()),
        ]
        .into_iter()
        .flatten()
        .collect(),
        MirTerminatorKind::Drop { unwind, .. } => ["return".to_owned()]
            .into_iter()
            .chain(optional("unwind", unwind.is_some()))
            .collect(),
        MirTerminatorKind::Assert { unwind, .. } => ["success".to_owned()]
            .into_iter()
            .chain(optional("unwind", unwind.is_some()))
            .collect(),
        MirTerminatorKind::FalseEdge { .. } => vec!["real".to_owned(), "imaginary".to_owned()],
        MirTerminatorKind::FalseUnwind { unwind, .. } => ["real".to_owned()]
            .into_iter()
            .chain(optional("unwind", unwind.is_some()))
            .collect(),
    }
}

/// `Ty.toString()`.
fn ty_to_string(db: &RoverDb, ty: &Ty) -> String {
    ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &FxHashSet::default(),
        true,
        false,
        false,
        false,
    )
}

/// `Const.toString()`.
fn format_const(db: &RoverDb, const_: &Const) -> String {
    match const_.kind() {
        ConstKind::Value(value) => value.to_string(),
        ConstKind::ConstParameter(parameter) => parameter
            .parameter
            .name(db)
            .map_or_else(|| "<unknown>".to_owned(), |it| it.to_string()),
        _ => "<unknown>".to_owned(),
    }
}

fn create_comment(db: &RoverDb, filename_prefix: &str, source: &MirSourceInfo) -> String {
    let scope_at = format!("scope {} at", source.scope.index);
    let reference = source
        .span
        .reference()
        .expect("can't print fake source info");
    let file = SourceFile::of(db, reference);
    let file_name = format!("{filename_prefix}{}", file.name);
    let range = reference.text_range();
    let (start, end) = match &source.span {
        MirSpan::Full(_) => {
            let end = reference
                .cast::<RsSelfParameter>()
                .map(|it| it.syntax_node(db))
                .filter(|it| it.colon().is_some())
                .and_then(|it| it.self_())
                .map_or(range.end(), |self_| self_.text_range().end());
            (file.location(range.start()), file.location(end))
        }
        MirSpan::EndPoint(_) => {
            let end = file.location(range.end());
            (end.previous(), end)
        }
        MirSpan::End(_) => (file.location(range.end()), file.location(range.end())),
        MirSpan::Start(_) => (file.location(range.start()), file.location(range.start())),
        MirSpan::Fake => unreachable!("fake spans have no reference"),
    };
    let location = LocationRange {
        file_name,
        start,
        end,
    };
    format!("{scope_at} {location}")
}

/// The name and the text of the file an element belongs to, IntelliJ's
/// `contextualFile.originalFile` with its document.
struct SourceFile {
    name: String,
    text: String,
}

impl SourceFile {
    fn of(db: &RoverDb, element: &PsiNode<RsNode>) -> SourceFile {
        let file = element
            .contextual_file(db)
            .expect("element without a file")
            .original_file(db);
        let name = match &file {
            RsFileBase::File(file) => file.name(db).unwrap_or_default(),
            RsFileBase::CodeFragment(_) => String::new(),
        };
        SourceFile {
            name,
            text: file.text(db),
        }
    }

    fn location(&self, offset: TextSize) -> Location {
        let before = &self.text[..usize::from(offset)];
        let line_start = before.rfind('\n').map_or(0, |it| it + 1);
        Location {
            line: before.matches('\n').count(),
            line_offset: before[line_start..].encode_utf16().count(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Location {
    line: usize,
    line_offset: usize,
}

impl Location {
    fn previous(self) -> Location {
        Location {
            line: self.line,
            line_offset: self
                .line_offset
                .checked_sub(1)
                .expect("location before the start of a line"),
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line + 1, self.line_offset + 1)
    }
}

struct LocationRange {
    file_name: String,
    start: Location,
    end: Location,
}

impl fmt::Display for LocationRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.file_name, self.start, self.end)
    }
}
