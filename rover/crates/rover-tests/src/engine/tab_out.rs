//! The tab-out scopes of the editors, IntelliJ's `TabOutScopesTrackerImpl`: the scopes between
//! paired braces and quotes inserted while typing or completing, which the `BraceOrQuoteOut`
//! action moves the caret out of.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_db::edit::text_diff;
use rover_ide::framework::{Editor, RangeMarker, RangeMarkerId};

/// The tracked scopes of the editor of every file.
#[derive(Default)]
struct TabOutScopes {
    scopes: Mutex<HashMap<FileId, Vec<Scope>>>,
}

#[derive(Debug, Clone, Copy)]
struct Scope {
    marker: RangeMarkerId,
    /// How far after the end of the scope tabbing out moves the caret.
    caret_shift: TextSize,
}

fn tracker(db: &RoverDb) -> Arc<TabOutScopes> {
    db.service_or_register(|| Arc::new(TabOutScopes::default()))
}

/// `TabOutScopesTracker.registerEmptyScope`: a scope at `offset`, between a just inserted pair
/// of braces or quotes, tabbing out of which moves the caret after the closing one.
pub fn register_empty_scope(db: &RoverDb, editor: &mut Editor, offset: TextSize) {
    register_scope_range(db, editor, offset, offset, offset + TextSize::new(1));
}

/// `TabOutScopesTracker.registerScopeRange`: tabbing out of the scope `start..end` moves the
/// caret to `tab_out_offset`.
pub fn register_scope_range(
    db: &RoverDb,
    editor: &mut Editor,
    start: TextSize,
    end: TextSize,
    tab_out_offset: TextSize,
) {
    assert!(
        start <= end,
        "regionEnd ({end:?}) should be larger than regionStart ({start:?})"
    );
    assert!(
        tab_out_offset > end,
        "tabOutOffset ({tab_out_offset:?}) should be larger than rangeEnd ({end:?})"
    );
    let marker =
        editor.add_range_marker(RangeMarker::new(TextRange::new(start, end)).greedy(true, true));
    tracker(db)
        .scopes
        .lock()
        .entry(editor.file_id())
        .or_default()
        .push(Scope {
            marker,
            caret_shift: tab_out_offset - end,
        });
}

/// The offset tabbing out of the scope ending at `offset` moves the caret to, removing the
/// scope if `remove`.
fn check_or_remove_scope_ending_at(
    db: &RoverDb,
    editor: &mut Editor,
    offset: TextSize,
    remove: bool,
) -> Option<TextSize> {
    let tracker = db.try_service::<TabOutScopes>()?;
    let mut scopes = tracker.scopes.lock();
    let scopes = scopes.get_mut(&editor.file_id())?;
    let index = scopes.iter().position(|scope| {
        editor
            .marker_range(scope.marker)
            .is_some_and(|range| range.end() == offset)
    })?;
    let scope = scopes[index];
    if remove {
        scopes.remove(index);
        editor.dispose_range_marker(scope.marker);
    }
    Some(offset + scope.caret_shift)
}

/// `TabOutScopesTracker.hasScopeEndingAt`.
pub fn has_scope_ending_at(db: &RoverDb, editor: &mut Editor, offset: TextSize) -> bool {
    check_or_remove_scope_ending_at(db, editor, offset, false).is_some()
}

/// `TabOutScopesTracker.removeScopeEndingAt`: the offset to move the caret to.
pub fn remove_scope_ending_at(
    db: &RoverDb,
    editor: &mut Editor,
    offset: TextSize,
) -> Option<TextSize> {
    check_or_remove_scope_ending_at(db, editor, offset, true)
}

/// `BraceOrQuoteOutAction`: moves the caret out of the scope ending at it.
pub fn brace_or_quote_out(db: &RoverDb, editor: &mut Editor) {
    let caret = editor.caret_offset();
    if let Some(target) = remove_scope_ending_at(db, editor, caret) {
        editor.move_caret_to_offset(target);
    }
}

/// The document and the scopes before a modification.
struct BeforeChange {
    text: String,
    caret: TextSize,
    scopes: Vec<(RangeMarkerId, TextRange)>,
}

fn before_change(db: &RoverDb, editor: &Editor) -> Option<BeforeChange> {
    let tracker = db.try_service::<TabOutScopes>()?;
    let scopes = tracker.scopes.lock();
    let scopes: Vec<_> = scopes
        .get(&editor.file_id())?
        .iter()
        .filter_map(|scope| Some((scope.marker, editor.marker_range(scope.marker)?)))
        .collect();
    if scopes.is_empty() {
        return None;
    }
    Some(BeforeChange {
        text: editor.text().to_owned(),
        caret: editor.caret_offset(),
        scopes,
    })
}

/// `Tracker.beforeDocumentChange`: a change drops the scopes it is not completely inside of,
/// unless the caret is inside the scope and the change is away from it.
fn is_reset_by_change(scope: TextRange, change: TextRange, caret: TextSize) -> bool {
    (change.start() < scope.start() || change.end() > scope.end())
        && (caret < scope.start()
            || caret > scope.end()
            || change.end() >= scope.start() && change.start() <= scope.end())
}

fn after_change(db: &RoverDb, editor: &mut Editor, before: BeforeChange) {
    if before.text == editor.text() {
        return;
    }
    let edit = text_diff(&before.text, editor.text());
    let reset: Vec<RangeMarkerId> = before
        .scopes
        .iter()
        .filter(|(_, range)| {
            edit.iter()
                .any(|indel| is_reset_by_change(*range, indel.delete, before.caret))
        })
        .map(|(marker, _)| *marker)
        .collect();
    if reset.is_empty() {
        return;
    }
    let tracker = tracker(db);
    let mut scopes = tracker.scopes.lock();
    if let Some(scopes) = scopes.get_mut(&editor.file_id()) {
        scopes.retain(|scope| !reset.contains(&scope.marker));
    }
    for marker in reset {
        editor.dispose_range_marker(marker);
    }
}

/// Runs `f`, a modification of the document of `editor`, dropping the scopes it resets.
pub fn track_changes<T>(
    db: &RoverDb,
    editor: &mut Editor,
    f: impl FnOnce(&mut Editor) -> T,
) -> T {
    let before = before_change(db, editor);
    let result = f(editor);
    if let Some(before) = before {
        after_change(db, editor, before);
    }
    result
}
