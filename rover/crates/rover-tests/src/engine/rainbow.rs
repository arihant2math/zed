//! Rainbow highlighting: the infos of `RsRainbowVisitor` colored the way `RainbowVisitor.getInfo`
//! picks colors with `UsedColors`.

use rover_base::ids::FileId;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_ide::highlight::RsRainbowVisitor;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::SyntaxElement;
use rover_test_harness::hooks::{HookError, HookResult, RainbowHighlight};
use rustc_hash::FxHashMap;

/// The rainbow highlights of `file`, `GeneralHighlightingPass` running `RsRainbowVisitor` on
/// every element of the file.
pub fn rainbow_highlighting(
    db: &RoverDb,
    file: FileId,
    colors_count: usize,
) -> HookResult<Vec<RainbowHighlight>> {
    let root = db
        .rust_syntax(file)
        .ok_or_else(|| HookError::Failed(format!("{file:?} has no syntax tree")))?;
    let mut visitor = RsRainbowVisitor::new();
    let suitable = RsFileBase::from_root(&root).is_some_and(|it| visitor.suitable_for_file(&it));
    if !suitable {
        return Ok(Vec::new());
    }
    for node in root.descendants() {
        visitor.visit(db, &SyntaxElement::from(node));
    }
    let mut used_colors: FxHashMap<NodeKey, UsedColors> = FxHashMap::default();
    Ok(visitor
        .take_infos()
        .into_iter()
        .map(|info| RainbowHighlight {
            range: info.range,
            color_index: used_colors
                .entry(info.context)
                .or_default()
                .get_or_add_color_index(&info.color_tag, colors_count),
        })
        .collect())
}

/// The colors given to the names of one context, `UsedColors`: a name keeps its color, and new
/// names get their hashed color unless another one is less used.
#[derive(Debug, Default)]
struct UsedColors {
    colors: Vec<(String, usize)>,
}

impl UsedColors {
    fn get_or_add_color_index(&mut self, name: &str, colors_count: usize) -> usize {
        let hashed_index = hash_color(name, colors_count);
        let color_index = match self.colors.as_slice() {
            [] => hashed_index,
            [(used_name, index)] => {
                if used_name == name {
                    return *index;
                }
                if hashed_index == *index {
                    (hashed_index + 1) % colors_count
                } else {
                    hashed_index
                }
            }
            colors => {
                let mut index_to_usage = vec![0usize; colors_count];
                for (used_name, index) in colors {
                    index_to_usage[*index] += 1;
                    if used_name == name {
                        return *index;
                    }
                }
                let min_index1 = index_of_min(&index_to_usage, hashed_index, colors_count);
                let min_index2 = index_of_min(&index_to_usage, 0, hashed_index);
                if index_to_usage[min_index1] <= index_to_usage[min_index2] {
                    min_index1
                } else {
                    min_index2
                }
            }
        };
        self.colors.push((name.to_owned(), color_index));
        color_index
    }
}

fn hash_color(name: &str, colors_count: usize) -> usize {
    let count = i32::try_from(colors_count).expect("invariant: few rainbow colors");
    (murmur(name, 0x55AA) % count).unsigned_abs() as usize
}

fn index_of_min(values: &[usize], start: usize, end: usize) -> usize {
    let mut min = usize::MAX;
    let mut min_index = start;
    for (index, &value) in values.iter().enumerate().take(end).skip(start) {
        if value < min {
            min = value;
            min_index = index;
        }
    }
    min_index
}

/// `StringHash.murmur`: MurmurHash2 of the UTF-16 code units of `data`.
fn murmur(data: &str, seed: i32) -> i32 {
    const M: i32 = 0x5bd1_e995;
    const R: u32 = 24;
    let units: Vec<u16> = data.encode_utf16().collect();
    let length = units.len();
    let mut h = seed ^ length as i32;
    let mut chunks = units.chunks_exact(4);
    for chunk in &mut chunks {
        let mut k = i32::from(chunk[3]);
        k = (k << 8) | i32::from(chunk[2] & 0xff);
        k = (k << 8) | i32::from(chunk[1] & 0xff);
        k = (k << 8) | i32::from(chunk[0] & 0xff);
        k = k.wrapping_mul(M);
        k ^= ((k as u32) >> R) as i32;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M);
        h ^= k;
    }
    let rest = chunks.remainder();
    if !rest.is_empty() {
        if rest.len() >= 3 {
            h ^= i32::from(rest[2]) << 16;
        }
        if rest.len() >= 2 {
            h ^= i32::from(rest[1]) << 8;
        }
        h ^= i32::from(rest[0]);
        h = h.wrapping_mul(M);
    }
    h ^= ((h as u32) >> 13) as i32;
    h = h.wrapping_mul(M);
    h ^= ((h as u32) >> 15) as i32;
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashed_colors() {
        let indices: Vec<usize> = ["test#0", "test#1", "x#0", "y#0"]
            .iter()
            .map(|it| hash_color(it, 4))
            .collect();
        assert_eq!(indices, [1, 1, 3, 3]);
    }

    #[test]
    fn colors_of_names() {
        let mut colors = UsedColors::default();
        let indices: Vec<usize> = ["test#0", "x#0", "y#0", "test#1", "x#0", "test#0"]
            .iter()
            .map(|it| colors.get_or_add_color_index(it, 4))
            .collect();
        assert_eq!(indices, [1, 3, 0, 2, 3, 1]);
    }
}
