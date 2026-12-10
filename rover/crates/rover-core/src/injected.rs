pub mod injected_file;
pub use self::injected_file::*;
pub mod rs_doctest_language_injector;
pub use self::rs_doctest_language_injector::*;
pub mod rs_macro_call_manipulator;
pub use self::rs_macro_call_manipulator::*;
pub mod rs_reg_exp_injector;
pub use self::rs_reg_exp_injector::*;
pub mod rs_string_literal_escaper;
pub use self::rs_string_literal_escaper::*;
pub mod rs_string_literal_manipulator;
pub use self::rs_string_literal_manipulator::*;

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::ptr::NodeKey;
use rover_syntax::text_edit::TextEdit;

use crate::psi::element::{PsiNode, RsNode};

/// A language that can be injected into a host element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InjectedLanguage {
    Rust,
    RegExp,
}

/// A part of the host element's text that is a part of an injected file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InjectionPlace {
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub host: NodeKey,
    pub range_in_host: TextRange,
}

/// A file of an injected language assembled from places in host elements.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Injection {
    pub language: InjectedLanguage,
    pub places: Vec<InjectionPlace>,
}

/// Collects the injections requested by a [`MultiHostInjector`].
#[derive(Debug, Default)]
pub struct MultiHostRegistrar {
    injections: Vec<Injection>,
    current: Option<Injection>,
}

impl MultiHostRegistrar {
    pub fn new() -> MultiHostRegistrar {
        MultiHostRegistrar::default()
    }

    pub fn start_injecting(&mut self, language: InjectedLanguage) -> &mut MultiHostRegistrar {
        assert!(
            self.current.is_none(),
            "the previous injection is not finished"
        );
        self.current = Some(Injection {
            language,
            places: Vec::new(),
        });
        self
    }

    pub fn add_place(
        &mut self,
        prefix: Option<&str>,
        suffix: Option<&str>,
        host: NodeKey,
        range_in_host: TextRange,
    ) -> &mut MultiHostRegistrar {
        let injection = self
            .current
            .as_mut()
            .expect("invariant: `start_injecting` is called before `add_place`");
        injection.places.push(InjectionPlace {
            prefix: prefix.map(str::to_owned),
            suffix: suffix.map(str::to_owned),
            host,
            range_in_host,
        });
        self
    }

    pub fn done_injecting(&mut self) {
        let injection = self
            .current
            .take()
            .expect("invariant: `start_injecting` is called before `done_injecting`");
        if !injection.places.is_empty() {
            self.injections.push(injection);
        }
    }

    pub fn injections(&self) -> &[Injection] {
        &self.injections
    }

    pub fn into_injections(self) -> Vec<Injection> {
        self.injections
    }
}

/// Provides injections of other languages into elements of the given kinds.
pub trait MultiHostInjector {
    fn elements_to_inject_in(&self) -> &'static [SyntaxKind];

    fn get_languages_to_inject(
        &self,
        db: &RoverDb,
        registrar: &mut MultiHostRegistrar,
        context: &PsiNode<RsNode>,
    );
}

/// Edits the content of an injection host, IntelliJ's `ElementManipulator`.
pub trait ElementManipulator<T: AstNode> {
    /// The edit of the file containing `element` that replaces `range` (relative to the element)
    /// with `new_content`. `None` if the change is not supported.
    fn handle_content_change(
        &self,
        db: &RoverDb,
        element: &PsiNode<T>,
        range: TextRange,
        new_content: &str,
    ) -> Option<TextEdit>;

    /// The range of the editable content in the element, relative to the element.
    fn get_range_in_element(&self, db: &RoverDb, element: &PsiNode<T>) -> TextRange {
        TextRange::up_to(TextSize::of(&element.text(db)))
    }
}
