//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacroBinding.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroBinding;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;

pub trait RsMacroBindingExt {
    /// The fragment specifier of `$name:spec`, like `expr`.
    fn fragment_specifier(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl RsMacroBindingExt for PsiNode<RsMacroBinding> {
    fn fragment_specifier(&self, db: &RoverDb) -> Option<SmolStr> {
        let identifier = self.syntax_node(db).identifier()?;
        Some(SmolStr::new(identifier.text()))
    }
}
