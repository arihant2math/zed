//! Resolution of module declarations and extern crates.

use super::*;

/// Looks up the file corresponding to the module designated by a module declaration item:
///
/// ```rust,ignore
/// // foo.rs
/// pub mod bar; // looks up `bar.rs` or `bar/mod.rs` in the same dir if `foo` is crate root,
///              // `foo/bar.rs` or `foo/bar/mod.rs` otherwise
///
/// pub mod nested {
///     pub mod baz; // looks up `nested/baz.rs` or `nested/baz/mod.rs` if `foo` is crate root,
///                  // `foo/nested/baz.rs` or `foo/nested/baz/mod.rs` otherwise
/// }
/// ```
///
/// A module without a body is loaded from an external file, by default with the same name as
/// the module, plus the `.rs` extension. When a nested sub-module is loaded from an external
/// file, it is loaded from a subdirectory path that mirrors the module hierarchy.
///
/// See <https://github.com/rust-lang-nursery/reference/blob/master/src/items/modules.md>
pub fn process_mod_decl_resolve_variants(
    db: &RoverDb,
    mod_decl: &PsiNode<RsModDeclItem>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(containing_mod) = mod_decl.containing_mod(db) else {
        return false;
    };
    let Some(contextual_file) = mod_decl.contextual_file(db) else {
        return false;
    };
    let owned_directory = containing_mod.get_owned_directory(db, false);
    let original_file = contextual_file
        .original_file(db)
        .as_file()
        .and_then(RsFile::file_id);
    let contextual_rs_file = contextual_file.as_file();
    let in_mod_rs = contextual_rs_file.is_some_and(|file| file.is_mod_rs_file(db));
    let in_crate_root = OnceCell::new();
    let vfs = db.vfs();
    let rust_file = |file_id| RsFile::from_file_id(db, file_id).map(AnyRsElement::from);

    if let Some(explicit_path) = mod_decl.path_attribute(db) {
        // An explicit path is relative to the owned directory when the module is declared
        // in an inline module, and to the directory of the declaring file otherwise.
        let dir = if matches!(containing_mod, AnyRsMod::File(_)) {
            contextual_rs_file
                .and_then(|file| file.path(db))
                .and_then(|path| path.parent())
        } else {
            owned_directory.clone()
        };
        let Some(dir) = dir.and_then(|dir| vfs.find_file(&dir)) else {
            return false;
        };
        let Some(file) = dir.find_file_by_relative_path(&explicit_path.replace('\\', "/")) else {
            return false;
        };
        let Some(mod_) = RsFile::from_file_id(db, file.file_id()) else {
            return false;
        };
        let Some(name) = mod_decl.name(db) else {
            return false;
        };
        return processor.process_simple(&name, TYPES, mod_);
    }
    let Some(owned_directory) = owned_directory.and_then(|dir| vfs.find_file(&dir)) else {
        return false;
    };
    if mod_decl.is_local(db) {
        return false;
    }
    let Some(mod_decl_name) = mod_decl.reference_name(db) else {
        return false;
    };

    let file_name = |raw_name: &str| -> SmolStr {
        let file_name = name_without_extension(raw_name);
        // Handle case-insensitive file systems.
        if mod_decl_name.eq_ignore_ascii_case(file_name) {
            mod_decl_name.clone()
        } else {
            SmolStr::new(file_name)
        }
    };

    let (dirs, files): (Vec<_>, Vec<_>) = owned_directory
        .children()
        .into_iter()
        .partition(|it| it.is_directory());

    for file in &files {
        let raw_file_name = file.name();
        if Some(file.file_id()) == original_file || raw_file_name == MOD_RS_FILE {
            continue;
        }
        if processor.lazy(&file_name(&raw_file_name), TYPES, || {
            rust_file(file.file_id())
        }) {
            return true;
        }
    }

    for dir in &dirs {
        if let Some(mod_) = dir.find_child(MOD_RS_FILE)
            && processor.lazy(&dir.name(), TYPES, || rust_file(mod_.file_id()))
        {
            return true;
        }

        // Possible module files in subdirectories are not searched if the module declaration
        // is located in `mod.rs`.
        if in_mod_rs {
            NameResolutionTestmarks::MOD_RS_FILE.hit();
            continue;
        }

        // A submodule file of the crate root (e.g. `mod foo;` in `src/main.rs`) can be
        // located in the same directory as the parent module (`src/foo.rs`) or in `mod.rs` of
        // a subdirectory of the crate root directory (`src/foo/mod.rs`). Both cases are
        // handled above.
        if *in_crate_root.get_or_init(|| containing_mod.is_crate_root(db)) {
            NameResolutionTestmarks::CRATE_ROOT_MODULE.hit();
            continue;
        }

        if containing_mod.mod_name(db).as_deref() == Some(dir.name().as_str()) {
            for file in dir.children() {
                if file.is_directory() {
                    continue;
                }
                let raw_file_name = file.name();
                if raw_file_name == MOD_RS_FILE {
                    continue;
                }
                if processor.lazy(&file_name(&raw_file_name), TYPES, || {
                    rust_file(file.file_id())
                }) {
                    return true;
                }
            }
        }
    }

    false
}

/// IntelliJ's `FileUtil.getNameWithoutExtension`.
pub(super) fn name_without_extension(name: &str) -> &str {
    name.rfind('.').map_or(name, |index| &name[..index])
}

/// The variants of [`process_extern_crate_resolve_variants`] plus all renamings
/// `extern crate name as alias;`, see
/// <https://doc.rust-lang.org/reference/names/preludes.html#extern-prelude>
pub fn process_extern_prelude_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(info) = ctx.containing_mod_info() else {
        return false;
    };
    let entries = info
        .def_map
        .extern_prelude
        .read()
        .entries_with_names(processor.names());
    for (name, extern_crate) in entries {
        let Some(extern_crate_root) = info
            .def_map
            .get_def_map(extern_crate)
            .and_then(|def_map| def_map.root_as_rs_mod(db))
        else {
            continue;
        };
        if processor.process_simple(&name, TYPES, extern_crate_root) {
            return true;
        }
    }
    false
}

/// Processes the dependency crates (specified in `Cargo.toml`), and the crate itself unless in
/// completion.
pub fn process_extern_crate_resolve_variants(
    db: &RoverDb,
    element: &impl RsElement,
    is_completion: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    process_extern_crate_resolve_variants_with_self(
        db,
        element,
        is_completion,
        !is_completion,
        processor,
    )
}

pub fn process_extern_crate_resolve_variants_with_self(
    db: &RoverDb,
    element: &impl RsElement,
    is_completion: bool,
    with_self: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let crate_ = element.containing_crate(db);

    if with_self && processor.lazy("self", TYPES, || crate_.root_mod(db).map(Into::into)) {
        return true;
    }

    let mut explicit_deps_first = crate_.dependencies_with_cyclic();
    explicit_deps_first.sort_by_key(|it| match it.crate_.origin() {
        PackageOrigin::Workspace | PackageOrigin::Dependency => 0,
        PackageOrigin::Stdlib | PackageOrigin::StdlibDependency => 1,
    });

    let mut visited_deps = FxHashSet::default();
    for dependency in &explicit_deps_first {
        let dependency_crate = &dependency.crate_;
        let origin = dependency_crate.origin();
        let is_dependency_or_workspace =
            matches!(origin, PackageOrigin::Dependency | PackageOrigin::Workspace);
        if is_completion && !is_dependency_or_workspace {
            continue;
        }
        if origin == PackageOrigin::Stdlib && visited_deps.contains(&dependency.norm_name) {
            continue;
        }
        visited_deps.insert(dependency.norm_name.clone());

        let found = processor.lazy(&dependency.norm_name, TYPES, || {
            dependency_crate
                .root_mod_file()
                .and_then(|file_id| RsFile::from_file_id(db, file_id))
                .map(Into::into)
        });
        if found {
            return true;
        }
    }
    false
}

/// The root of the crate named by the single-segment `path`: a dependency, `crate` or the
/// crate `$crate` refers to.
pub fn find_dependency_crate_by_name_path(
    db: &RoverDb,
    context: &impl RsElement,
    path: &PsiNode<RsPath>,
) -> Option<RsFile> {
    let reference_name = path.reference_name(db)?;
    match reference_name.as_str() {
        MACRO_DOLLAR_CRATE_IDENTIFIER => path.resolve_dollar_crate_identifier(db)?.root_mod(db),
        "crate" => match context.crate_root(db)? {
            AnyRsMod::File(file) => Some(RsFile::new(file)),
            AnyRsMod::ModItem(_) => None,
        },
        name => find_dependency_crate_by_name(db, context, name),
    }
}

pub fn find_dependency_crate_by_name(
    db: &RoverDb,
    context: &impl RsElement,
    name: &str,
) -> Option<RsFile> {
    pick_first_resolve_variant(db, Some(name), |it| {
        process_extern_crate_resolve_variants(db, context, false, it)
    })
    .and_then(|it| RsFile::from_psi_node(it.psi()))
}
