//! Rust files injected into host elements of physical files, IntelliJ's injected `PsiFile`s with
//! their `DocumentWindow`: building them, mapping their offsets to the host file and committing
//! their modifications to the host.

use std::ops::Range;
use std::sync::Arc;

use rover_base::ids::{FileId, TreeId};
use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::Key;
use rover_db::edit::text_diff;
use rover_db::{CacheKey, CacheNs, Deps, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::{SyntaxElement, SyntaxNode, TreeOrigin};
use rover_syntax::text_edit::TextEdit;

use crate::doc::psi::impl_::psi::RsDocCodeFenceImpl;
use crate::injected::{
    DoctestInclude, InjectedLanguage, Injection, MultiHostInjector, MultiHostRegistrar,
    RsDoctestLanguageInjector,
};
use crate::psi::element::{PsiNode, RsNode};

/// A part of an injected file: `prefix`, the text of `range_in_host` of the host element and
/// `suffix`, IntelliJ's `PsiLanguageInjectionHost.Shred`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shred {
    pub prefix: String,
    pub suffix: String,
    /// The range of the host text, relative to the host element.
    pub range_in_host: TextRange,
}

impl Shred {
    fn len(&self) -> TextSize {
        TextSize::of(&self.prefix) + self.range_in_host.len() + TextSize::of(&self.suffix)
    }

    /// The text of the shred in the injected file, `host_text` being the text of the host.
    fn text(&self, host_text: &str) -> String {
        [&self.prefix, &host_text[self.range_in_host], &self.suffix].concat()
    }
}

#[derive(Debug)]
struct InjectionData {
    host: SyntaxNode,
    shreds: Vec<Shred>,
}

static INJECTION_DATA: Key<InjectionData> = Key::new("InjectedFile.injectionData");

const INJECTED_FILES: CacheNs = CacheNs::new("InjectedLanguageManager.injectedFiles");

/// A Rust file injected into a host element of a physical file. Its tree has the
/// [`TreeOrigin::Doctest`] origin.
#[derive(Debug, Clone)]
pub struct InjectedFile {
    root: SyntaxNode,
    data: Arc<InjectionData>,
}

impl PartialEq for InjectedFile {
    fn eq(&self, other: &InjectedFile) -> bool {
        self.root == other.root
    }
}

impl Eq for InjectedFile {}

impl InjectedFile {
    /// The file injected by `injection` into `host`. Its tree gets the id `reused_tree_id`
    /// returns for the host range and the text of the file, if any, and a new one otherwise.
    fn new(
        host_file: FileId,
        host: SyntaxNode,
        injection: &Injection,
        reused_tree_id: impl FnOnce(TextRange, &str) -> Option<TreeId>,
    ) -> InjectedFile {
        let host_text = host.text();
        let shreds: Vec<Shred> = injection
            .places
            .iter()
            .map(|place| Shred {
                prefix: place.prefix.clone().unwrap_or_default(),
                suffix: place.suffix.clone().unwrap_or_default(),
                range_in_host: place.range_in_host,
            })
            .collect();
        let text: String = shreds.iter().map(|shred| shred.text(&host_text)).collect();
        let origin = TreeOrigin::Doctest {
            tree_id: reused_tree_id(host.text_range(), &text)
                .unwrap_or_else(TreeId::next_ephemeral),
            host_file,
            host_range: host.text_range(),
        };
        let root = parse_file_with_origin(&text, origin).syntax_node();
        let data = Arc::new(InjectionData { host, shreds });
        root.tree_root()
            .user_data()
            .put_arc(&INJECTION_DATA, data.clone());
        InjectedFile { root, data }
    }

    /// The injected file whose tree has the root `root`, if it is one.
    pub fn of_root(root: &SyntaxNode) -> Option<InjectedFile> {
        let data = root.tree_root().user_data().get(&INJECTION_DATA)?;
        Some(InjectedFile {
            root: root.clone(),
            data,
        })
    }

    pub fn root(&self) -> &SyntaxNode {
        &self.root
    }

    /// The element the file is injected into.
    pub fn host(&self) -> &SyntaxNode {
        &self.data.host
    }

    pub fn host_file(&self) -> Option<FileId> {
        self.data.host.file_id()
    }

    pub fn shreds(&self) -> &[Shred] {
        &self.data.shreds
    }

    /// The ranges of the injected text that come from the host, with the corresponding
    /// ranges of the host file, IntelliJ's editable fragments.
    fn fragments(&self) -> impl Iterator<Item = (TextRange, TextRange)> + '_ {
        let host_start = self.data.host.text_range().start();
        let mut start = TextSize::ZERO;
        self.data.shreds.iter().map(move |shred| {
            let injected = TextRange::at(
                start + TextSize::of(&shred.prefix),
                shred.range_in_host.len(),
            );
            start += shred.len();
            (injected, shred.range_in_host + host_start)
        })
    }

    /// The range of the host file showing `range` of the injected file: the cover of the parts
    /// of `range` that come from the host. `None` if `range` lies entirely in prefixes and
    /// suffixes.
    pub fn injected_to_host(&self, range: TextRange) -> Option<TextRange> {
        self.fragments()
            .filter_map(|(injected, host)| {
                let intersection = injected.intersect(range)?;
                if intersection.is_empty() && !range.is_empty() {
                    return None;
                }
                Some(intersection - injected.start() + host.start())
            })
            .reduce(|left, right| left.cover(right))
    }

    /// The parts of `range` of the injected file that come from the host, IntelliJ's
    /// `InjectedLanguageManager.intersectWithAllEditableFragments`: empty intersections only
    /// count when there is no other one.
    pub fn intersect_with_all_editable_fragments(&self, range: TextRange) -> Vec<TextRange> {
        let intersections: Vec<TextRange> = self
            .fragments()
            .filter_map(|(injected, _)| injected.intersect(range))
            .collect();
        if intersections.iter().any(|it| !it.is_empty()) {
            intersections
                .into_iter()
                .filter(|it| !it.is_empty())
                .collect()
        } else {
            intersections.last().copied().into_iter().collect()
        }
    }

    /// The offset of the injected file shown at `offset` of the host file, IntelliJ's
    /// `DocumentWindow.hostToInjected`. `None` if `offset` is not inside a part of the host
    /// that is injected.
    pub fn host_to_injected(&self, offset: TextSize) -> Option<TextSize> {
        self.fragments().find_map(|(injected, host)| {
            host.contains_inclusive(offset)
                .then(|| injected.start() + (offset - host.start()))
        })
    }

    /// The edit of the host file making the injected text the result of applying `edit` to it,
    /// IntelliJ's `InjectedFileViewProvider.rootChangedImpl` with the host updating its text via
    /// `RsDocCodeFenceImpl.updateText`. `None` if `edit` modifies a prefix or a suffix, which
    /// are not in the host text.
    pub fn host_edit(&self, db: &RoverDb, edit: &TextEdit) -> Option<TextEdit> {
        let new_text = edit.try_apply(&self.root.text()).ok()?;
        let changes = self.calculate_min_edit_sequence(&new_text)?;
        let host = &self.data.host;
        let host_text = host.text();
        let mut new_host_text = host_text.clone();
        for (shred, change) in self.data.shreds.iter().zip(&changes).rev() {
            if let Some(change) = change {
                new_host_text.replace_range(Range::<usize>::from(shred.range_in_host), change);
            }
        }
        if new_host_text == host_text {
            return Some(TextEdit::default());
        }
        let fence = RsDocCodeFenceImpl::cast(host.clone())?;
        let new_fence_text = fence.update_text(db, &new_host_text).syntax().text();
        let host_start = host.text_range().start();
        let edit = text_diff(&host_text, &new_fence_text)
            .into_indels()
            .into_iter()
            .map(|mut indel| {
                indel.delete += host_start;
                indel
            })
            .collect();
        TextEdit::from_indels(edit).ok()
    }

    /// The new texts of the parts of the host of each shred, `None` for unchanged ones,
    /// IntelliJ's `DocumentWindowImpl.calculateMinEditSequence`.
    fn calculate_min_edit_sequence(&self, new_text: &str) -> Option<Vec<Option<String>>> {
        let shreds = &self.data.shreds;
        let host_text = self.data.host.text();
        let mut result = vec![None; shreds.len()];
        if shreds.is_empty() {
            return Some(result);
        }
        self.min_edit_sequence(&host_text, new_text, &mut result, 0, shreds.len() - 1)?;
        for (shred, change) in shreds.iter().zip(&mut result) {
            if let Some(text) = change {
                let content = text
                    .strip_prefix(shred.prefix.as_str())?
                    .strip_suffix(shred.suffix.as_str())?;
                *change = Some(content.to_owned());
            }
        }
        Some(result)
    }

    fn shred_text(&self, host_text: &str, index: usize) -> String {
        self.data.shreds[index].text(host_text)
    }

    fn min_edit_sequence(
        &self,
        host_text: &str,
        new_text: &str,
        result: &mut [Option<String>],
        i: usize,
        j: usize,
    ) -> Option<()> {
        let range_text1 = self.shred_text(host_text, i);
        if i == j {
            result[i] = (range_text1 != new_text).then(|| new_text.to_owned());
            return Some(());
        }
        if let Some(rest) = new_text.strip_prefix(range_text1.as_str()) {
            result[i] = None;
            return self.min_edit_sequence(host_text, rest, result, i + 1, j);
        }
        let range_text2 = self.shred_text(host_text, j);
        if let Some(rest) = new_text.strip_suffix(range_text2.as_str()) {
            result[j] = None;
            return self.min_edit_sequence(host_text, rest, result, i, j - 1);
        }
        if i + 1 == j {
            let suffix = &self.data.shreds[i].suffix;
            let prefix = &self.data.shreds[j].prefix;
            let separator = format!("{suffix}{prefix}");
            if !separator.is_empty() {
                // The change edits the suffix and the prefix between two shreds
                let sep = new_text.find(&separator)?;
                result[i] = Some(new_text[..sep + suffix.len()].to_owned());
                result[j] = Some(new_text[sep + separator.len()..].to_owned());
                return Some(());
            }
            let common_prefix = common_prefix_len(&range_text1, new_text);
            result[i] = Some(new_text[..common_prefix].to_owned());
            result[j] = Some(new_text[common_prefix..].to_owned());
            return Some(());
        }
        let middle_text = self.shred_text(host_text, i + 1);
        if let Some(m) = new_text.find(&middle_text) {
            result[i] = Some(new_text[..m].to_owned());
            result[i + 1] = None;
            return self.min_edit_sequence(
                host_text,
                &new_text[m + middle_text.len()..],
                result,
                i + 2,
                j,
            );
        }
        let middle_text = self.shred_text(host_text, j - 1);
        if let Some(m) = new_text.rfind(&middle_text) {
            result[j] = Some(new_text[m + middle_text.len()..].to_owned());
            result[j - 1] = None;
            return self.min_edit_sequence(host_text, &new_text[..m], result, i, j - 2);
        }
        result[i] = Some(String::new());
        result[j] = Some(String::new());
        self.min_edit_sequence(host_text, new_text, result, i + 1, j - 1)
    }
}

/// The length of the longest common prefix of `a` and `b`, at a char boundary.
fn common_prefix_len(a: &str, b: &str) -> usize {
    a.char_indices()
        .zip(b.chars())
        .find(|((_, a), b)| a != b)
        .map_or(a.len().min(b.len()), |((index, _), _)| index)
}

/// The current root of the tree that `root` is a root of: the tree of the physical file, or the
/// file injected into the same host element of it, like IntelliJ keeps PSI valid across
/// modifications.
pub fn current_root(db: &RoverDb, root: &SyntaxNode) -> Option<SyntaxNode> {
    if let Some(file_id) = root.file_id() {
        return db.rust_syntax(file_id);
    }
    let injected = InjectedFile::of_root(root)?;
    let host_root = db.rust_syntax(injected.host_file()?)?;
    // Modifications of an injected file change the host element without moving its start
    let host_start = injected.host().text_range().start();
    injected_files(db, &host_root)
        .into_iter()
        .find(|it| it.host().text_range().start() == host_start)
        .map(|it| it.root)
}

/// The Rust files injected into the doc comments of the physical file with the tree `root`,
/// IntelliJ's `InjectedLanguageManager.enumerate` over all hosts of a file.
pub fn injected_files(db: &RoverDb, root: &SyntaxNode) -> Vec<InjectedFile> {
    let Some(host_file) = root.file_id() else {
        return Vec::new();
    };
    // The cache belongs to the tree of the file, which is parsed again once its syntax tree
    // was dropped to save memory; a stale tree may be passed as well
    let key = CacheKey::new(INJECTED_FILES, root.tree_id());
    let is_valid = |injected: &Arc<InjectedFiles>| {
        injected
            .files
            .iter()
            .all(|file| file.data.host.root() == *root)
            && injected
                .includes
                .iter()
                .all(|include| include.is_up_to_date(db))
    };
    let previous = db
        .caches()
        .get::<Arc<InjectedFiles>>(db.revisions(), &key)
        .filter(|injected| !is_valid(injected));
    db.cached_validated(key, Deps::CARGO, is_valid, || {
        Arc::new(compute_injected_files(
            db,
            host_file,
            root,
            previous
                .as_ref()
                .map_or(&[], |previous| previous.files.as_slice()),
        ))
    })
    .files
    .clone()
}

/// The files injected into a tree, with the files their doctests `include!`.
#[derive(Debug)]
struct InjectedFiles {
    files: Vec<InjectedFile>,
    includes: Vec<DoctestInclude>,
}

/// The files injected into the tree `root` of `host_file`.
///
/// `previous` are the files injected into an earlier tree of the file with the same text,
/// which was dropped and parsed again. A file injected into the same host range with the
/// same text keeps the tree id of the previous one, so that the values cached for its nodes
/// stay valid, like those of the nodes of the file.
fn compute_injected_files(
    db: &RoverDb,
    host_file: FileId,
    root: &SyntaxNode,
    previous: &[InjectedFile],
) -> InjectedFiles {
    let reused_tree_id = |host_range: TextRange, text: &str| {
        previous
            .iter()
            .find(|file| file.data.host.text_range() == host_range && file.root.text() == text)
            .map(|file| file.root.tree_id())
    };
    let injector = RsDoctestLanguageInjector;
    let mut result = Vec::new();
    let mut includes: Vec<DoctestInclude> = Vec::new();
    // The traversal descends into the parsed contents of doc comments
    for host in root
        .descendants_with_tokens()
        .filter_map(SyntaxElement::into_node)
        .filter(|node| {
            injector
                .elements_to_inject_in()
                .iter()
                .any(|kind| kind.raw() == node.kind())
        })
    {
        let mut registrar = MultiHostRegistrar::new();
        let context = PsiNode::new(RsNode::from(host.clone()));
        for include in injector.inject_doctest(db, &mut registrar, &context) {
            if !includes.contains(&include) {
                includes.push(include);
            }
        }
        result.extend(
            registrar
                .into_injections()
                .iter()
                .filter(|injection| injection.language == InjectedLanguage::Rust)
                .map(|injection| {
                    InjectedFile::new(host_file, host.clone(), injection, reused_tree_id)
                }),
        );
    }
    for file in &result {
        db.add_derived_tree(file.data.host.node_key(), file.root.tree_id());
    }
    InjectedFiles {
        files: result,
        includes,
    }
}

#[cfg(test)]
mod tests {
    use rover_syntax::generated::SyntaxKind;
    use rover_syntax::parser::parse_file;

    use super::*;
    use crate::injected::InjectionPlace;

    /// The injection of the lines of the code fence of `text` into a `main` function.
    fn injected_file(text: &str) -> InjectedFile {
        let root = parse_file(text, FileId(0)).syntax_node();
        let fence = root
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_node)
            .find(|node| node.kind() == SyntaxKind::DOC_CODE_FENCE.raw())
            .unwrap();
        let fence_text = fence.text();
        let lines: Vec<TextRange> = fence_text
            .match_indices("/// ")
            .map(|(index, prefix)| index + prefix.len())
            .filter(|&start| !fence_text[start..].starts_with("```"))
            .map(|start| {
                let end = fence_text[start..].find('\n').unwrap() + start + 1;
                TextRange::new(TextSize::new(start as u32), TextSize::new(end as u32))
            })
            .collect();
        let last = lines.len() - 1;
        let places = lines
            .into_iter()
            .enumerate()
            .map(|(index, range_in_host)| InjectionPlace {
                prefix: (index == 0).then(|| "fn main() {\n".to_owned()),
                suffix: (index == last).then(|| "}".to_owned()),
                host: fence.node_key(),
                range_in_host,
            })
            .collect();
        let injection = Injection {
            language: InjectedLanguage::Rust,
            places,
        };
        InjectedFile::new(FileId(0), fence, &injection, |_, _| None)
    }

    #[test]
    fn maps_ranges_to_host() {
        let text = "/// ```\n/// foo();\n/// bar();\n/// ```\nfn foo() {}";
        let file = injected_file(text);
        let injected = file.root().text();
        assert_eq!(injected, "fn main() {\nfoo();\nbar();\n}");
        let bar = TextRange::at(TextSize::new(19), TextSize::new(3));
        assert_eq!(&injected[bar], "bar");
        let host = file.injected_to_host(bar).unwrap();
        assert_eq!(&text[host], "bar");
        assert_eq!(file.host_to_injected(host.start()), Some(bar.start()));
        assert_eq!(
            file.injected_to_host(TextRange::up_to(TextSize::new(2))),
            None
        );
    }

    #[test]
    fn min_edit_sequence_changes_one_shred() {
        let file = injected_file("/// ```\n/// foo();\n/// bar();\n/// ```\nfn foo() {}");
        let changes = file
            .calculate_min_edit_sequence("fn main() {\nfoo();\nuse a::bar;\nbar();\n}")
            .unwrap();
        assert_eq!(changes, [None, Some("use a::bar;\nbar();\n".to_owned())]);
        assert_eq!(
            file.calculate_min_edit_sequence("fn main() {\nfoo();\nbar();\n"),
            None
        );
    }
}
