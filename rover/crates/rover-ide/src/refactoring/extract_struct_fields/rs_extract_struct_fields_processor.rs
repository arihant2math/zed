//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractStructFields/RsExtractStructFieldsProcessor.kt

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsExpr, RsFieldLookup, RsNamedFieldDecl, RsPatStruct, RsPath, RsStructItem, RsStructLiteral,
    RsVis,
};

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::extract_struct_fields::RsExtractStructFieldsContext;
use crate::refactoring::generate::StructMember;

const TRANSITIVE_ATTRIBUTES: &[&str] = &["derive", "repr"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RsStructUsage {
    LiteralUsage {
        literal: PsiNode<RsStructLiteral>,
    },
    PatUsage {
        pat: PsiNode<RsPatStruct>,
    },
    FieldUsage {
        field_lookup: PsiNode<RsFieldLookup>,
    },
}

#[derive(Debug, Clone)]
pub struct RsExtractStructFieldsProcessor {
    ctx: RsExtractStructFieldsContext,
}

impl RsExtractStructFieldsProcessor {
    pub fn new(ctx: RsExtractStructFieldsContext) -> RsExtractStructFieldsProcessor {
        RsExtractStructFieldsProcessor { ctx }
    }

    pub fn run(&self, rcx: &mut RefactoringContext<'_>) {
        let usages = self.find_usages(rcx.db);
        self.perform_refactoring(rcx, &usages);
    }

    pub fn command_name(&self) -> String {
        RsBundle::message("action.Rust.RsExtractStructFields.command.name", &[])
    }

    pub fn refactoring_id(&self) -> &'static str {
        "refactoring.extractStructFields"
    }

    fn find_usages(&self, db: &RoverDb) -> Vec<RsStructUsage> {
        todo!()
    }

    fn perform_refactoring(&self, rcx: &mut RefactoringContext<'_>, usages: &[RsStructUsage]) {
        todo!()
    }
}

fn replace_fields(
    rcx: &mut RefactoringContext<'_>,
    name: &str,
    struct_: &PsiNode<RsStructItem>,
    replaced_fields: &[StructMember],
    ty: &Ty,
) -> Option<PsiNode<RsNamedFieldDecl>> {
    todo!()
}

fn generate_name(db: &RoverDb, struct_: &PsiNode<RsStructItem>, struct_name: &str) -> String {
    todo!()
}

fn create_struct(db: &RoverDb, ctx: &RsExtractStructFieldsContext) -> PsiNode<RsStructItem> {
    todo!()
}

/// Find the visibility for the field containing the newly extracted struct.
/// If any of the extracted fields were pub, use pub.
/// Otherwise, if any of the extracted fields were pub(crate), use pub(crate).
/// Otherwise, find the ancestor module that encompasses all of the extracted fields.
fn get_broadest_visibility(db: &RoverDb, replaced_fields: &[StructMember]) -> Option<RsVis> {
    todo!()
}

fn replace_usage(
    rcx: &mut RefactoringContext<'_>,
    usage: &RsStructUsage,
    field_name: &str,
    struct_name: &str,
    fields: &IndexMap<String, PsiNode<RsNamedFieldDecl>>,
) -> Option<PsiNode<RsPath>> {
    todo!()
}

fn replace_literal_usage(
    rcx: &mut RefactoringContext<'_>,
    literal: &PsiNode<RsStructLiteral>,
    field_name: &str,
    struct_name: &str,
    fields: &IndexMap<String, PsiNode<RsNamedFieldDecl>>,
) -> Option<PsiNode<RsPath>> {
    todo!()
}

fn replace_pat_usage(
    rcx: &mut RefactoringContext<'_>,
    pat: &PsiNode<RsPatStruct>,
    field_name: &str,
    struct_name: &str,
    fields: &IndexMap<String, PsiNode<RsNamedFieldDecl>>,
) -> Option<PsiNode<RsPath>> {
    todo!()
}

fn replace_field_usage(
    rcx: &mut RefactoringContext<'_>,
    field_lookup: &PsiNode<RsFieldLookup>,
    field_name: &str,
) -> Option<PsiNode<RsPath>> {
    todo!()
}

/// Either return the dotdot expression directly or extract it into a local variable and return a reference to it.
fn extract_dot_dot_expr(
    rcx: &mut RefactoringContext<'_>,
    literal: &PsiNode<RsStructLiteral>,
    expr: &PsiNode<RsExpr>,
) -> Option<RsExpr> {
    todo!()
}
