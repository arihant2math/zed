//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/AnnotationSessionEx.kt

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::user_data::Key;
use rover_core::crate_::{CrateExt, CrateRef};
use rover_core::psi::attr_cache::{AttrCache, HashMapCache};
use rover_core::psi::element::AnyRsElement;
use rover_core::psi::ext::{CodeStatusCache, RsElementExt};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use crate::framework::annotator::{AnnotationHolder, AnnotationSession};

static CRATE_KEY: Key<Option<CrateRef>> = Key::new("org.rust.ide.annotator.currentCrate");
static ATTR_CACHE_KEY: Key<Mutex<AttrCache>> = Key::new("org.rust.ide.annotator.attrCache");
static CODE_STATUS_CACHE_KEY: Key<CodeStatusCache> =
    Key::new("org.rust.ide.annotator.codeStatusCache");
static OWN_CRATE_CODE_STATUS_CACHE_KEY: Key<CodeStatusCache> =
    Key::new("org.rust.ide.annotator.ownCrateCodeStatusCache");

pub trait AnnotationSessionExAnnotationSessionExt {
    /// The (non-fake) crate the annotated file belongs to, computed once per session.
    fn current_crate(&self, db: &RoverDb) -> Option<CrateRef>;

    fn set_current_crate(&self, crate_: Option<CrateRef>);
}

impl AnnotationSessionExAnnotationSessionExt for AnnotationSession {
    fn current_crate(&self, db: &RoverDb) -> Option<CrateRef> {
        self.user_data
            .get_or_insert_with(&CRATE_KEY, || {
                let file = RsFile::from_file_id(db, self.file_id)?;
                AnyRsElement::from(file.into_psi_node())
                    .containing_crate(db)
                    .as_not_fake()
            })
            .as_ref()
            .clone()
    }

    fn set_current_crate(&self, crate_: Option<CrateRef>) {
        self.user_data.put(&CRATE_KEY, crate_);
    }
}

pub trait AnnotationSessionExAnnotationHolderExt {
    fn current_crate(&self, db: &RoverDb) -> Option<CrateRef>;

    /// The attribute macro cache shared by the annotators of the session.
    fn attr_cache(&self, db: &RoverDb) -> Arc<Mutex<AttrCache>>;

    /// The code statuses for the crate of the session shared by the annotators of the
    /// session.
    fn code_status_cache(&self, db: &RoverDb) -> Arc<CodeStatusCache>;

    /// The code statuses for the crates the elements belong to shared by the annotators of
    /// the session.
    fn own_crate_code_status_cache(&self) -> Arc<CodeStatusCache>;
}

impl AnnotationSessionExAnnotationHolderExt for AnnotationHolder {
    fn current_crate(&self, db: &RoverDb) -> Option<CrateRef> {
        self.session().current_crate(db)
    }

    fn attr_cache(&self, db: &RoverDb) -> Arc<Mutex<AttrCache>> {
        let session = self.session();
        session.user_data.get_or_insert_with(&ATTR_CACHE_KEY, || {
            Mutex::new(AttrCache::HashMapCache(HashMapCache::new(
                session.current_crate(db),
            )))
        })
    }

    fn code_status_cache(&self, db: &RoverDb) -> Arc<CodeStatusCache> {
        let session = self.session();
        session
            .user_data
            .get_or_insert_with(&CODE_STATUS_CACHE_KEY, || {
                CodeStatusCache::new(session.current_crate(db))
            })
    }

    fn own_crate_code_status_cache(&self) -> Arc<CodeStatusCache> {
        self.session()
            .user_data
            .get_or_insert_with(&OWN_CRATE_CODE_STATUS_CACHE_KEY, || {
                CodeStatusCache::new(None)
            })
    }
}
