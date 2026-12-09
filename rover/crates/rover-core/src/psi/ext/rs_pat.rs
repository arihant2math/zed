//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPat.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsPat, RsPatBinding, RsPatTup, RsPath};

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{RsEnumItemExt, RsEnumVariantExt, RsReferenceElement};
use crate::resolve::ref_::RsPathReferenceImplExt;

pub trait RsPatExt {
    /// Whether the pattern matches any value of its type.
    fn is_irrefutable(&self, db: &RoverDb) -> bool;

    /// The pattern inside any number of single-element tuple patterns.
    fn skip_unnecessary_tup_down(&self, db: &RoverDb) -> PsiNode<RsPat>;
}

impl RsPatExt for PsiNode<RsPat> {
    fn is_irrefutable(&self, db: &RoverDb) -> bool {
        let pat = self.skip_unnecessary_tup_down(db);
        match pat.syntax_node(db) {
            RsPat::PatSlice(slice) => {
                let mut pats = slice.pat_list();
                match (pats.next(), pats.next()) {
                    (Some(RsPat::PatRest(_)), None) => true,
                    (Some(RsPat::PatIdent(ident)), None) => {
                        matches!(ident.pat(), Some(RsPat::PatRest(_)))
                    }
                    _ => false,
                }
            }
            RsPat::PatTup(tup) => tup.pat_list().all(|it| PsiNode::new(it).is_irrefutable(db)),
            RsPat::PatBox(pat_box) => pat_box
                .pat()
                .is_none_or(|it| PsiNode::new(it).is_irrefutable(db)),
            RsPat::PatRef(pat_ref) => pat_ref
                .pat()
                .is_none_or(|it| PsiNode::new(it).is_irrefutable(db)),
            RsPat::PatStruct(pat_struct) => {
                pat_struct
                    .path()
                    .is_some_and(|path| is_path_irrefutable(db, &PsiNode::new(path)))
                    && pat_struct.pat_field_list().all(|field| {
                        match field.pat_field_full().and_then(|full| full.pat()) {
                            Some(pat) => PsiNode::new(pat).is_irrefutable(db),
                            None => field.pat_binding().is_some(),
                        }
                    })
            }
            RsPat::PatTupleStruct(pat_tuple_struct) => {
                pat_tuple_struct
                    .path()
                    .is_some_and(|path| is_path_irrefutable(db, &PsiNode::new(path)))
                    && pat_tuple_struct
                        .pat_list()
                        .all(|it| PsiNode::new(it).is_irrefutable(db))
            }
            RsPat::PatIdent(ident) => ident
                .pat_binding()
                .is_none_or(|binding| is_binding_irrefutable(db, &PsiNode::new(binding))),
            RsPat::PatConst(pat_const) => match pat_const.expr() {
                Some(RsExpr::PathExpr(expr)) => expr
                    .path()
                    .is_some_and(|path| is_path_irrefutable(db, &PsiNode::new(path))),
                _ => false,
            },
            RsPat::PatRange(_) => false,
            // FIXME: support it
            RsPat::OrPat(_) => false,
            RsPat::PatWild(_) | RsPat::PatRest(_) | RsPat::PatMacro(_) => true,
        }
    }

    fn skip_unnecessary_tup_down(&self, db: &RoverDb) -> PsiNode<RsPat> {
        let mut pat = self.clone();
        while let Some(tup) = pat.cast::<RsPatTup>() {
            let mut pats = tup.syntax_node(db).pat_list();
            match (pats.next(), pats.next()) {
                (Some(single), None) => pat = PsiNode::new(single),
                _ => return pat,
            }
        }
        pat
    }
}

/// Whether the path of a struct or tuple struct pattern refers to a struct or to the only
/// variant of an enum.
fn is_path_irrefutable(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    let resolved = path
        .reference(db)
        .and_then(|reference| reference.deep_resolve(db));
    match resolved {
        Some(AnyRsElement::StructItem(_)) => true,
        Some(AnyRsElement::EnumVariant(variant)) => variant.parent_enum(db).variants(db).len() == 1,
        _ => false,
    }
}

/// Whether a binding pattern is not a constant and not a variant of an enum with several
/// variants.
fn is_binding_irrefutable(db: &RoverDb, binding: &PsiNode<RsPatBinding>) -> bool {
    match binding
        .reference(db)
        .and_then(|reference| reference.resolve(db))
    {
        Some(AnyRsElement::Constant(_)) => false,
        Some(AnyRsElement::StructItem(_)) => true,
        Some(AnyRsElement::EnumVariant(variant)) => variant.parent_enum(db).variants(db).len() == 1,
        _ => true,
    }
}
