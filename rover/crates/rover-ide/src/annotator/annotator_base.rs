//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/AnnotatorBase.kt

use std::sync::Arc;

use parking_lot::RwLock;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::framework::annotator::{AnnotationHolder, Annotator};

/// An annotator of Rust files. In unit tests, annotators only run when enabled with
/// [`AnnotatorBase::enable_annotator`].
pub trait AnnotatorBase: Send + Sync {
    /// The class name of the annotator, e.g. `RsErrorAnnotator`, identifying it in tests.
    const NAME: &'static str;

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    );

    /// Enables the annotator in unit tests for the lifetime of `db`.
    fn enable_annotator(db: &RoverDb)
    where
        Self: Sized,
    {
        EnabledAnnotators::get(db).enable(Self::NAME);
    }

    fn is_enabled(db: &RoverDb) -> bool
    where
        Self: Sized,
    {
        is_annotator_enabled(db, Self::NAME)
    }
}

impl<T: AnnotatorBase> Annotator for T {
    fn annotate(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut AnnotationHolder) {
        if T::is_enabled(db) {
            self.annotate_internal(db, element, holder);
        }
    }
}

/// Whether the annotator named `annotator_name` runs: always outside of unit tests, and only when
/// enabled explicitly in them.
pub fn is_annotator_enabled(db: &RoverDb, annotator_name: &str) -> bool {
    !is_unit_test_mode() || EnabledAnnotators::get(db).is_enabled(annotator_name)
}

/// The annotators enabled in unit tests, by class name. Kept per database so that parallel tests
/// stay isolated.
#[derive(Debug, Default)]
pub struct EnabledAnnotators {
    names: RwLock<FxHashSet<SmolStr>>,
}

impl EnabledAnnotators {
    pub fn get(db: &RoverDb) -> Arc<EnabledAnnotators> {
        db.service_or_register(|| Arc::new(EnabledAnnotators::default()))
    }

    pub fn enable(&self, annotator_name: &str) {
        self.names.write().insert(SmolStr::new(annotator_name));
    }

    pub fn disable(&self, annotator_name: &str) {
        self.names.write().remove(annotator_name);
    }

    pub fn is_enabled(&self, annotator_name: &str) -> bool {
        self.names.read().contains(annotator_name)
    }
}
