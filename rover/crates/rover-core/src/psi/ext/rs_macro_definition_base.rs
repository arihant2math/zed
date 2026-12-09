//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacroDefinitionBase.kt

use std::sync::{Arc, LazyLock};

use regex::Regex;
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::stdext::HashCode;
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_syntax::generated::nodes::{RsMacro, RsMacro2, RsMacroBody};
use rover_syntax::literal::MacroBraces;
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::doc::RsDocPipelineRsDocAndAttributeOwnerExt;
use crate::macros::decl::{MacroGraph, MacroGraphBuilder};
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    AnyRsNamedElement, RsAttrProcMacroOwner, RsDocAndAttributeOwner, RsModificationTrackerOwner,
    RsNameIdentifierOwner, RsNamedElement, RsOuterAttributeOwner, RsQualifiedNamedElement,
};

/// A `macro_rules!` or a `macro` 2.0 definition.
pub trait RsMacroDefinitionBase:
    RsNameIdentifierOwner
    + RsQualifiedNamedElement
    + RsOuterAttributeOwner
    + RsAttrProcMacroOwner
    + RsModificationTrackerOwner
{
    /// The body of the macro, parsed from the stub when the element is stub-backed.
    fn macro_body_stubbed(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>>;

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode>;

    /// Whether the macro has the `#[rustc_builtin_macro]` attribute.
    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool;

    /// The braces the macro is usually called with according to its docs.
    fn preferred_braces(&self, db: &RoverDb) -> MacroBraces;
}

any_rs_enum! {
    $ dispatch_macro_definition_base;
    /// An IntelliJ-Rust `RsMacroDefinitionBase`.
    AnyRsMacroDefinitionBase {
        Macro(RsMacro) = MACRO,
        Macro2(RsMacro2) = MACRO_2,
    }
}

impl RsNamedElement for AnyRsMacroDefinitionBase {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_macro_definition_base!(self, |it| it.name(db))
    }

    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        dispatch_macro_definition_base!(self, |it| it.set_name(db, editor, name))
    }
}

impl RsNameIdentifierOwner for AnyRsMacroDefinitionBase {
    fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken> {
        dispatch_macro_definition_base!(self, |it| it.name_identifier(db))
    }
}

impl RsQualifiedNamedElement for AnyRsMacroDefinitionBase {
    fn crate_relative_path(&self, db: &RoverDb) -> Option<String> {
        dispatch_macro_definition_base!(self, |it| it.crate_relative_path(db))
    }
}

impl RsDocAndAttributeOwner for AnyRsMacroDefinitionBase {}

impl RsOuterAttributeOwner for AnyRsMacroDefinitionBase {}

impl RsAttrProcMacroOwner for AnyRsMacroDefinitionBase {}

impl RsModificationTrackerOwner for AnyRsMacroDefinitionBase {
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter> {
        dispatch_macro_definition_base!(self, |it| it.modification_tracker(db))
    }

    fn inc_modification_count(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        dispatch_macro_definition_base!(self, |it| it.inc_modification_count(db, element))
    }
}

impl RsMacroDefinitionBase for AnyRsMacroDefinitionBase {
    fn macro_body_stubbed(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>> {
        dispatch_macro_definition_base!(self, |it| it.macro_body_stubbed(db))
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        dispatch_macro_definition_base!(self, |it| it.body_hash(db))
    }

    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool {
        dispatch_macro_definition_base!(self, |it| it.has_rustc_builtin_macro(db))
    }

    fn preferred_braces(&self, db: &RoverDb) -> MacroBraces {
        dispatch_macro_definition_base!(self, |it| it.preferred_braces(db))
    }
}

pub trait RsMacroDefinitionBaseExt: RsMacroDefinitionBase {
    /// The graph of the macro's patterns, cached until the macro changes.
    fn graph(&self, db: &RoverDb) -> Option<Arc<MacroGraph>>;
}

impl<T: RsMacroDefinitionBase + ?Sized> RsMacroDefinitionBaseExt for T {
    fn graph(&self, db: &RoverDb) -> Option<Arc<MacroGraph>> {
        let macro_ = AnyRsMacroDefinitionBase::from_psi_node(self.psi())?;
        let tracker = macro_.modification_tracker(db);
        let key =
            CacheKey::new(MACRO_GRAPH_KEY, macro_.node_key()).with_discriminator(tracker.get());
        db.cached(key, Deps::NONE, || {
            MacroGraphBuilder::new(macro_.clone())
                .build(db)
                .map(Arc::new)
        })
    }
}

pub trait RsMacroDefinitionBaseRsDocAndAttributeOwnerExt: RsDocAndAttributeOwner {
    /// The braces the outer docs of a macro definition use most often to call the macro,
    /// parentheses if the docs do not call it.
    fn guess_preferred_braces(&self, db: &RoverDb) -> MacroBraces;
}

impl<T: RsDocAndAttributeOwner + ?Sized> RsMacroDefinitionBaseRsDocAndAttributeOwnerExt for T {
    fn guess_preferred_braces(&self, db: &RoverDb) -> MacroBraces {
        let documentation = self.documentation(db, false);
        if documentation.is_empty() {
            return MacroBraces::Parens;
        }
        let name = AnyRsNamedElement::from_psi_node(self.psi()).and_then(|it| it.name(db));

        let mut counts = [0usize; 3];
        for captures in MACRO_CALL_PATTERN.captures_iter(&documentation) {
            if captures.name("name").map(|it| it.as_str()) != name.as_deref() {
                continue;
            }
            let braces = match captures.name("brace").map(|it| it.as_str()) {
                Some("(") => MacroBraces::Parens,
                Some("[") => MacroBraces::Bracks,
                Some("{") => MacroBraces::Braces,
                _ => continue,
            };
            counts[braces as usize] += 1;
        }
        let mut best = (MacroBraces::Parens, 0);
        for braces in [
            MacroBraces::Parens,
            MacroBraces::Bracks,
            MacroBraces::Braces,
        ] {
            let count = counts[braces as usize];
            if count > best.1 {
                best = (braces, count);
            }
        }
        best.0
    }
}

/// A call of the macro `name` in docs: `name!(`, `name![` or `name!{`.
static MACRO_CALL_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(^|[^A-Za-z0-9_])(r#)?(?P<name>[A-Za-z0-9_]+)(?-u:\s)*!(?-u:\s)*(?P<brace>[({\[])")
        .expect("invariant: the pattern is valid")
});

const MACRO_GRAPH_KEY: CacheNs = CacheNs::new("MACRO_GRAPH_KEY");
