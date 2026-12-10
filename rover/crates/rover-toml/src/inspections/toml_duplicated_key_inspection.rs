//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/TomlDuplicatedKeyInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::bundle::RsTomlBundle;
use rover_db::RoverDb;
use rover_ide::framework::annotator::{
    HighlightSeverity, LocalInspection, ProblemDescriptor, ProblemHighlightType, RsProblemsHolder,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{
    AnyTomlHeaderOwner, AnyTomlKeyValueOwner, TomlFile, TomlHeaderOwner, TomlKey, TomlKeyValue,
    TomlKeyValueOwner,
};
use rustc_hash::FxHashMap;

use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};

/// Reports keys defined more than once in the same table.
#[derive(Debug, Clone, Copy, Default)]
pub struct TomlDuplicatedKeyInspection;

impl LocalInspection for TomlDuplicatedKeyInspection {
    fn short_name(&self) -> &'static str {
        "TomlDuplicatedKey"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.duplicated.key.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for TomlDuplicatedKeyInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        _db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        _is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        Some(Box::new(Visitor { holder }))
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl Visitor<'_, '_> {
    /// Reports the keys of all `entries` whose dotted names occur more than once.
    fn highlight_duplicates(&mut self, _db: &RoverDb, entries: &[TomlKeyValue]) {
        let mut groups: Vec<Vec<TomlKey>> = Vec::new();
        let mut group_by_name: FxHashMap<String, usize> = FxHashMap::default();
        for key in entries.iter().filter_map(TomlKeyValue::key) {
            let name = key
                .segments()
                .filter_map(|segment| segment.name())
                .collect::<Vec<_>>()
                .join(".");
            let index = *group_by_name.entry(name).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[index].push(key);
        }
        for key in groups.iter().filter(|keys| keys.len() > 1).flatten() {
            self.holder.holder.register_problem(ProblemDescriptor::new(
                key.syntax().text_range(),
                RsTomlBundle::message("inspection.duplicated.key.problem", &[]),
                ProblemHighlightType::GenericErrorOrWarning,
                Vec::new(),
            ));
        }
    }
}

impl TomlVisitor for Visitor<'_, '_> {
    fn visit_key_value_owner(&mut self, db: &RoverDb, element: &AnyTomlKeyValueOwner) {
        let entries: Vec<TomlKeyValue> = element.entries().collect();
        self.highlight_duplicates(db, &entries);
    }

    /// Top-level key-values have no key-value owner.
    fn visit_file(&mut self, db: &RoverDb, file: &TomlFile) {
        let entries: Vec<TomlKeyValue> = file.entries().collect();
        self.highlight_duplicates(db, &entries);
        self.highlight_duplicated_tables(file);
    }
}

impl Visitor<'_, '_> {
    /// Reports `[table]` headers defining a table defined before. A sub-table of an array of
    /// tables belongs to the last `[[array]]` declared before it, so `[a.b]` may repeat after
    /// every `[[a]]`.
    fn highlight_duplicated_tables(&mut self, file: &TomlFile) {
        let mut defined: Vec<Vec<String>> = Vec::new();
        for table in file
            .syntax()
            .children()
            .filter_map(AnyTomlHeaderOwner::cast)
        {
            let Some(key) = table.header().and_then(|header| header.key()) else {
                continue;
            };
            let Some(path) = key
                .segments()
                .map(|segment| segment.name())
                .collect::<Option<Vec<String>>>()
            else {
                continue;
            };
            match table {
                AnyTomlHeaderOwner::ArrayTable(_) => {
                    defined.retain(|it| !(it.len() > path.len() && it.starts_with(&path)));
                }
                AnyTomlHeaderOwner::Table(_) => {
                    if defined.contains(&path) {
                        self.holder.holder.register_problem(ProblemDescriptor::new(
                            key.syntax().text_range(),
                            RsTomlBundle::message("cargo.toml.duplicate.table", &[&path.join(".")]),
                            ProblemHighlightType::GenericErrorOrWarning,
                            Vec::new(),
                        ));
                    } else {
                        defined.push(path);
                    }
                }
            }
        }
    }
}
