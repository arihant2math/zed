//! Completion prefix matching: IntelliJ's camel-hump `MinusculeMatcherImpl` with its matching
//! degree, and the `CamelHumpMatcher` completion builds on it.

/// How letter case is matched, IntelliJ's `MatchingMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatchingMode {
    IgnoreCase,
    /// The first letter of the pattern must match case-sensitively.
    FirstLetter,
    MatchCase,
}

/// A matched range of a name, in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MatchedFragment {
    pub start: usize,
    pub end: usize,
}

/// Camel-hump matching is superlinear, so longer patterns fall back to substring matching.
const MAX_CAMEL_HUMP_MATCHING_LENGTH: usize = 100;

fn upper(c: char) -> char {
    let mut it = c.to_uppercase();
    match (it.next(), it.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

fn lower(c: char) -> char {
    let mut it = c.to_lowercase();
    match (it.next(), it.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

fn is_wildcard(c: char) -> bool {
    c == ' ' || c == '*'
}

fn is_word_separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '_' | '-' | ':' | '+' | '.')
}

fn is_ideographic(c: char) -> bool {
    matches!(c as u32, 0x3006 | 0x3007 | 0x3021..=0x3029 | 0x3038..=0x303A | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FFFF | 0x30000..=0x3FFFF)
}

/// Whether a word starts at `i`, IntelliJ's `NameUtilCore.isWordStart`.
pub fn is_word_start(text: &[char], i: usize) -> bool {
    let cur = text[i];
    let prev = i.checked_sub(1).map(|p| text[p]);
    if cur.is_uppercase() {
        if prev.is_some_and(char::is_uppercase) {
            return text.get(i + 1).is_some_and(|next| next.is_lowercase());
        }
        return true;
    }
    if cur.is_numeric() {
        return true;
    }
    if !cur.is_alphabetic() {
        return false;
    }
    if is_ideographic(cur) {
        return true;
    }
    prev.is_none_or(|prev| !prev.is_alphanumeric())
}

/// The start of the word after the one at `start`, IntelliJ's `NameUtilCore.nextWord`.
pub fn next_word(text: &[char], start: usize) -> usize {
    if !text[start].is_alphanumeric() {
        return start + 1;
    }
    let mut i = start;
    while i < text.len() && text[i].is_numeric() {
        i += 1;
    }
    if i > start {
        return i;
    }
    while i < text.len() && text[i].is_uppercase() {
        i += 1;
    }
    if i > start + 1 {
        if i == text.len() || !text[i].is_alphabetic() {
            return i;
        }
        return i - 1;
    }
    if i == start {
        i += 1;
    }
    while i < text.len() && text[i].is_alphabetic() && !is_word_start(text, i) {
        i += 1;
    }
    i
}

fn index_of_any(name: &[char], chars: &[char], start: usize, end: usize) -> bool {
    name[start.min(end)..end].iter().any(|c| chars.contains(c))
}

/// Tells whether a name matches a pattern with lowercase camel-hump matching, IntelliJ's
/// `MinusculeMatcherImpl`. `*` and spaces in the pattern match any text.
#[derive(Debug, Clone)]
pub struct MinusculeMatcher {
    pattern: Vec<char>,
    is_lower_case: Vec<bool>,
    is_upper_case: Vec<bool>,
    is_word_separator: Vec<bool>,
    to_upper_case: Vec<char>,
    to_lower_case: Vec<char>,
    hard_separators: Vec<char>,
    matching_mode: MatchingMode,
    mixed_case: bool,
    has_separators: bool,
    has_dots: bool,
    meaningful_characters: Vec<char>,
}

type Fragments = Vec<MatchedFragment>;

impl MinusculeMatcher {
    /// Humps do not work across `hard_separators` unless the pattern has an uppercase letter
    /// or the separator itself.
    pub fn new(
        pattern: &str,
        matching_mode: MatchingMode,
        hard_separators: &str,
    ) -> MinusculeMatcher {
        let pattern: Vec<char> = pattern
            .strip_suffix("* ")
            .unwrap_or(pattern)
            .chars()
            .collect();
        let mut meaningful = Vec::new();
        let mut seen_non_wildcard = false;
        let mut seen_lower_case = false;
        let mut seen_upper_case_not_immediately_after_wildcard = false;
        let mut has_dots = false;
        let mut has_separators = false;
        for &c in &pattern {
            if c.is_lowercase() {
                seen_lower_case = true;
            }
            if c == '.' {
                has_dots = true;
            }
            if seen_non_wildcard && c.is_uppercase() {
                seen_upper_case_not_immediately_after_wildcard = true;
            }
            if !is_wildcard(c) {
                seen_non_wildcard = true;
                meaningful.push(lower(c));
                meaningful.push(upper(c));
            }
            if seen_non_wildcard && is_word_separator(c) {
                has_separators = true;
            }
        }
        MinusculeMatcher {
            is_lower_case: pattern.iter().map(|c| c.is_lowercase()).collect(),
            is_upper_case: pattern.iter().map(|c| c.is_uppercase()).collect(),
            is_word_separator: pattern.iter().map(|&c| is_word_separator(c)).collect(),
            to_upper_case: pattern.iter().map(|&c| upper(c)).collect(),
            to_lower_case: pattern.iter().map(|&c| lower(c)).collect(),
            pattern,
            hard_separators: hard_separators.chars().collect(),
            matching_mode,
            mixed_case: seen_lower_case && seen_upper_case_not_immediately_after_wildcard,
            has_separators,
            has_dots,
            meaningful_characters: meaningful,
        }
    }

    pub fn pattern(&self) -> String {
        self.pattern.iter().collect()
    }

    pub fn matches(&self, name: &str) -> bool {
        self.match_fragments(name).is_some()
    }

    /// The matched fragments of `name` in order, `None` if it does not match.
    pub fn match_fragments(&self, name: &str) -> Option<Fragments> {
        let name: Vec<char> = name.chars().collect();
        self.match_chars(&name)
    }

    pub fn is_start_match(&self, name: &str) -> bool {
        self.match_fragments(name)
            .is_some_and(|fragments| fragments.first().is_none_or(|first| first.start == 0))
    }

    fn match_chars(&self, name: &[char]) -> Option<Fragments> {
        if name.len() < self.meaningful_characters.len() / 2 {
            return None;
        }
        if self.pattern.len() > MAX_CAMEL_HUMP_MATCHING_LENGTH {
            return self.match_by_substring(name);
        }
        if !name_contains_all_meaningful_chars_in_order(name, &self.meaningful_characters) {
            return None;
        }
        let mut fragments = self.match_wildcards(name, 0, 0)?;
        fragments.reverse();
        Some(fragments)
    }

    /// How well `name` matches, higher is better, IntelliJ's `matchingDegree`.
    pub fn matching_degree(&self, name: &str, value_start_case_match: bool) -> i32 {
        let chars: Vec<char> = name.chars().collect();
        let fragments = self.match_chars(&chars);
        self.matching_degree_with_fragments(&chars, value_start_case_match, fragments.as_deref())
    }

    fn matching_degree_with_fragments(
        &self,
        name: &[char],
        value_start_case_match: bool,
        fragments: Option<&[MatchedFragment]>,
    ) -> i32 {
        let Some(fragments) = fragments else {
            return i32::MIN;
        };
        let Some(first) = fragments.first() else {
            return 0;
        };
        let start_match = first.start == 0;
        let valued_start_match = start_match && value_start_case_match;
        let mut matching_case = 0;
        let mut p: isize = -1;
        let mut skipped_humps = 0;
        let mut next_hump_start = 0;
        let mut hump_start_matched_upper_case = false;
        for (fragment_index, range) in fragments.iter().enumerate() {
            for i in range.start..range.end {
                let after_gap = i == range.start && fragment_index != 0;
                let mut is_hump_start = false;
                while next_hump_start <= i {
                    if next_hump_start == i {
                        is_hump_start = true;
                    } else if after_gap {
                        skipped_humps += 1;
                    }
                    next_hump_start =
                        if next_hump_start < name.len() && name[next_hump_start].is_numeric() {
                            next_hump_start + 1
                        } else {
                            next_word(name, next_hump_start)
                        };
                }
                let c = name[i];
                let from = (p + 1) as usize;
                let Some(found) = self.pattern[from.min(self.pattern.len())..]
                    .iter()
                    .position(|&pc| pc == c || lower(pc) == lower(c) || upper(pc) == upper(c))
                else {
                    p = -1;
                    break;
                };
                p = (from + found) as isize;
                let p = p as usize;
                if is_hump_start {
                    hump_start_matched_upper_case = c == self.pattern[p] && self.is_upper_case[p];
                }
                matching_case += self.evaluate_case_matching(
                    valued_start_match,
                    p,
                    hump_start_matched_upper_case,
                    i,
                    after_gap,
                    is_hump_start,
                    c,
                );
            }
        }
        let start_index = first.start;
        let after_separator = index_of_any(name, &self.hard_separators, 0, start_index);
        let word_start = start_index == 0
            || is_word_start(name, start_index) && !is_word_start(name, start_index - 1);
        let final_match = fragments.last().is_some_and(|last| last.end == name.len());
        (if word_start { 1000 } else { 0 }) + matching_case
            - fragments.len() as i32
            - skipped_humps * 10
            + (if after_separator { 0 } else { 2 })
            + i32::from(start_match)
            + i32::from(final_match)
    }

    #[allow(clippy::too_many_arguments)]
    fn evaluate_case_matching(
        &self,
        valued_start_match: bool,
        pattern_index: usize,
        hump_start_matched_upper_case: bool,
        name_index: usize,
        after_gap: bool,
        is_hump_start: bool,
        name_char: char,
    ) -> i32 {
        if after_gap && is_hump_start && self.is_lower_case[pattern_index] {
            -10
        } else if name_char == self.pattern[pattern_index] {
            if self.is_upper_case[pattern_index] {
                50
            } else if name_index == 0 && valued_start_match {
                150
            } else if is_hump_start {
                1
            } else {
                0
            }
        } else if is_hump_start
            || self.is_lower_case[pattern_index] && hump_start_matched_upper_case
        {
            -1
        } else {
            0
        }
    }

    fn match_by_substring(&self, name: &[char]) -> Option<Fragments> {
        let meaningful_count = self.meaningful_characters.len() / 2;
        if name.len() < meaningful_count {
            return None;
        }
        if self.is_pattern_char(0, '*') {
            for i in 0..=name.len() - meaningful_count {
                let length = self.meaningful_chars_match_at(name, i);
                if length != 0 {
                    return Some(vec![MatchedFragment {
                        start: i,
                        end: i + length,
                    }]);
                }
            }
            return None;
        }
        let length = self.meaningful_chars_match_at(name, 0);
        (length != 0).then(|| {
            vec![MatchedFragment {
                start: 0,
                end: length,
            }]
        })
    }

    fn meaningful_chars_match_at(&self, name: &[char], name_index: usize) -> usize {
        let meaningful = &self.meaningful_characters;
        let mut meaningful_index = 0;
        let mut name_pos = name_index;
        while name_pos < name.len() && meaningful_index + 1 < meaningful.len() {
            let c = name[name_pos];
            if c == meaningful[meaningful_index] || c == meaningful[meaningful_index + 1] {
                meaningful_index += 2;
                name_pos += 1;
            } else if is_wildcard(c) {
                name_pos += 1;
            } else {
                return 0;
            }
        }
        name_pos - name_index
    }

    fn pattern_at(&self, index: isize) -> Option<char> {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.pattern.get(i).copied())
    }

    fn is_wildcard_at(&self, index: isize) -> bool {
        self.pattern_at(index).is_some_and(is_wildcard)
    }

    fn is_pattern_char(&self, index: isize, c: char) -> bool {
        self.pattern_at(index) == Some(c)
    }

    fn is_trailing_space_pattern(&self) -> bool {
        self.pattern.last() == Some(&' ')
    }

    fn is_upper_case_or_digit(&self, index: usize) -> bool {
        self.is_upper_case[index] || self.pattern[index].is_numeric()
    }

    /// After a wildcard, searches the name for the next non-wildcard pattern character.
    fn match_wildcards(
        &self,
        name: &[char],
        pattern_index: usize,
        name_index: isize,
    ) -> Option<Fragments> {
        let Ok(name_index) = usize::try_from(name_index) else {
            return None;
        };
        let mut pattern_index = pattern_index;
        if !self.is_wildcard_at(pattern_index as isize) {
            return if pattern_index == self.pattern.len() {
                Some(Vec::new())
            } else {
                self.match_fragment(name, pattern_index, name_index)
            };
        }
        loop {
            pattern_index += 1;
            if !self.is_wildcard_at(pattern_index as isize) {
                break;
            }
        }
        if pattern_index == self.pattern.len() {
            let ends_with_word_part =
                pattern_index < 2 || !self.is_upper_case_or_digit(pattern_index - 2);
            if self.is_trailing_space_pattern() && name_index != name.len() && ends_with_word_part {
                let space = name[name_index..].iter().position(|&c| c == ' ')? + name_index;
                return Some(vec![MatchedFragment {
                    start: space,
                    end: space + 1,
                }]);
            }
            return Some(Vec::new());
        }
        let next = self.find_next_pattern_char_occurrence(name, name_index, pattern_index);
        self.match_skipping_words(name, pattern_index, next, true)
    }

    /// Tries the places of `name` that could match the pattern at `pattern_index`.
    fn match_skipping_words(
        &self,
        name: &[char],
        pattern_index: usize,
        name_index: isize,
        allow_special_chars: bool,
    ) -> Option<Fragments> {
        let mut name_index = name_index;
        let mut max_found_length = 0;
        while name_index >= 0 {
            let ni = name_index as usize;
            let fragment_length = if self.seems_like_fragment_start(name, pattern_index, ni) {
                self.max_matching_fragment(name, pattern_index, ni)
            } else {
                0
            };
            if fragment_length > max_found_length
                || ni + fragment_length == name.len() && self.is_trailing_space_pattern()
            {
                if !self.is_middle_match(name, pattern_index, ni) {
                    max_found_length = fragment_length;
                }
                if let Some(ranges) =
                    self.match_inside_fragment(name, pattern_index, ni, fragment_length)
                {
                    return Some(ranges);
                }
            }
            let next = self.find_next_pattern_char_occurrence(name, ni + 1, pattern_index);
            name_index = if allow_special_chars {
                next
            } else {
                self.check_for_special_chars(name, ni + 1, next, pattern_index)
            };
        }
        None
    }

    fn find_next_pattern_char_occurrence(
        &self,
        name: &[char],
        start_at: usize,
        pattern_index: usize,
    ) -> isize {
        if !self.is_pattern_char(pattern_index as isize - 1, '*')
            && !self.is_word_separator[pattern_index]
        {
            self.index_of_word_start(name, pattern_index, start_at)
        } else {
            self.index_of_ignore_case(name, start_at, pattern_index)
        }
    }

    fn check_for_special_chars(
        &self,
        name: &[char],
        start: usize,
        end: isize,
        pattern_index: usize,
    ) -> isize {
        let Ok(end_index) = usize::try_from(end) else {
            return -1;
        };
        if !self.has_separators
            && !self.mixed_case
            && index_of_any(name, &self.hard_separators, start, end_index)
        {
            return -1;
        }
        if self.has_dots
            && !self.is_pattern_char(pattern_index as isize - 1, '.')
            && index_of_any(name, &['.'], start, end_index)
        {
            return -1;
        }
        end
    }

    fn seems_like_fragment_start(
        &self,
        name: &[char],
        pattern_index: usize,
        next_occurrence: usize,
    ) -> bool {
        !self.is_upper_case[pattern_index]
            || name[next_occurrence].is_uppercase()
            || is_word_start(name, next_occurrence)
            || !self.mixed_case && self.matching_mode != MatchingMode::MatchCase
    }

    fn char_equals(
        &self,
        pattern_char: char,
        pattern_index: usize,
        c: char,
        ignore_case: bool,
    ) -> bool {
        pattern_char == c
            || ignore_case
                && (self.to_lower_case[pattern_index] == c
                    || self.to_upper_case[pattern_index] == c)
    }

    fn match_fragment(
        &self,
        name: &[char],
        pattern_index: usize,
        name_index: usize,
    ) -> Option<Fragments> {
        let fragment_length = self.max_matching_fragment(name, pattern_index, name_index);
        if fragment_length == 0 {
            return None;
        }
        self.match_inside_fragment(name, pattern_index, name_index, fragment_length)
    }

    fn max_matching_fragment(
        &self,
        name: &[char],
        pattern_index: usize,
        name_index: usize,
    ) -> usize {
        if !self.is_first_char_matching(name, name_index, pattern_index) {
            return 0;
        }
        let ignore_case = self.matching_mode != MatchingMode::MatchCase;
        let mut i = 1;
        while name_index + i < name.len() && pattern_index + i < self.pattern.len() {
            let name_char = name[name_index + i];
            if !self.char_equals(
                self.pattern[pattern_index + i],
                pattern_index + i,
                name_char,
                ignore_case,
            ) {
                if self.is_skipping_digit_between_pattern_digits(pattern_index + i, name_char) {
                    return 0;
                }
                break;
            }
            i += 1;
        }
        i
    }

    fn is_skipping_digit_between_pattern_digits(
        &self,
        pattern_index: usize,
        name_char: char,
    ) -> bool {
        self.pattern[pattern_index].is_numeric()
            && self.pattern[pattern_index - 1].is_numeric()
            && name_char.is_numeric()
    }

    /// Matches the rest of the pattern after the longest fragment matching at `name_index`.
    fn match_inside_fragment(
        &self,
        name: &[char],
        pattern_index: usize,
        name_index: usize,
        fragment_length: usize,
    ) -> Option<Fragments> {
        // Exact middle matches must be at least 3 characters long to avoid irrelevant matches.
        let min_fragment = if self.is_middle_match(name, pattern_index, name_index) {
            3
        } else {
            1
        };
        self.improve_camel_humps(
            name,
            pattern_index,
            name_index,
            fragment_length,
            min_fragment,
        )
        .or_else(|| {
            self.find_longest_matching_prefix(
                name,
                pattern_index,
                name_index,
                fragment_length,
                min_fragment,
            )
        })
    }

    fn is_middle_match(&self, name: &[char], pattern_index: usize, name_index: usize) -> bool {
        self.is_pattern_char(pattern_index as isize - 1, '*')
            && !self.is_wildcard_at(pattern_index as isize + 1)
            && name[name_index].is_alphanumeric()
            && !is_word_start(name, name_index)
    }

    fn find_longest_matching_prefix(
        &self,
        name: &[char],
        pattern_index: usize,
        name_index: usize,
        fragment_length: usize,
        min_fragment: usize,
    ) -> Option<Fragments> {
        if pattern_index + fragment_length >= self.pattern.len() {
            return Some(vec![MatchedFragment {
                start: name_index,
                end: name_index + fragment_length,
            }]);
        }
        let mut i = fragment_length;
        while i >= min_fragment || i > 0 && self.is_wildcard_at((pattern_index + i) as isize) {
            let ranges = if self.is_wildcard_at((pattern_index + i) as isize) {
                self.match_wildcards(name, pattern_index + i, (name_index + i) as isize)
            } else {
                let next = self.find_next_pattern_char_occurrence(
                    name,
                    name_index + i + 1,
                    pattern_index + i,
                );
                let next =
                    self.check_for_special_chars(name, name_index + i, next, pattern_index + i);
                if next >= 0 {
                    self.match_skipping_words(name, pattern_index + i, next, false)
                } else {
                    None
                }
            };
            if let Some(ranges) = ranges {
                return Some(append_range(ranges, name_index, i));
            }
            i -= 1;
        }
        None
    }

    /// For pattern `CU` and name `CurrentUser`, `Cu` matches as a prefix, but matching `U`
    /// with the uppercase hump later in the name is better.
    fn improve_camel_humps(
        &self,
        name: &[char],
        pattern_index: usize,
        name_index: usize,
        max_fragment: usize,
        min_fragment: usize,
    ) -> Option<Fragments> {
        for i in min_fragment..max_fragment {
            if self.is_upper_case[pattern_index + i]
                && self.pattern[pattern_index + i] != name[name_index + i]
            {
                let next_word_start =
                    self.index_of_word_start(name, pattern_index + i, name_index + i);
                if let Some(ranges) = self.match_wildcards(name, pattern_index + i, next_word_start)
                {
                    return Some(append_range(ranges, name_index, i));
                }
            }
        }
        None
    }

    fn is_first_char_matching(
        &self,
        name: &[char],
        name_index: usize,
        pattern_index: usize,
    ) -> bool {
        if name_index >= name.len() {
            return false;
        }
        let ignore_case = self.matching_mode != MatchingMode::MatchCase;
        if !self.char_equals(
            self.pattern[pattern_index],
            pattern_index,
            name[name_index],
            ignore_case,
        ) {
            return false;
        }
        let is_first_pattern_char =
            pattern_index == 0 || pattern_index == 1 && self.is_wildcard_at(0);
        let has_case = self.is_upper_case[pattern_index] || self.is_lower_case[pattern_index];
        !(self.matching_mode == MatchingMode::FirstLetter
            && is_first_pattern_char
            && has_case
            && self.is_upper_case[pattern_index] != name[0].is_uppercase())
    }

    fn index_of_word_start(&self, name: &[char], pattern_index: usize, start_from: usize) -> isize {
        let p = self.pattern[pattern_index];
        let after_separator = pattern_index > 0 && self.is_word_separator[pattern_index - 1];
        if start_from >= name.len()
            || self.mixed_case && self.is_lower_case[pattern_index] && !after_separator
        {
            return -1;
        }
        let is_special_symbol = !p.is_alphanumeric();
        let mut i = start_from;
        loop {
            let Ok(found) = usize::try_from(self.index_of_ignore_case(name, i, pattern_index))
            else {
                return -1;
            };
            if is_special_symbol || is_word_start(name, found) {
                return found as isize;
            }
            i = found + 1;
        }
    }

    fn index_of_ignore_case(
        &self,
        name: &[char],
        from_index: usize,
        pattern_index: usize,
    ) -> isize {
        let p_upper = self.to_upper_case[pattern_index];
        let p_lower = self.to_lower_case[pattern_index];
        name.iter()
            .enumerate()
            .skip(from_index)
            .find(|&(_, &c)| {
                c == p_upper || c == p_lower || lower(c) == p_lower || upper(c) == p_upper
            })
            .map_or(-1, |(i, _)| i as isize)
    }
}

fn name_contains_all_meaningful_chars_in_order(name: &[char], meaningful: &[char]) -> bool {
    let index_of = |c: char, from: usize| {
        name[from.min(name.len())..]
            .iter()
            .position(|&it| it == c)
            .map(|i| i + from)
    };
    let mut meaningful_index = 0;
    let mut name_index = 0;
    while meaningful_index + 1 < meaningful.len() {
        if name_index >= name.len() {
            return false;
        }
        let c1 = meaningful[meaningful_index];
        let c2 = meaningful[meaningful_index + 1];
        let first = index_of(c1, name_index);
        if first == Some(name_index) {
            name_index += 1;
        } else if c1 == c2 {
            match first {
                Some(index) => name_index = index + 1,
                None => return false,
            }
        } else {
            name_index = match (first, index_of(c2, name_index)) {
                (Some(a), Some(b)) => a.min(b) + 1,
                (Some(a), None) => a + 1,
                (None, Some(b)) => b + 1,
                (None, None) => return false,
            };
        }
        meaningful_index += 2;
    }
    true
}

/// Prepends the fragment `[from, from + length)` to fragments collected in reverse order.
fn append_range(mut ranges: Fragments, from: usize, length: usize) -> Fragments {
    match ranges.last_mut() {
        Some(last) if last.start == from + length => last.start = from,
        _ => ranges.push(MatchedFragment {
            start: from,
            end: from + length,
        }),
    }
    ranges
}

fn skip_underscores(name: &str) -> usize {
    name.chars().take_while(|&c| c == '_').count()
}

/// The matcher of completion prefixes, IntelliJ's `CamelHumpMatcher` with the default settings:
/// the prefix may match in the middle of a name, and with case sensitivity only its first letter
/// is matched case-sensitively.
#[derive(Debug, Clone)]
pub struct CamelHumpMatcher {
    prefix: String,
    case_sensitive: bool,
    matcher: MinusculeMatcher,
    case_insensitive_matcher: MinusculeMatcher,
}

impl CamelHumpMatcher {
    pub fn new(prefix: impl Into<String>, case_sensitive: bool) -> CamelHumpMatcher {
        let prefix = prefix.into();
        let pattern = apply_middle_matching(&prefix);
        let mode = if case_sensitive {
            MatchingMode::FirstLetter
        } else {
            MatchingMode::IgnoreCase
        };
        CamelHumpMatcher {
            matcher: MinusculeMatcher::new(&pattern, mode, ""),
            case_insensitive_matcher: MinusculeMatcher::new(&pattern, MatchingMode::IgnoreCase, ""),
            prefix,
            case_sensitive,
        }
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn is_case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    pub fn clone_with_prefix(&self, prefix: &str) -> CamelHumpMatcher {
        if prefix == self.prefix {
            return self.clone();
        }
        CamelHumpMatcher::new(prefix, self.case_sensitive)
    }

    pub fn prefix_matches(&self, name: &str) -> bool {
        if name.starts_with('_') && self.first_letter_case_differs(name) {
            return false;
        }
        self.matcher.matches(name)
    }

    /// Whether one of `lookup_strings` matches; case-insensitive items also match ignoring case.
    pub fn prefix_matches_any<'s>(
        &self,
        lookup_strings: impl IntoIterator<Item = &'s str>,
        item_case_sensitive: bool,
    ) -> bool {
        lookup_strings.into_iter().any(|name| {
            if !item_case_sensitive && starts_with_ignore_case(name, &self.prefix)
                || self.prefix_matches(name)
            {
                return true;
            }
            !item_case_sensitive && self.case_insensitive_matcher.matches(name)
        })
    }

    pub fn is_start_match(&self, name: &str) -> bool {
        self.matcher.is_start_match(name)
    }

    /// Whether one of `lookup_strings` matches at its start, ignoring leading underscores.
    pub fn is_start_match_any<'s>(
        &self,
        lookup_strings: impl IntoIterator<Item = &'s str>,
    ) -> bool {
        lookup_strings.into_iter().any(|name| {
            match self.case_insensitive_matcher.match_fragments(name) {
                None => false,
                Some(fragments) => fragments
                    .first()
                    .is_none_or(|first| skip_underscores(name) >= first.start),
            }
        })
    }

    pub fn matching_degree(&self, name: &str) -> i32 {
        let underscore_end = skip_underscores(name);
        if underscore_end > 0
            && let Some(fragments) = self.case_insensitive_matcher.match_fragments(name)
            && let Some(first) = fragments.first()
            && first.start > 0
            && first.start <= underscore_end
        {
            let rest: String = name.chars().skip(first.start).collect();
            return self.case_insensitive_matcher.matching_degree(&rest, true) - 1;
        }
        self.matcher.matching_degree(name, true)
    }

    fn first_letter_case_differs(&self, name: &str) -> bool {
        let name_first = name.chars().nth(skip_underscores(name));
        let prefix_first = self.prefix.chars().nth(skip_underscores(&self.prefix));
        match (name_first, prefix_first) {
            (Some(a), Some(b)) => {
                a.is_lowercase() != b.is_lowercase() || a.is_uppercase() != b.is_uppercase()
            }
            _ => false,
        }
    }
}

fn apply_middle_matching(prefix: &str) -> String {
    if prefix.is_empty() {
        return String::new();
    }
    format!("*{}", prefix.replace('.', ". ").trim())
}

fn starts_with_ignore_case(name: &str, prefix: &str) -> bool {
    let mut name = name.chars();
    prefix
        .chars()
        .all(|p| name.next().is_some_and(|c| lower(c) == lower(p)))
}
