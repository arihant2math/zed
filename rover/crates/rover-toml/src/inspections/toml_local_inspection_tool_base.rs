//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/TomlLocalInspectionToolBase.kt

use rover_db::RoverDb;
use rover_ide::framework::annotator::{LocalInspection, RsProblemsHolder};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::toml_syntax::{
    AnyTomlKeyValueOwner, TomlArray, TomlArrayTable, TomlFile, TomlInlineTable, TomlKey,
    TomlKeySegment, TomlKeyValue, TomlLiteral, TomlTable, TomlTableHeader, TomlValue,
};

use crate::toml::util::toml_plugin_is_abi_compatible;

/// Visits TOML nodes, the TOML plugin's `TomlVisitor`. Every method defaults to the method of
/// the more general kind of node, ending in [`TomlVisitor::visit_element`].
pub trait TomlVisitor {
    fn visit_element(&mut self, _db: &RoverDb, _element: &SyntaxNode) {}

    fn visit_file(&mut self, db: &RoverDb, file: &TomlFile) {
        self.visit_element(db, file.syntax());
    }

    fn visit_value(&mut self, db: &RoverDb, element: &TomlValue) {
        self.visit_element(db, element.syntax());
    }

    fn visit_key_value(&mut self, db: &RoverDb, element: &TomlKeyValue) {
        self.visit_element(db, element.syntax());
    }

    fn visit_key_segment(&mut self, db: &RoverDb, element: &TomlKeySegment) {
        self.visit_element(db, element.syntax());
    }

    fn visit_key(&mut self, db: &RoverDb, element: &TomlKey) {
        self.visit_element(db, element.syntax());
    }

    fn visit_literal(&mut self, db: &RoverDb, element: &TomlLiteral) {
        self.visit_value(db, &TomlValue::Literal(element.clone()));
    }

    fn visit_key_value_owner(&mut self, db: &RoverDb, element: &AnyTomlKeyValueOwner) {
        self.visit_element(db, element.syntax());
    }

    fn visit_array(&mut self, db: &RoverDb, element: &TomlArray) {
        self.visit_value(db, &TomlValue::Array(element.clone()));
    }

    fn visit_table(&mut self, db: &RoverDb, element: &TomlTable) {
        self.visit_key_value_owner(db, &AnyTomlKeyValueOwner::Table(element.clone()));
    }

    fn visit_table_header(&mut self, db: &RoverDb, element: &TomlTableHeader) {
        self.visit_element(db, element.syntax());
    }

    fn visit_inline_table(&mut self, db: &RoverDb, element: &TomlInlineTable) {
        self.visit_key_value_owner(db, &AnyTomlKeyValueOwner::InlineTable(element.clone()));
    }

    fn visit_array_table(&mut self, db: &RoverDb, element: &TomlArrayTable) {
        self.visit_key_value_owner(db, &AnyTomlKeyValueOwner::ArrayTable(element.clone()));
    }

    /// Calls the method of the kind of `node`, IntelliJ's `element.accept(visitor)`.
    fn visit(&mut self, db: &RoverDb, node: &SyntaxNode) {
        let node = node.clone();
        if let Some(file) = TomlFile::cast(node.clone()) {
            self.visit_file(db, &file);
        } else if let Some(table) = TomlTable::cast(node.clone()) {
            self.visit_table(db, &table);
        } else if let Some(table) = TomlArrayTable::cast(node.clone()) {
            self.visit_array_table(db, &table);
        } else if let Some(header) = TomlTableHeader::cast(node.clone()) {
            self.visit_table_header(db, &header);
        } else if let Some(key_value) = TomlKeyValue::cast(node.clone()) {
            self.visit_key_value(db, &key_value);
        } else if let Some(key) = TomlKey::cast(node.clone()) {
            self.visit_key(db, &key);
        } else if let Some(segment) = TomlKeySegment::cast(node.clone()) {
            self.visit_key_segment(db, &segment);
        } else if let Some(literal) = TomlLiteral::cast(node.clone()) {
            self.visit_literal(db, &literal);
        } else if let Some(array) = TomlArray::cast(node.clone()) {
            self.visit_array(db, &array);
        } else if let Some(table) = TomlInlineTable::cast(node.clone()) {
            self.visit_inline_table(db, &table);
        } else {
            self.visit_element(db, &node);
        }
    }
}

/// A local inspection of TOML files.
///
/// Implementors forward [`LocalInspection::visit`] to
/// [`TomlLocalInspectionToolBase::inspect_element`].
pub trait TomlLocalInspectionToolBase: LocalInspection {
    /// The visitor reporting the problems of the inspection to `holder`, `None` if the inspection
    /// does not apply to the file of `holder`.
    fn build_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>>;

    fn build_visitor<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        if !toml_plugin_is_abi_compatible() {
            return None;
        }
        self.build_visitor_internal(db, holder, is_on_the_fly)
    }

    /// Runs the visitor of the inspection on `element`.
    fn inspect_element(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let Some(node) = element.as_node() else {
            return;
        };
        let is_on_the_fly = holder.is_on_the_fly();
        if let Some(mut visitor) = self.build_visitor(db, holder, is_on_the_fly) {
            visitor.visit(db, node);
        }
    }
}
