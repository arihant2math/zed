//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/RsCommandCompletionProvider.kt

use std::sync::Arc;

use rover_base::text::TextSize;
use rover_cargo::project::model::{CargoProject, CargoProjectsService};
use rover_cargo::project::workspace::CargoWorkspace;

use crate::completion::RsKeywordCompletionProviderExt;
use crate::framework::completion::{CompletionResultSet, InsertionContext, LookupElement};

/// IntelliJ's `CharFilter.Result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CharFilterResult {
    SelectItemAndFinishLookup,
    HideLookup,
    AddToPrefix,
}

pub type WorkspaceGetter = Arc<dyn Fn() -> Option<CargoWorkspace> + Send + Sync>;

pub type ArgCompleter = Arc<dyn Fn(&Context) -> Vec<LookupElement> + Send + Sync>;

pub trait RsCommandCompletionProvider: Send + Sync {
    fn projects(&self) -> &Arc<dyn CargoProjectsService>;

    fn implicit_text_prefix(&self) -> &str;

    fn workspace_getter(&self) -> &WorkspaceGetter;

    fn common_commands(&self) -> &[Box<dyn CmdBase>];

    fn get_prefix(&self, current_text_prefix: &str) -> String {
        self.split_context_prefix(current_text_prefix).1
    }

    fn accept_char(&self, c: char) -> Option<CharFilterResult> {
        (c == '-').then_some(CharFilterResult::AddToPrefix)
    }

    fn add_completion_variants(
        &self,
        text: &str,
        offset: TextSize,
        prefix: &str,
        result: &mut CompletionResultSet,
    ) {
        let (ctx, _) = self.split_context_prefix(text);
        result.add_all_elements(self.complete(&ctx));
    }

    fn split_context_prefix(&self, text: &str) -> (String, String) {
        todo!()
    }

    fn complete(&self, context: &str) -> Vec<LookupElement> {
        todo!()
    }
}

pub trait CmdBase: Send + Sync {
    fn name(&self) -> &str;

    fn options(&self) -> &[Opt];

    fn lookup_element(&self) -> LookupElement {
        LookupElement::create(self.name()).with_insert_handler(
            |ctx: &mut InsertionContext<'_>, _: &LookupElement| ctx.add_suffix(" "),
        )
    }
}

#[derive(Clone)]
pub struct Context {
    pub projects: Vec<Arc<CargoProject>>,
    pub current_workspace: Option<CargoWorkspace>,
    pub command_line_prefix: Vec<String>,
}

#[derive(Clone)]
pub struct Opt {
    pub name: String,
    pub arg_completer: Option<ArgCompleter>,
}

impl Opt {
    pub fn new(name: impl Into<String>, arg_completer: Option<ArgCompleter>) -> Opt {
        Opt {
            name: name.into(),
            arg_completer,
        }
    }

    pub fn long(&self) -> String {
        format!("--{}", self.name)
    }

    pub fn lookup_element(&self) -> LookupElement {
        todo!()
    }
}

pub trait OptBuilder {
    fn result(&mut self) -> &mut Vec<Opt>;

    fn flag(&mut self, long: &str) {
        self.result().push(Opt::new(long, None));
    }

    fn opt(&mut self, long: &str, arg_completer: ArgCompleter) {
        self.result().push(Opt::new(long, Some(arg_completer)));
    }
}
