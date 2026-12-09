//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/PerNsHashMap.kt

use crate::resolve::Namespace;
use crate::resolve2::{ModData, ModPath, PerNs, VisItem, Visibility};

use super::t_hash_map_base::{THashMapBase, THashMapValues};
use std::sync::Weak;

/// A memory-optimized `HashMap<K, PerNs>`.
///
/// In real projects only a few percent of [`PerNs`] values have more than one [`VisItem`], so
/// a [`PerNs`] with exactly one [`VisItem`] is stored inline: its [`VisItem::path`] in the items
/// array and all other fields encoded in a byte of the masks array.
///
/// Deletion is not supported.
pub type PerNsHashMap<K> = THashMapBase<K, PerNsValues>;

/// A [`PerNs`] stored in a slot of a [`PerNsHashMap`].
enum PerNsItem {
    /// The path of the single [`VisItem`]; its other fields are encoded in the mask of the slot.
    Single(ModPath),
    /// A [`PerNs`] with more than one [`VisItem`], or one whose visibility can't be encoded.
    PerNs(PerNs),
}

/// The value storage of a [`PerNsHashMap`].
pub struct PerNsValues {
    containing_mod: Weak<ModData>,
    root_mod: Weak<ModData>,
    items: Box<[Option<PerNsItem>]>,
    /// The encoded data of the single [`VisItem`] of each [`PerNsItem::Single`] slot:
    /// - the first three bits encode the namespace and [`VisItem::is_mod_or_enum`] /
    ///   [`VisItem::is_trait`],
    /// - the next three bits encode [`VisItem::visibility`],
    /// - the next bit encodes [`VisItem::is_from_named_import`],
    /// - the last bit is unused.
    masks: Box<[u8]>,
}

impl THashMapValues for PerNsValues {
    type Value = PerNs;
    type ValueRef<'a> = PerNs;

    fn get_value_at_index(&self, index: usize) -> Option<PerNs> {
        todo!()
    }

    fn set_value_at_index(&mut self, index: usize, value: PerNs) -> Option<PerNs> {
        todo!()
    }

    fn create_new_arrays(&mut self, capacity: usize) {
        self.items = std::iter::repeat_with(|| None).take(capacity).collect();
        self.masks = vec![0; capacity].into_boxed_slice();
    }

    fn rehash(&mut self, new_capacity: usize, moves: &[(usize, usize)]) {
        todo!()
    }
}

impl PerNsValues {
    /// Encodes all fields of `vis_item` except its path, or returns `None` if its visibility is
    /// restricted to a module other than the containing module, its parent and the crate root.
    fn encode_mask(&self, vis_item: &VisItem, namespace: Namespace) -> Option<u8> {
        todo!()
    }

    fn decode_visibility(&self, mask: u8) -> Visibility {
        todo!()
    }
}

fn decode_is_from_named_import(mask: u8) -> bool {
    mask & 0b1_000_000 != 0
}

fn decode_is_mod_or_enum(mask: u8) -> bool {
    mask & 0b111 == 0
}

fn decode_is_trait(mask: u8) -> bool {
    mask & 0b111 == 1
}

fn decode_namespace(mask: u8) -> Namespace {
    match mask & 0b111 {
        0..=2 => Namespace::Types,
        3 => Namespace::Values,
        4 => Namespace::Macros,
        _ => {
            tracing::error!("Inconsistent namespace in PerNsHashMap mask {mask:#b}");
            Namespace::Types
        }
    }
}

impl<K> THashMapBase<K, PerNsValues> {
    pub fn new(containing_mod: Weak<ModData>, root_mod: Weak<ModData>) -> Self {
        THashMapBase::with_values(PerNsValues {
            containing_mod,
            root_mod,
            items: Box::default(),
            masks: Box::default(),
        })
    }
}

pub trait PerNsHashMapExt {
    /// The only [`VisItem`] of this [`PerNs`] with its namespace, or `None` if there are no or
    /// several items.
    fn as_single_vis_item(&self) -> Option<(&VisItem, Namespace)>;
}

impl PerNsHashMapExt for PerNs {
    fn as_single_vis_item(&self) -> Option<(&VisItem, Namespace)> {
        todo!()
    }
}
