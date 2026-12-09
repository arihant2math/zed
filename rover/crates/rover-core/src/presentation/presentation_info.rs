//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/PresentationInfo.kt

use rover_base::openapiext::utils::UtilsStringExt;
use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::psi::element::AnyRsNamedElement;
use crate::psi::ext::RsNamedElement;

/// The pieces of an element declaration used to render it in quick documentation and in
/// member choosers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PresentationInfo {
    pub type_: Option<String>,
    pub name: String,
    declaration: DeclarationInfo,
    location: String,
    short_signature_text: String,
    pub signature_text: String,
}

impl PresentationInfo {
    pub fn new(
        db: &RoverDb,
        element: &AnyRsNamedElement,
        type_: Option<String>,
        name: String,
        declaration: DeclarationInfo,
    ) -> PresentationInfo {
        todo!()
    }

    pub fn project_structure_item_text(&self) -> String {
        format!("{}{}", self.name, self.declaration.suffix)
    }

    pub fn quick_documentation_text(&self) -> String {
        let type_prefix = match &self.type_ {
            Some(type_) if self.declaration.is_ambiguous => format!("<i>{type_}:</i> "),
            _ => String::new(),
        };
        format!(
            "{type_prefix}{}{}{}",
            self.signature_text,
            self.value_text().escaped(),
            self.location
        )
    }

    fn value_text(&self) -> String {
        if self.declaration.value.is_empty() {
            String::new()
        } else {
            format!(" {}", self.declaration.value)
        }
    }
}

pub trait PresentationInfoExt {
    fn presentation_info(&self, db: &RoverDb) -> Option<PresentationInfo>;
}

impl<T: RsNamedElement + ?Sized> PresentationInfoExt for T {
    fn presentation_info(&self, db: &RoverDb) -> Option<PresentationInfo> {
        todo!()
    }
}

/// A declaration split around its name, e.g. for `pub const Foo: u32 = 100;` the prefix is
/// `pub const `, the suffix is `: u32` and the value is `= 100`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct DeclarationInfo {
    pub prefix: String,
    pub suffix: String,
    pub value: String,
    pub is_ambiguous: bool,
}

fn create_declaration_info(
    decl: &SyntaxNode,
    name: Option<&SyntaxElement>,
    is_ambiguous: bool,
    stop_at: &[Option<SyntaxElement>],
    value_separator: Option<&SyntaxElement>,
) -> Option<DeclarationInfo> {
    todo!()
}

fn offset_in(element: &SyntaxElement, owner: &SyntaxNode) -> TextSize {
    todo!()
}
