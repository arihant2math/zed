//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FileModificationTracker.kt

use std::cell::RefCell;
use std::io::{self, Write};

use rover_base::stdext::HashCode;
use rover_db::RoverDb;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::psi::rs_file::{Attributes, RsFile};
use crate::resolve2::crate_def_map::CrateDefMap;
use crate::resolve2::mod_collector_base::{
    ImportLight, ItemLight, Macro2DefLight, MacroCallLight, MacroDefLight, ModOrEnumItemLight,
    ModVisitor, ProcMacroCallLight, SimpleItemLight,
};
use crate::stubs::stub_implementations::RsStubNode;

pub trait Writeable {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()>;
}

pub trait FileModificationTrackerExt {
    fn modification_stamp_for_resolve(&self, db: &RoverDb) -> u64;
}

impl FileModificationTrackerExt for RsFile {
    fn modification_stamp_for_resolve(&self, db: &RoverDb) -> u64 {
        todo!()
    }
}

pub fn is_file_changed(
    db: &RoverDb,
    file: &RsFile,
    def_map: &CrateDefMap,
    crate_: &CrateRef,
) -> bool {
    todo!()
}

fn calculate_mod_hash(
    mod_data: &mut ModDataLight,
    stdlib_attributes: Option<Attributes>,
) -> HashCode {
    todo!()
}

#[derive(Default)]
struct ModDataLight {
    items: Vec<Box<dyn ItemLight>>,
    enums: Vec<EnumLight>,
    imports: Vec<ImportLight>,
    macro_calls: Vec<MacroCallLight>,
    proc_macro_calls: Vec<ProcMacroCallLight>,
    macro_defs: Vec<MacroDefLight>,
    macro2_defs: Vec<Macro2DefLight>,
}

impl ModDataLight {
    fn sort(&mut self) {
        todo!()
    }
}

/// Calculates the hash of a single file (including all inline modules).
#[derive(Debug)]
pub struct HashCalculator {
    is_enabled_by_cfg_inner: bool,
    /// We can't use `Map<String /* file_relative_path */, HashCode>`, because two modules with
    /// different cfg attributes can have the same `file_relative_path`.
    modules_hash: RefCell<Vec<ModHash>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ModHash {
    file_relative_path: String,
    hash: HashCode,
}

impl HashCalculator {
    pub fn new(is_enabled_by_cfg_inner: bool) -> HashCalculator {
        HashCalculator {
            is_enabled_by_cfg_inner,
            modules_hash: RefCell::new(Vec::new()),
        }
    }

    pub fn get_visitor<'a>(
        &'a self,
        db: &'a RoverDb,
        crate_: &'a CrateRef,
        file_relative_path: &str,
        stdlib_attributes: Option<Attributes>,
    ) -> impl ModVisitor + 'a {
        ModLightCollector::new(
            db,
            crate_,
            self,
            file_relative_path.to_owned(),
            false,
            stdlib_attributes,
        )
    }

    pub fn on_collect_mod(&self, file_relative_path: String, hash: HashCode) {
        self.modules_hash.borrow_mut().push(ModHash {
            file_relative_path,
            hash,
        });
    }

    /// Called after visiting all inline submodules.
    pub fn get_file_hash(&self) -> HashCode {
        todo!()
    }
}

struct ModLightCollector<'a> {
    db: &'a RoverDb,
    crate_: &'a CrateRef,
    hash_calculator: &'a HashCalculator,
    file_relative_path: String,
    collect_child_modules: bool,
    /// `Some` only for the crate root.
    stdlib_attributes: Option<Attributes>,
    mod_data: ModDataLight,
}

impl<'a> ModLightCollector<'a> {
    fn new(
        db: &'a RoverDb,
        crate_: &'a CrateRef,
        hash_calculator: &'a HashCalculator,
        file_relative_path: String,
        collect_child_modules: bool,
        stdlib_attributes: Option<Attributes>,
    ) -> ModLightCollector<'a> {
        ModLightCollector {
            db,
            crate_,
            hash_calculator,
            file_relative_path,
            collect_child_modules,
            stdlib_attributes,
            mod_data: ModDataLight::default(),
        }
    }

    fn collect_enum(&mut self, enum_: &ModOrEnumItemLight, enum_stub: RsStubNode<'_>) {
        todo!()
    }

    fn collect_mod(
        &mut self,
        mod_: RsStubNode<'_>,
        mod_name: &SmolStr,
        is_deeply_enabled_by_cfg: bool,
    ) {
        todo!()
    }
}

impl ModVisitor for ModLightCollector<'_> {
    fn collect_simple_item(&mut self, item: &SimpleItemLight) {
        self.mod_data.items.push(Box::new(item.clone()));
    }

    fn collect_mod_or_enum_item(&mut self, item: &ModOrEnumItemLight, stub: RsStubNode<'_>) {
        todo!()
    }

    fn collect_import(&mut self, import: &ImportLight) {
        self.mod_data.imports.push(import.clone());
    }

    fn collect_macro_call(&mut self, call: &MacroCallLight, _stub: RsStubNode<'_>) {
        self.mod_data.macro_calls.push(call.clone());
    }

    fn collect_proc_macro_call(&mut self, call: &ProcMacroCallLight) {
        self.mod_data.proc_macro_calls.push(call.clone());
    }

    fn collect_macro_def(&mut self, def: &MacroDefLight) {
        self.mod_data.macro_defs.push(def.clone());
    }

    fn collect_macro2_def(&mut self, def: &Macro2DefLight) {
        self.mod_data.macro2_defs.push(def.clone());
    }

    fn after_collect_mod(&mut self) {
        let file_hash = calculate_mod_hash(&mut self.mod_data, self.stdlib_attributes);
        self.hash_calculator
            .on_collect_mod(self.file_relative_path.clone(), file_hash);
    }
}

struct EnumVariantLight {
    name: SmolStr,
    is_deeply_enabled_by_cfg: bool,
    has_block_fields: bool,
}

impl EnumVariantLight {
    const IS_DEEPLY_ENABLED_BY_CFG_MASK: u8 = 1 << 0;
    const HAS_BLOCK_FIELDS: u8 = 1 << 1;
}

impl Writeable for EnumVariantLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

struct EnumLight {
    item: ModOrEnumItemLight,
    variants: Vec<EnumVariantLight>,
}

impl Writeable for EnumLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

fn write_elements<'e>(
    data: &mut dyn Write,
    elements: impl ExactSizeIterator<Item = &'e dyn Writeable>,
) -> io::Result<()> {
    todo!()
}
