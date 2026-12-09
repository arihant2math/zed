pub mod rs_cfg_not_test_index;
pub use self::rs_cfg_not_test_index::*;
pub mod rs_feature_index;
pub use self::rs_feature_index::*;
pub mod rs_goto_class_index;
pub use self::rs_goto_class_index::*;
pub mod rs_modules_index;
pub use self::rs_modules_index::*;
pub mod rs_named_element_index;
pub use self::rs_named_element_index::*;

use rover_db::RoverDb;
use rover_db::index::{GlobalSearchScope, IndexKeyCodec, StubIndex};
use rover_syntax::ast_traits::AstNode;

use crate::psi::element::PsiNode;

/// The elements indexed under `key` in `index` whose files are in `scope`, `getElements`.
pub(crate) fn get_elements<K: IndexKeyCodec, N: AstNode>(
    db: &RoverDb,
    index: &StubIndex<K, N>,
    key: &K,
    scope: &GlobalSearchScope,
) -> Vec<PsiNode<N>> {
    db.stub_index_get(index, key, scope)
        .into_iter()
        .filter_map(|(file_id, stub_id)| {
            let tree = db.file_stub(file_id)?;
            PsiNode::from_stub_tree(file_id, &tree, stub_id)
        })
        .collect()
}
