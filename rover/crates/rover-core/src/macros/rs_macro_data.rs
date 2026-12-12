//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsMacroData.kt

use std::fmt;
use std::sync::{Arc, LazyLock};

use rover_base::stdext::HashCode;
use rover_cargo::project::workspace::Edition;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroBody;
use smol_str::SmolStr;

pub use crate::macros::proc::RsProcMacroData;

use crate::macros::builtin::BuiltinMacroExpander;
use crate::macros::rs_macro_data_with_hash::RsMacroDataWithHash;
use crate::psi::ext::{AnyRsMacroDefinitionBase, RsElementExt, RsMacroDefinitionBase};

/// The definition of a macro of any kind, as needed to expand calls of the macro.
#[derive(Debug, Clone)]
pub enum RsMacroData {
    Decl(RsDeclMacroData),
    Proc(RsProcMacroData),
    Builtin(RsBuiltinMacroData),
}

impl From<RsDeclMacroData> for RsMacroData {
    fn from(data: RsDeclMacroData) -> RsMacroData {
        RsMacroData::Decl(data)
    }
}

impl From<RsProcMacroData> for RsMacroData {
    fn from(data: RsProcMacroData) -> RsMacroData {
        RsMacroData::Proc(data)
    }
}

impl From<RsBuiltinMacroData> for RsMacroData {
    fn from(data: RsBuiltinMacroData) -> RsMacroData {
        RsMacroData::Builtin(data)
    }
}

/// [`RsMacroData`] or the data of one particular kind of macro.
pub trait MacroDefinitionData {
    /// Whether the macro is a procedural macro, whose expansion also depends on the environment
    /// of the call.
    fn is_proc_macro(&self) -> bool;

    /// Whether the expansion depends on the `cfg` configuration of the crate of the call.
    fn depends_on_crate_cfg(&self) -> bool {
        false
    }
}

impl MacroDefinitionData for RsMacroData {
    fn is_proc_macro(&self) -> bool {
        matches!(self, RsMacroData::Proc(_))
    }

    fn depends_on_crate_cfg(&self) -> bool {
        match self {
            RsMacroData::Builtin(data) => data.depends_on_crate_cfg(),
            RsMacroData::Decl(_) | RsMacroData::Proc(_) => false,
        }
    }
}

impl MacroDefinitionData for RsDeclMacroData {
    fn is_proc_macro(&self) -> bool {
        false
    }
}

impl MacroDefinitionData for RsProcMacroData {
    fn is_proc_macro(&self) -> bool {
        true
    }
}

impl MacroDefinitionData for RsBuiltinMacroData {
    fn is_proc_macro(&self) -> bool {
        false
    }

    fn depends_on_crate_cfg(&self) -> bool {
        matches!(self.name.as_str(), "cfg" | "cfg_select")
    }
}

type LazyMacroBody = LazyLock<Option<RsMacroBody>, Box<dyn FnOnce() -> Option<RsMacroBody> + Send>>;

/// A `macro_rules!` or `macro` 2.0 definition. The body is parsed lazily: thanks to the macro
/// expansion cache it is usually not needed at all. `edition` is the edition of the crate the
/// macro is defined in: it determines what fragment specifiers like `expr` match.
#[derive(Clone)]
pub struct RsDeclMacroData {
    macro_body: Arc<LazyMacroBody>,
    pub edition: Edition,
}

impl RsDeclMacroData {
    pub fn new(
        macro_body: impl FnOnce() -> Option<RsMacroBody> + Send + 'static,
        edition: Edition,
    ) -> RsDeclMacroData {
        RsDeclMacroData {
            macro_body: Arc::new(LazyLock::new(Box::new(macro_body))),
            edition,
        }
    }

    /// The hash of a definition with the body hash `body_hash` defined in `edition`. Fragment
    /// specifiers only change their meaning with edition 2024 (`expr`), so the hashes of older
    /// editions are left as is.
    pub fn mix_edition_hash(body_hash: HashCode, edition: Edition) -> HashCode {
        if edition >= Edition::Edition2024 {
            HashCode::mix(
                body_hash,
                HashCode::compute(Edition::Edition2024.presentation()),
            )
        } else {
            body_hash
        }
    }

    /// The data of the macro definition `def`, whose body is taken from its stub if possible.
    pub fn from_def(db: &RoverDb, def: &AnyRsMacroDefinitionBase) -> RsDeclMacroData {
        let macro_body = def
            .macro_body_stubbed(db)
            .and_then(|body| body.try_syntax_node(db));
        let edition = def.containing_crate(db).edition();
        RsDeclMacroData::new(move || macro_body, edition)
    }

    pub fn macro_body(&self) -> Option<&RsMacroBody> {
        LazyLock::force(&self.macro_body).as_ref()
    }
}

impl fmt::Debug for RsDeclMacroData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RsDeclMacroData")
            .field("edition", &self.edition)
            .finish_non_exhaustive()
    }
}

/// A compiler built-in macro (a `macro_rules!` with `#[rustc_builtin_macro]`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsBuiltinMacroData {
    pub name: SmolStr,
}

static BUILTIN_DEF_HASH: LazyLock<HashCode> =
    LazyLock::new(|| HashCode::compute(&BuiltinMacroExpander::EXPANDER_VERSION.to_string()));

impl RsBuiltinMacroData {
    pub fn new(name: impl Into<SmolStr>) -> RsBuiltinMacroData {
        RsBuiltinMacroData { name: name.into() }
    }

    pub fn with_hash(self) -> RsMacroDataWithHash<RsBuiltinMacroData> {
        let hash = HashCode::mix(HashCode::compute(&self.name), *BUILTIN_DEF_HASH);
        RsMacroDataWithHash::new(self, Some(hash))
    }
}
