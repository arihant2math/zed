//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPatField.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatBinding, RsPatField};
use rover_syntax::literal::unescaped_text;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsNamedElement, RsReferenceElementBase};

/// The shape of a field of a struct pattern: `PatField ::= identifier ':' Pat | box? PatBinding`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsPatFieldKind {
    Full {
        ident: SyntaxToken,
        pat: PsiNode<RsPat>,
    },
    Shorthand {
        binding: PsiNode<RsPatBinding>,
        is_box: bool,
    },
}

impl RsPatFieldKind {
    pub fn field_name(&self, db: &RoverDb) -> SmolStr {
        match self {
            RsPatFieldKind::Full { ident, .. } => {
                SmolStr::new(unescaped_text(&ident.clone().into()))
            }
            RsPatFieldKind::Shorthand { binding, .. } => binding
                .name(db)
                .expect("invariant: a binding of a field pattern has a name"),
        }
    }
}

pub trait RsPatFieldExt {
    /// The shape of the field, IntelliJ-Rust's `RsPatField.kind`.
    fn pat_field_kind(&self, db: &RoverDb) -> RsPatFieldKind;
}

impl RsPatFieldExt for PsiNode<RsPatField> {
    fn pat_field_kind(&self, db: &RoverDb) -> RsPatFieldKind {
        let field = self.syntax_node(db);
        if let Some(binding) = field.pat_binding() {
            return RsPatFieldKind::Shorthand {
                binding: PsiNode::new(binding),
                is_box: field.box_().is_some(),
            };
        }
        let full = PsiNode::new(
            field
                .pat_field_full()
                .expect("invariant: a field pattern without a binding is a full pattern field"),
        );
        RsPatFieldKind::Full {
            ident: full
                .reference_name_element(db)
                .expect("invariant: a full pattern field has a name"),
            pat: PsiNode::new(
                full.syntax_node(db)
                    .pat()
                    .expect("invariant: a full pattern field has a pattern"),
            ),
        }
    }
}
