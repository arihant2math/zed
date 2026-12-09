//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/model/CargoProjectsServiceTest.kt

use std::sync::Arc;

use camino::Utf8PathBuf;
use rover_base::notifications::RecordingNotificationSink;
use rover_base::task_queue::RsProjectTaskQueueService;
use rover_cargo::project::model::CargoProjectsService;
use rover_cargo::project::model::impl_::cargo_project_impl::{
    CargoProjectsServiceImpl, CargoProjectsState,
};
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::util::trim_indent;
use rover_test_harness::xml::{XmlElement, element_from_xml_string};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "CargoProjectsServiceTest",
        "test serialization",
        test_serialization,
    );
}

/// `CargoProjectsServiceImpl.loadState(element)`.
fn load_state(service: &CargoProjectsServiceImpl, state: &XmlElement) {
    let cargo_projects = state
        .children_named("cargoProject")
        .filter_map(|it| it.attribute("FILE"))
        .map(str::to_owned)
        .collect();
    service.load_state(CargoProjectsState { cargo_projects });
}

/// `CargoProjectsServiceImpl.getState()`.
fn get_state(service: &CargoProjectsServiceImpl) -> XmlElement {
    let mut state = XmlElement::new("state");
    for file in service.get_state().cargo_projects {
        state
            .children
            .push(XmlElement::new("cargoProject").with_attribute("FILE", file));
    }
    state
}

fn test_serialization(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let service = CargoProjectsServiceImpl::new(
            fixture.vfs().clone(),
            Arc::new(RustProjectSettingsService::default()),
            Arc::new(RsProjectTaskQueueService::default()),
            Arc::new(RecordingNotificationSink::default()),
        );
        let text = r#"
            <state>
              <cargoProject FILE="/foo" />
              <cargoProject FILE="/bar" />
            </state>
        "#;
        load_state(&service, &element_from_xml_string(text));
        let actual = get_state(&service).to_xml_string();
        assert_eq!(trim_indent(text), actual);
        let mut projects: Vec<Utf8PathBuf> = service
            .all_projects()
            .iter()
            .map(|it| it.manifest().to_owned())
            .collect();
        projects.sort();
        assert_eq!(
            vec![Utf8PathBuf::from("/bar"), Utf8PathBuf::from("/foo")],
            projects
        );
    });
}
