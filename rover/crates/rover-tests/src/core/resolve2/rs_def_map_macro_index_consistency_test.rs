//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve2/RsDefMapMacroIndexConsistencyTest.kt

use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsNamedElement, FromPsiNode, PsiElement,
};
use rover_core::psi::ext::rs_item_element::RsItemElementExt;
use rover_core::psi::ext::rs_items_owner::{AnyRsItemsOwner, RsItemsOwnerExt};
use rover_core::psi::ext::rs_named_element::RsNamedElement;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use rover_core::resolve2::{MacroDefInfo, MacroIndex, get_mod_info};
use rover_db::RoverDb;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

/// The text an element of the crate root is listed with in the expected indices.
fn element_description(db: &RoverDb, element: &AnyRsElement) -> Option<String> {
    let psi = element.psi();
    if let Some(item) = AnyRsItemElement::from_psi_node(psi.clone()) {
        let named = AnyRsNamedElement::from_psi_node(psi)?;
        let keyword = item
            .item_def_keyword(db)
            .expect("a named item has a definition keyword");
        let name = named.name(db).expect("a named item has a name");
        return Some(format!("{} {name}", keyword.text()));
    }
    Some(match element {
        AnyRsElement::Macro(macro_) => {
            format!("macro {}", macro_.name(db).expect("a macro has a name"))
        }
        AnyRsElement::MacroCall(call) => {
            format!(
                "{}!()",
                call.path(db).expect("a macro call has a path").text(db)
            )
        }
        AnyRsElement::MetaItem(meta) => {
            let path = meta.path(db).expect("a meta item has a path").text(db);
            if RsProcMacroPsiUtil::can_be_custom_derive(db, meta) {
                format!("#[derive({path})]")
            } else {
                format!("#[{path}]")
            }
        }
        _ => return None,
    })
}

fn indices_to_string(indices: &[(MacroIndex, String)]) -> String {
    indices
        .iter()
        .map(|(index, name)| format!("{index} {name}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `doTest(code, itemIndices)`: checks that the macro indices computed for the expanded items of
/// the crate root during resolve match `itemIndices` and those assigned to the legacy macros
/// while building the def map.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let item_indices = ctx.call.string(1)?;
    ctx.base().run(|fixture| {
        fixture.inline_file(code, "main.rs");
        let db = fixture.db();
        let file = fixture
            .find_file_in_temp_dir("main.rs")
            .expect("main.rs exists");
        let crate_root = RsFile::from_file_id(db, file).expect("main.rs is a Rust file");
        let crate_root = AnyRsItemsOwner::File(crate_root.psi_node().clone());
        let info = get_mod_info(db, &crate_root).expect("the crate root has a mod info");

        let mut expanded_items = Vec::new();
        crate_root.process_expanded_items_internal(db, true, &mut |item| {
            expanded_items.push(item.clone());
            false
        });

        let mut macro_indices_during_resolve: Vec<(MacroIndex, String)> = Vec::new();
        for element in &expanded_items {
            let Some(name) = element_description(db, element) else {
                continue;
            };
            let index = info
                .get_macro_index(db, element, &info.crate_)
                .unwrap_or_else(|| panic!("no macro index for `{name}`"));
            if macro_indices_during_resolve
                .last()
                .is_some_and(|(previous, _)| *previous == index)
            {
                continue;
            }
            macro_indices_during_resolve.push((index, name));
        }

        let mut macro_indices_during_build: Vec<(MacroIndex, String)> = info
            .def_map
            .root
            .legacy_macros
            .read()
            .values()
            .filter_map(|defs| {
                let [def] = defs else {
                    panic!("expected a single legacy macro, got {}", defs.len());
                };
                match def {
                    MacroDefInfo::Decl(def) => Some(def.clone()),
                    _ => None,
                }
            })
            .map(|def| {
                (
                    def.macro_index.clone(),
                    format!("macro {}", def.path.name()),
                )
            })
            .collect();
        macro_indices_during_build.sort_by(|(a, _), (b, _)| a.cmp(b));

        let expected_item_indices = trim_indent(item_indices);
        let expected_legacy_macros_indices = expected_item_indices
            .lines()
            .filter(|line| line.contains("] macro "))
            .collect::<Vec<_>>()
            .join("\n");

        assert_eq!(
            expected_item_indices,
            indices_to_string(&macro_indices_during_resolve)
        );
        assert_eq!(
            expected_legacy_macros_indices,
            indices_to_string(&macro_indices_during_build)
        );
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsDefMapMacroIndexConsistencyTest", "doTest", do_test);
}
