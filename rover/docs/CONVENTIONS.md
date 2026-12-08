# Rover Mechanical Translation Conventions (Kotlin → Rust)

This document is the binding mechanical guide for porting **intellij-rust** Kotlin sources and tests to Rust. Hundreds of agents work in parallel on separate packages (Skeleton phase) and files (Body & Test Port phases), so **names, module paths, and signatures must be 100% deterministic**: an agent must be able to reference an item in a package that has not yet been written and get the exact path and signature right on the first try.

---

## 1. File Path & Module Path Mapping

### 1.1 Kotlin Path → Rust Crate & File Path
1. Look up the Kotlin source path (relative to `~/src/intellij-rust`) in `rover/plan/mapping_rules.json` using **longest prefix match** (each `"port"` rule specifies `("crate", "module")`).
2. Convert the Kotlin filename (and any relative subdirectories when `prefix` ends with `/`) to Rust `snake_case`:
   - `FooBarBaz.kt` → `foo_bar_baz.rs`
   - Acronyms collapse cleanly: `RsHTTPServer.kt` → `rs_http_server.rs`, `RsMIRBuilder.kt` → `rs_mir_builder.rs`, `RsPsiImplUtil.kt` → `rs_psi_impl_util.rs`.
   - If the resulting filename or any module segment is a Rust keyword (`as`, `async`, `await`, `box`, `const`, `crate`, `dyn`, `enum`, `extern`, `fn`, `for`, `if`, `impl`, `in`, `let`, `loop`, `match`, `mod`, `move`, `mut`, `pub`, `ref`, `return`, `self`, `static`, `struct`, `super`, `trait`, `try`, `type`, `unsafe`, `use`, `where`, `while`, `yield`, `macro`), append `_` (e.g., `impl.kt` → `impl_.rs`, `ref/` → `ref_`, `move/` → `move_`, `type/` → `type_`, `crate/` → `crate_`).
3. **Exact path formula (matching `~/port/tools/expand.py`)**:
   - For both directory rules (`prefix` ending with `/`) and single-file rules (`prefix` ending with `.kt`), the Rust file path is:
     `rover/crates/<crate>/src/<module_segs>/<rel_dir_segs>/<snake_stem>.rs`
   - Its parent package module file is:
     `rover/crates/<crate>/src/<module_segs>/<rel_dir_segs>.rs` (or `src/lib.rs` if `<module_segs>` is empty).
4. **Never create `mod.rs` files.** Always use Rust 2018+ module layout:
   - Module `foo::bar` in crate `rover-core` lives at `rover/crates/rover-core/src/foo/bar.rs`, with child submodules under `rover/crates/rover-core/src/foo/bar/`.
   - Every library crate in `rover/` uses standard `src/lib.rs`.
5. **Mandatory traceability header**: Every ported file (including files written in Phase 0 foundation tasks `F02`–`F14`) MUST start with one line per Kotlin source file it implements:
   ```rust
   //! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ImplLookup.kt
   ```
   `expand.py` scans these exact headers to determine which Kotlin files are already claimed.

### 1.2 Calling Another Package's Items (Deterministic Imports & Glob Collision Rule)
To import a Kotlin item `org.rust.<pkg>.<Item>` from another package:
1. Find the rule for `src/main/kotlin/org/rust/<pkg_path>/<File>.kt` in `rover/plan/mapping_rules.json` → `("crate", "module")`.
2. Crate name converts `-` to `_`: `rover-core` → `rover_core`.
3. Every package module file (`<module>.rs`) declares `pub mod <file_stem>;` and re-exports all public API items of its direct child file modules via `pub use self::<file_stem>::*;` — **subject to the Glob Collision Rule**:
   - **Keep non-API helpers private**: File-internal constants and helpers (`SERVICE_NAME`, `LOG`, `MOCK`, internal `Context`, `get_context`, `ErrorCode`) MUST be file-private (`const`/`fn`) or `pub(crate)`, never `pub`-exported via globs.
   - **Explicit re-exports on same-package name clashes**: Whenever two files in the same package export a public item with the same name (e.g., `rover-core::macros::MacroExpander` in `macro_expander.rs` vs `macro_expansion.rs`, `rover-core::utils::evaluation::ConstExpr`, `rover-core::psi::ext::QueryAttributes`), the package module file MUST use explicit `pub use self::<file_stem>::{ItemA, ItemB};` lists for the clashing files instead of `pub use self::<file_stem>::*;`.
   - Callers can then import via the package path `rover_core::resolve::ImplLookup` OR the exact file module `rover_core::resolve::impl_lookup::ImplLookup`.
4. Promoted cross-layer modules (`rover_base::colors`, `rover_base::settings`, `rover_core::import`, `rover_core::psi::completion_utils`, `rover_cargo::manifest_edit`) are re-exported at their original logical path in downstream crates (`rover_ide::colors`, `rover_ide::settings`, `rover_ide::utils::import`, `rover_ide::completion`).

Example:
- Kotlin: `import org.rust.lang.core.types.infer.RsInferenceResult`
- Mapping rule: `src/main/kotlin/org/rust/lang/core/types/infer/` → `crate = "rover-core"`, `module = "types::infer"`
- Rust: `use rover_core::types::infer::RsInferenceResult;` (or `crate::types::infer::RsInferenceResult;` inside `rover-core`).

---

## 2. Item Naming & Idiomatic Translation Rules

Every rule below gives **one deterministic translation** (no arbitrary "OR" choices) so parallel agents agree without seeing each other's code.

### 2.1 Identifiers & Casing
- **Types, Traits, Enums, Enum Variants**: Preserve `UpperCamelCase` names verbatim. Kotlin `SCREAMING_SNAKE` enum variants become `UpperCamelCase`: `Mutability.IMMUTABLE` → `Mutability::Immutable`, `Edition.EDITION_2021` → `Edition::Edition2021`.
- **Functions, Methods, Fields, Local Variables**: Convert `camelCase` → `snake_case` (`findCrateById` → `find_crate_by_id`, `isDeeplyEnabledByCfg` → `is_deeply_enabled_by_cfg`). Apply §2.10 strictly on Rust keyword collisions.
- **Constants & Statics**: `SCREAMING_SNAKE_CASE` verbatim (`DEFAULT_RECURSION_LIMIT`).
- **Boolean getters**: Kotlin `val isFoo: Boolean` → `fn is_foo(&self, ...) -> bool`; `val hasBar: Boolean` → `fn has_bar(&self, ...) -> bool`.
- **Property getters/setters**: Kotlin `val foo: T` → `fn foo(&self, ...) -> T` (or `pub foo: T` on plain `data class` structs); `var foo: T` → `fn foo(&self)` + `fn set_foo(&mut self, value: T)`.

### 2.2 Classes, Data Classes, and Database Parameter (`db: &RoverDb`)
- **Final / `data class`**: `#[derive(Debug, Clone, PartialEq, Eq, Hash)] pub struct Foo { ... }` (omit `Eq`/`Hash` if containing floats or non-hashable fields).
- **`open class` / `abstract class` with closed subclasses** (same module): Rust `enum` or composition (`pub base: BaseData` + shared trait).
- **`abstract class` with open implementations** (`RsLocalInspectionTool`, `RsElementBaseIntentionAction`, `RsQuickFix`): Rust **trait** with default methods.
- **Database parameter (`db: &RoverDb`)**: ALWAYS pass `db: &RoverDb` (never invent a `Project` type alias!).
  - Lightweight handles (`PsiNode<N>`, `Ty`, `Crate`, `ModData`): pass `db: &RoverDb` as the **first parameter after `&self`** (`fn resolve(&self, db: &RoverDb) -> Option<AnyRsElement>`), or the **first parameter** of free functions (`pub fn infer_types_in(db: &RoverDb, owner: &AnyRsInferenceContextOwner) -> Arc<RsInferenceResult>`).
  - Short-lived analysis contexts (`RsInferenceContext<'db>`, `ImplLookup<'db>`, `DefCollector<'db>`): store `pub db: &'db RoverDb`.
  - Long-lived `RoverDb` services: store `Weak<RoverDb>` or receive `db: &RoverDb` on method calls.

### 2.3 `object` and `companion object`
- **Stateless `object Foo { fun bar() ... }`**: ALWAYS translate to a unit struct `pub struct Foo;` with inherent `impl Foo { pub fn bar(...) }` (never `pub mod foo`), so `Foo::bar(...)` matches Kotlin `Foo.bar(...)` 1-to-1.
- **`companion object` on `class Foo`**: Inherent associated items (`pub const`, `pub fn`) directly inside `impl Foo { ... }`.
  - Kotlin `RsInferenceResult.EMPTY` → `RsInferenceResult::empty()` (or `RsInferenceResult::EMPTY` if `const`).
  - Kotlin `TypeInferenceOptions.DEFAULT` → `TypeInferenceOptions::default()` (implement `Default`).
- **Stateful singleton `object`**: Register as a service on `RoverDb` (so parallel tests remain isolated!) or `static FOO: LazyLock<...>` only if truly immutable/process-global.

### 2.4 Extension Functions & Extension Properties
- **Always use `<FileStem>Ext` traits** for Kotlin extension functions/properties on a receiver type (e.g., extensions on `RsFunction` in `RsFunction.kt` → `pub trait RsFunctionExt { fn is_main(&self, db: &RoverDb) -> bool; }` implemented for `PsiNode<RsFunction>` and re-exported by the package module).
- Specifically for **`rover-core::psi::ext`**: All 108 files in `psi/ext/RsFoo.kt` define `pub trait RsFooExt` implemented for `PsiNode<RsFoo>` and re-exported in `rover_core::psi::ext::*`, so `use crate::psi::ext::*;` brings every PSI extension method into scope identically to Kotlin's `import org.rust.lang.core.psi.ext.*`.
- If a single Kotlin file extends multiple distinct receiver types (`RsExpr` and `RsPat`), name the traits `<FileStem><Receiver>Ext` (e.g., `ExprUtilsRsExprExt`) or split per receiver type cleanly in the same file, all re-exported by the package module.

### 2.5 Top-Level Functions & Properties
- Kotlin top-level `fun foo(...)` in `File.kt` → `pub fn foo(...)` in `file.rs`, re-exported by the package module.
- Kotlin top-level `const val X` / `val X = ...` → `pub const X: ...` or `pub static X: LazyLock<...>`.

### 2.6 Nested & Inner Classes
- **Sealed hierarchy**: `sealed class Outer { class A : Outer(); class B : Outer() }` → ALWAYS `pub enum Outer { A(...), B(...) }` (or wrapper struct `{ <shared fields>, pub kind: OuterKind }` per §2.7).
- **Non-sealed nested helper classes**: Export directly in the same module without prefix when unambiguous (e.g. `CargoWorkspace.Package` → `rover_cargo::project::workspace::Package`, `Target`, `Edition`). Prefix with `Outer` (`OuterInner`) only when another class in the same package has the same short name.

### 2.7 Sealed Hierarchies & Enums
- Kotlin `sealed class` / `sealed interface` with **no shared fields** → `pub enum Name { VariantA(...), ... }`.
- Kotlin `sealed class` with **shared fields** (e.g., `RsDiagnostic(val element, val endElement)`) → ALWAYS a wrapper struct `{ pub element: NodeKey, pub end_element: Option<NodeKey>, pub kind: RsDiagnosticKind }` holding a `pub enum <Name>Kind`. Never duplicate shared fields across every variant.
- Kotlin `enum class` → `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum Name`.

### 2.8 Generics & Variance
- Kotlin `out T` / `in T` → Rust generic `T`.
- Star projections `Foo<*>` → concrete non-generic type or erased enum (`RsPlaceholderStub<?>` → `RsPlaceholderStub`).
- `reified T` inline functions (`descendantsOfType<RsExpr>()`) → generic Rust functions (`descendants_of_type::<RsExpr>(node)`).

### 2.9 Nullability & Option
- Kotlin `T?` → `Option<T>`.
- `a?.b?.c` → `a.and_then(|x| x.b()).and_then(|y| y.c())` or `?`.
- `a ?: default` → `a.unwrap_or(default)` / `a.unwrap_or_else(|| ...)`.
- `a ?: return` → `let Some(a) = a else { return ... };`.
- **Never** translate `!!` to `.unwrap()` blindly; propagate `Option`/`Result` or use `.expect("invariant: ...")` ONLY when the invariant is structurally guaranteed.

### 2.10 Rust Keyword Collisions (Strict 1-to-1 Rule)
**ALWAYS append `_`** to any Kotlin identifier (function, method, field, parameter, variable, module, filename) that collides with a Rust keyword — **never invent ad-hoc synonyms**:
- `type` → `type_` (use `ty` ONLY when the Kotlin identifier is literally named `ty`!)
- `mod` → `mod_`
- `ref` → `ref_`
- `fn` → `fn_`
- `impl` → `impl_`
- `crate` → `crate_`
- `match` → `match_`
- `move` → `move_`
- `in` → `in_`
- `self` → `self_`
- `super` → `super_`
- `loop` → `loop_`
- `where` → `where_`
- `async` → `async_`
- `await` → `await_`
- `dyn` → `dyn_`
- `try` → `try_`
- `macro` → `macro_`

### 2.11 `lazy`, `cancelableLazy`, and Interior Caching
- Static/global `by lazy { ... }` → `std::sync::LazyLock<T>`.
- Per-struct `by lazy { ... }` → `std::sync::OnceLock<T>`.
- `by cancelableLazy { ... }` → `rover_base::stdext::CancellableOnceLock<T>` (uses RAII drop guard so unwinding on `Cancelled` leaves it uninitialized for retry!).

### 2.12 Exceptions & Error Handling
- Kotlin `RsResult<T, E>` → `Result<T, E>`.
- Expected failure exceptions (`CargoMetadataException`, `CheckMatchException`, `ProcessCreationException`) → `thiserror::Error` enums returned via `Result<T, E>`.
- `ProcessCanceledException` → `rover_base::cancel::Cancelled` unwind via `check_canceled_current()`.
- `error("msg")` / `check(cond)` for impossible bugs → `tracing::error!` + fallback return (never crash `rover-lsp`!) or `debug_assert!`.

### 2.13 Collections & Iteration
- `List<T>` / `MutableList<T>` → `Vec<T>` (or `Arc<[T]>` / `SmallVec<[T; 4]>` for immutable cached collections).
- `Set<T>` / `HashSet<T>` → `FxHashSet<T>`, or `IndexSet<T>` whenever iteration order affects diagnostics, completion, or generated code (Kotlin's `mutableSetOf`/`LinkedHashSet` preserves insertion order!).
- `Map<K, V>` / `HashMap<K, V>` → `FxHashMap<K, V>`, or `IndexMap<K, V>` when Kotlin uses `mutableMapOf`/`linkedMapOf` and order matters.
- `ConcurrentHashMap<K, V>` → `dashmap::DashMap<K, V>`.
- `Sequence<T>` → `impl Iterator<Item = T>`.
- `MultiMap<K, V>` → `FxHashMap<K, SmallVec<[V; 2]>>` or `rover_base::stdext::MultiMap<K, V>`.
- Short identifiers/names → `SmolStr`.

### 2.14 `RsBundle` Messages & Logging
- Kotlin `RsBundle.message("key", arg0, arg1)` → `rover_base::bundle::RsBundle::message("key", &[&arg0, &arg1])`.
- Kotlin `LOG.warn(...)` / `LOG.debug(...)` / `LOG.error(...)` → `tracing::warn!(...)` / `tracing::debug!(...)` / `tracing::error!(...)`. Never use `println!` (stdout is reserved for LSP JSON-RPC!).

### 2.15 Kotlin Default Parameters (269 Functions)
Rust has no default parameter values. Follow this deterministic rule:
1. The **canonical Rust function ALWAYS takes the full Kotlin parameter list** in the exact same order, with defaultable parameters typed as their concrete type (or `Option<T>` when Kotlin defaults to `null`):
   - Kotlin: `fun foo(x: RsExpr, isStrict: Boolean = false, lookup: ImplLookup? = null)`
   - Rust: `pub fn foo(db: &RoverDb, x: &PsiNode<RsExpr>, is_strict: bool, lookup: Option<&ImplLookup<'_>>)`
2. Only when a function has **>10 call sites** using all default values, Skeleton MAY also declare a convenience wrapper named `<fn_name>_default` delegating to the full function (e.g., `pub fn foo_default(db: &RoverDb, x: &PsiNode<RsExpr>)`).

### 2.16 Kotlin Function Overloading (527 Same-File Overloads)
Rust has no ad-hoc function overloading in the same scope. Follow this deterministic disambiguation order:
1. **Different receiver types** (extension functions): Each receiver gets its own trait impl (no rename needed!).
2. **Same-file overloads differing by parameter type**: Append `_<first_differing_param_type_snake>` to every overloaded variant (e.g., `resolve(path: RsPath)` vs `resolve(ty: RsTypeReference)` → `resolve_rs_path`, `resolve_rs_type_reference`). If one overload is clearly the primary general form (e.g. `process(el: AnyRsElement)` vs `process(file: RsFile)`), keep the general name only if unambiguous; otherwise suffix both consistently.
3. **Same-file overloads differing by parameter count/name with identical types**: Append `_by_<extra_param_name>` or `_with_<extra_param_name>` (e.g., `find_by_name`, `find_by_id`).

---

## 3. PSI Interfaces, Stub-Aware Accessors, Mixins, and Core Types

In Rover, IntelliJ-Rust's AST/PSI/Stub hierarchy maps cleanly to **three layers with zero dynamic-dispatch bloat**:

1. **Syntax layer (`rover-syntax::generated::nodes`)**:
   - `pub struct RsStructItem(SyntaxNode);` implementing `AstNode`.
   - Generated child/token accessors directly on `RsStructItem` using **zero-alloc `AstChildren<N>` iterators** for repeated children (`fn outer_attr_list(&self) -> AstChildren<RsOuterAttr>`, `fn block_fields(&self) -> Option<RsBlockFields>`, `fn identifier(&self) -> Option<SyntaxToken>`).
   - `extends` hierarchies become enums (`RsExpr`, `RsPat`, `RsTypeReference`, etc.).
2. **Dual Stub/AST Handle (`rover-core::psi::PsiNode<N>`) & Generated Stub-Aware Accessors (`rover-core::psi::generated_accessors`)**:
   - `pub struct PsiNode<N: AstNode>(PsiNodeRepr<N>);` where `PsiNodeRepr` is:
     - `Ast(N)`
     - `Stub { file_id: FileId, stub_id: StubId, ptr: SyntaxNodePtr }`
   - **Canonical `NodeKey` Identity**: `PsiNode::node_key(&self) -> NodeKey` returns `NodeKey { tree_id, ptr }`. `PartialEq`, `Eq`, and `Hash` on `PsiNode<N>` and every `AnyRs*` enum compare `NodeKey` strictly — so `PsiNode::Ast(x) == PsiNode::Stub(x)` and hashes identically **without `&RoverDb`**.
   - **Stub-Aware Child Accessors**: `rover-grammar-gen --out-psi-accessors` generates `fn <child>(&self, db: &RoverDb) -> Option<PsiNode<RsChild>>` and `fn <child>_list(&self, db: &RoverDb) -> Vec<PsiNode<RsChild>>` on `PsiNode<RsFoo>` for all 176 stubbed rules. In `Stub` mode, these iterate `db.file_stub(file_id)` children directly (ZERO AST load!); in `Ast` mode, they wrap `SyntaxNode` children.
   - Calling `.syntax(db)` transparently upgrades to AST and enforces `AstLoadGuard`.
3. **Semantic Traits & Mixins (`rover-core::psi::ext`)**:
   - Every Kotlin PSI interface (`RsElement`, `RsNamedElement`, `RsQualifiedNamedElement`, `RsGenericDeclaration`, `RsVisibilityOwner`, `RsDocAndAttributeOwner`, `RsInferenceContextOwner`, `RsMod`, `RsItemElement`, `RsReferenceElement`, `RsPossibleMacroCall`, etc.) is a Rust **trait** in `rover_core::psi::ext`.
   - Polymorphic PSI values (`AnyRsElement`, `AnyRsNamedElement`, `AnyRsItemElement`, `AnyRsInferenceContextOwner`, `AnyRsMod`) are **closed enums** wrapping `PsiNode<SyntaxNode>` + `SyntaxKind` (`Clone + Eq + Hash + Send + Sync`).
   - Every Kotlin `psi/ext/RsFoo.kt` defines `pub trait RsFooExt` implemented for `PsiNode<RsFoo>` and re-exported in `rover_core::psi::ext::*`.
4. **Arc-Interned Core Semantic Types (`rover-core::types`, pinned in `F11c`)**:
   - `pub struct Ty(triomphe::Arc<TyData>)` with precomputed `TypeFlags` and cached `u64` hash (`O(1)` clone, fast-path `Eq`/`Hash`). Same `Arc` wrapper pattern for `Const`.

---

## 4. IntelliJ Platform & Dropped-Glue Replacements

| IntelliJ Platform / Dropped Pattern | Rover Replacement |
|---|---|
| `Project` | `db: &RoverDb` (never `type Project`) |
| `project.service<MyService>()` / `val Project.crateGraph` | `db.crate_graph()` via `db.service::<CrateGraphService>()` |
| `plugin.xml` `<localInspection>`, `<intentionAction>`, `<annotator>`, `<completion.contributor>` | Explicit registration slices in `rover-ide`: `ALL_ANNOTATORS`, `ALL_INSPECTIONS`, `ALL_INTENTIONS`, `ALL_COMPLETION_PROVIDERS` (order matching `META-INF/rust-core.xml`!) |
| `CachedValuesManager.getCachedValue(el) { Result.create(v, deps) }` | `db.cached(CacheKey::new(NS, el.node_key()), Deps::RUST_STRUCTURE.with_tree(el.tree_id()), \|\| compute(db, el))` |
| `ProjectCache` | `rover_db::cache::ProjectCache` |
| `project.rustPsiManager.rustStructureModificationTracker` | `Deps::RUST_STRUCTURE` / `db.revisions().rust_structure_rev()` |
| `PsiModificationTracker.MODIFICATION_COUNT` | `Deps::PSI_ANY` / `db.revisions().psi_rev()` |
| `DumbService.isDumb(project)` | `db.is_dumb_mode()` |
| `RecursionManager.doPreventingRecursion(key, memoize) { ... }` | `rover_base::stdext::recursion_guard(key, \|\| ...)` (RAII unwind-safe) |
| `UserDataHolderEx` / `Key.create<T>("...")` | `rover_base::user_data::Key<T>` + `node.root().user_data()` |
| `StubIndex.getElements(KEY, key, project, scope, cls)` | `db.stub_index_get(RS_IMPL_INDEX, &key, scope)` |
| `ProgressManager.checkCanceled()` | `rover_base::cancel::check_canceled_current()` |
| `WriteCommandAction` / `el.replace(newEl)` / `addAfter` / `delete` | `SyntaxEditor` (`rover-syntax`) + `PsiTransaction` (`rover-db::edit`) |
| `MessageBus` / `Topic<Listener>` | `db.events().subscribe(...)` / `db.events().emit(...)` |
| `showBalloon` / `RsNotifications` / `ide/notifications/Utils.kt` | `rover_base::notifications::NotificationSink` |
| `CargoIcons.*` / `RsIcons.*` | `rover_base::icons::IconKind` |
| `RsJacksonSerializer` / `RsJacksonDeserializer` | `serde::{Serialize, Deserialize}` |
| `RsWslToolchain` checks | Omit (Zed runs `rover-lsp` natively inside remote WSL/SSH servers) |
| `CargoCommandConfigurationType` | Direct `CargoCommandConfiguration::new(...)` in `rover-ide::runconfig::command` |
| `RsBaseEditorRefactoringAction` | `rover_ide::framework::refactoring::RefactoringHandler` |
| `RsInPlaceVariableIntroducer` | `Editor` template placeholder API in `rover-ide::framework::editor` |
| `RsChangeSignatureDialog` / `CargoNewCrateDialog` UI hooks | `ChangeSignatureUi` / `CargoNewCrateUi` via `rover_ide::framework::refactoring::RefactoringUi` |
| `RsConsoleView.VIRTUAL_FILE_NAME` | `rover_ide::console::CONSOLE_VIRTUAL_FILE_NAME` |
| `DelayedBackgroundableProcessIndicator` | `CancellationToken` + progress callback in `rover_base::task_queue` |
| `RsDiagnostic.addToHolder(holder)` / `CompilerFeature` fixes | `rover-core` builds `RsDiagnostic` carrying `FixDescriptor`; `rover-ide::annotator::diagnostic_fixes` attaches `LocalQuickFix`es |
| `RsImportHelper.getTypeReferencesInfoFromTys` | `rover_core::import::rs_import_helper::RsImportHelper::get_type_references_info_from_tys` |
| `Processors.collectCompletionVariants` | `rover_ide::completion::variants_collector::collect_completion_variants` (resolve processors stay in `rover_core::resolve::processors`) |
| `ide.annotator.format.parseParameters` | `rover_core::macros::builtin::format_parser::parse_parameters` |

---

## 5. Worked Kotlin → Rust Translation Examples

### Example 1: PSI Extension + Stub-Aware Access + Nullability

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
pub struct Adjustment {
    pub target: Ty,
    pub kind: AdjustmentKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AdjustmentKind {
    NeverToAny,
    Deref { overloaded: Option<Mutability> },
}

impl TypeFoldable for Adjustment {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Self {
        Self {
            target: self.target.fold_with(folder),
            kind: self.kind.clone(),
        }
    }
}
```

### Example 3: Cached Query Keyed by `NodeKey` (Never Bare `TextRange`)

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
    let key = CacheKey::new(CacheNs::TypeInference, owner.node_key());
    db.cached(key, Deps::RUST_STRUCTURE.with_tree(owner.tree_id()), || {
        infer_types_in(db, owner)
    })
}
```

### Example 4: Chained / Nested PSI Mutations with `SyntaxEditor` + `PsiTransaction`

**Kotlin** (typical intention/quick-fix performing replace + addAfter + import):
```kotlin
val newExpr = factory.createExpression("foo($argText)")
val replaced = expr.replace(newExpr)
replaced.parent.addAfter(factory.createComma(), replaced)
RsImportHelper.importTypeReferencesFromTy(replaced, ty)
```

**Rust** (`rover-ide`):
```rust
// Phase 1: chained/nested tree edits via SyntaxEditor -> single non-overlapping TextEdit
let mut editor = SyntaxEditor::new(file.syntax(db));
let new_expr = factory.create_expression(&format!("foo({arg_text})"));
editor.replace(expr.syntax(db), new_expr.syntax().clone());
editor.insert_after(expr.syntax(db), factory.create_comma());
let edit = editor.finish_text_edit();

// Phase 2: commit if subsequent semantic import resolution needs the updated tree
let mut tx = PsiTransaction::new();
tx.add_file_edit(file.file_id(), edit);
tx.commit_to_db(db);

// Phase 3: re-resolve anchor in updated tree and record import edit
let updated_file = db.rust_file(file.file_id());
if let Some(updated_node) = updated_file.element_at_offset(db, expr_offset) {
    if let Some(import_edit) = rs_import_helper::import_type_references_from_ty(db, &updated_node, &ty) {
        tx.add_file_edit(file.file_id(), import_edit);
    }
}
```

---

## 6. Test Conversion Rules & Worked Example

### 6.1 Data-Driven JSON Corpus vs Hand-Porting
1. **91.7% Fully Literal Tests (`rover/testdata/intellij/*.json`)**: `rover/testdata/intellij/` already holds 11,576 extracted test methods (10,619 fully literal). Prefer running literal test suites through `rover_test_harness::json_runner` directly instead of hand-copying 163k LOC of Kotlin fixture strings into Rust raw strings!
2. **External Golden Fixtures (`~/src/intellij-rust/src/test/resources/`)**: Tests calling zero-arg `doTest()` load golden `.rs`/`.txt` files via `rover_test_harness::golden` (matching IntelliJ PSI/lexer/stub/MIR dump formats).
3. **Hand-Ported Tests (~8.3% non-literal tests & custom test bases)**: Follow `rover/plan/mapping_rules.json` into `rover-tests/tests/<suite>/<module>/<test_file>.rs`.

### 6.2 Mechanical Rules for Hand-Ported Tests
1. **Test class → module + `#[test]` functions**:
   - Each Kotlin test class `class RsFooTest : RsResolveTestBase()` becomes `rs_foo_test.rs`.
   - Each `@Test fun \`test foo bar\`()` becomes `#[test] fn test_foo_bar()`.
2. **JUnit annotations → `RsTestBase` builder calls**:
   - `@MockEdition(Edition.EDITION_2021)` → `.edition(Edition::Edition2021)`
   - `@MockAdditionalCfgOptions("foo", "bar = \"baz\"")` → `.cfg_options(&["foo", "bar = \"baz\""])`
   - `@MockCargoFeatures("feat_a")` → `.cargo_features(&["feat_a"])`
   - `@ProjectDescriptor(WithStdlibRustProjectDescriptor::class)` → `.descriptor(ProjectDescriptor::WithStdlib)`
   - `@MockRustcVersion("1.65.0")` → `.mock_rustc_version("1.65.0")`
   - `@MinRustcVersion("1.60.0")` / `@MaxRustcVersion("1.70.0")` → `.min_rustc_version("1.60.0")` / `.max_rustc_version("1.70.0")`
   - `@SkipTestWrapping` → `.skip_test_wrapping()`
   - `@WithDumbMode` → `.with_dumb_mode()`
   - `@WithExperimentalFeatures(...)` / `@WithoutExperimentalFeatures(...)` → `.experimental_feature(..., true)` / `.without_experimental_feature(...)`
   - `@WithExcludedPath("...")` → `.with_excluded_path("...")`
   - `@BothEditions` → `.both_editions()`
   - `@ExpandMacros(...)` / `@WithDisabledMacroExpansion` → `.expand_macros(...)` / `.disabled_macro_expansion()`
   - `@CheckTestmarkHit(...)` / `@CheckTestmarkNotHit(...)` → `.check_testmark_hit(...)` / `.check_testmark_not_hit(...)`
   - `@Ignore` / `expect<AssertionError>` → `#[ignore = "..."]` or `#[should_panic]` ONLY if the upstream Kotlin test itself had `@Ignore` or `expect`! Never ignore a test to paper over a bug.
3. **Triple-quoted Kotlin fixtures (`"""...""".trimIndent()`)** → Rust raw strings `r#"..."#`.
4. **Preserve ALL markers verbatim**: `/*caret*/`, `//^`, `//X`, `<selection>`, `<error descr="...">`, `<warning>`, `<hint text="..."/>`, `//- path/to/file.rs`.

### 6.3 Worked Test Conversion Example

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
