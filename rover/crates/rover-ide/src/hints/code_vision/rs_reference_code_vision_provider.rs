//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/codeVision/RsReferenceCodeVisionProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_core::psi::RsPsiImplUtil;
use rover_core::psi::SearchScope;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsFileNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsNamedElement, RsAbstractableExt, RsElementExt, RsNamedElement,
    RsReferenceElement,
};
use rover_db::GlobalSearchScope;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsModDeclItem;

/// `ide.unused.symbol.calculation.maxFilesToSearchUsagesIn`
const MAX_FILES_TO_SEARCH_USAGES_IN: usize = 10;
/// `ide.unused.symbol.calculation.maxFilesSizeToSearchUsagesIn`
const MAX_FILES_SIZE_TO_SEARCH_USAGES_IN: usize = 524288;

/// Shows the number of usages of declarations above them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsReferenceCodeVisionProvider {
    /// The `org.rust.code.vision.usage` registry key.
    pub usage_enabled: bool,
    /// The `org.rust.code.vision.usage.slow` registry key: whether to also show usages of
    /// elements whose search can be arbitrarily slow.
    pub usage_slow_enabled: bool,
}

impl Default for RsReferenceCodeVisionProvider {
    fn default() -> RsReferenceCodeVisionProvider {
        RsReferenceCodeVisionProvider {
            usage_enabled: true,
            usage_slow_enabled: false,
        }
    }
}

impl RsReferenceCodeVisionProvider {
    pub const ID: &'static str = "rust.references";

    pub fn id(&self) -> &'static str {
        Self::ID
    }

    /// The ids of the providers this one is ordered relative to.
    pub fn relative_orderings(&self) -> Vec<&'static str> {
        Vec::new()
    }

    pub fn accepts_file(&self, file: &AnyRsElement) -> bool {
        matches!(file, AnyRsElement::File(_))
    }

    pub fn accepts_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        if !self.usage_enabled {
            return false;
        }

        if let Some(abstractable) = AnyRsAbstractable::from_psi_node(element.psi()) {
            // Searching references for an associated item (e.g. for a method) may require
            // to infer types in many functions which can be arbitrary slow
            return if abstractable.owner_by_syntax_only(db).is_impl_or_trait() {
                self.usage_slow_enabled
            } else {
                true
            };
        }

        match element.kind() {
            // Searching references for a field may require
            // to infer types in many functions which can be arbitrary slow
            SyntaxKind::NAMED_FIELD_DECL
            // Searching references for an enum variant may require `ImplLookup` instantiation
            // and a type normalization which can be slow in some cases
            | SyntaxKind::ENUM_VARIANT
            // `RsMacro` and `RsMacro2` need a proper `getUseScope()` implementation
            | SyntaxKind::MACRO
            | SyntaxKind::MACRO_2 => self.usage_slow_enabled,

            SyntaxKind::STRUCT_ITEM
            | SyntaxKind::ENUM_ITEM
            | SyntaxKind::TRAIT_ITEM
            | SyntaxKind::TRAIT_ALIAS
            | SyntaxKind::MOD_ITEM
            | SyntaxKind::MOD_DECL_ITEM => true,

            _ => false,
        }
    }

    pub fn get_hint(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        file: &PsiNode<RsFileNode>,
    ) -> Option<String> {
        let named_element = if let Some(mod_decl) = element.cast::<PsiNode<RsModDeclItem>>() {
            match mod_decl.reference(db)?.resolve(db)? {
                resolved @ AnyRsElement::File(_) => resolved,
                _ => return None,
            }
        } else {
            AnyRsNamedElement::from_psi_node(element.psi())?;
            element.clone()
        };
        let name = AnyRsNamedElement::from_psi_node(named_element.psi())?.name(db)?;

        let use_scope = use_scope(db, &named_element);
        if is_global(&use_scope)
            && !is_cheap_enough_to_search(db, &name, &use_scope, file.file_id())
        {
            // Don't show the usages count in case of too many occurrences
            return None;
        }

        let mut usage_count = named_element.search_references(db, None).len();

        if element.kind() == SyntaxKind::MOD_DECL_ITEM && usage_count > 0 {
            // `mod foo;` is itself a usage of the mod, so let's subtract it
            usage_count -= 1;
        }

        if usage_count == 0 {
            return None;
        }

        Some(RsBundle::message(
            "rust.code.vision.usage.hint",
            &[&usage_count],
        ))
    }
}

/// The scope `element` can be referenced from, IntelliJ's `getUseScope`.
fn use_scope(db: &RoverDb, element: &AnyRsElement) -> SearchScope {
    let scope = match element.kind() {
        SyntaxKind::TRAIT_ITEM
        | SyntaxKind::CONSTANT
        | SyntaxKind::EXTERN_CRATE_ITEM
        | SyntaxKind::NAMED_FIELD_DECL
        | SyntaxKind::FUNCTION
        | SyntaxKind::TUPLE_FIELD_DECL
        | SyntaxKind::MOD_DECL_ITEM
        | SyntaxKind::TYPE_ALIAS
        | SyntaxKind::STRUCT_ITEM
        | SyntaxKind::ENUM_ITEM
        | SyntaxKind::ENUM_VARIANT
        | SyntaxKind::MOD_ITEM => RsPsiImplUtil::get_declaration_use_scope(db, element),
        _ => None,
    };
    scope.unwrap_or(SearchScope::Global(GlobalSearchScope::All))
}

/// Whether `scope` is a `GlobalSearchScope` in IntelliJ terms: a set of files.
fn is_global(scope: &SearchScope) -> bool {
    match scope {
        SearchScope::Local(_) => false,
        SearchScope::Global(_) | SearchScope::Directory { .. } => true,
        SearchScope::Union(scopes) => scopes.iter().all(is_global),
    }
}

fn scope_contains_file(db: &RoverDb, scope: &SearchScope, file_id: FileId) -> bool {
    let Some(data) = db.file_data(file_id) else {
        return false;
    };
    match scope {
        SearchScope::Global(global) => global.contains(file_id, data.source_root()),
        SearchScope::Directory {
            path,
            with_subdirectories,
        } => {
            let file_path = data.path();
            if *with_subdirectories {
                file_path.starts_with(path)
            } else {
                file_path.parent().as_ref() == Some(path)
            }
        }
        SearchScope::Local(_) => false,
        SearchScope::Union(scopes) => scopes
            .iter()
            .any(|scope| scope_contains_file(db, scope, file_id)),
    }
}

/// Whether the files of `scope` other than `file_to_ignore` that contain `name` as a word are
/// few and small enough to be searched, IntelliJ's `PsiSearchHelper.isCheapEnoughToSearch`.
fn is_cheap_enough_to_search(
    db: &RoverDb,
    name: &str,
    scope: &SearchScope,
    file_to_ignore: Option<FileId>,
) -> bool {
    let mut files_count = 0;
    let mut files_size = 0;
    for file_id in db.files().file_ids() {
        if Some(file_id) == file_to_ignore || !scope_contains_file(db, scope, file_id) {
            continue;
        }
        let Some(data) = db.file_data(file_id) else {
            continue;
        };
        if !contains_word(data.text(), name) {
            continue;
        }
        files_count += 1;
        files_size += data.text().len();
        if files_count >= MAX_FILES_TO_SEARCH_USAGES_IN
            || files_size >= MAX_FILES_SIZE_TO_SEARCH_USAGES_IN
        {
            return false;
        }
    }
    true
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn contains_word(text: &str, word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    text.match_indices(word).any(|(start, matched)| {
        let before = text[..start].chars().next_back();
        let after = text[start + matched.len()..].chars().next();
        !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
    })
}

#[cfg(test)]
mod tests {
    use super::contains_word;

    #[test]
    fn word_boundaries() {
        assert!(contains_word("struct Foo;", "Foo"));
        assert!(contains_word("Foo", "Foo"));
        assert!(contains_word("r#Foo", "Foo"));
        assert!(!contains_word("struct FooBar;", "Foo"));
        assert!(!contains_word("struct _Foo;", "Foo"));
        assert!(contains_word("FooBar Foo", "Foo"));
        assert!(!contains_word("", "Foo"));
    }
}
