//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsLookupElementTest.kt

use std::sync::Arc;

use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement};
use rover_core::psi::rs_file::RsFile;
use rover_core::resolve::Namespaces;
use rover_core::resolve::processors::AnyScopeEntry;
use rover_core::resolve::scope_entry::SimpleScopeEntry;
use rover_ide::completion::lookup_elements::{
    CompletionScopeEntry, RsDefaultInsertHandler, create_lookup_element_scope_entry,
};
use rover_ide::completion::rs_common_completion_provider::RsCompletionContext;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported("RsLookupElementTest", "test mod", test_mod);
}

fn test_mod(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let file_id = fixture.configure_by_text_named("foo.rs", "");
        let db = fixture.db();
        let file = RsFile::from_file_id(db, file_id).expect("a Rust file");
        let element = AnyRsElement::from_psi_node(file.psi()).expect("a file is an element");
        let entry = SimpleScopeEntry::new("foo".into(), element, Namespaces::TYPES);
        let lookup = create_lookup_element_scope_entry(
            db,
            CompletionScopeEntry::Scope(AnyScopeEntry::from(entry)),
            &RsCompletionContext::new(db, None, None, false),
            None,
            Arc::new(RsDefaultInsertHandler),
        );
        assert!(lookup.icon().is_some());
        assert_eq!("foo", lookup.presentable_text());
    });
}
