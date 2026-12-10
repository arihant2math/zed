//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansion.kt

use std::sync::Arc;

use rover_base::stdext::HashCode;
use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlock, RsExpr, RsMacroCall, RsPat, RsTypeReference};

pub use rover_syntax::parser::MacroExpansionContext;

use crate::macros::errors::MacroExpansionAndParsingError;
use crate::macros::expanded_macro_storage::ExpandedMacroStorageExt;
use crate::macros::macro_expander::MacroExpander;
use crate::macros::memory_expansion_files::MemoryExpansionFiles;
use crate::macros::range_map::RangeMap;
use crate::macros::rs_expanded_element::AnyRsExpandedElement;
use crate::macros::rs_macro_call_data::RsMacroCallData;
use crate::macros::rs_macro_call_data_with_hash::RsMacroCallDataWithHash;
use crate::macros::rs_macro_data::MacroDefinitionData;
use crate::macros::rs_macro_data_with_hash::RsMacroDataWithHash;
use crate::macros::shared_cache::{ExpansionErrorCachePolicy, MacroExpansionSharedCache};
use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::{
    AnyRsAttr, AnyRsPossibleMacroCall, PsiElementExt, RsAttr, RsElementExt,
    RsPossibleMacroCallBodyExt,
};
use crate::psi::rs_file::RsFile;
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::stubs::stub_builder::RsStubBuilder;

static MACRO_RANGE_MAP_KEY: Key<RangeMap> = Key::new("MACRO_RANGE_MAP_KEY");

pub trait MacroExpansionRsMacroCallExt {
    /// The syntactic context the macro call is expanded in, determined by its parent.
    fn expansion_context(&self, db: &RoverDb) -> MacroExpansionContext;

    fn is_expr_or_stmt_context(&self, db: &RoverDb) -> bool;
}

impl MacroExpansionRsMacroCallExt for PsiNode<RsMacroCall> {
    fn expansion_context(&self, db: &RoverDb) -> MacroExpansionContext {
        let Some(context) = self.context(db) else {
            return MacroExpansionContext::Item;
        };
        match context.kind() {
            SyntaxKind::MACRO_EXPR => MacroExpansionContext::Expr,
            SyntaxKind::BLOCK => MacroExpansionContext::Stmt,
            SyntaxKind::PAT_MACRO => MacroExpansionContext::Pat,
            SyntaxKind::MACRO_TYPE => MacroExpansionContext::Type,
            SyntaxKind::META_ITEM => MacroExpansionContext::MetaItemValue,
            _ => MacroExpansionContext::Item,
        }
    }

    fn is_expr_or_stmt_context(&self, db: &RoverDb) -> bool {
        matches!(
            self.expansion_context(db),
            MacroExpansionContext::Expr | MacroExpansionContext::Stmt
        )
    }
}

pub trait MacroExpansionRsPossibleMacroCallExt {
    /// The syntactic context the macro call is expanded in. Attribute and derive macros are
    /// always expanded to items.
    fn expansion_context(&self, db: &RoverDb) -> MacroExpansionContext;
}

impl MacroExpansionRsPossibleMacroCallExt for AnyRsPossibleMacroCall {
    fn expansion_context(&self, db: &RoverDb) -> MacroExpansionContext {
        match self {
            AnyRsPossibleMacroCall::MacroCall(call) => call.expansion_context(db),
            AnyRsPossibleMacroCall::MetaItem(_) => MacroExpansionContext::Item,
        }
    }
}

/// The result of a macro expansion: the expanded elements in the file they were parsed into.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroExpansion {
    pub file: RsFile,
    pub kind: MacroExpansionKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MacroExpansionKind {
    Expr {
        expr: PsiNode<RsExpr>,
    },
    Pat {
        pat: PsiNode<RsPat>,
    },
    Type {
        type_: PsiNode<RsTypeReference>,
    },
    MetaItemValue {
        value: AnyRsExpandedElement,
    },
    /// Can contain items, macros and macro calls.
    Items {
        elements: Vec<AnyRsExpandedElement>,
    },
    /// Can contain items, statements and a tail expression.
    Stmts {
        elements: Vec<AnyRsExpandedElement>,
    },
}

impl MacroExpansion {
    pub fn new(file: RsFile, kind: MacroExpansionKind) -> MacroExpansion {
        MacroExpansion { file, kind }
    }

    /// The expanded elements. Can be empty.
    pub fn elements(&self) -> Vec<AnyRsExpandedElement> {
        match &self.kind {
            MacroExpansionKind::Expr { expr } => vec![expr.clone().into()],
            MacroExpansionKind::Pat { pat } => vec![pat.clone().into()],
            MacroExpansionKind::Type { type_ } => vec![type_.clone().into()],
            MacroExpansionKind::MetaItemValue { value } => vec![value.clone()],
            MacroExpansionKind::Items { elements } | MacroExpansionKind::Stmts { elements } => {
                elements.clone()
            }
        }
    }

    /// The mapping of the ranges of the expansion to the body of the macro call. Expansion
    /// files store it as an attribute, in-memory expansions keep it in their user data.
    pub fn ranges(&self, db: &RoverDb) -> Arc<RangeMap> {
        let ranges = match self.file.file_id() {
            Some(file_id) => MemoryExpansionFiles::find(db, file_id)
                .map(|file| file.ranges.clone())
                .or_else(|| file_id.load_range_map(db)),
            None => self
                .file
                .syntax(db)
                .tree_root()
                .user_data()
                .get(&MACRO_RANGE_MAP_KEY),
        };
        ranges.unwrap_or_else(|| Arc::new(RangeMap::EMPTY))
    }
}

/// Parses `expanded_text` in `context` and extracts the expanded elements.
pub fn parse_expanded_text_with_context(
    db: &RoverDb,
    context: MacroExpansionContext,
    factory: &RsPsiFactory,
    expanded_text: &str,
) -> Option<MacroExpansion> {
    let file = factory.create_file(&context.prepare_expanded_text_for_parsing(expanded_text));
    get_expansion_from_expanded_file(db, context, &file)
}

/// Extracts the expanded elements from `expanded_file`, the file a call was previously expanded
/// to in `context`.
pub fn get_expansion_from_expanded_file(
    db: &RoverDb,
    context: MacroExpansionContext,
    expanded_file: &RsFile,
) -> Option<MacroExpansion> {
    let file = expanded_file.clone();
    let kind = match context {
        MacroExpansionContext::Expr => MacroExpansionKind::Expr {
            expr: expanded_file.stub_descendant_of_type_or_strict(db)?,
        },
        MacroExpansionContext::Pat => MacroExpansionKind::Pat {
            pat: expanded_file.stub_descendant_of_type_or_strict(db)?,
        },
        MacroExpansionContext::Type => MacroExpansionKind::Type {
            type_: expanded_file.stub_descendant_of_type_or_strict(db)?,
        },
        MacroExpansionContext::Stmt => {
            let block = expanded_file.stub_descendant_of_type_or_strict::<PsiNode<RsBlock>>(db)?;
            MacroExpansionKind::Stmts {
                elements: block.stub_children_of_type(db),
            }
        }
        MacroExpansionContext::MetaItemValue => {
            let attr = expanded_file.stub_descendant_of_type_or_strict::<AnyRsAttr>(db)?;
            let meta_item = attr.meta_item(db)?;
            let value = match meta_item.lit_expr(db) {
                Some(lit_expr) => AnyRsExpandedElement::from(lit_expr),
                None => meta_item.child_of_type::<PsiNode<RsMacroCall>>(db)?.into(),
            };
            MacroExpansionKind::MetaItemValue { value }
        }
        MacroExpansionContext::Item => MacroExpansionKind::Items {
            elements: expanded_file.stub_children_of_type(db),
        },
    };
    Some(MacroExpansion::new(file, kind))
}

pub trait MacroExpansionMacroExpanderExt<T, E>: MacroExpander<T, E> {
    /// Expands `call` with the macro `def` and parses the expansion. With `use_cache`, the
    /// expansion is taken from (and stored to) the macro expansion cache, and item expansions
    /// get their stubs from it too. With `store_range_map`, the range map of the expansion is
    /// kept with the expansion file.
    fn expand_macro(
        &self,
        db: &RoverDb,
        def: &RsMacroDataWithHash<T>,
        call: &AnyRsPossibleMacroCall,
        store_range_map: bool,
        use_cache: bool,
    ) -> Result<MacroExpansion, MacroExpansionAndParsingError<E>>
    where
        T: MacroDefinitionData,
        E: ExpansionErrorCachePolicy + Clone + Send + Sync + 'static,
    {
        if use_cache && call.expansion_context(db) == MacroExpansionContext::Item {
            expand_macro_with_stub(self, db, def, call, store_range_map)
        } else {
            expand_macro_without_stub(self, db, def, call, store_range_map, use_cache)
        }
    }
}

impl<T, E, M: MacroExpander<T, E> + ?Sized> MacroExpansionMacroExpanderExt<T, E> for M {}

/// The hash of the expansion of `call` by `def` in the macro expansion cache, `None` if the
/// expansion is not cached.
pub fn expansion_mix_hash<T: MacroDefinitionData>(
    db: &RoverDb,
    def: &RsMacroDataWithHash<T>,
    call: &AnyRsPossibleMacroCall,
) -> Option<HashCode> {
    call_data_and_mix_hash::<T, ()>(db, def, call)
        .ok()
        .map(|(_, mix_hash)| mix_hash)
}

/// The call data and the hash of the expansion of `call` by `def` in the macro expansion cache.
fn call_data_and_mix_hash<T: MacroDefinitionData, E>(
    db: &RoverDb,
    def: &RsMacroDataWithHash<T>,
    call: &AnyRsPossibleMacroCall,
) -> Result<(RsMacroCallData, HashCode), MacroExpansionAndParsingError<E>> {
    let call_data = RsMacroCallData::from_psi(db, call)
        .ok_or(MacroExpansionAndParsingError::MacroCallSyntaxError)?;
    let call_data_with_hash = RsMacroCallDataWithHash::new(call_data, call.body_hash(db));
    let mix_hash = def
        .mix_hash_in_crate(db, &call_data_with_hash, &*call.containing_crate(db))
        .ok_or(MacroExpansionAndParsingError::MacroCallSyntaxError)?;
    Ok((call_data_with_hash.data, mix_hash))
}

fn expand_macro_without_stub<T, E, M>(
    expander: &M,
    db: &RoverDb,
    def: &RsMacroDataWithHash<T>,
    call: &AnyRsPossibleMacroCall,
    store_range_map: bool,
    use_cache: bool,
) -> Result<MacroExpansion, MacroExpansionAndParsingError<E>>
where
    M: MacroExpander<T, E> + ?Sized,
    T: MacroDefinitionData,
    E: ExpansionErrorCachePolicy + Clone + Send + Sync + 'static,
{
    let (expanded_text, ranges) = if use_cache {
        let (call_data, mix_hash) = call_data_and_mix_hash(db, def, call)?;
        MacroExpansionSharedCache::<E>::get_instance(db)
            .cached_expand(mix_hash, || {
                expander.expand_macro_as_text_with_err(db, &def.data, &call_data)
            })
            .map(|expansion| (expansion.text.clone(), expansion.ranges.clone()))
    } else {
        let call_data = RsMacroCallData::from_psi(db, call)
            .ok_or(MacroExpansionAndParsingError::MacroCallSyntaxError)?;
        expander.expand_macro_as_text_with_err(db, &def.data, &call_data)
    }
    .map_err(MacroExpansionAndParsingError::ExpansionError)?;

    let context = call.expansion_context(db);
    let expansion =
        parse_expanded_text_with_context(db, context, &RsPsiFactory::new(), &expanded_text)
            .ok_or_else(|| MacroExpansionAndParsingError::ParsingError {
                expansion_text: expanded_text,
                context,
            })?;
    if store_range_map {
        store_ranges(db, &expansion, ranges);
    }
    Ok(expansion)
}

fn expand_macro_with_stub<T, E, M>(
    expander: &M,
    db: &RoverDb,
    def: &RsMacroDataWithHash<T>,
    call: &AnyRsPossibleMacroCall,
    store_range_map: bool,
) -> Result<MacroExpansion, MacroExpansionAndParsingError<E>>
where
    M: MacroExpander<T, E> + ?Sized,
    T: MacroDefinitionData,
    E: ExpansionErrorCachePolicy + Clone + Send + Sync + 'static,
{
    let (call_data, mix_hash) = call_data_and_mix_hash(db, def, call)?;
    let (stub, expansion_result) = MacroExpansionSharedCache::<E>::get_instance(db)
        .create_expansion_stub(
            mix_hash,
            || expander.expand_macro_as_text_with_err(db, &def.data, &call_data),
            |text| {
                let file = RsPsiFactory::new().create_file(text);
                Some(Arc::new(RsStubBuilder::build(&file.syntax(db))))
            },
        )
        .map_err(MacroExpansionAndParsingError::ExpansionError)?;
    let ranges = store_range_map.then_some(&expansion_result.ranges);
    let file = MemoryExpansionFiles::get_or_create(
        db,
        call,
        mix_hash,
        &expansion_result.text,
        stub,
        ranges,
    );
    get_expansion_from_expanded_file(db, MacroExpansionContext::Item, &file).ok_or_else(|| {
        MacroExpansionAndParsingError::ParsingError {
            expansion_text: expansion_result.text.clone(),
            context: MacroExpansionContext::Item,
        }
    })
}

fn store_ranges(db: &RoverDb, expansion: &MacroExpansion, ranges: RangeMap) {
    expansion
        .file
        .syntax(db)
        .tree_root()
        .user_data()
        .put(&MACRO_RANGE_MAP_KEY, ranges);
}

#[cfg(test)]
mod tests {
    use rover_syntax::generated::nodes::RsMacroCall;

    use super::*;

    fn expand(context: MacroExpansionContext, text: &str) -> MacroExpansion {
        let db = RoverDb::new();
        parse_expanded_text_with_context(&db, context, &RsPsiFactory::new(), text).unwrap()
    }

    fn kinds(expansion: &MacroExpansion) -> Vec<SyntaxKind> {
        expansion.elements().iter().map(|it| it.kind()).collect()
    }

    #[test]
    fn expansion_contexts_of_macro_calls() {
        let db = RoverDb::new();
        let file = RsPsiFactory::new().create_file(
            "foo!(); fn f() { let a = foo!(); foo!(); let foo!() = 1; let _: foo!(); }",
        );
        let contexts: Vec<_> = file
            .descendants_of_type::<PsiNode<RsMacroCall>>(&db)
            .iter()
            .map(|call| call.expansion_context(&db))
            .collect();
        assert_eq!(
            contexts,
            [
                MacroExpansionContext::Item,
                MacroExpansionContext::Expr,
                MacroExpansionContext::Stmt,
                MacroExpansionContext::Pat,
                MacroExpansionContext::Type,
            ]
        );
    }

    #[test]
    fn parses_expansions_in_every_context() {
        let expansion = expand(MacroExpansionContext::Expr, "1 + 2");
        assert!(matches!(expansion.kind, MacroExpansionKind::Expr { .. }));
        assert_eq!(kinds(&expansion), [SyntaxKind::BINARY_EXPR]);

        let expansion = expand(MacroExpansionContext::Pat, "Some(x)");
        assert_eq!(kinds(&expansion), [SyntaxKind::PAT_TUPLE_STRUCT]);

        let expansion = expand(MacroExpansionContext::Type, "Vec<u8>");
        assert_eq!(kinds(&expansion), [SyntaxKind::PATH_TYPE]);

        let expansion = expand(MacroExpansionContext::Stmt, "let x = 1; foo!(); x");
        assert!(matches!(expansion.kind, MacroExpansionKind::Stmts { .. }));
        assert_eq!(
            kinds(&expansion),
            [
                SyntaxKind::LET_DECL,
                SyntaxKind::MACRO_CALL,
                SyntaxKind::EXPR_STMT
            ]
        );

        let expansion = expand(MacroExpansionContext::MetaItemValue, "\"value\"");
        assert_eq!(kinds(&expansion), [SyntaxKind::LIT_EXPR]);

        let expansion = expand(MacroExpansionContext::MetaItemValue, "foo!()");
        assert_eq!(kinds(&expansion), [SyntaxKind::MACRO_CALL]);

        let expansion = expand(MacroExpansionContext::Item, "struct S; foo!(); fn f() {}");
        assert_eq!(
            kinds(&expansion),
            [
                SyntaxKind::STRUCT_ITEM,
                SyntaxKind::MACRO_CALL,
                SyntaxKind::FUNCTION
            ]
        );
        assert!(
            expand(MacroExpansionContext::Item, "")
                .elements()
                .is_empty()
        );
    }

    #[test]
    fn range_map_of_in_memory_expansion() {
        let db = RoverDb::new();
        let expansion = expand(MacroExpansionContext::Item, "struct S;");
        assert_eq!(*expansion.ranges(&db), RangeMap::EMPTY);
        let ranges = RangeMap::from_range(crate::macros::range_map::MappedTextRange::new(1, 0, 9));
        store_ranges(&db, &expansion, ranges.clone());
        assert_eq!(*expansion.ranges(&db), ranges);
    }
}
