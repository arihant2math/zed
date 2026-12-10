//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FileModificationTracker.kt

use std::cell::RefCell;
use std::io::{self, Write};

use rover_base::stdext::{HashCode, IoDataOutputExt};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::psi::element::StubRef;
use crate::psi::ext::rs_doc_and_attribute_owner::{
    RsDocAndAttributeOwnerExt, RsDocAndAttributeOwnerRsStubNodeExt,
};
use crate::psi::ext::rs_enum_item::RsEnumItemRsStubNodeExt;
use crate::psi::rs_file::{Attributes, RsFile};
use crate::resolve::impl_lookup::DEFAULT_RECURSION_LIMIT;
use crate::resolve2::crate_def_map::CrateDefMap;
use crate::resolve2::mod_collector::ModCollectorRsFileBaseExt;
use crate::resolve2::mod_collector_base::{
    ImplLight, ImportLight, ItemLight, Macro2DefLight, MacroCallLight, MacroDefLight,
    ModCollectorBase, ModOrEnumItemLight, ModVisitor, ProcMacroCallLight, SimpleItemLight,
};
use crate::stubs::stub_implementations::{RsStubNode, RsStubPayload};

pub trait Writeable {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()>;
}

pub trait FileModificationTrackerExt {
    fn modification_stamp_for_resolve(&self, db: &RoverDb) -> u64;
}

impl FileModificationTrackerExt for RsFile {
    fn modification_stamp_for_resolve(&self, db: &RoverDb) -> u64 {
        self.file_id()
            .map_or(0, |file_id| db.revisions().file_content_rev(file_id).0)
    }
}

pub fn is_file_changed(
    db: &RoverDb,
    file: &RsFile,
    def_map: &CrateDefMap,
    crate_: &CrateRef,
) -> bool {
    let Some(file_id) = file.file_id() else {
        return false;
    };
    let file_infos = def_map.file_infos.read();
    let Some(file_info) = file_infos.get(&file_id) else {
        tracing::error!("can't find file info for {file_id:?} in {def_map:?}");
        return false;
    };

    let is_crate_root = Some(file_id) == crate_.root_mod_file();
    if is_crate_root && file_recursion_limit(db, file, crate_) != def_map.recursion_limit_raw {
        return true;
    }

    let is_enabled_by_cfg_inner = file.psi_node().is_enabled_by_cfg_self(db, Some(crate_));
    // Don't use `file.is_deeply_enabled_by_cfg` - it can trigger resolve (and cause infinite
    // recursion).
    let is_deeply_enabled_by_cfg =
        file_info.mod_data.is_deeply_enabled_by_cfg_outer && is_enabled_by_cfg_inner;
    let hash_calculator = HashCalculator::new(is_enabled_by_cfg_inner);
    let mut visitor = ModLightCollector::new(
        db,
        crate_,
        &hash_calculator,
        String::new(),
        true,
        is_crate_root.then(|| file_stdlib_attributes(db, file, crate_)),
    );
    let Some(stub_tree) = file.get_or_build_file_stub(db) else {
        return false;
    };
    let Some(file_stub) = RsStubNode::root(&stub_tree) else {
        return false;
    };
    ModCollectorBase::collect_mod(
        db,
        file_stub,
        is_deeply_enabled_by_cfg,
        &mut visitor,
        crate_,
    );
    hash_calculator.get_file_hash() != file_info.hash
}

fn file_stub_payload(db: &RoverDb, file: &RsFile) -> Option<StubRef> {
    file.stub(db)
}

fn file_may_have(
    stub: &Option<StubRef>,
    may_have: impl FnOnce(&crate::stubs::stub_implementations::RsFileStub) -> bool,
) -> bool {
    match stub
        .as_ref()
        .and_then(|stub| stub.payload::<RsStubPayload>())
    {
        Some(RsStubPayload::File(file_stub)) => may_have(file_stub),
        _ => true,
    }
}

/// `RsFile.getStdlibAttributes`
fn file_stdlib_attributes(db: &RoverDb, file: &RsFile, crate_: &CrateRef) -> Attributes {
    let stub = file_stub_payload(db, file);
    if !file_may_have(&stub, |file_stub| file_stub.may_have_stdlib_attributes()) {
        return Attributes::None;
    }
    let attributes = file
        .psi_node()
        .get_query_attributes(db, Some(crate_), stub.as_ref(), false);
    if attributes.has_atom_attribute(db, "no_core") {
        return Attributes::NoCore;
    }
    if attributes.has_atom_attribute(db, "no_std") {
        return Attributes::NoStd;
    }
    Attributes::None
}

/// `RsFile.getRecursionLimit`
fn file_recursion_limit(db: &RoverDb, file: &RsFile, crate_: &CrateRef) -> i32 {
    let stub = file_stub_payload(db, file);
    if !file_may_have(&stub, |file_stub| {
        file_stub.may_have_recursion_limit_attribute()
    }) {
        return DEFAULT_RECURSION_LIMIT as i32;
    }
    let attributes = file
        .psi_node()
        .get_query_attributes(db, Some(crate_), stub.as_ref(), false);
    attributes
        .lookup_string_value_for_key(db, "recursion_limit")
        .and_then(|limit| limit.parse().ok())
        .unwrap_or(DEFAULT_RECURSION_LIMIT as i32)
}

fn calculate_mod_hash(
    mod_data: &mut ModDataLight,
    stdlib_attributes: Option<Attributes>,
) -> HashCode {
    mod_data.sort();
    let stdlib_attributes_ordinal = match stdlib_attributes {
        Some(Attributes::NoCore) => 0,
        Some(Attributes::NoStd) => 1,
        Some(Attributes::None) => 2,
        None => 3,
    };
    HashCode::compute_with(|digest| {
        let mut write = || -> io::Result<()> {
            write_elements(
                digest,
                mod_data.items.iter().map(|it| &**it as &dyn Writeable),
            )?;
            write_elements(digest, mod_data.enums.iter().map(|it| it as &dyn Writeable))?;
            write_elements(
                digest,
                mod_data.imports.iter().map(|it| it as &dyn Writeable),
            )?;
            write_elements(
                digest,
                mod_data.macro_calls.iter().map(|it| it as &dyn Writeable),
            )?;
            write_elements(
                digest,
                mod_data
                    .proc_macro_calls
                    .iter()
                    .map(|it| it as &dyn Writeable),
            )?;
            write_elements(
                digest,
                mod_data.macro_defs.iter().map(|it| it as &dyn Writeable),
            )?;
            write_elements(
                digest,
                mod_data.macro2_defs.iter().map(|it| it as &dyn Writeable),
            )?;
            write_elements(digest, mod_data.impls.iter().map(|it| it as &dyn Writeable))?;
            digest.write_all(&[stdlib_attributes_ordinal])
        };
        write().expect("invariant: writing to a hash never fails");
    })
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
    impls: Vec<ImplLight>,
}

impl ModDataLight {
    fn sort(&mut self) {
        self.items.sort_by(|a, b| a.name().cmp(b.name()));
        self.enums.sort_by(|a, b| a.item.name.cmp(&b.item.name));
        self.imports.sort_by(|a, b| a.use_path.cmp(&b.use_path));
        self.macro2_defs.sort_by(|a, b| a.name.cmp(&b.name));
        self.impls.sort_by(|a, b| {
            (&a.fingerprints, a.is_deeply_enabled_by_cfg)
                .cmp(&(&b.fingerprints, b.is_deeply_enabled_by_cfg))
        });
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
        let mut modules_hash = self.modules_hash.borrow_mut();
        modules_hash.sort_by(|a, b| a.file_relative_path.cmp(&b.file_relative_path));
        HashCode::compute_with(|digest| {
            for ModHash {
                file_relative_path,
                hash,
            } in modules_hash.iter()
            {
                digest.update(file_relative_path.as_bytes());
                digest.update(hash.as_bytes());
            }
            digest.update(&[self.is_enabled_by_cfg_inner as u8]);
        })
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
        let mut variants: Vec<EnumVariantLight> = enum_stub
            .variants()
            .into_iter()
            .filter_map(|variant| {
                Some(EnumVariantLight {
                    name: SmolStr::new(variant.name()?),
                    is_deeply_enabled_by_cfg: enum_.is_deeply_enabled_by_cfg
                        && variant.is_enabled_by_cfg_self(self.db, self.crate_),
                    has_block_fields: variant.block_fields().is_some(),
                })
            })
            .collect();
        variants.sort_by(|a, b| a.name.cmp(&b.name));
        self.mod_data.enums.push(EnumLight {
            item: enum_.clone(),
            variants,
        });
    }

    fn collect_mod(
        &mut self,
        mod_: RsStubNode<'_>,
        mod_name: &SmolStr,
        is_deeply_enabled_by_cfg: bool,
    ) {
        let file_relative_path = format!("{}::{}", self.file_relative_path, mod_name);
        let mut visitor = ModLightCollector::new(
            self.db,
            self.crate_,
            self.hash_calculator,
            file_relative_path,
            true,
            None,
        );
        ModCollectorBase::collect_mod(
            self.db,
            mod_,
            is_deeply_enabled_by_cfg,
            &mut visitor,
            self.crate_,
        );
    }
}

impl ModVisitor for ModLightCollector<'_> {
    fn collect_simple_item(&mut self, item: &SimpleItemLight) {
        self.mod_data.items.push(Box::new(item.clone()));
    }

    fn collect_mod_or_enum_item(&mut self, item: &ModOrEnumItemLight, stub: RsStubNode<'_>) {
        if stub.kind() == SyntaxKind::ENUM_ITEM {
            self.collect_enum(item, stub);
            return;
        }

        self.mod_data.items.push(Box::new(item.clone()));
        if self.collect_child_modules && stub.kind() == SyntaxKind::MOD_ITEM {
            self.collect_mod(stub, &item.name, item.is_deeply_enabled_by_cfg);
        }
    }

    fn collect_import(&mut self, import: &ImportLight) {
        self.mod_data.imports.push(import.clone());
    }

    fn collect_macro_call(&mut self, call: &MacroCallLight, _stub: RsStubNode<'_>) {
        self.mod_data.macro_calls.push(call.clone());
    }

    fn collect_proc_macro_call(&mut self, call: &ProcMacroCallLight, _stub: RsStubNode<'_>) {
        self.mod_data.proc_macro_calls.push(call.clone());
    }

    fn collect_macro_def(&mut self, def: &MacroDefLight) {
        self.mod_data.macro_defs.push(def.clone());
    }

    fn collect_macro2_def(&mut self, def: &Macro2DefLight) {
        self.mod_data.macro2_defs.push(def.clone());
    }

    fn collect_impl(&mut self, impl_: &ImplLight) {
        self.mod_data.impls.push(impl_.clone());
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
        write_utf(data, &self.name)?;

        let mut flags = 0;
        if self.is_deeply_enabled_by_cfg {
            flags |= Self::IS_DEEPLY_ENABLED_BY_CFG_MASK;
        }
        if self.has_block_fields {
            flags |= Self::HAS_BLOCK_FIELDS;
        }
        data.write_all(&[flags])
    }
}

struct EnumLight {
    item: ModOrEnumItemLight,
    variants: Vec<EnumVariantLight>,
}

impl Writeable for EnumLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        self.item.write_to(data)?;
        write_elements(data, self.variants.iter().map(|it| it as &dyn Writeable))
    }
}

fn write_elements<'e>(
    data: &mut dyn Write,
    elements: impl ExactSizeIterator<Item = &'e dyn Writeable>,
) -> io::Result<()> {
    let len = i32::try_from(elements.len())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    data.write_var_int(len)?;
    for element in elements {
        element.write_to(data)?;
    }
    Ok(())
}

fn write_utf(data: &mut dyn Write, value: &str) -> io::Result<()> {
    let len =
        i32::try_from(value.len()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    data.write_var_int(len)?;
    data.write_all(value.as_bytes())
}
