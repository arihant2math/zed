//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsNamedElement.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::nodes::{
    RsAlias, RsConstParameter, RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem,
    RsFunction, RsLabelDecl, RsLifetime, RsLifetimeParameter, RsMacro, RsMacro2, RsMacroBinding,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPatBinding, RsSelfParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter, RsTypeReferenceCodeFragmentElement,
};
use rover_syntax::generated::{STUBBED_KINDS, SyntaxKind};
use rover_syntax::literal::{escape_identifier_if_needed, unescaped_text};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

pub use crate::psi::element::AnyRsNamedElement;
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsElement, RsFileNode, RsNode};
use crate::psi::ext::rs_function::derive_proc_macro_name_identifier;
use crate::psi::rs_file::RsFile;
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::stubs::stub_implementations::RsStubPayload;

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
        self.name(db)
            .map(|name| escape_identifier_if_needed(&name).into_owned())
    }
}

/// The name of a named element: the name of its stub or its unescaped name identifier.
fn name_of(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<SmolStr> {
    match element.kind() {
        SyntaxKind::SELF_PARAMETER => return Some(SmolStr::new_inline("self")),
        SyntaxKind::FILE => {
            return RsFile::from_psi_node(element.clone())?
                .name(db)
                .map(SmolStr::new);
        }
        SyntaxKind::TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT => return None,
        kind if STUBBED_KINDS.contains(kind.raw()) => {
            if let Some(stub) = element.stub(db)
                && let Some(named) = stub
                    .payload::<RsStubPayload>()
                    .and_then(RsStubPayload::as_named)
            {
                return named.name().map(SmolStr::new);
            }
        }
        _ => {}
    }
    let identifier = name_identifier_of(db, element)?;
    if identifier.kind() == SyntaxKind::IDENTIFIER.raw()
        && element.kind() != SyntaxKind::MACRO_BINDING
    {
        return Some(SmolStr::new(unescaped_text(&identifier.into())));
    }
    Some(SmolStr::new(identifier.text()))
}

/// The name identifier of a named element: the `IDENTIFIER` child token unless the element
/// is named otherwise.
fn name_identifier_of(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<SyntaxToken> {
    let kind = element.kind();
    if matches!(
        kind,
        SyntaxKind::FILE | SyntaxKind::TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT
    ) {
        return None;
    }
    let syntax = element.syntax(db);
    let identifier = || support::token(&syntax, SyntaxKind::IDENTIFIER.raw());
    match kind {
        SyntaxKind::SELF_PARAMETER => RsSelfParameter::cast(syntax.clone())?.self_(),
        SyntaxKind::LIFETIME => RsLifetime::cast(syntax.clone())?.quote_identifier(),
        SyntaxKind::LIFETIME_PARAMETER => {
            RsLifetimeParameter::cast(syntax.clone())?.quote_identifier()
        }
        SyntaxKind::LABEL_DECL => RsLabelDecl::cast(syntax.clone())?.quote_identifier(),
        SyntaxKind::MACRO_BINDING => RsMacroBinding::cast(syntax.clone())?
            .meta_var_identifier()?
            .syntax()
            .first_token(),
        SyntaxKind::ALIAS => {
            let alias = RsAlias::cast(syntax.clone())?;
            alias.identifier().or_else(|| alias.underscore())
        }
        SyntaxKind::EXTERN_CRATE_ITEM => {
            let item = RsExternCrateItem::cast(syntax.clone())?;
            item.identifier().or_else(|| item.self_())
        }
        SyntaxKind::MACRO => syntax
            .children_with_tokens()
            .filter_map(|child| child.into_token())
            .filter(|token| token.kind() == SyntaxKind::IDENTIFIER.raw())
            .nth(1),
        SyntaxKind::FUNCTION => element
            .cast::<RsFunction>()
            .and_then(|function| derive_proc_macro_name_identifier(db, &function))
            .or_else(identifier),
        _ => identifier(),
    }
}

fn set_name_of(db: &RoverDb, element: &PsiNode<RsNode>, editor: &mut SyntaxEditor, name: &str) {
    let factory = RsPsiFactory::new();
    match element.kind() {
        SyntaxKind::SELF_PARAMETER => tracing::warn!("`self` can't be renamed"),
        SyntaxKind::FILE | SyntaxKind::TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT => {}
        SyntaxKind::MACRO_BINDING => {
            let binding = RsMacroBinding::cast(element.syntax(db));
            if let Some(old) = binding.and_then(|it| it.meta_var_identifier()) {
                let new = factory.create_metavar_identifier(name);
                editor.replace(old.syntax().clone(), new.syntax().clone());
            }
        }
        SyntaxKind::LIFETIME | SyntaxKind::LIFETIME_PARAMETER | SyntaxKind::LABEL_DECL => {
            if let Some(old) = name_identifier_of(db, element) {
                editor.replace(old, factory.create_quote_identifier(name));
            }
        }
        _ => {
            if let Some(old) = name_identifier_of(db, element) {
                editor.replace(old, factory.create_identifier(name));
            }
        }
    }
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
