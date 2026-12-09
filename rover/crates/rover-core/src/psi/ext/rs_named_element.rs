//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsNamedElement.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsAlias, RsConstParameter, RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem,
    RsFunction, RsLabelDecl, RsLifetime, RsLifetimeParameter, RsMacro, RsMacro2, RsMacroBinding,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPatBinding, RsSelfParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter, RsTypeReferenceCodeFragmentElement,
};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

pub use crate::psi::element::AnyRsNamedElement;
use crate::psi::element::{PsiElement, PsiNode, RsElement, RsFileNode, RsNode};

/// IntelliJ's `PsiNamedElement` for Rust elements.
pub trait RsNamedElement: RsElement {
    /// The name of the element with raw identifier prefixes removed, read from the stub when
    /// the element has one.
    fn name(&self, db: &RoverDb) -> Option<SmolStr>;

    /// Renames the element by replacing its name identifier.
    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str);
}

/// A named element whose name is an identifier in its own text.
pub trait RsNameIdentifierOwner: RsNamedElement {
    fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// The offset of the name identifier, the start of the element if it has none.
    fn text_offset(&self, db: &RoverDb) -> TextSize {
        self.name_identifier(db)
            .map_or_else(|| self.text_range().start(), |it| it.text_range().start())
    }
}

pub trait RsNamedElementExt: RsNamedElement {
    /// The name with a raw identifier prefix added if it is a keyword.
    fn escaped_name(&self, db: &RoverDb) -> Option<String>;
}

impl<T: RsNamedElement + ?Sized> RsNamedElementExt for T {
    fn escaped_name(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }
}

/// The name of a named element: the name of its stub or its unescaped name identifier.
fn name_of(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<SmolStr> {
    todo!()
}

/// The `IDENTIFIER` child token of a named element.
fn name_identifier_of(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<SyntaxToken> {
    todo!()
}

fn set_name_of(db: &RoverDb, element: &PsiNode<RsNode>, editor: &mut SyntaxEditor, name: &str) {
    todo!()
}

macro_rules! named_elements {
    ($($node:ty),+ $(,)?) => {
        $(
            impl RsNamedElement for PsiNode<$node> {
                fn name(&self, db: &RoverDb) -> Option<SmolStr> {
                    name_of(db, &self.upcast())
                }

                fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
                    set_name_of(db, &self.upcast(), editor, name)
                }
            }
        )+
    };
}

macro_rules! name_identifier_owners {
    ($($node:ty),+ $(,)?) => {
        named_elements!($($node),+);

        $(
            impl RsNameIdentifierOwner for PsiNode<$node> {
                fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken> {
                    name_identifier_of(db, &self.upcast())
                }
            }
        )+
    };
}

name_identifier_owners!(
    RsLifetime,
    RsSelfParameter,
    RsLifetimeParameter,
    RsTypeParameter,
    RsConstParameter,
    RsFunction,
    RsPatBinding,
    RsConstant,
    RsAlias,
    RsExternCrateItem,
    RsModItem,
    RsModDeclItem,
    RsStructItem,
    RsEnumItem,
    RsEnumVariant,
    RsNamedFieldDecl,
    RsTraitItem,
    RsTraitAlias,
    RsTypeAlias,
    RsLabelDecl,
    RsMacro,
    RsMacroBinding,
    RsMacro2,
);

named_elements!(RsFileNode, RsTypeReferenceCodeFragmentElement);

impl RsNamedElement for AnyRsNamedElement {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        name_of(db, &self.psi())
    }

    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        set_name_of(db, &self.psi(), editor, name)
    }
}
