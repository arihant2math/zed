//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirVisitor.kt

use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{
    AggregateKind, Contents, MirAssertKind, MirBasicBlock, MirBody, MirBorrowKind, MirConstant,
    MirLocal, MirLocation, MirOperand, MirPlace, MirProjectionElem, MirRvalue, MirSourceInfo,
    MirSourceScope, MirSpan, MirStatement, MirStatementKind, MirTerminator, MirTerminatorKind,
    MirVarDebugInfo, PlaceElem,
};
use crate::types::consts::const_::Const;
use crate::types::ty::Ty;

// https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/mir/visit.rs#L1206
pub trait MirVisitor {
    fn return_place(&self) -> MirLocal;

    fn visit_body<B>(&mut self, body: &B)
    where
        B: MirBody<BasicBlock = MirBasicBlockImpl> + ?Sized,
    {
        for block in body.basic_blocks() {
            self.visit_basic_block(block);
        }
        for scope in body.source_scopes() {
            self.visit_source_scope(scope);
        }
        for local in body.local_decls() {
            self.visit_local_decl(local);
        }
        for var_debug_info in body.var_debug_info() {
            self.visit_var_debug_info(body, var_debug_info);
        }
        self.visit_span(body.span());
    }

    fn visit_basic_block(&mut self, block: &MirBasicBlockImpl) {
        for (index, statement) in block.statements().iter().enumerate() {
            let location = MirLocation::new(block.clone(), index);
            self.visit_statement(statement, &location);
        }
        self.visit_terminator(&block.terminator(), &block.terminator_location());
    }

    fn visit_source_scope(&mut self, scope: &MirSourceScope) {
        self.visit_span(&scope.span);
        if let Some(parent) = scope.parent_scope() {
            self.visit_source_scope(parent);
        }
    }

    fn visit_local_decl(&mut self, local: &MirLocal) {
        let context = TyContext::LocalDecl {
            local: local.clone(),
            source_info: local.source.clone(),
        };
        self.visit_ty(&local.ty, &context);
        self.visit_source_info(&local.source);
    }

    fn visit_var_debug_info<B>(&mut self, body: &B, var_debug_info: &MirVarDebugInfo)
    where
        B: MirBody<BasicBlock = MirBasicBlockImpl> + ?Sized,
    {
        self.visit_source_info(&var_debug_info.source);
        let Some(first_block) = body.basic_blocks().iter().find(|it| it.index() == 0) else {
            return;
        };
        let location = MirLocation::new(first_block.clone(), 0);
        match &var_debug_info.contents {
            Contents::Constant(constant) => self.visit_constant(constant, &location),
            Contents::Place(place) => self.visit_place(
                place,
                &MirPlaceContext::NonUse(NonUse::VarDebugInfo),
                &location,
            ),
            Contents::Composite { ty, fragments } => {
                self.visit_ty(ty, &TyContext::Location(location.clone()));
                for fragment in fragments {
                    self.visit_place(
                        &fragment.contents,
                        &MirPlaceContext::NonUse(NonUse::VarDebugInfo),
                        &location,
                    );
                }
            }
        }
    }

    fn visit_place(&mut self, place: &MirPlace, context: &MirPlaceContext, location: &MirLocation) {
        let mut context = *context;
        if !place.projections.is_empty() && context.is_use() {
            context = if context.is_mutating_use() {
                MirPlaceContext::MutatingUse(MutatingUse::Projection)
            } else {
                MirPlaceContext::NonMutatingUse(NonMutatingUse::Projection)
            };
        }
        self.visit_local(&place.local, &context, location);
        self.visit_projection(place, &context, location);
    }

    fn visit_projection(
        &mut self,
        place: &MirPlace,
        _context: &MirPlaceContext,
        location: &MirLocation,
    ) {
        for elem in place.projections.iter().rev() {
            self.visit_projection_elem(elem, location);
        }
    }

    fn visit_projection_elem(&mut self, elem: &PlaceElem, location: &MirLocation) {
        match elem {
            MirProjectionElem::Field { elem, .. } => {
                self.visit_ty(elem, &TyContext::Location(location.clone()));
            }
            MirProjectionElem::Index(index) => {
                self.visit_local(
                    index,
                    &MirPlaceContext::NonMutatingUse(NonMutatingUse::Copy),
                    location,
                );
            }
            MirProjectionElem::Deref
            | MirProjectionElem::ConstantIndex { .. }
            | MirProjectionElem::Downcast { .. } => {}
        }
    }

    fn visit_local(
        &mut self,
        _local: &MirLocal,
        _context: &MirPlaceContext,
        _location: &MirLocation,
    ) {
    }

    fn visit_constant(&mut self, constant: &MirConstant, _location: &MirLocation) {
        self.visit_span(&constant.span);
    }

    fn visit_span(&mut self, _span: &MirSpan) {}

    fn visit_statement(&mut self, statement: &MirStatement, location: &MirLocation) {
        self.visit_source_info(&statement.source);
        match &statement.kind {
            MirStatementKind::Assign { place, rvalue } => {
                self.visit_assign(place, rvalue, location)
            }
            MirStatementKind::FakeRead { place, .. } => self.visit_place(
                place,
                &MirPlaceContext::NonMutatingUse(NonMutatingUse::Inspect),
                location,
            ),
            MirStatementKind::StorageDead { local } => self.visit_local(
                local,
                &MirPlaceContext::NonUse(NonUse::StorageLive),
                location,
            ),
            MirStatementKind::StorageLive { local } => self.visit_local(
                local,
                &MirPlaceContext::NonUse(NonUse::StorageDead),
                location,
            ),
        }
    }

    fn visit_assign(&mut self, place: &MirPlace, rvalue: &MirRvalue, location: &MirLocation) {
        self.visit_place(
            place,
            &MirPlaceContext::MutatingUse(MutatingUse::Store),
            location,
        );
        self.visit_rvalue(rvalue, location);
    }

    fn visit_rvalue(&mut self, rvalue: &MirRvalue, location: &MirLocation) {
        match rvalue {
            MirRvalue::Use(operand) => self.visit_operand(operand, location),
            MirRvalue::Repeat { operand, count } => {
                self.visit_operand(operand, location);
                self.visit_ty_const(count, location);
            }
            MirRvalue::ThreadLocalRef
            | MirRvalue::CopyForDeref
            | MirRvalue::AddressOf
            | MirRvalue::NullaryOpUse => {}
            MirRvalue::Ref { borrow_kind, place } => {
                let context = match borrow_kind {
                    MirBorrowKind::Shared => {
                        MirPlaceContext::NonMutatingUse(NonMutatingUse::SharedBorrow)
                    }
                    MirBorrowKind::Shallow => {
                        MirPlaceContext::NonMutatingUse(NonMutatingUse::ShallowBorrow)
                    }
                    MirBorrowKind::Unique => {
                        MirPlaceContext::NonMutatingUse(NonMutatingUse::UniqueBorrow)
                    }
                    MirBorrowKind::Mut { .. } => MirPlaceContext::MutatingUse(MutatingUse::Borrow),
                };
                self.visit_place(place, &context, location);
            }
            MirRvalue::BinaryOpUse { left, right, .. }
            | MirRvalue::CheckedBinaryOpUse { left, right, .. } => {
                self.visit_operand(left, location);
                self.visit_operand(right, location);
            }
            MirRvalue::UnaryOpUse { operand, .. } => self.visit_operand(operand, location),
            MirRvalue::Discriminant(place) | MirRvalue::Len(place) => self.visit_place(
                place,
                &MirPlaceContext::NonMutatingUse(NonMutatingUse::Inspect),
                location,
            ),
            MirRvalue::Aggregate { operands, kind } => {
                match kind {
                    AggregateKind::Array { ty } => {
                        self.visit_ty(ty, &TyContext::Location(location.clone()));
                    }
                    AggregateKind::Adt { .. } | AggregateKind::Tuple => {}
                }
                for operand in operands {
                    self.visit_operand(operand, location);
                }
            }
            MirRvalue::Cast { operand, ty, .. } => {
                self.visit_operand(operand, location);
                self.visit_ty(ty, &TyContext::Location(location.clone()));
            }
        }
    }

    fn visit_terminator(&mut self, terminator: &MirTerminator, location: &MirLocation) {
        self.visit_source_info(&terminator.source);
        match &terminator.kind {
            MirTerminatorKind::Assert { cond, msg, .. } => {
                self.visit_operand(cond, location);
                self.visit_assert_message(msg, location);
            }
            MirTerminatorKind::Return => self.visit_local(
                &self.return_place(),
                &MirPlaceContext::NonMutatingUse(NonMutatingUse::Move),
                location,
            ),
            MirTerminatorKind::SwitchInt { discriminant, .. } => {
                self.visit_operand(discriminant, location);
            }
            MirTerminatorKind::Drop { place, .. } => self.visit_place(
                place,
                &MirPlaceContext::MutatingUse(MutatingUse::Drop),
                location,
            ),
            MirTerminatorKind::Goto { .. }
            | MirTerminatorKind::Resume
            | MirTerminatorKind::Unreachable
            | MirTerminatorKind::FalseEdge { .. }
            | MirTerminatorKind::FalseUnwind { .. } => {}
            MirTerminatorKind::Call {
                callee,
                args,
                destination,
                ..
            } => {
                self.visit_operand(callee, location);
                for arg in args {
                    self.visit_operand(arg, location);
                }
                self.visit_place(
                    destination,
                    &MirPlaceContext::MutatingUse(MutatingUse::Call),
                    location,
                );
            }
        }
    }

    fn visit_operand(&mut self, operand: &MirOperand, location: &MirLocation) {
        match operand {
            MirOperand::Copy(place) => self.visit_place(
                place,
                &MirPlaceContext::NonMutatingUse(NonMutatingUse::Copy),
                location,
            ),
            MirOperand::Move(place) => self.visit_place(
                place,
                &MirPlaceContext::NonMutatingUse(NonMutatingUse::Move),
                location,
            ),
            MirOperand::Constant(constant) => self.visit_constant(constant, location),
        }
    }

    fn visit_assert_message(&mut self, msg: &MirAssertKind, location: &MirLocation) {
        match msg {
            MirAssertKind::Overflow { left, right, .. } => {
                self.visit_operand(left, location);
                self.visit_operand(right, location);
            }
            MirAssertKind::OverflowNeg(arg)
            | MirAssertKind::DivisionByZero(arg)
            | MirAssertKind::ReminderByZero(arg) => self.visit_operand(arg, location),
            MirAssertKind::BoundsCheck { len, index } => {
                self.visit_operand(len, location);
                self.visit_operand(index, location);
            }
        }
    }

    fn visit_source_info(&mut self, source: &MirSourceInfo) {
        self.visit_span(&source.span);
        self.visit_source_scope(&source.scope);
    }

    fn visit_ty(&mut self, _ty: &Ty, _context: &TyContext) {}

    fn visit_ty_const(&mut self, _const_: &Const, _location: &MirLocation) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum MirPlaceContext {
    NonMutatingUse(NonMutatingUse),
    MutatingUse(MutatingUse),
    NonUse(NonUse),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NonMutatingUse {
    Projection,
    Inspect,
    Copy,
    Move,
    SharedBorrow,
    ShallowBorrow,
    UniqueBorrow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MutatingUse {
    Projection,
    Store,
    Borrow,
    Call,
    Drop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NonUse {
    VarDebugInfo,
    StorageLive,
    StorageDead,
}

impl MirPlaceContext {
    pub fn is_use(&self) -> bool {
        !matches!(self, MirPlaceContext::NonUse(_))
    }

    pub fn is_mutating_use(&self) -> bool {
        matches!(self, MirPlaceContext::MutatingUse(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TyContext {
    LocalDecl {
        /// The local variable we are visiting.
        local: MirLocal,
        /// The source location where this local variable was declared.
        source_info: MirSourceInfo,
    },
    /// A type found at some location.
    Location(MirLocation),
}
