//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/test/CargoBenchRunConfigurationProducer.kt

use rover_core::psi::element::{AnyRsMod, FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsItemElement, RsFunctionExt as _, RsItemsOwnerExt as _};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsModDeclItem};

use super::cargo_test_run_configuration_producer_base::{
    CargoTestRunConfigurationProducerBase, TestConfigProvider, is_suitable_base,
};

/// Produces `cargo bench` run configurations for bench functions, modules, files and
/// directories.
pub struct CargoBenchRunConfigurationProducer {
    test_config_providers: Vec<TestConfigProvider<CargoBenchRunConfigurationProducer>>,
}

impl CargoBenchRunConfigurationProducer {
    pub fn new() -> CargoBenchRunConfigurationProducer {
        let mut producer = CargoBenchRunConfigurationProducer {
            test_config_providers: Vec::new(),
        };
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for::<PsiNode<RsModDeclItem>>(db, elements, climb_up)
        });
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for::<PsiNode<RsFunction>>(db, elements, climb_up)
        });
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for::<AnyRsMod>(db, elements, climb_up)
        });
        producer.register_config_provider(|producer, db, elements, climb_up| {
            producer.create_config_for_multiple_files(db, elements, climb_up)
        });
        producer.register_directory_config_provider(|producer, db, dir| {
            producer.create_config_for_directory(db, dir)
        });
        producer
    }

    fn has_bench_function(db: &RoverDb, mod_: &AnyRsMod) -> bool {
        mod_.process_expanded_items_except_impls_and_uses(db, |item| match item {
            AnyRsItemElement::Function(function) => function.is_bench(db),
            AnyRsItemElement::ModItem(mod_item) => {
                Self::has_bench_function(db, &AnyRsMod::ModItem(mod_item.clone()))
            }
            _ => false,
        })
    }
}

impl Default for CargoBenchRunConfigurationProducer {
    fn default() -> CargoBenchRunConfigurationProducer {
        CargoBenchRunConfigurationProducer::new()
    }
}

impl CargoTestRunConfigurationProducerBase for CargoBenchRunConfigurationProducer {
    fn command_name(&self) -> &str {
        "bench"
    }

    fn test_config_providers(&self) -> &[TestConfigProvider<CargoBenchRunConfigurationProducer>] {
        &self.test_config_providers
    }

    fn test_config_providers_mut(
        &mut self,
    ) -> &mut Vec<TestConfigProvider<CargoBenchRunConfigurationProducer>> {
        &mut self.test_config_providers
    }

    fn is_suitable(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        if !is_suitable_base(db, element) {
            return false;
        }
        if let Some(mod_) = AnyRsMod::from_psi_node(element.clone()) {
            return Self::has_bench_function(db, &mod_);
        }
        PsiNode::<RsFunction>::from_psi_node(element.clone())
            .is_some_and(|function| function.is_bench(db))
    }
}
