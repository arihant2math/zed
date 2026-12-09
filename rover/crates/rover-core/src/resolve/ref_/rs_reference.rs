//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsReference.kt

use std::any::Any;

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::AnyRsElement;

/// A reference from a Rust element (its [`RsReference::element`]) to the elements it names,
/// IntelliJ's `PsiPolyVariantReference`.
///
/// The behaviour shared by all references lives in
/// [`RsReferenceBase`](super::rs_reference_base::RsReferenceBase).
pub trait RsReference: Any + Send + Sync {
    /// The referencing element.
    fn element(&self) -> AnyRsElement;

    /// The single element the reference resolves to, if the resolution is unambiguous.
    fn resolve(&self, db: &RoverDb) -> Option<AnyRsElement> {
        let mut resolved = self.multi_resolve(db);
        if resolved.len() == 1 {
            resolved.pop()
        } else {
            None
        }
    }

    /// All elements the reference resolves to.
    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement>;

    /// The range of the reference relative to the start of [`RsReference::element`].
    fn range_in_element(&self, db: &RoverDb) -> TextRange;

    /// Whether the reference resolves to `element`.
    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool;

    /// Records in `editor` the edits renaming the reference to `new_name`.
    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str);

    /// Records in `editor` the edits making the reference point to `target`. Returns `false` if
    /// the reference can't be rebound.
    fn bind_to_element(
        &self,
        _db: &RoverDb,
        _editor: &mut SyntaxEditor,
        _target: &AnyRsElement,
    ) -> bool {
        false
    }
}

impl dyn RsReference {
    pub fn downcast_ref<R: RsReference>(&self) -> Option<&R> {
        (self as &dyn Any).downcast_ref()
    }

    pub fn is<R: RsReference>(&self) -> bool {
        (self as &dyn Any).is::<R>()
    }
}
