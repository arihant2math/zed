//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/Utils.kt

use crate::mir::schemas::impls::MirBasicBlockImpl;
use std::collections::VecDeque;

use crate::mir::WithIndex;
use crate::mir::schemas::MirBody;

const WORD_BITS: usize = u64::BITS as usize;

/// A growable set of non-negative integers, matching the semantics of `java.util.BitSet`.
#[derive(Debug, Clone, Default)]
pub struct BitSet {
    words: Vec<u64>,
}

impl BitSet {
    pub fn new(size: usize) -> Self {
        Self {
            words: vec![0; size.div_ceil(WORD_BITS)],
        }
    }

    pub fn get(&self, index: usize) -> bool {
        self.words
            .get(index / WORD_BITS)
            .is_some_and(|word| word & (1 << (index % WORD_BITS)) != 0)
    }

    pub fn set(&mut self, index: usize) {
        self.ensure_words(index / WORD_BITS + 1);
        self.words[index / WORD_BITS] |= 1 << (index % WORD_BITS);
    }

    pub fn set_to(&mut self, index: usize, value: bool) {
        if value {
            self.set(index);
        } else {
            self.clear(index);
        }
    }

    /// Sets the bits from `from` (inclusive) to `to` (exclusive).
    pub fn set_range(&mut self, from: usize, to: usize) {
        for index in from..to {
            self.set(index);
        }
    }

    pub fn clear(&mut self, index: usize) {
        if let Some(word) = self.words.get_mut(index / WORD_BITS) {
            *word &= !(1 << (index % WORD_BITS));
        }
    }

    pub fn clear_all(&mut self) {
        self.words.fill(0);
    }

    /// Sets the bit and returns `true` if it was not set before.
    pub fn add(&mut self, element: usize) -> bool {
        if self.get(element) {
            false
        } else {
            self.set(element);
            true
        }
    }

    pub fn or(&mut self, other: &BitSet) {
        self.ensure_words(other.words.len());
        for (word, other_word) in self.words.iter_mut().zip(&other.words) {
            *word |= other_word;
        }
    }

    pub fn and(&mut self, other: &BitSet) {
        for (i, word) in self.words.iter_mut().enumerate() {
            *word &= other.words.get(i).copied().unwrap_or(0);
        }
    }

    pub fn and_not(&mut self, other: &BitSet) {
        for (word, other_word) in self.words.iter_mut().zip(&other.words) {
            *word &= !other_word;
        }
    }

    pub fn cardinality(&self) -> usize {
        self.words
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&word| word == 0)
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(i, &word)| {
            (0..WORD_BITS)
                .filter(move |bit| word & (1 << bit) != 0)
                .map(move |bit| i * WORD_BITS + bit)
        })
    }

    fn ensure_words(&mut self, len: usize) {
        if self.words.len() < len {
            self.words.resize(len, 0);
        }
    }

    fn significant_words(&self) -> &[u64] {
        let len = self
            .words
            .iter()
            .rposition(|&word| word != 0)
            .map_or(0, |i| i + 1);
        &self.words[..len]
    }
}

impl PartialEq for BitSet {
    fn eq(&self, other: &Self) -> bool {
        self.significant_words() == other.significant_words()
    }
}

impl Eq for BitSet {}

impl std::hash::Hash for BitSet {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.significant_words().hash(state);
    }
}

pub struct WorkQueue<T: WithIndex> {
    deque: VecDeque<T>,
    set: BitSet,
}

impl<T: WithIndex> WorkQueue<T> {
    pub fn new(size: usize) -> Self {
        Self {
            deque: VecDeque::with_capacity(size),
            set: BitSet::new(size),
        }
    }

    pub fn insert(&mut self, element: T) {
        if self.set.add(element.index()) {
            self.deque.push_front(element);
        }
    }

    pub fn pop(&mut self) -> Option<T> {
        let element = self.deque.pop_front()?;
        self.set.clear(element.index());
        Some(element)
    }

    pub fn is_empty(&self) -> bool {
        self.deque.is_empty()
    }
}

pub trait UtilsMirBodyExt {
    fn get_basic_blocks_in_post_order(&self) -> Vec<MirBasicBlockImpl>;
    fn get_basic_blocks_in_pre_order(&self) -> Vec<MirBasicBlockImpl>;
}

impl<T: MirBody<BasicBlock = MirBasicBlockImpl> + ?Sized> UtilsMirBodyExt for T {
    fn get_basic_blocks_in_post_order(&self) -> Vec<MirBasicBlockImpl> {
        get_basic_blocks_in_order(self, |queue| queue.pop_front())
    }

    fn get_basic_blocks_in_pre_order(&self) -> Vec<MirBasicBlockImpl> {
        get_basic_blocks_in_order(self, |queue| queue.pop_back())
    }
}

type Element = (MirBasicBlockImpl, std::vec::IntoIter<MirBasicBlockImpl>);

fn get_basic_blocks_in_order<B: MirBody<BasicBlock = MirBasicBlockImpl> + ?Sized>(
    body: &B,
    remove_next: fn(&mut VecDeque<Element>) -> Option<Element>,
) -> Vec<MirBasicBlockImpl> {
    let basic_blocks = body.basic_blocks();
    let mut visited = BitSet::new(basic_blocks.len());
    let mut queue: VecDeque<Element> = VecDeque::new();
    let mut result = Vec::new();
    let mut push_node = |queue: &mut VecDeque<Element>, node: MirBasicBlockImpl| {
        if visited.add(node.index()) {
            let successors = node.terminator().successors().into_iter();
            queue.push_front((node, successors));
        }
    };

    if let Some(start) = basic_blocks.first() {
        push_node(&mut queue, start.clone());
    }
    while let Some((node, mut iterator)) = remove_next(&mut queue) {
        match iterator.next() {
            Some(target) => {
                queue.push_front((node, iterator));
                push_node(&mut queue, target);
            }
            None => result.push(node),
        }
    }
    result
}
