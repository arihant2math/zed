//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/highlight/RsRainbowVisitor.kt

use indexmap::IndexMap;
use rover_base::text::TextRange;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsPatBinding};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxToken};

/// An identifier highlighted with a rainbow color, IntelliJ's rainbow `HighlightInfo`: all the
/// identifiers of one `context` sharing a `color_tag` get the same color.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RainbowInfo {
    pub context: NodeKey,
    pub range: TextRange,
    pub color_tag: String,
}

/// Highlights the local variables of a function with distinct colors, IntelliJ's
/// `RainbowVisitor`.
#[derive(Debug, Default)]
pub struct RsRainbowVisitor {
    infos: Vec<RainbowInfo>,
}

impl RsRainbowVisitor {
    pub fn new() -> RsRainbowVisitor {
        RsRainbowVisitor::default()
    }

    pub fn suitable_for_file(&self, file: &RsFileBase) -> bool {
        matches!(file, RsFileBase::File(_))
    }

    pub fn clone_visitor(&self) -> RsRainbowVisitor {
        RsRainbowVisitor::new()
    }

    pub fn visit(&mut self, db: &RoverDb, function: &SyntaxElement) {
        todo!()
    }

    /// The infos collected by [`RsRainbowVisitor::visit`].
    pub fn infos(&self) -> &[RainbowInfo] {
        &self.infos
    }

    pub fn take_infos(&mut self) -> Vec<RainbowInfo> {
        std::mem::take(&mut self.infos)
    }

    fn add_info(&mut self, function: &PsiNode<RsFunction>, ident: &SyntaxToken, color_tag: &str) {
        self.infos.push(RainbowInfo {
            context: function.node_key(),
            range: ident.text_range(),
            color_tag: color_tag.to_owned(),
        });
    }

    /// Names every binding of the function after its name and the index among the bindings
    /// of the same name.
    fn binding_to_unique_name(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> IndexMap<PsiNode<RsPatBinding>, String> {
        todo!()
    }
}
