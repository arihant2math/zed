//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsValueParameter.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstChildren, AstNode};
use rover_syntax::generated::nodes::{RsPat, RsPatField, RsPath, RsValueParameter};
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::PsiElementPsiNodeExt;

pub trait RsValueParameterExt {
    /// A short presentation of the pattern, from the stub when available.
    fn pat_text(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl RsValueParameterExt for PsiNode<RsValueParameter> {
    fn pat_text(&self, db: &RoverDb) -> Option<SmolStr> {
        if let Some(stub) = self.green_stub(db) {
            return stub.pat_text.clone();
        }
        let pat = self.syntax_node(db).pat()?;
        Some(SmolStr::new(presentable_text(db, &PsiNode::new(pat))))
    }
}

/// A short presentation of a pattern: nested patterns presented recursively, bindings by
/// name.
fn presentable_text(db: &RoverDb, pat: &PsiNode<RsPat>) -> String {
    let pats = |pats: AstChildren<RsPat>| {
        pats.map(|pat| presentable_text(db, &PsiNode::new(pat)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let path_text =
        |path: Option<RsPath>| path.map(|path| path.syntax().text()).unwrap_or_default();
    match pat.syntax_node(db) {
        RsPat::PatTup(pat) => format!("({})", pats(pat.pat_list())),
        RsPat::PatSlice(pat) => format!("[{}]", pats(pat.pat_list())),
        RsPat::PatStruct(pat) => {
            let fields = pat
                .pat_field_list()
                .map(|field| pat_field_presentable_text(db, &PsiNode::new(field)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{} {{{}}}", path_text(pat.path()), fields)
        }
        RsPat::PatTupleStruct(pat) => {
            format!("{}({})", path_text(pat.path()), pats(pat.pat_list()))
        }
        RsPat::PatIdent(pat) => pat
            .pat_binding()
            .and_then(|binding| binding.identifier())
            .map(|identifier| identifier.text().to_owned())
            .unwrap_or_default(),
        _ => pat.text(db),
    }
}

fn pat_field_presentable_text(db: &RoverDb, field: &PsiNode<RsPatField>) -> String {
    let field = field.syntax_node(db);
    field
        .pat_binding()
        .and_then(|binding| binding.identifier())
        .or_else(|| field.pat_field_full().and_then(|full| full.identifier()))
        .map(|identifier| identifier.text().to_owned())
        .unwrap_or_default()
}
