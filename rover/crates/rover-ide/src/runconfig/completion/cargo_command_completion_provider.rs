//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/CargoCommandCompletionProvider.kt

use std::sync::Arc;

use rover_base::icons::{RsIcon, RsIcons};
use rover_cargo::project::model::{CargoProject, CargoProjectsService};
use rover_cargo::project::workspace::{CargoWorkspace, Package, PackageOrigin, Target, TargetKind};
use rover_cargo::util::CargoCommands;

use crate::framework::completion::LookupElement;
use crate::runconfig::completion::rs_command_completion_provider::{
    ArgCompleter, CmdBase, Context, Opt, OptBuilder, RsCommandCompletionProvider, WorkspaceGetter,
};

/// `CargoIcons.ICON`; `rover_base::icons` has no Cargo icon yet.
const CARGO_ICON: RsIcon = RsIcons::RUST;

pub struct CargoCommandCompletionProvider {
    projects: Arc<dyn CargoProjectsService>,
    implicit_text_prefix: String,
    workspace_getter: WorkspaceGetter,
    common_commands: Vec<Box<dyn CmdBase>>,
}

impl CargoCommandCompletionProvider {
    pub fn new(
        projects: Arc<dyn CargoProjectsService>,
        implicit_text_prefix: impl Into<String>,
        workspace_getter: WorkspaceGetter,
    ) -> CargoCommandCompletionProvider {
        let common_commands = CargoCommands::ALL
            .into_iter()
            .map(|command| {
                Box::new(Cmd::new(command.presentable_name(), |builder| {
                    for option in command.options() {
                        match get_completer_for_option(option.name) {
                            Some(completer) => builder.opt(option.name, completer),
                            None => builder.flag(option.name),
                        }
                    }
                })) as Box<dyn CmdBase>
            })
            .collect();
        CargoCommandCompletionProvider {
            projects,
            implicit_text_prefix: implicit_text_prefix.into(),
            workspace_getter,
            common_commands,
        }
    }

    pub fn with_workspace_getter(
        projects: Arc<dyn CargoProjectsService>,
        workspace_getter: WorkspaceGetter,
    ) -> CargoCommandCompletionProvider {
        CargoCommandCompletionProvider::new(projects, "", workspace_getter)
    }

    pub fn with_workspace(
        projects: Arc<dyn CargoProjectsService>,
        workspace: Option<CargoWorkspace>,
    ) -> CargoCommandCompletionProvider {
        CargoCommandCompletionProvider::with_workspace_getter(
            projects,
            Arc::new(move || workspace.clone()),
        )
    }
}

impl RsCommandCompletionProvider for CargoCommandCompletionProvider {
    fn projects(&self) -> &Arc<dyn CargoProjectsService> {
        &self.projects
    }

    fn implicit_text_prefix(&self) -> &str {
        &self.implicit_text_prefix
    }

    fn workspace_getter(&self) -> &WorkspaceGetter {
        &self.workspace_getter
    }

    fn common_commands(&self) -> &[Box<dyn CmdBase>] {
        &self.common_commands
    }
}

struct Cmd {
    name: String,
    options: Vec<Opt>,
}

impl Cmd {
    fn new(name: impl Into<String>, init_options: impl FnOnce(&mut CargoOptBuilder)) -> Cmd {
        let mut builder = CargoOptBuilder::default();
        init_options(&mut builder);
        Cmd {
            name: name.into(),
            options: builder.result,
        }
    }
}

impl CmdBase for Cmd {
    fn name(&self) -> &str {
        &self.name
    }

    fn options(&self) -> &[Opt] {
        &self.options
    }
}

#[derive(Default)]
struct CargoOptBuilder {
    result: Vec<Opt>,
}

impl OptBuilder for CargoOptBuilder {
    fn result(&mut self) -> &mut Vec<Opt> {
        &mut self.result
    }
}

fn target_completer(kind: TargetKind) -> ArgCompleter {
    Arc::new(move |ctx| {
        let Some(workspace) = &ctx.current_workspace else {
            return Vec::new();
        };
        workspace
            .packages()
            .filter(|package| package.origin() == PackageOrigin::Workspace)
            .flat_map(|package| {
                package
                    .targets()
                    .filter(|target| *target.kind() == kind)
                    .map(|target| target_lookup_element(&target))
                    .collect::<Vec<_>>()
            })
            .collect()
    })
}

fn get_completer_for_option(name: &str) -> Option<ArgCompleter> {
    let completer: ArgCompleter = match name {
        "bin" => target_completer(TargetKind::Bin),
        "example" => target_completer(TargetKind::ExampleBin),
        "test" => target_completer(TargetKind::Test),
        "bench" => target_completer(TargetKind::Bench),
        "package" => Arc::new(|ctx| {
            ctx.current_workspace
                .iter()
                .flat_map(|workspace| workspace.packages())
                .map(|package| package_lookup_element(&package))
                .collect()
        }),
        "manifest-path" => Arc::new(|ctx| {
            ctx.projects
                .iter()
                .map(|project| project_lookup_element(project))
                .collect()
        }),
        "target" => Arc::new(get_target_triple_completions),
        _ => return None,
    };
    Some(completer)
}

fn get_target_triple_completions(ctx: &Context) -> Vec<LookupElement> {
    let Some(project) = ctx.projects.first() else {
        return Vec::new();
    };
    let Some(targets) = project.rustc_info().and_then(|info| info.targets.as_ref()) else {
        return Vec::new();
    };
    targets
        .iter()
        .map(|target| LookupElement::create(target.as_str()))
        .collect()
}

fn project_lookup_element(project: &CargoProject) -> LookupElement {
    LookupElement::create(project.manifest().to_string()).with_icon(CARGO_ICON)
}

fn target_lookup_element(target: &Target) -> LookupElement {
    LookupElement::create(target.name())
}

fn package_lookup_element(package: &Package) -> LookupElement {
    let priority = if package.origin() == PackageOrigin::Workspace {
        1.0
    } else {
        0.0
    };
    LookupElement::create(package.name()).with_priority(priority)
}
