//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/highlight/RsRainbowVisitor.kt

use indexmap::IndexMap;
use rover_base::text::TextRange;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{RsNamedElement, RsReferenceElement, RsReferenceElementBase};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsPatBinding, RsPath};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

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
        let Some(function) = function
            .as_node()
            .and_then(|node| RsFunction::cast(node.clone()))
            .map(PsiNode::new)
        else {
            return;
        };

        let binding_to_unique_name = RsRainbowVisitor::binding_to_unique_name(db, &function);

        for (binding, name) in &binding_to_unique_name {
            if let Some(ident) = binding.reference_name_element(db) {
                self.add_info(&function, &ident, name);
            }
        }

        for path in function.descendants_of_type::<PsiNode<RsPath>>(db) {
            let Some(AnyRsElement::PatBinding(target)) = path
                .reference(db)
                .and_then(|reference| reference.resolve(db))
            else {
                continue;
            };
            let Some(color_tag) = binding_to_unique_name.get(&target) else {
                return;
            };
            let Some(ident) = path.reference_name_element(db) else {
                return;
            };
            self.add_info(&function, &ident, color_tag);
        }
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
        let all_bindings = function
            .descendants_of_type::<PsiNode<RsPatBinding>>(db)
            .into_iter()
            .filter_map(|binding| Some((binding.name(db)?, binding)))
            .collect::<Vec<_>>();
        let mut counts: FxHashMap<SmolStr, usize> = FxHashMap::default();
        all_bindings
            .into_iter()
            .map(|(name, binding)| {
                let index = counts.entry(name.clone()).or_default();
                let unique_name = format!("{name}#{index}");
                *index += 1;
                (binding, unique_name)
            })
            .collect()
    }
}
