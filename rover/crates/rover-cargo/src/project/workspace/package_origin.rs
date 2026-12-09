//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/workspace/PackageOrigin.kt

/// The reason a package is in a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackageOrigin {
    /// The package comes from the standard library.
    Stdlib,
    /// The package is a part of our workspace.
    Workspace,
    /// External dependency of [`PackageOrigin::Workspace`] or other
    /// [`PackageOrigin::Dependency`] package.
    Dependency,
    /// External dependency of [`PackageOrigin::Stdlib`] or other
    /// [`PackageOrigin::StdlibDependency`] package.
    StdlibDependency,
}
