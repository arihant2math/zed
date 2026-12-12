//! Reports `package = "name"` keys of dependencies that repeat the dependency key, which makes
//! the rename a no-op.

use rover_base::bundle::{RsBundle, RsTomlBundle};
use rover_db::RoverDb;
use rover_ide::framework::action::{ActionContext, LocalQuickFix};
use rover_ide::framework::annotator::{
    HighlightSeverity, LocalInspection, ProblemDescriptor, ProblemHighlightType, RsProblemsHolder,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::toml_syntax::{TomlInlineTable, TomlKeyValue, TomlSyntaxKind};

use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};
use crate::toml::cargo_toml_psi_pattern::CargoTomlPsiPattern;
use crate::toml::util::UtilTomlValueExt;

#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlRedundantPackageInspection;

impl LocalInspection for CargoTomlRedundantPackageInspection {
    fn short_name(&self) -> &'static str {
        "CargoTomlRedundantPackage"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.cargo.toml.redundant.package.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for CargoTomlRedundantPackageInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        self.build_cargo_toml_visitor_internal(db, holder, is_on_the_fly)
    }
}

impl CargoTomlInspectionToolBase for CargoTomlRedundantPackageInspection {
    fn build_cargo_toml_visitor<'a>(
        &'a self,
        holder: &'a mut RsProblemsHolder<'_>,
    ) -> Box<dyn TomlVisitor + 'a> {
        Box::new(Visitor { holder })
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl TomlVisitor for Visitor<'_, '_> {
    fn visit_key_value(&mut self, _db: &RoverDb, element: &TomlKeyValue) {
        if !CargoTomlPsiPattern::dependency_property("package")
            .accepts(&SyntaxElement::Node(element.syntax().clone()))
        {
            return;
        }
        let Some(value) = element.value() else {
            return;
        };
        let Some(package) = value.string_value() else {
            return;
        };
        let Some(dependency) = value.containing_dependency_key().and_then(|it| it.name()) else {
            return;
        };
        if package != dependency {
            return;
        }
        self.holder.holder.register_problem(ProblemDescriptor::new(
            element.syntax().text_range(),
            RsTomlBundle::message("cargo.toml.redundant.package", &[&package]),
            ProblemHighlightType::LikeUnusedSymbol,
            vec![Box::new(RemoveTomlKeyValueFix::new(element.clone()))],
        ));
    }
}

/// Removes a key-value together with the separator and the line it leaves empty.
#[derive(Debug, Clone)]
pub(crate) struct RemoveTomlKeyValueFix {
    key_value: TomlKeyValue,
}

impl RemoveTomlKeyValueFix {
    pub fn new(key_value: TomlKeyValue) -> RemoveTomlKeyValueFix {
        RemoveTomlKeyValueFix { key_value }
    }
}

impl LocalQuickFix for RemoveTomlKeyValueFix {
    fn name(&self) -> String {
        let key = self
            .key_value
            .key()
            .map(|key| key.syntax().text())
            .unwrap_or_default();
        RsTomlBundle::message("cargo.toml.remove.key", &[&key])
    }

    fn family_name(&self) -> String {
        RsTomlBundle::message("cargo.toml.remove.key.family", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let node = self.key_value.syntax().clone();
        let Some(parent) = node.parent() else {
            return;
        };
        let element = SyntaxElement::Node(node.clone());
        let range = if TomlInlineTable::can_cast(parent.kind()) {
            inline_table_entry_range(&element)
        } else {
            line_entry_range(&element)
        };
        let mut editor = SyntaxEditor::new(parent);
        editor.delete_all(range);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove a key-value: {error}");
        }
    }
}

fn is_kind(element: &SyntaxElement, kind: TomlSyntaxKind) -> bool {
    element.kind() == kind.raw()
}

/// The entry with the comma separating it from the previous entry, or from the next one if
/// it is the first.
fn inline_table_entry_range(entry: &SyntaxElement) -> std::ops::RangeInclusive<SyntaxElement> {
    let previous_comma = std::iter::successors(entry.prev_sibling_or_token(), |it| {
        it.prev_sibling_or_token()
    })
    .find(|it| !is_kind(it, TomlSyntaxKind::WHITESPACE) && !is_kind(it, TomlSyntaxKind::NEWLINE))
    .filter(|it| is_kind(it, TomlSyntaxKind::COMMA));
    if let Some(comma) = previous_comma {
        return comma..=entry.clone();
    }
    let mut end = entry.clone();
    let mut next = entry.next_sibling_or_token();
    while let Some(element) = next {
        if is_kind(&element, TomlSyntaxKind::COMMA) {
            end = element.clone();
            let mut after = element.next_sibling_or_token();
            while let Some(whitespace) = after.filter(|it| is_kind(it, TomlSyntaxKind::WHITESPACE))
            {
                end = whitespace.clone();
                after = whitespace.next_sibling_or_token();
            }
            break;
        }
        if !is_kind(&element, TomlSyntaxKind::WHITESPACE) {
            break;
        }
        next = element.next_sibling_or_token();
    }
    entry.clone()..=end
}

/// The entry with the rest of its line if it is only whitespace.
fn line_entry_range(entry: &SyntaxElement) -> std::ops::RangeInclusive<SyntaxElement> {
    let mut end = entry.clone();
    let mut next = entry.next_sibling_or_token();
    while let Some(element) = next {
        if is_kind(&element, TomlSyntaxKind::WHITESPACE) {
            next = element.next_sibling_or_token();
            continue;
        }
        if is_kind(&element, TomlSyntaxKind::NEWLINE) {
            end = element;
        }
        break;
    }
    entry.clone()..=end
}
