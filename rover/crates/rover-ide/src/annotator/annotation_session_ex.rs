//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/AnnotationSessionEx.kt

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::user_data::Key;
use rover_core::crate_::CrateRef;
use rover_core::psi::attr_cache::AttrCache;
use rover_db::RoverDb;

use crate::framework::annotator::{AnnotationHolder, AnnotationSession};

static CRATE_KEY: Key<Option<CrateRef>> = Key::new("org.rust.ide.annotator.currentCrate");
static ATTR_CACHE_KEY: Key<Mutex<AttrCache>> = Key::new("org.rust.ide.annotator.attrCache");

pub trait AnnotationSessionExAnnotationSessionExt {
    /// The (non-fake) crate the annotated file belongs to, computed once per session.
    fn current_crate(&self, db: &RoverDb) -> Option<CrateRef>;

    fn set_current_crate(&self, crate_: Option<CrateRef>);
}

impl AnnotationSessionExAnnotationSessionExt for AnnotationSession {
    fn current_crate(&self, db: &RoverDb) -> Option<CrateRef> {
        todo!()
    }

    fn set_current_crate(&self, crate_: Option<CrateRef>) {
        self.user_data.put(&CRATE_KEY, crate_);
    }
}

pub trait AnnotationSessionExAnnotationHolderExt {
    fn current_crate(&self, db: &RoverDb) -> Option<CrateRef>;

    /// The attribute macro cache shared by the annotators of the session.
    fn attr_cache(&self, db: &RoverDb) -> Arc<Mutex<AttrCache>>;
}

impl AnnotationSessionExAnnotationHolderExt for AnnotationHolder {
    fn current_crate(&self, db: &RoverDb) -> Option<CrateRef> {
        self.session().current_crate(db)
    }

    fn attr_cache(&self, db: &RoverDb) -> Arc<Mutex<AttrCache>> {
        todo!()
    }
}
