//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/icons/RsIcons.kt

use std::fmt;

use serde::{Deserialize, Serialize};

/// The base image of an icon; clients map these to their own icon sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IconKind {
    Rust,
    Cargo,
    RustFile,
    MainRs,
    ModRs,
    FinalMark,
    StaticMark,
    TestMark,
    DocsMark,
    FeatureCheckedMark,
    FeatureUncheckedMark,
    FeaturesSettings,
    Crate,
    Module,
    Trait,
    Struct,
    Union,
    Enum,
    TypeAlias,
    Impl,
    Function,
    Macro,
    Macro2,
    ProcMacro,
    Constant,
    MutStatic,
    Method,
    Attribute,
    MutArgument,
    MutBinding,
    Field,
    EnumVariant,
    MacroExpansion,
    VisibilitySort,
    Implemented,
    ImplementingMethod,
    OverridingMethod,
    RecursiveCall,
    Repl,
    CargoGenerate,
    WasmPack,
    Gear,
    GearOff,
    GearAnimated,
}

/// A modifier layered over the base image of an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IconBadge {
    Final,
    Static,
    Test,
    Abstract,
    /// The icon repeated twice with an offset, for groups of items.
    Multiple,
    /// Half-transparent.
    Grayed,
}

impl IconBadge {
    pub const ALL: [IconBadge; 6] = [
        IconBadge::Final,
        IconBadge::Static,
        IconBadge::Test,
        IconBadge::Abstract,
        IconBadge::Multiple,
        IconBadge::Grayed,
    ];

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct IconBadges(u8);

impl IconBadges {
    pub const EMPTY: IconBadges = IconBadges(0);

    pub const fn with(self, badge: IconBadge) -> IconBadges {
        IconBadges(self.0 | badge.bit())
    }

    pub const fn contains(self, badge: IconBadge) -> bool {
        self.0 & badge.bit() != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = IconBadge> {
        IconBadge::ALL
            .into_iter()
            .filter(move |badge| self.contains(*badge))
    }
}

impl fmt::Debug for IconBadges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsIcon {
    pub kind: IconKind,
    pub badges: IconBadges,
}

impl RsIcon {
    pub const fn new(kind: IconKind) -> RsIcon {
        RsIcon {
            kind,
            badges: IconBadges::EMPTY,
        }
    }

    pub const fn with_badge(self, badge: IconBadge) -> RsIcon {
        RsIcon {
            kind: self.kind,
            badges: self.badges.with(badge),
        }
    }

    pub const fn add_final_mark(self) -> RsIcon {
        self.with_badge(IconBadge::Final)
    }

    pub const fn add_static_mark(self) -> RsIcon {
        self.with_badge(IconBadge::Static)
    }

    pub const fn add_test_mark(self) -> RsIcon {
        self.with_badge(IconBadge::Test)
    }

    pub const fn add_abstract_mark(self) -> RsIcon {
        self.with_badge(IconBadge::Abstract)
    }

    pub const fn multiple(self) -> RsIcon {
        self.with_badge(IconBadge::Multiple)
    }

    pub const fn grayed(self) -> RsIcon {
        self.with_badge(IconBadge::Grayed)
    }
}

impl From<IconKind> for RsIcon {
    fn from(kind: IconKind) -> RsIcon {
        RsIcon::new(kind)
    }
}

/// Icons that are used by various plugin components.
pub struct RsIcons;

impl RsIcons {
    // Logos

    pub const RUST: RsIcon = RsIcon::new(IconKind::Rust);
    pub const CARGO: RsIcon = RsIcon::new(IconKind::Cargo);

    // File types

    pub const RUST_FILE: RsIcon = RsIcon::new(IconKind::RustFile);
    pub const MAIN_RS: RsIcon = RsIcon::new(IconKind::MainRs);
    pub const MOD_RS: RsIcon = RsIcon::new(IconKind::ModRs);

    // Marks

    pub const FINAL_MARK: RsIcon = RsIcon::new(IconKind::FinalMark);
    pub const STATIC_MARK: RsIcon = RsIcon::new(IconKind::StaticMark);
    pub const TEST_MARK: RsIcon = RsIcon::new(IconKind::TestMark);
    pub const DOCS_MARK: RsIcon = RsIcon::new(IconKind::DocsMark);
    pub const FEATURE_CHECKED_MARK: RsIcon = RsIcon::new(IconKind::FeatureCheckedMark);
    pub const FEATURE_UNCHECKED_MARK: RsIcon = RsIcon::new(IconKind::FeatureUncheckedMark);
    pub const FEATURE_CHECKED_MARK_GRAYED: RsIcon = RsIcons::FEATURE_CHECKED_MARK.grayed();
    pub const FEATURE_UNCHECKED_MARK_GRAYED: RsIcon = RsIcons::FEATURE_UNCHECKED_MARK.grayed();
    pub const FEATURES_SETTINGS: RsIcon = RsIcon::new(IconKind::FeaturesSettings);

    // Source code elements

    pub const CRATE: RsIcon = RsIcon::new(IconKind::Crate);
    pub const MODULE: RsIcon = RsIcon::new(IconKind::Module);

    pub const TRAIT: RsIcon = RsIcon::new(IconKind::Trait);
    pub const STRUCT: RsIcon = RsIcon::new(IconKind::Struct);
    pub const UNION: RsIcon = RsIcon::new(IconKind::Union);
    pub const ENUM: RsIcon = RsIcon::new(IconKind::Enum);
    pub const TYPE_ALIAS: RsIcon = RsIcon::new(IconKind::TypeAlias);
    pub const IMPL: RsIcon = RsIcon::new(IconKind::Impl);
    pub const FUNCTION: RsIcon = RsIcon::new(IconKind::Function);
    pub const MACRO: RsIcon = RsIcon::new(IconKind::Macro);
    pub const MACRO2: RsIcon = RsIcon::new(IconKind::Macro2);
    pub const PROC_MACRO: RsIcon = RsIcon::new(IconKind::ProcMacro);

    pub const CONSTANT: RsIcon = RsIcon::new(IconKind::Constant);
    pub const MUT_STATIC: RsIcon = RsIcon::new(IconKind::MutStatic);
    pub const STATIC: RsIcon = RsIcons::MUT_STATIC.add_final_mark();

    pub const METHOD: RsIcon = RsIcon::new(IconKind::Method);
    pub const ASSOC_FUNCTION: RsIcon = RsIcons::FUNCTION.add_static_mark();
    pub const ASSOC_CONSTANT: RsIcon = RsIcons::CONSTANT.add_static_mark();
    pub const ASSOC_TYPE_ALIAS: RsIcon = RsIcons::TYPE_ALIAS.add_static_mark();

    pub const ABSTRACT_METHOD: RsIcon = RsIcons::METHOD.add_abstract_mark();
    pub const ABSTRACT_ASSOC_FUNCTION: RsIcon =
        RsIcons::FUNCTION.add_abstract_mark().add_static_mark();
    pub const ABSTRACT_ASSOC_CONSTANT: RsIcon =
        RsIcons::CONSTANT.add_abstract_mark().add_static_mark();
    pub const ABSTRACT_ASSOC_TYPE_ALIAS: RsIcon =
        RsIcons::TYPE_ALIAS.add_abstract_mark().add_static_mark();

    pub const ATTRIBUTE: RsIcon = RsIcon::new(IconKind::Attribute);
    pub const MUT_ARGUMENT: RsIcon = RsIcon::new(IconKind::MutArgument);
    pub const ARGUMENT: RsIcon = RsIcons::MUT_ARGUMENT.add_final_mark();
    pub const MUT_BINDING: RsIcon = RsIcon::new(IconKind::MutBinding);
    pub const BINDING: RsIcon = RsIcons::MUT_BINDING.add_final_mark();

    pub const FIELD: RsIcon = RsIcon::new(IconKind::Field);
    pub const ENUM_VARIANT: RsIcon = RsIcon::new(IconKind::EnumVariant);

    // Structure view

    pub const MACRO_EXPANSION: RsIcon = RsIcon::new(IconKind::MacroExpansion);
    pub const VISIBILITY_SORT: RsIcon = RsIcon::new(IconKind::VisibilitySort);

    // Gutter

    pub const IMPLEMENTED: RsIcon = RsIcon::new(IconKind::Implemented);
    pub const IMPLEMENTING_METHOD: RsIcon = RsIcon::new(IconKind::ImplementingMethod);
    pub const OVERRIDING_METHOD: RsIcon = RsIcon::new(IconKind::OverridingMethod);
    pub const RECURSIVE_CALL: RsIcon = RsIcon::new(IconKind::RecursiveCall);

    // Repl

    pub const REPL: RsIcon = RsIcon::new(IconKind::Repl);

    pub const CARGO_GENERATE: RsIcon = RsIcon::new(IconKind::CargoGenerate);
    pub const WASM_PACK: RsIcon = RsIcon::new(IconKind::WasmPack);

    // Progress

    pub const GEAR: RsIcon = RsIcon::new(IconKind::Gear);
    pub const GEAR_OFF: RsIcon = RsIcon::new(IconKind::GearOff);
    pub const GEAR_ANIMATED: RsIcon = RsIcon::new(IconKind::GearAnimated);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layered_icons() {
        assert_eq!(RsIcons::STATIC.kind, IconKind::MutStatic);
        assert!(RsIcons::STATIC.badges.contains(IconBadge::Final));
        assert_eq!(
            RsIcons::ABSTRACT_ASSOC_FUNCTION
                .badges
                .iter()
                .collect::<Vec<_>>(),
            [IconBadge::Static, IconBadge::Abstract]
        );
        assert!(RsIcons::FUNCTION.badges.is_empty());
        assert_eq!(
            RsIcons::FUNCTION.add_test_mark().multiple(),
            RsIcons::FUNCTION.multiple().add_test_mark()
        );
        assert_ne!(RsIcons::FUNCTION.add_test_mark(), RsIcons::FUNCTION);
    }
}
