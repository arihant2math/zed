//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPatFieldFull.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPatFieldFull, RsPatStruct};
use rover_syntax::literal::unescaped_text;
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, PsiElement, PsiNode};
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::name_resolution::process_struct_pattern_field_resolve_variants;
use crate::resolve::processors::collect_resolve_variants;
use crate::resolve::ref_::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;

impl RsReferenceElementBase for PsiNode<RsPatFieldFull> {
    /// The field name identifier or integer literal.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        let field = self.syntax_node(db);
        field.identifier().or_else(|| field.integer_literal())
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        let element = self.reference_name_element(db)?;
        Some(SmolStr::new(unescaped_text(&element.into())))
    }
}

impl RsReferenceElement for PsiNode<RsPatFieldFull> {
    type Reference = dyn RsReference;

    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsPatFieldFullReference {
            base: RsReferenceBase::new(self.clone()),
        }))
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsPatFieldFull> {}

pub trait RsPatFieldFullExt {
    fn parent_struct_pattern(&self, db: &RoverDb) -> PsiNode<RsPatStruct>;
}

impl RsPatFieldFullExt for PsiNode<RsPatFieldFull> {
    fn parent_struct_pattern(&self, db: &RoverDb) -> PsiNode<RsPatStruct> {
        self.ancestor_strict(db)
            .expect("invariant: a full pattern field is inside a struct pattern")
    }
}

struct RsPatFieldFullReference {
    base: RsReferenceBase<RsPatFieldFull>,
}

impl RsReference for RsPatFieldFullReference {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.cached_multi_resolve(db)
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        self.base.is_reference_to(db, self, element)
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

impl RsReferenceCached for RsPatFieldFullReference {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let element = &self.base.element;
        collect_resolve_variants(db, element.reference_name(db).as_deref(), |processor| {
            process_struct_pattern_field_resolve_variants(db, element, processor)
        })
    }
}
