//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsSyntaxErrorsAnnotator.kt

use rover_db::RoverDb;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use semver::Version;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

/// The Rust version deprecating `where` clauses of type aliases placed before `=`.
const DEPRECATED_WHERE_CLAUSE_LOCATION_VERSION: Version = Version::new(1, 61, 0);

/// Reports code accepted by the parser but rejected by the compiler: misplaced or missing
/// items parts (bodies, types, qualifiers), invalid parameters and patterns, misordered
/// generic parameters and arguments, misused labels and reserved keywords.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSyntaxErrorsAnnotator;

impl AnnotatorBase for RsSyntaxErrorsAnnotator {
    const NAME: &'static str = "RsSyntaxErrorsAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}

/// The kind of a generic parameter or argument, which have to follow in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TypeKind {
    Lifetime,
    Type,
    Const,
}

impl TypeKind {
    fn presentable_name(self) -> &'static str {
        match self {
            TypeKind::Lifetime => "lifetime",
            TypeKind::Type => "type",
            TypeKind::Const => "const",
        }
    }

    fn can_stand_after(self, prev: TypeKind) -> bool {
        self != TypeKind::Lifetime || prev == TypeKind::Lifetime
    }

    fn for_type(seeking_element: &SyntaxNode) -> Option<TypeKind> {
        todo!()
    }
}
