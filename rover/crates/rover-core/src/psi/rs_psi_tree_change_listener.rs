//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsPsiTreeChangeListener.kt

use std::fmt;

use rover_base::ids::FileId;
use rover_base::vfs::VfsPath;
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

/// A PSI element a tree change event refers to: an element of a syntax tree, or a file or a
/// directory for changes in the file system.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PsiTreeElement {
    Syntax(SyntaxElement),
    File(FileId),
    Directory(VfsPath),
}

impl fmt::Display for PsiTreeElement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PsiTreeElement::Syntax(element) => element.fmt(f),
            PsiTreeElement::File(file_id) => write!(f, "{file_id:?}"),
            PsiTreeElement::Directory(path) => path.fmt(f),
        }
    }
}

/// Whether an event is sent before or after the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsPsiTreeChangePhase {
    Before,
    After,
}

impl fmt::Display for RsPsiTreeChangePhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RsPsiTreeChangePhase::Before => f.write_str("Before"),
            RsPsiTreeChangePhase::After => f.write_str("After"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RsPsiTreeChangeEvent {
    ChildAddition(ChildAddition),
    ChildRemoval(ChildRemoval),
    ChildReplacement(ChildReplacement),
    ChildMovement(ChildMovement),
    ChildrenChange(ChildrenChange),
    PropertyChange(PropertyChange),
}

impl RsPsiTreeChangeEvent {
    /// The changed file. `None` if the event relates to changes in the file system, e.g. file
    /// creation, deletion or movement.
    pub fn file(&self) -> Option<FileId> {
        match self {
            RsPsiTreeChangeEvent::ChildAddition(event) => event.file,
            RsPsiTreeChangeEvent::ChildRemoval(event) => event.file,
            RsPsiTreeChangeEvent::ChildReplacement(event) => event.file,
            RsPsiTreeChangeEvent::ChildMovement(event) => event.file,
            RsPsiTreeChangeEvent::ChildrenChange(event) => event.file,
            RsPsiTreeChangeEvent::PropertyChange(_) => None,
        }
    }

    pub fn phase(&self) -> RsPsiTreeChangePhase {
        match self {
            RsPsiTreeChangeEvent::ChildAddition(event) => event.phase,
            RsPsiTreeChangeEvent::ChildRemoval(event) => event.phase,
            RsPsiTreeChangeEvent::ChildReplacement(event) => event.phase,
            RsPsiTreeChangeEvent::ChildMovement(event) => event.phase,
            RsPsiTreeChangeEvent::ChildrenChange(event) => event.phase,
            RsPsiTreeChangeEvent::PropertyChange(event) => event.phase,
        }
    }
}

impl fmt::Display for RsPsiTreeChangeEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RsPsiTreeChangeEvent::ChildAddition(event) => event.fmt(f),
            RsPsiTreeChangeEvent::ChildRemoval(event) => event.fmt(f),
            RsPsiTreeChangeEvent::ChildReplacement(event) => event.fmt(f),
            RsPsiTreeChangeEvent::ChildMovement(event) => event.fmt(f),
            RsPsiTreeChangeEvent::ChildrenChange(event) => event.fmt(f),
            RsPsiTreeChangeEvent::PropertyChange(event) => event.fmt(f),
        }
    }
}

struct OptionalElement<'a>(Option<&'a PsiTreeElement>);

impl fmt::Display for OptionalElement<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(element) => element.fmt(f),
            None => f.write_str("null"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildAddition {
    pub file: Option<FileId>,
    pub parent: PsiTreeElement,
    /// Always present after the change.
    pub child: Option<PsiTreeElement>,
    pub phase: RsPsiTreeChangePhase,
}

impl fmt::Display for ChildAddition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ChildAddition.{}(file={:?}, parent=`{}`, child=`{}`)",
            self.phase,
            self.file,
            self.parent,
            OptionalElement(self.child.as_ref()),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildRemoval {
    pub file: Option<FileId>,
    pub parent: PsiTreeElement,
    /// Invalid after the change.
    pub child: PsiTreeElement,
    pub phase: RsPsiTreeChangePhase,
}

impl fmt::Display for ChildRemoval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ChildRemoval.{}(file={:?}, parent=`{}`, child=`{}`)",
            self.phase, self.file, self.parent, self.child,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildReplacement {
    pub file: Option<FileId>,
    pub parent: PsiTreeElement,
    /// Invalid after the change.
    pub old_child: PsiTreeElement,
    /// Always present after the change.
    pub new_child: Option<PsiTreeElement>,
    pub phase: RsPsiTreeChangePhase,
}

impl fmt::Display for ChildReplacement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ChildReplacement.{}(file={:?}, parent=`{}`, oldChild=`{}`, newChild=`{}`)",
            self.phase,
            self.file,
            self.parent,
            self.old_child,
            OptionalElement(self.new_child.as_ref()),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildMovement {
    pub file: Option<FileId>,
    pub old_parent: PsiTreeElement,
    pub new_parent: PsiTreeElement,
    pub child: PsiTreeElement,
    pub phase: RsPsiTreeChangePhase,
}

impl fmt::Display for ChildMovement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ChildMovement.{}(file={:?}, oldParent=`{}`, newParent=`{}`, child=`{}`)",
            self.phase, self.file, self.old_parent, self.new_parent, self.child,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildrenChange {
    pub file: Option<FileId>,
    pub parent: PsiTreeElement,
    /// A "generic change" event means that "something changed inside an element" and is sent
    /// before/after all events for concrete PSI changes in the element.
    pub is_generic_change: bool,
    pub phase: RsPsiTreeChangePhase,
}

impl fmt::Display for ChildrenChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ChildrenChange.{}(file={:?}, parent=`{}`, isGenericChange={})",
            self.phase, self.file, self.parent, self.is_generic_change,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyChange {
    pub property_name: SmolStr,
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    pub element: Option<PsiTreeElement>,
    pub child: Option<PsiTreeElement>,
    pub phase: RsPsiTreeChangePhase,
}

impl fmt::Display for PropertyChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "PropertyChange.{}(propertyName='{}', oldValue={}, newValue={}, element={}, child={})",
            self.phase,
            self.property_name,
            self.old_value.as_deref().unwrap_or("null"),
            self.new_value.as_deref().unwrap_or("null"),
            OptionalElement(self.element.as_ref()),
            OptionalElement(self.child.as_ref()),
        )
    }
}

/// A PSI tree change listener that receives every change as an [`RsPsiTreeChangeEvent`].
pub trait RsPsiTreeChangeAdapter {
    fn handle_event(&self, event: RsPsiTreeChangeEvent);

    fn before_property_change(
        &self,
        property_name: SmolStr,
        old_value: Option<String>,
        new_value: Option<String>,
        element: Option<PsiTreeElement>,
        child: Option<PsiTreeElement>,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::PropertyChange(PropertyChange {
            property_name,
            old_value,
            new_value,
            element,
            child,
            phase: RsPsiTreeChangePhase::Before,
        }));
    }

    fn property_changed(
        &self,
        property_name: SmolStr,
        old_value: Option<String>,
        new_value: Option<String>,
        element: Option<PsiTreeElement>,
        child: Option<PsiTreeElement>,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::PropertyChange(PropertyChange {
            property_name,
            old_value,
            new_value,
            element,
            child,
            phase: RsPsiTreeChangePhase::After,
        }));
    }

    fn before_child_replacement(
        &self,
        file: Option<FileId>,
        parent: PsiTreeElement,
        old_child: PsiTreeElement,
        new_child: Option<PsiTreeElement>,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::ChildReplacement(ChildReplacement {
            file,
            parent,
            old_child,
            new_child,
            phase: RsPsiTreeChangePhase::Before,
        }));
    }

    fn child_replaced(
        &self,
        file: Option<FileId>,
        parent: PsiTreeElement,
        old_child: PsiTreeElement,
        new_child: PsiTreeElement,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::ChildReplacement(ChildReplacement {
            file,
            parent,
            old_child,
            new_child: Some(new_child),
            phase: RsPsiTreeChangePhase::After,
        }));
    }

    fn before_child_addition(
        &self,
        file: Option<FileId>,
        parent: PsiTreeElement,
        child: Option<PsiTreeElement>,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::ChildAddition(ChildAddition {
            file,
            parent,
            child,
            phase: RsPsiTreeChangePhase::Before,
        }));
    }

    fn child_added(&self, file: Option<FileId>, parent: PsiTreeElement, child: PsiTreeElement) {
        self.handle_event(RsPsiTreeChangeEvent::ChildAddition(ChildAddition {
            file,
            parent,
            child: Some(child),
            phase: RsPsiTreeChangePhase::After,
        }));
    }

    fn before_child_movement(
        &self,
        file: Option<FileId>,
        old_parent: PsiTreeElement,
        new_parent: PsiTreeElement,
        child: PsiTreeElement,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::ChildMovement(ChildMovement {
            file,
            old_parent,
            new_parent,
            child,
            phase: RsPsiTreeChangePhase::Before,
        }));
    }

    fn child_moved(
        &self,
        file: Option<FileId>,
        old_parent: PsiTreeElement,
        new_parent: PsiTreeElement,
        child: PsiTreeElement,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::ChildMovement(ChildMovement {
            file,
            old_parent,
            new_parent,
            child,
            phase: RsPsiTreeChangePhase::After,
        }));
    }

    fn before_child_removal(
        &self,
        file: Option<FileId>,
        parent: PsiTreeElement,
        child: PsiTreeElement,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::ChildRemoval(ChildRemoval {
            file,
            parent,
            child,
            phase: RsPsiTreeChangePhase::Before,
        }));
    }

    fn child_removed(&self, file: Option<FileId>, parent: PsiTreeElement, child: PsiTreeElement) {
        self.handle_event(RsPsiTreeChangeEvent::ChildRemoval(ChildRemoval {
            file,
            parent,
            child,
            phase: RsPsiTreeChangePhase::After,
        }));
    }

    fn before_children_change(
        &self,
        file: Option<FileId>,
        parent: PsiTreeElement,
        is_generic_change: bool,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::ChildrenChange(ChildrenChange {
            file,
            parent,
            is_generic_change,
            phase: RsPsiTreeChangePhase::Before,
        }));
    }

    fn children_changed(
        &self,
        file: Option<FileId>,
        parent: PsiTreeElement,
        is_generic_change: bool,
    ) {
        self.handle_event(RsPsiTreeChangeEvent::ChildrenChange(ChildrenChange {
            file,
            parent,
            is_generic_change,
            phase: RsPsiTreeChangePhase::After,
        }));
    }
}
