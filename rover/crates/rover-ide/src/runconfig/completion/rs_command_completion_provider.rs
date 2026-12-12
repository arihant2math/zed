//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/RsCommandCompletionProvider.kt

use std::sync::Arc;

use rover_base::text::TextSize;
use rover_cargo::project::model::{CargoProject, CargoProjectsService};
use rover_cargo::project::workspace::CargoWorkspace;
use rover_cargo::util::{ParametersListLexer, ParametersListUtil};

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
        _offset: TextSize,
        _prefix: &str,
        result: &mut CompletionResultSet,
    ) {
        let (ctx, _) = self.split_context_prefix(text);
        result.add_all_elements(self.complete(&ctx));
    }

    fn split_context_prefix(&self, text: &str) -> (String, String) {
        let mut lexer = ParametersListLexer::new(text);
        let mut context_end = 0;
        while lexer.next_token() {
            if lexer.token_end() == text.len() {
                return (
                    text[..context_end].to_owned(),
                    lexer.current_token().to_owned(),
                );
            }
            context_end = lexer.token_end();
        }
        (text[..context_end].to_owned(), String::new())
    }

    fn complete(&self, context: &str) -> Vec<LookupElement> {
        let args = ParametersListUtil::parse(&format!("{}{context}", self.implicit_text_prefix()));
        if args.iter().any(|arg| arg == "--") {
            return Vec::new();
        }
        let Some(first) = args.first() else {
            return self
                .common_commands()
                .iter()
                .map(|command| command.lookup_element())
                .collect();
        };

        let Some(command) = self
            .common_commands()
            .iter()
            .find(|command| command.name() == first)
        else {
            return Vec::new();
        };

        let arg_completer = args.last().and_then(|last| {
            command
                .options()
                .iter()
                .find(|option| option.long() == *last)
                .and_then(|option| option.arg_completer.as_ref())
        });
        if let Some(arg_completer) = arg_completer {
            return arg_completer(&Context {
                projects: self.projects().all_projects(),
                current_workspace: (self.workspace_getter())(),
                command_line_prefix: args,
            });
        }

        command
            .options()
            .iter()
            .filter(|option| !args.contains(&option.long()))
            .map(Opt::lookup_element)
            .collect()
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
        let has_arg_completer = self.arg_completer.is_some();
        LookupElement::create(self.long()).with_insert_handler(
            move |ctx: &mut InsertionContext<'_>, _: &LookupElement| {
                if has_arg_completer {
                    ctx.add_suffix(" ");
                }
            },
        )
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
