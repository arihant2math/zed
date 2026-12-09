//! A minimal line diff, for telling apart the separate edits an action made to a text.

use std::ops::Range;

use rover_base::text::{TextRange, TextSize};
use rover_db::edit::text_diff;
use rover_syntax::text_edit::Indel;

/// The edits turning `old` into `new`: changed lines found by Myers' algorithm, each hunk
/// narrowed down to the characters that differ.
pub fn diff(old: &str, new: &str) -> Vec<Indel> {
    hunks(old, new)
        .into_iter()
        .flat_map(|hunk| refine(old, new, &hunk))
        .collect()
}

/// A run of changed lines: the byte range of `old` and the byte range of `new` replacing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextHunk {
    pub old: TextRange,
    pub new: Range<usize>,
}

/// The runs of changed lines between `old` and `new`, in order.
pub fn hunks(old: &str, new: &str) -> Vec<TextHunk> {
    let old_lines: Vec<&str> = old.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = new.split_inclusive('\n').collect();
    let old_starts = line_starts(&old_lines);
    let new_starts = line_starts(&new_lines);
    line_hunks(&old_lines, &new_lines)
        .into_iter()
        .map(|hunk| TextHunk {
            old: TextRange::new(
                TextSize::new(old_starts[hunk.old.start] as u32),
                TextSize::new(old_starts[hunk.old.end] as u32),
            ),
            new: new_starts[hunk.new.start]..new_starts[hunk.new.end],
        })
        .collect()
}

/// The edits of a hunk, narrowed down to the characters that differ.
pub fn refine(old: &str, new: &str, hunk: &TextHunk) -> Vec<Indel> {
    let shift = hunk.old.start();
    text_diff(&old[hunk.old], &new[hunk.new.clone()])
        .into_indels()
        .into_iter()
        .map(|indel| Indel {
            insert: indel.insert,
            delete: TextRange::new(indel.delete.start() + shift, indel.delete.end() + shift),
        })
        .collect()
}

fn line_starts(lines: &[&str]) -> Vec<usize> {
    let mut starts = Vec::with_capacity(lines.len() + 1);
    let mut offset = 0;
    starts.push(0);
    for line in lines {
        offset += line.len();
        starts.push(offset);
    }
    starts
}

struct Hunk {
    old: Range<usize>,
    new: Range<usize>,
}

/// The ranges of differing lines, in order.
fn line_hunks(old: &[&str], new: &[&str]) -> Vec<Hunk> {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &old[prefix..old.len() - suffix];
    let b = &new[prefix..new.len() - suffix];
    let mut hunks = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (x, y) in common_lines(a, b).into_iter().chain([(a.len(), b.len())]) {
        if x > i || y > j {
            hunks.push(Hunk {
                old: prefix + i..prefix + x,
                new: prefix + j..prefix + y,
            });
        }
        i = x + 1;
        j = y + 1;
    }
    hunks
}

/// The pairs of indices of a longest common subsequence of lines, by Myers' algorithm.
fn common_lines(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = n + m;
    let offset = max + 1;
    let at = |k: isize| (k + offset) as usize;
    let mut v = vec![0isize; 2 * max as usize + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    'search: for d in 0..=max {
        trace.push(v.clone());
        for k in (-d..=d).step_by(2) {
            let mut x = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) {
                v[at(k + 1)]
            } else {
                v[at(k - 1)] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[at(k)] = x;
            if x >= n && y >= m {
                break 'search;
            }
        }
    }
    let mut pairs = Vec::new();
    let (mut x, mut y) = (n, m);
    for (d, v) in trace.iter().enumerate().rev() {
        let d = d as isize;
        let k = x - y;
        let previous_k = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) {
            k + 1
        } else {
            k - 1
        };
        let previous_x = v[at(previous_k)];
        let previous_y = previous_x - previous_k;
        while x > previous_x && y > previous_y {
            x -= 1;
            y -= 1;
            pairs.push((x as usize, y as usize));
        }
        x = previous_x;
        y = previous_y;
    }
    pairs.reverse();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(old: &str, indels: &[Indel]) -> String {
        let mut text = old.to_owned();
        for indel in indels.iter().rev() {
            indel.apply(&mut text);
        }
        text
    }

    #[test]
    fn separate_hunks_stay_separate() {
        let old = "use a::B;\n\nfn f() {\n    x.ar\n}\n";
        let new = "use a::B;\nuse a::Trait;\n\nfn f() {\n    x.area()\n}\n";
        let indels = diff(old, new);
        assert_eq!(apply(old, &indels), new);
        let inserted: Vec<&str> = indels.iter().map(|it| it.insert.as_str()).collect();
        assert_eq!(inserted, ["use a::Trait;\n", "ea()"]);
    }

    #[test]
    fn diffs_arbitrary_texts() {
        for (old, new) in [
            ("", "a\nb\n"),
            ("a\nb\n", ""),
            ("a\nb\nc\nd\n", "a\nx\nc\ny\nd\n"),
            ("same\n", "same\n"),
            ("no newline", "no newline at the end"),
            ("1\n2\n3\n4\n5\n", "0\n2\n3\n5\n6\n"),
        ] {
            assert_eq!(apply(old, &diff(old, new)), new, "{old:?} -> {new:?}");
        }
    }
}
