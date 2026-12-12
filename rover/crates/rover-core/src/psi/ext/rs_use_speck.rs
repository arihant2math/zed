//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsUseSpeck.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsPath, RsUseGroup, RsUseSpeck};
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    PsiElementPsiNodeExt, RsNamedElement, RsReferenceElementBase, RsUseGroupExt,
};

pub trait RsUseSpeckExt {
    /// Whether the speck is `path::*`.
    fn is_star_import(&self, db: &RoverDb) -> bool;

    /// Whether the speck has `::` before its group or star.
    fn has_colon_colon(&self, db: &RoverDb) -> bool;

    /// The path of the use speck the group of this speck belongs to.
    fn qualifier(&self, db: &RoverDb) -> Option<PsiNode<RsPath>>;

    fn path_or_qualifier(&self, db: &RoverDb) -> Option<PsiNode<RsPath>>;

    /// The name the speck brings into scope, its alias if it has one.
    fn name_in_scope(&self, db: &RoverDb) -> Option<SmolStr> {
        self.item_name(db, true)
    }

    /// The name of the imported item (or the alias if `with_alias`), `None` for groups.
    fn item_name(&self, db: &RoverDb, with_alias: bool) -> Option<SmolStr>;

    /// Whether the speck is a single identifier.
    fn is_identifier(&self, db: &RoverDb) -> bool;

    /// Calls `consumer` for the specks without groups in the speck.
    fn for_each_leaf_speck(&self, db: &RoverDb, consumer: &mut dyn FnMut(PsiNode<RsUseSpeck>));
}

impl RsUseSpeckExt for PsiNode<RsUseSpeck> {
    fn is_star_import(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_star_import,
            None => self.syntax_node(db).mul().is_some(),
        }
    }

    fn has_colon_colon(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.has_colon_colon,
            None => self.syntax_node(db).coloncolon().is_some(),
        }
    }

    fn qualifier(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        let group = self.context(db)?.cast::<RsUseGroup>()?;
        group.parent_use_speck(db).path_or_qualifier(db)
    }

    fn path_or_qualifier(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        self.path(db).or_else(|| self.qualifier(db))
    }

    fn item_name(&self, db: &RoverDb, with_alias: bool) -> Option<SmolStr> {
        if self.use_group(db).is_some() {
            return None;
        }
        if with_alias && let Some(name) = self.alias(db).and_then(|alias| alias.name(db)) {
            return Some(name);
        }
        let base_name = RsReferenceElementBase::reference_name(&self.path(db)?, db)?;
        if base_name == "self" {
            return self
                .qualifier(db)
                .and_then(|qualifier| RsReferenceElementBase::reference_name(&qualifier, db));
        }
        Some(base_name)
    }

    fn is_identifier(&self, db: &RoverDb) -> bool {
        let syntax = self.syntax(db);
        let Some(path) = syntax.children().find_map(RsPath::cast) else {
            return false;
        };
        let is_path = |element: Option<SyntaxElement>| match element {
            Some(SyntaxElement::Node(node)) => node == *path.syntax(),
            _ => false,
        };
        is_path(syntax.first_child_or_token())
            && is_path(syntax.last_child_or_token())
            && path.identifier().is_some()
            && path.path().is_none()
            && path.coloncolon().is_none()
    }

    fn for_each_leaf_speck(&self, db: &RoverDb, consumer: &mut dyn FnMut(PsiNode<RsUseSpeck>)) {
        match self.use_group(db) {
            None => consumer(self.clone()),
            Some(group) => {
                for speck in group.use_speck_list(db) {
                    speck.for_each_leaf_speck(db, consumer);
                }
            }
        }
    }
}
