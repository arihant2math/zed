//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsGotoSuperHandler.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxElement;

use rover_core::macros::RsExpandedElementPsiElementExt;
use rover_core::presentation::get_presentation;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsNamedElement, RsAbstractableExt, RsElementExt, RsMod, RsNamedElement,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::stubs::index::RsModulesIndex;

use crate::framework::{Editor, NavigationTarget, find_element_at};

const CARGO_MANIFEST_NAME: &str = "Cargo.toml";

/// What "go to super" does for the targets found at the caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GotoSuperAction {
    /// There is nothing to navigate to.
    None,
    Navigate(NavigationTarget),
    /// The user has to choose one of the targets.
    Choose {
        title: String,
        targets: Vec<NavigationTarget>,
    },
}

/// Navigates from an associated item of an impl to the item of the trait, from a module
/// declaration to its parent module and from a file to the declarations of its module.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsGotoSuperHandler;

impl RsGotoSuperHandler {
    pub fn start_in_write_action(&self) -> bool {
        false
    }

    pub fn is_valid_for(&self, db: &RoverDb, file_id: FileId) -> bool {
        RsFile::from_file_id(db, file_id).is_some()
    }

    pub fn invoke(&self, db: &RoverDb, editor: &Editor) -> GotoSuperAction {
        let Some(file) = RsFile::from_file_id(db, editor.file_id()) else {
            return GotoSuperAction::None;
        };
        let focused_element = db
            .rust_syntax(editor.file_id())
            .and_then(|root| find_element_at(&root, editor.caret_offset()))
            .and_then(|token| token.parent())
            .map(|parent| PsiNode::new(RsNode::from(parent)))
            .unwrap_or_else(|| file.psi());
        let mut targets = goto_super_targets(db, &focused_element);
        match targets.len() {
            0 => GotoSuperAction::None,
            1 => GotoSuperAction::Navigate(targets.remove(0)),
            _ => GotoSuperAction::Choose {
                title: RsBundle::message("popup.title.choose.module.declaration", &[]),
                targets,
            },
        }
    }
}

/// The targets of "go to super" at `source`.
pub fn goto_super_targets(db: &RoverDb, source: &impl PsiElement) -> Vec<NavigationTarget> {
    let item = source.ancestors(db).find_map(|node| {
        if let Some(abstractable) = AnyRsAbstractable::from_psi_node(node.clone()) {
            Some(SuperSource::Abstractable(abstractable))
        } else {
            AnyRsMod::from_psi_node(node).map(SuperSource::Mod)
        }
    });
    let elements = match item {
        Some(SuperSource::Abstractable(item)) => {
            if item.owner(db).is_trait_impl() {
                item.super_item(db)
                    .and_then(|super_item| AnyRsElement::from_psi_node(super_item.psi()))
                    .into_iter()
                    .collect()
            } else {
                return match item.parent(db) {
                    Some(parent) => goto_super_targets(db, &parent),
                    None => Vec::new(),
                };
            }
        }
        Some(SuperSource::Mod(AnyRsMod::File(file))) => {
            let file = RsFile::new(file);
            if file.psi_node().is_crate_root(db) {
                return manifest_target(db, &file).into_iter().collect();
            }
            file_declarations(db, &file)
        }
        Some(SuperSource::Mod(module)) => module
            .super_(db)
            .and_then(|super_mod| AnyRsElement::from_psi_node(super_mod.psi()))
            .into_iter()
            .collect(),
        None => Vec::new(),
    };
    elements
        .iter()
        .filter_map(|element| navigation_target(db, element))
        .collect()
}

enum SuperSource {
    Abstractable(AnyRsAbstractable),
    Mod(AnyRsMod),
}

fn file_declarations(db: &RoverDb, file: &RsFile) -> Vec<AnyRsElement> {
    let RsFileBase::File(original) = file.original_file(db) else {
        return Vec::new();
    };
    RsModulesIndex::get_declarations_for(db, &original)
        .into_iter()
        .filter_map(|declaration| AnyRsElement::from_psi_node(declaration.psi()))
        .collect()
}

fn manifest_target(db: &RoverDb, file: &RsFile) -> Option<NavigationTarget> {
    let manifest_path = file
        .containing_cargo_package(db)?
        .root_directory()
        .join(CARGO_MANIFEST_NAME);
    let manifest = file.path(db)?.join(manifest_path.as_str());
    let manifest = db.vfs().find_file(&manifest)?;
    let length = TextSize::from(u32::try_from(manifest.length()).unwrap_or(u32::MAX));
    Some(NavigationTarget::new(
        manifest.file_id(),
        TextRange::up_to(length),
        CARGO_MANIFEST_NAME,
    ))
}

fn navigation_target(db: &RoverDb, element: &AnyRsElement) -> Option<NavigationTarget> {
    let psi = element.psi();
    let (file_id, full_range, focus_range) = match psi.find_navigation_target_if_macro_expansion(db)
    {
        Some(SyntaxElement::Node(node)) => (node.file_id()?, node.text_range(), None),
        Some(SyntaxElement::Token(token)) => (
            token.file_id()?,
            token.text_range(),
            Some(token.text_range()),
        ),
        None => (
            psi.file_id()?,
            psi.text_range(),
            support::token(&psi.syntax(db), SyntaxKind::IDENTIFIER.raw())
                .map(|identifier| identifier.text_range()),
        ),
    };
    let presentation = get_presentation(db, element);
    let name = presentation.presentable_text.or_else(|| {
        AnyRsNamedElement::from_psi_node(psi.clone())
            .and_then(|named| named.name(db))
            .map(|name| name.to_string())
    });
    let mut target = NavigationTarget::new(file_id, full_range, name.unwrap_or_default());
    target.focus_range = focus_range;
    target.kind = presentation.icon.map(|icon| icon.kind);
    target.container_name = presentation.location_string.map(Into::into);
    target.element = Some(psi.node_key());
    Some(target)
}
