//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/PerNsHashMap.kt

use crate::crate_::CratePersistentId;
use crate::resolve::Namespace;
use crate::resolve2::crate_def_map::ModPathSegments;
use crate::resolve2::{ModData, ModPath, PerNs, VisItem, Visibility};

use super::t_hash_map_base::{THashMapBase, THashMapValues};
use std::sync::{Arc, Weak};

/// A memory-optimized `HashMap<K, PerNs>`.
///
/// In real projects only a few percent of [`PerNs`] values have more than one [`VisItem`], so
/// a [`PerNs`] with exactly one [`VisItem`] is stored inline: the segments of its
/// [`VisItem::path`] in the items array, the crate of the path in the crates array and all other
/// fields encoded in a byte of the masks array. Other [`PerNs`] values are boxed, so that a slot
/// of the items array takes two words.
///
/// Deletion is not supported.
pub type PerNsHashMap<K> = THashMapBase<K, PerNsValues>;

/// A [`PerNs`] stored in a slot of a [`PerNsHashMap`].
#[derive(Clone)]
enum PerNsItem {
    /// The path segments of the single [`VisItem`]; the crate of the path is in the crates
    /// array, its other fields are encoded in the mask of the slot.
    Single(ModPathSegments),
    /// A [`PerNs`] with more than one [`VisItem`], or one whose visibility can't be encoded.
    PerNs(Box<PerNs>),
}

/// The value storage of a [`PerNsHashMap`].
#[derive(Clone)]
pub struct PerNsValues {
    containing_mod: Weak<ModData>,
    root_mod: Weak<ModData>,
    items: Box<[Option<PerNsItem>]>,
    /// The crate of the path of the single [`VisItem`] of each [`PerNsItem::Single`] slot.
    crates: Box<[CratePersistentId]>,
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
        let segments = match self.items[index].as_ref()? {
            PerNsItem::PerNs(per_ns) => return Some(PerNs::clone(per_ns)),
            PerNsItem::Single(segments) => segments,
        };
        let mask = self.masks[index];
        let vis_item = VisItem {
            path: ModPath {
                crate_: self.crates[index],
                segments: segments.clone(),
            },
            visibility: self.decode_visibility(mask),
            is_mod_or_enum: decode_is_mod_or_enum(mask),
            is_trait: decode_is_trait(mask),
            is_from_named_import: decode_is_from_named_import(mask),
        };
        let vis_items = vec![vis_item];
        Some(match decode_namespace(mask) {
            Namespace::Values => PerNs::new(Vec::new(), vis_items, Vec::new()),
            Namespace::Macros => PerNs::new(Vec::new(), Vec::new(), vis_items),
            _ => PerNs::new(vis_items, Vec::new(), Vec::new()),
        })
    }

    fn set_value_at_index(&mut self, index: usize, value: PerNs) -> Option<PerNs> {
        let old = self.get_value_at_index(index);
        let encoded = value
            .as_single_vis_item()
            .and_then(|(vis_item, namespace)| {
                let mask = self.encode_mask(vis_item, namespace)?;
                Some((vis_item.path.clone(), mask))
            });
        match encoded {
            Some((path, mask)) => {
                self.items[index] = Some(PerNsItem::Single(path.segments));
                self.crates[index] = path.crate_;
                self.masks[index] = mask;
            }
            None => self.items[index] = Some(PerNsItem::PerNs(Box::new(value))),
        }
        old
    }

    fn create_new_arrays(&mut self, capacity: usize) {
        self.items = std::iter::repeat_with(|| None).take(capacity).collect();
        self.crates = vec![CratePersistentId(0); capacity].into_boxed_slice();
        self.masks = vec![0; capacity].into_boxed_slice();
    }

    fn rehash(&mut self, new_capacity: usize, moves: &[(usize, usize)]) {
        let mut old_items = std::mem::take(&mut self.items);
        let old_crates = std::mem::take(&mut self.crates);
        let old_masks = std::mem::take(&mut self.masks);
        self.create_new_arrays(new_capacity);
        for &(new_index, old_index) in moves {
            self.items[new_index] = old_items[old_index].take();
            self.crates[new_index] = old_crates[old_index];
            self.masks[new_index] = old_masks[old_index];
        }
    }
}

impl PerNsValues {
    /// Encodes all fields of `vis_item` except its path, or returns `None` if its visibility is
    /// restricted to a module other than the containing module, its parent and the crate root.
    fn encode_mask(&self, vis_item: &VisItem, namespace: Namespace) -> Option<u8> {
        let namespace_mask = if vis_item.is_mod_or_enum {
            0
        } else if vis_item.is_trait {
            1
        } else {
            match namespace {
                Namespace::Types => 2,
                Namespace::Values => 3,
                Namespace::Macros => 4,
                Namespace::Lifetimes => return None,
            }
        };

        let visibility_mask = match &vis_item.visibility {
            Visibility::CfgDisabled => 0,
            Visibility::Invisible => 1,
            Visibility::Public => 2,
            Visibility::Restricted(scope) => {
                if Weak::ptr_eq(scope, &self.containing_mod) {
                    // private
                    3
                } else {
                    let scope = scope.upgrade()?;
                    if scope.is_crate_root() {
                        // pub(crate)
                        4
                    } else {
                        // pub(super)
                        let parent = self.containing_mod.upgrade()?.parent()?;
                        if !Arc::ptr_eq(&scope, &parent) {
                            return None;
                        }
                        5
                    }
                }
            }
        };

        let is_from_named_import_mask = u8::from(vis_item.is_from_named_import);
        Some(namespace_mask | (visibility_mask << 3) | (is_from_named_import_mask << 6))
    }

    fn decode_visibility(&self, mask: u8) -> Visibility {
        match (mask >> 3) & 0b111 {
            0 => Visibility::CfgDisabled,
            1 => Visibility::Invisible,
            2 => Visibility::Public,
            3 => Visibility::Restricted(self.containing_mod.clone()),
            4 => Visibility::Restricted(self.root_mod.clone()),
            5 => match self.containing_mod.upgrade().and_then(|it| it.parent()) {
                Some(parent) => parent.visibility_in_self(),
                None => {
                    tracing::error!("Inconsistent mask in PerNsHashMap {mask:#b}");
                    Visibility::Invisible
                }
            },
            _ => {
                tracing::error!("Inconsistent visibility in PerNsHashMap mask {mask:#b}");
                Visibility::Invisible
            }
        }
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
            crates: Box::default(),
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
        if self.types.len() + self.values.len() + self.macros.len() != 1 {
            return None;
        }
        if let [item] = self.types.as_slice() {
            return Some((item, Namespace::Types));
        }
        if let [item] = self.values.as_slice() {
            return Some((item, Namespace::Values));
        }
        if let [item] = self.macros.as_slice() {
            return Some((item, Namespace::Macros));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_two_words() {
        assert_eq!(size_of::<ModPath>(), 16);
        assert_eq!(size_of::<Option<PerNsItem>>(), 16);
    }
}
