# Rover Mechanical Translation Conventions (Kotlin → Rust)

This document is the binding mechanical guide for porting **intellij-rust** Kotlin sources and tests to Rust. Hundreds of agents work in parallel on separate packages (Skeleton phase) and files (Body & Test Port phases), so **names, module paths, and signatures must be 100% deterministic**: an agent must be able to reference an item in a package that has not yet been written and get the exact path and signature right on the first try.

---

## 1. File Path & Module Path Mapping

### 1.1 Kotlin Path → Rust Crate & File Path
1. Look up the Kotlin source path (relative to `~/src/intellij-rust`) in `rover/plan/mapping_rules.json` using **longest prefix match**.
2. Convert the Kotlin filename to Rust `snake_case`:
   - `FooBarBaz.kt` → `foo_bar_baz.rs`
   - Acronyms collapse cleanly: `RsHTTPServer.kt` → `rs_http_server.rs`, `RsMIRBuilder.kt` → `rs_mir_builder.rs`, `RsPsiImplUtil.kt` → `rs_psi_impl_util.rs`.
   - If the resulting filename or any module segment is a Rust keyword (`as`, `async`, `await`, `box`, `const`, `crate`, `dyn`, `enum`, `extern`, `fn`, `for`, `if`, `impl`, `in`, `let`, `loop`, `match`, `mod`, `move`, `mut`, `pub`, `ref`, `return`, `self`, `static`, `struct`, `super`, `trait`, `try`, `type`, `unsafe`, `use`, `where`, `while`, `yield`, `macro`), append `_` (e.g., `impl.kt` → `impl_.rs`, `ref/` → `ref_`, `move/` → `move_`, `type/` → `type_`, `crate/` → `crate_`).
3. **Never create `mod.rs` files.** Always use Rust 2018+ module layout:
   - Module `foo::bar` in crate `rover-core` lives at `rover/crates/rover-core/src/foo/bar.rs`, with child submodules under `rover/crates/rover-core/src/foo/bar/`.
4. **Module traceability header**: Every ported file starts with one line:
   ```rust
   //! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ImplLookup.kt
   ```

### 1.2 Calling Another Package's Items (Deterministic Imports)
To import a Kotlin item `org.rust.<pkg>.<Item>` from another package:
1. Find the rule for `src/main/kotlin/org/rust/<pkg_path>/<File>.kt` in `rover/plan/mapping_rules.json` → `(target_crate, target_module)`.
2. Crate name converts `-` to `_`: `rover-core` → `rover_core`.
3. Every package module file (`<target_module>.rs`) **re-exports all public items** of its direct child file modules via `pub use self::<file_mod>::*;` (except where two files define colliding private helpers).
   - Therefore, any agent can import either via the package module path `rover_core::resolve::ImplLookup` OR the exact file module `rover_core::resolve::impl_lookup::ImplLookup`.
   - **Rule for Skeleton agents**: Every package's parent module file MUST `pub mod <file_stem>;` and `pub use self::<file_stem>::*;` for all public types, traits, constants, and functions declared in that package's files, matching Kotlin's flat package namespace!
4. For promoted cross-layer modules (`rover_base::colors`, `rover_base::settings`, `rover_core::import`, `rover_core::psi::completion_utils`, `rover_cargo::manifest_edit`), downstream crates also re-export them at their original logical path (`rover_ide::colors`, `rover_ide::settings`, `rover_ide::utils::import`, `rover_ide::completion`) so imports work naturally from either layer.

Example:
- Kotlin: `import org.rust.lang.core.types.infer.RsInferenceResult`
- Mapping rule: `src/main/kotlin/org/rust/lang/core/types/infer/` → crate `rover-core`, module `types::infer`
- Rust: `use rover_core::types::infer::RsInferenceResult;` (or `crate::types::infer::RsInferenceResult;` inside `rover-core`).

---

## 2. Item Naming & Idiomatic Translation Rules

### 2.1 Identifiers & Casing
- **Types, Traits, Enums, Enum Variants**: Preserve `UpperCamelCase` names verbatim (e.g., `RsInferenceResult`, `CrateDefMap`, `TyAdt`, `Mutability::Mutable` — Kotlin `SCREAMING_SNAKE` enum variants become `UpperCamelCase` in Rust: `Mutability.IMMUTABLE` → `Mutability::Immutable`, `Edition.EDITION_2021` → `Edition::Edition2021`).
- **Functions, Methods, Fields, Local Variables**: Convert `camelCase` → `snake_case` (e.g., `findCrateById` → `find_crate_by_id`, `isDeeplyEnabledByCfg` → `is_deeply_enabled_by_cfg`, `type` → `ty` or `type_` — see §2.10).
- **Constants & Statics**: `SCREAMING_SNAKE_CASE` verbatim (`DEFAULT_RECURSION_LIMIT`).
- **Boolean getters**: Kotlin `val isFoo: Boolean` → `fn is_foo(&self, ...) -> bool`; `val hasBar: Boolean` → `fn has_bar(&self, ...) -> bool`.
- **Property getters/setters**: Kotlin `val foo: T` → `fn foo(&self, ...) -> T` (or `pub foo: T` on plain data structs); `var foo: T` → `fn foo(&self)` + `fn set_foo(&mut self, value: T)`.

### 2.2 Classes, Data Classes, and Inheritance
- **Final / `data class`**: `#[derive(Debug, Clone, PartialEq, Eq, Hash)] pub struct Foo { ... }` (omit `Eq`/`Hash` if containing floats or non-hashable fields).
- **`open class` / `abstract class` with known closed subclasses** (within the same module/package): Prefer a Rust `enum` or composition (embed the base struct as a field `pub base: BaseData` + implement a shared trait).
- **`abstract class` with open implementations** (e.g., `RsLocalInspectionTool`, `RsElementBaseIntentionAction`, `RsQuickFix`): Translate to a **trait** with default methods + a helper state struct if needed.
- **Database parameter (`db: &RoverDb`)**: Kotlin classes that hold `val project: Project` or access `element.project` either:
  - Pass `db: &RoverDb` explicitly to methods on lightweight value/handle types (`PsiNode<N>`, `Ty`, `Crate`, `ModData`), OR
  - Hold `db: &'db RoverDb` on short-lived analysis contexts (`RsInferenceContext<'db>`, `ImplLookup<'db>`, `DefCollector<'db>`), OR
  - Hold `db: Weak<RoverDb>` / `Arc<RoverDb>` on long-lived services registered in `RoverDb`.
  - **Rule**: `db: &RoverDb` is ALWAYS the **first parameter** after `&self` (e.g., `fn resolve(&self, db: &RoverDb) -> Option<AnyRsElement>`), or the first parameter of free functions (`pub fn infer_types_in(db: &RoverDb, owner: &AnyRsInferenceContextOwner) -> Arc<RsInferenceResult>`).

### 2.3 `object` and `companion object`
- **Stateless `object Foo { fun bar() ... }`**: Unit struct `pub struct Foo;` with `impl Foo { pub fn bar(...) }` OR a module `pub mod foo { pub fn bar(...) }` when purely a namespace (prefer `pub struct Foo;` with inherent `impl Foo` so `Foo::bar(...)` matches Kotlin `Foo.bar(...)` 1-to-1!).
- **`companion object` on `class Foo`**: Inherent associated items (`pub const`, `pub fn`) directly inside `impl Foo { ... }`.
  - Kotlin `RsInferenceResult.EMPTY` → `RsInferenceResult::EMPTY` (or `RsInferenceResult::empty()`).
  - Kotlin `TypeInferenceOptions.DEFAULT` → `TypeInferenceOptions::default()` (implement `Default`).
- **Stateful singleton `object`** (e.g. caches or registries): `static FOO: LazyLock<...>` or a service registered on `RoverDb` (prefer `RoverDb` service so parallel tests remain isolated!).

### 2.4 Extension Functions & Extension Properties
Kotlin extension functions/properties (`fun RsFunction.isMain(): Boolean`, `val RsExpr.type: Ty`) translate deterministically by one of two rules:
1. **Same crate as the receiver type**: Add an extension trait `<FileStem>Ext` (e.g., `pub trait RsFunctionExt { fn is_main(&self, db: &RoverDb) -> bool; }`) implemented for the receiver type AND re-exported from the package module (`pub use self::rs_function::RsFunctionExt;`), OR add directly to the receiver's inherent `impl` if defined in the same module (`psi::ext`).
   - Specifically for **`rover-core::psi::ext`**: All 108 files in `psi/ext/RsFoo.kt` implement an extension trait `pub trait RsFooExt` (e.g., `RsFunctionExt`, `RsStructItemExt`, `RsPathExt`, `RsExprExt`) for `PsiNode<RsFoo>` (and/or inherent methods on `RsFooHandle`), all re-exported in `rover_core::psi::ext::*`! That way `use crate::psi::ext::*;` brings EVERY PSI extension method into scope just like Kotlin's `import org.rust.lang.core.psi.ext.*`!
2. **Different crate from the receiver type** (e.g., `rover-ide` extending `RsExpr`): Define an extension trait `<ModuleOrFeature>Ext` (e.g., `pub trait ExprUtilsExt`) and re-export it from the module, OR provide a free function `pub fn is_pure(db: &RoverDb, expr: &RsExpr) -> bool` when Kotlin already has a clear standalone name.

### 2.5 Top-Level Functions & Properties
- Kotlin top-level `fun foo(...)` in `File.kt` → `pub fn foo(...)` in `file.rs`, re-exported by the package module.
- Kotlin top-level `const val X` / `val X = ...` → `pub const X: ...` or `pub static X: LazyLock<...>`.

### 2.6 Nested & Inner Classes
- Kotlin `class Outer { class Inner { ... } }`:
  - Flatten to `OuterInner` only if unambiguous, OR place `pub struct Inner` in a sibling submodule `pub mod outer { pub struct Inner { ... } }` or directly alongside `Outer` as `pub struct Inner` when there is no name clash in the file.
  - **Deterministic rule**: For `sealed class Outer { class A : Outer(); class B : Outer() }`, ALWAYS translate to `pub enum Outer { A(OuterA), B(OuterB) }` (or tuple/struct variants directly: `Outer::A { ... }`), so pattern matching is `match x { Outer::A { .. } => ... }`!
  - For non-sealed nested helper classes (e.g., `CargoWorkspace.Package`, `CargoWorkspace.Target`, `CargoWorkspace.Edition`), export them in `rover_cargo::project::workspace` as `Package`, `Target`, `Edition` (and `pub type CargoPackage = Package;` if disambiguation is needed).

### 2.7 Sealed Hierarchies & Enums
- Kotlin `sealed class` / `sealed interface` → Rust `pub enum`.
  - If variants carry shared fields (e.g., `RsDiagnostic(val element, val endElement)`), either wrap in a struct `{ pub element: SyntaxNodePtr, pub end_element: Option<SyntaxNodePtr>, pub kind: RsDiagnosticKind }` (preferred — avoids duplicating shared fields across 100 variants!) or expose accessor methods on the enum.
- Kotlin `enum class` → Rust `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum`. Add methods in `impl MyEnum` for any Kotlin enum properties/methods.

### 2.8 Generics & Variance
- Kotlin `out T` (covariance) / `in T` (contravariance) → Rust generic parameter `T` (Rust handles variance automatically on immutable references `&T` / `Arc<T>`).
- Star projections `Foo<*>` → concrete non-generic trait object, erased enum, or `Foo<()>` depending on context (e.g., `RsPlaceholderStub<?>` → `RsPlaceholderStub` with no type parameter!).
- `reified T` inline functions (`descendantsOfType<RsExpr>()`) → generic Rust functions (`descendants_of_type::<RsExpr>(node)`).

### 2.9 Nullability & Option
- Kotlin `T?` → `Option<T>`.
- `a?.b?.c` → `a.and_then(|x| x.b()).and_then(|y| y.c())` or `?` inside a closure/function returning `Option<_>`.
- `a ?: default` → `a.unwrap_or(default)` / `a.unwrap_or_else(|| ...)`.
- `a ?: return` / `a ?: return null` → `let Some(a) = a else { return ... };`.
- **Never** translate `!!` to `.unwrap()` blindly; propagate `Option`/`Result` or use `.expect("invariant: ...")` ONLY when the invariant is structurally guaranteed.

### 2.10 Rust Keyword Collisions
- `type` → `ty` (for Rust types `Ty`) or `kind` / `type_` (for syntax/element types).
- `mod` → `mod_` or `module`.
- `ref` → `ref_` or `reference`.
- `impl` → `impl_`.
- `crate` → `crate_`.
- `match` → `match_`.
- `move` → `move_`.
- `in` → `in_`.
- `fn` → `func` / `fn_`.
- `self` → `self_`.

### 2.11 `lazy`, `cancelableLazy`, and Interior Caching
- Static/global `by lazy { ... }` → `std::sync::LazyLock<T>`.
- Per-struct `by lazy { ... }` → `std::sync::OnceLock<T>` (thread-safe, `Sync`).
- `by cancelableLazy { ... }` → `rover_base::stdext::CancellableOnceLock<T>` (retries on next call if interrupted by `Cancelled`!).

### 2.12 Exceptions & Error Handling
- Kotlin `RsResult<T, E>` → standard Rust `Result<T, E>`!
- Checked/unchecked Kotlin exceptions representing expected failures (e.g., `CargoMetadataException`, `CheckMatchException`, `ProcessCreationException`) → typed `thiserror::Error` enums returned via `Result<T, E>`.
- `ProcessCanceledException` → `rover_base::cancel::Cancelled` unwind via `check_canceled_current()`.
- `error("msg")` / `check(cond) { ... }` for impossible bugs → `tracing::error!` + fallback return (in analysis code, never crash the LSP server!) or `debug_assert!`.

### 2.13 Collections & Iteration
- `List<T>` / `MutableList<T>` → `Vec<T>` (or `Arc<[T]>` / `SmallVec<[T; 4]>` for immutable cached collections).
- `Set<T>` / `HashSet<T>` → `FxHashSet<T>` (`rustc_hash::FxHashSet`) or `IndexSet<T>` when deterministic iteration order matters (Kotlin's `LinkedHashSet` / `mutableSetOf` preserves insertion order — **use `IndexSet`/`IndexMap` whenever iteration order affects diagnostics, completion, or generated code!**).
- `Map<K, V>` / `HashMap<K, V>` → `FxHashMap<K, V>` (or `IndexMap<K, V>` when Kotlin uses `linkedMapOf`/`mutableMapOf` and order matters).
- `ConcurrentHashMap<K, V>` → `dashmap::DashMap<K, V>`.
- `Sequence<T>` → `impl Iterator<Item = T>` (lazy iterators; never eagerly collect unless required).
- `MultiMap<K, V>` → `FxHashMap<K, SmallVec<[V; 2]>>` or `rover_base::stdext::MultiMap<K, V>`.
- `String` (short identifiers/names) → `SmolStr` (stack-allocated up to 23 bytes, O(1) clone!).

### 2.14 `RsBundle` Messages & Logging
- Kotlin `RsBundle.message("inspection.Rust.Foo.description", arg0, arg1)` →
  ```rust
  rover_base::bundle::RsBundle::message("inspection.Rust.Foo.description", &[&arg0, &arg1])
  ```
- Kotlin `LOG.warn(...)` / `LOG.debug(...)` / `LOG.error(...)` → `tracing::warn!(...)`, `tracing::debug!(...)`, `tracing::error!(...)`. Never use `println!` (stdout is reserved for LSP JSON-RPC!).

---

## 3. PSI Interfaces, Mixins, and Element Types in Rust

In `intellij-rust`, every AST node has:
1. A Grammar-Kit generated interface (`RsStructItem`) and impl (`RsStructItemImpl`),
2. Optional `implements` marker interfaces (`RsNamedElement`, `RsGenericDeclaration`, `RsVisibilityOwner`, `RsOuterAttributeOwner`),
3. An optional hand-written mixin (`RsStructItemImplMixin`) and extension functions (`psi/ext/RsStructItem.kt`),
4. An optional stub (`RsStructItemStub`).

In Rover, this maps cleanly to **three layers with zero dynamic-dispatch bloat**:

1. **Syntax layer (`rover-syntax::generated::nodes`)**:
   - `pub struct RsStructItem(SyntaxNode);` implementing `AstNode`.
   - Generated child/token accessors directly on `RsStructItem`: `pub fn struct_token(&self) -> Option<SyntaxToken>`, `pub fn identifier(&self) -> Option<SyntaxToken>`, `pub fn type_parameter_list(&self) -> Option<RsTypeParameterList>`, `pub fn block_fields(&self) -> Option<RsBlockFields>`, etc.
   - `extends` hierarchies become enums: `pub enum RsExpr { LitExpr(RsLitExpr), PathExpr(RsPathExpr), CallExpr(RsCallExpr), ... }`, `pub enum RsPat { ... }`, `pub enum RsTypeReference { ... }`.
2. **Dual Stub/AST Handle (`rover-core::psi::PsiNode<N>`)**:
   - `pub struct PsiNode<N: AstNode>(PsiNodeRepr<N>);` where `PsiNodeRepr` is `Ast(N)` or `Stub { file_id: FileId, stub_id: StubId, _marker: PhantomData<N> }`.
   - Type aliases for convenience: `pub type RsStructItemPsi = PsiNode<RsStructItem>;` (or methods implemented on both `RsStructItem` and `PsiNode<RsStructItem>` via the semantic trait).
   - Stub-backed methods read from `db.file_stub(file_id).get(stub_id)` when in `Stub` mode and fall back to AST when in `Ast` mode — **never forcing AST load on stub-only paths**.
3. **Semantic Traits & Mixins (`rover-core::psi::ext`)**:
   - Every Kotlin PSI interface (`RsElement`, `RsNamedElement`, `RsQualifiedNamedElement`, `RsGenericDeclaration`, `RsVisibilityOwner`, `RsDocAndAttributeOwner`, `RsInferenceContextOwner`, `RsMod`, `RsItemElement`, `RsReferenceElement`, `RsPossibleMacroCall`, etc.) becomes a Rust **trait** in `rover_core::psi::ext`.
   - Polymorphic PSI values (like Kotlin `PsiElement`, `RsElement`, `RsNamedElement`, `RsItemElement`) are represented as **closed enum wrappers** (`AnyRsElement`, `AnyRsNamedElement`, `AnyRsItemElement`, `AnyRsInferenceContextOwner`, `AnyRsMod`) holding `PsiNode<SyntaxNode>` + `SyntaxKind` — **not** `Box<dyn RsElement>`! This keeps them `Clone + Eq + Hash + Send + Sync` and fast to match.
   - Every Kotlin `RsFooImplMixin` + `psi/ext/RsFoo.kt` maps to:
     - Trait impls (`impl RsNamedElement for PsiNode<RsStructItem>`, `impl RsGenericDeclaration for PsiNode<RsStructItem>`, ...)
     - Extension trait `pub trait RsStructItemExt { ... }` implemented for `PsiNode<RsStructItem>` (and `RsStructItem` where AST-only).

---

## 4. IntelliJ Platform & Dropped-Glue Replacements

| IntelliJ Platform / Dropped Pattern | Rover Replacement |
|---|---|
| `Project` | `&RoverDb` (or `Arc<RoverDb>`) |
| `project.service<MyService>()` / `val Project.crateGraph` | `db.crate_graph()` via `db.service::<CrateGraphService>()` |
| `plugin.xml` `<localInspection>`, `<intentionAction>`, `<annotator>`, `<completion.contributor>` | Explicit registration slices/registries in `rover-ide`: `ALL_ANNOTATORS`, `ALL_INSPECTIONS`, `ALL_INTENTIONS`, `ALL_COMPLETION_PROVIDERS` (deterministic order matching `rust-core.xml`!) |
| `CachedValuesManager.getCachedValue(el) { Result.create(v, deps) }` | `db.cached(CacheKey::new(NS, el.ptr()), Deps::RUST_STRUCTURE, \|\| compute(db, el))` |
| `ProjectCache` | `rover_db::cache::ProjectCache` |
| `project.rustPsiManager.rustStructureModificationTracker` | `Deps::RUST_STRUCTURE` / `db.revisions().rust_structure_rev()` |
| `PsiModificationTracker.MODIFICATION_COUNT` | `Deps::PSI_ANY` / `db.revisions().psi_rev()` |
| `RecursionManager.doPreventingRecursion(key, memoize) { ... }` | `rover_base::stdext::recursion_guard(key, \|\| ...)` |
| `UserDataHolderEx` / `Key.create<T>("...")` | `rover_base::user_data::Key<T>` + `node.root().user_data()` |
| `StubIndex.getElements(KEY, key, project, scope, cls)` | `db.stub_index_get(RS_IMPL_INDEX, &key, scope)` |
| `ProgressManager.checkCanceled()` | `rover_base::cancel::check_canceled_current()` |
| `WriteCommandAction` / `el.replace(newEl)` | `PsiEditor` / `PsiTransaction` recording `TextEdit`s |
| `MessageBus` / `Topic<Listener>` | `db.events().subscribe(...)` / `db.events().emit(...)` |
| `showBalloon` / `RsNotifications` | `rover_base::notifications::NotificationSink` |
| `RsJacksonSerializer` / `RsJacksonDeserializer` | `serde::{Serialize, Deserialize}` |
| `RsWslToolchain` checks | Omit (Zed runs `rover-lsp` natively inside remote WSL/SSH servers) |
| `CargoCommandConfiguration.workingDirectory` / `mergeWithDefault` | `CargoProject::working_directory()` & `rover_ide::runconfig::CargoRunConfig` |
| `RsBaseEditorRefactoringAction` | `rover_ide::framework::refactoring::RefactoringHandler` |
| `DelayedBackgroundableProcessIndicator` | `CancellationToken` + progress callback in `rover_base::task_queue` |
| `RsDiagnostic.addToHolder(holder)` / `CompilerFeature` fixes | `rover-core` builds `RsDiagnostic` carrying `FixDescriptor`; `rover-ide::annotator::diagnostic_fixes` attaches `LocalQuickFix`es into `RsAnnotationHolder` |
| `Processors.collectCompletionVariants` | `rover_ide::completion::variants_collector::collect_completion_variants` (resolve processors stay in `rover_core::resolve::processors`) |
| `ide.annotator.format.parseParameters` | `rover_core::macros::builtin::format_parser::parse_parameters` |

---

## 5. Worked Kotlin → Rust Translation Examples

### Example 1: PSI Extension + Caching + Nullability

**Kotlin** (`src/main/kotlin/org/rust/lang/core/psi/ext/RsTraitItem.kt`):
```kotlin
val RsTraitItem.isAuto: Boolean
    get() {
        val stub = greenStub
        return stub?.isAuto ?: (auto != null)
    }

val RsTraitItem.langAttribute: String?
    get() = queryAttributes.langAttribute
```

**Rust** (`rover/crates/rover-core/src/psi/ext/rs_trait_item.rs`):
```rust
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTraitItem.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTraitItem;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::RsDocAndAttributeOwnerExt;

pub trait RsTraitItemExt {
    fn is_auto(&self, db: &RoverDb) -> bool;
    fn lang_attribute(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl RsTraitItemExt for PsiNode<RsTraitItem> {
    fn is_auto(&self, db: &RoverDb) -> bool {
        if let Some(stub) = self.green_stub(db) {
            return stub.is_auto;
        }
        self.syntax_node(db).auto_token().is_some()
    }

    fn lang_attribute(&self, db: &RoverDb) -> Option<SmolStr> {
        self.query_attributes(db).lang_attribute()
    }
}
```

### Example 2: Sealed Class + Type Folding

**Kotlin** (`src/main/kotlin/org/rust/lang/core/types/infer/TypeInference.kt`):
```kotlin
sealed class Adjustment : TypeFoldable<Adjustment> {
    abstract val target: Ty
    class NeverToAny(override val target: Ty) : Adjustment()
    class Deref(override val target: Ty, val overloaded: Mutability?) : Adjustment()
}
```

**Rust** (`rover/crates/rover-core/src/types/infer/type_inference.rs`):
```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Adjustment {
    NeverToAny { target: Ty },
    Deref { target: Ty, overloaded: Option<Mutability> },
}

impl Adjustment {
    pub fn target(&self) -> &Ty {
        match self {
            Adjustment::NeverToAny { target } | Adjustment::Deref { target, .. } => target,
        }
    }
}

impl TypeFoldable for Adjustment {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Self {
        match self {
            Adjustment::NeverToAny { target } => Adjustment::NeverToAny {
                target: target.fold_with(folder),
            },
            Adjustment::Deref { target, overloaded } => Adjustment::Deref {
                target: target.fold_with(folder),
                overloaded: *overloaded,
            },
        }
    }
}
```

### Example 3: Cached Query with Recursion Guard

**Kotlin**:
```kotlin
val RsInferenceContextOwner.selfInferenceResult: RsInferenceResult
    get() = CachedValuesManager.getCachedValue(this) {
        val inferred = inferTypesIn(this)
        CachedValueProvider.Result.create(inferred, project.rustPsiManager.rustStructureModificationTracker)
    }
```

**Rust**:
```rust
pub fn self_inference_result(
    db: &RoverDb,
    owner: &AnyRsInferenceContextOwner,
) -> Arc<RsInferenceResult> {
    let key = CacheKey::new(CacheNs::TypeInference, owner.ptr());
    db.cached(key, Deps::RUST_STRUCTURE.with_file(owner.file_id()), || {
        infer_types_in(db, owner)
    })
}
```

---

## 6. Test Conversion Rules & Worked Example

### 6.1 Mechanical Rules
1. **File location**: Follow `rover/plan/mapping_rules.json` (all ported tests live in `rover-tests/tests/<suite>/<module>/<test_file>.rs`, declared in `tests/<suite>.rs` and its module tree).
2. **Test class → module + `#[test]` functions**:
   - Each Kotlin test class `class RsFooTest : RsResolveTestBase()` becomes a Rust module file `rs_foo_test.rs`.
   - Each `@Test fun \`test foo bar\`()` becomes `#[test] fn test_foo_bar()`.
   - Remove backticks; replace spaces/punctuation in test names with `_` (lowercase `snake_case`, ensuring uniqueness within the file).
3. **JUnit annotations → `RsTestBase` builder calls**:
   - `@MockEdition(Edition.EDITION_2021)` → `.edition(Edition::Edition2021)`
   - `@MockAdditionalCfgOptions("foo", "bar = \"baz\"")` → `.cfg_options(&["foo", "bar = \"baz\""])`
   - `@MockCargoFeatures("feat_a")` → `.cargo_features(&["feat_a"])`
   - `@ProjectDescriptor(WithStdlibRustProjectDescriptor::class)` → `.descriptor(ProjectDescriptor::WithStdlib)`
   - `@WithExperimentalFeatures(RsExperiments.PROC_MACROS)` → `.experimental_feature(RsExperiments::PROC_MACROS, true)`
   - `@CheckTestmarkHit(NameResolutionTestmarks.SelfInUse::class)` → `.check_testmark_hit(&NameResolutionTestmarks::SELF_IN_USE)`
   - `@WithDisabledMacroExpansion` → `.disabled_macro_expansion()`
   - `@Ignore` / `expect<AssertionError>` → `#[ignore = "..."]` or `#[should_panic]` ONLY if the upstream Kotlin test itself had `@Ignore` or `expect`! Never ignore a test to paper over a bug.
4. **Triple-quoted Kotlin fixtures (`"""...""".trimIndent()`)** → Rust raw strings `r#"..."#` (the harness automatically strips leading/trailing indentation matching `trimIndent()`!).
5. **Preserve ALL markers verbatim**: `/*caret*/`, `//^`, `//X`, `<selection>`, `<error descr="...">`, `<warning>`, `<hint text="..."/>`, `//- path/to/file.rs`.

### 6.2 Worked Test Conversion Example

**Kotlin** (`src/test/kotlin/org/rust/lang/core/resolve/RsResolveTest.kt`):
```kotlin
class RsResolveTest : RsResolveTestBase() {
    @MockEdition(Edition.EDITION_2021)
    fun `test function call`() = checkByCode("""
        fn foo() {}
         //X
        fn main() {
            foo();
          //^
        }
    """)

    fun `test stub only cross file`() = stubOnlyResolve("""
    //- main.rs
        mod bar;
        fn main() {
            bar::baz();
               //^ bar.rs
        }
    //- bar.rs
        pub fn baz() {}
    """)
}
```

**Rust** (`rover/crates/rover-tests/tests/core/resolve/rs_resolve_test.rs`):
```rust
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/RsResolveTest.kt

use rover_cargo::project::workspace::Edition;
use rover_test_harness::harness::RsResolveTestBase;

#[test]
fn test_function_call() {
    RsResolveTestBase::new()
        .edition(Edition::Edition2021)
        .check_by_code(r#"
            fn foo() {}
             //X
            fn main() {
                foo();
              //^
            }
        "#);
}

#[test]
fn test_stub_only_cross_file() {
    RsResolveTestBase::new().stub_only_resolve(r#"
    //- main.rs
        mod bar;
        fn main() {
            bar::baz();
               //^ bar.rs
        }
    //- bar.rs
        pub fn baz() {}
    "#);
}
```
