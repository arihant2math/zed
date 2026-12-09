# rover-core integration notes

Naming and shape decisions made while integrating the skeletons.

## MIR
- `MirBody` / `MirBasicBlock` stay traits (Kotlin interfaces), but `MirBasicBlock` is not
  dyn-compatible (`Clone + Eq + Hash`) and `MirBody` has an associated block type. Consumers
  (`mir::dataflow`, `mir::borrowck`, `mir::util`) take the concrete `MirBodyImpl` /
  `MirBasicBlockImpl` (the only implementations), e.g. `&MirBodyImpl`,
  `MirTerminator<MirBasicBlockImpl>`.
- `MirBasicBlockImpl` is already a shared handle; never wrap it in `Arc`.
- `java.util.BitSet` is `mir::dataflow::framework::BitSet` (there is no `rover_base` one):
  `bs[i] = v` is `set_to(i, v)`, `set(from, to)` is `set_range(from, to)`.
- Analyses implement `GenKillAnalysis` only; `Analysis<BitSet>` comes from the blanket impl.
- `MaybeUninitializedPlaces<'db>` stores `db` because the drop-flag helpers need it.
- `BasicBlocksBuilder::new(&mut self, unwind)` is the Kotlin `new()` method; construct the
  builder with `BasicBlocksBuilder::default()`.

## Resolve
- `Set<Namespace>` is `Namespaces` (bitflags), e.g. in `RsCodeFragmentFactory::create_path`.
- `RsResolveProcessorBase<ScopeEntry>` is `RsResolveProcessorBase<AnyScopeEntry>`.
- `RsResolveProcessorBase<DotExprResolveVariant>` uses the new closed enum
  `resolve::ref_::AnyDotExprResolveVariant` (`Field` | `Method`).
- `OverloadableBinaryOperator` as a value type is `psi::ext::AnyOverloadableBinaryOperator`.
- `KnownItems` is a cheap handle: pass it by value, never as `Arc<KnownItems>`.

## Crates
- `Crate` is a trait: borrowed parameters are `&dyn Crate`, owned values are `CrateRef`
  (`Arc<dyn Crate>`). Same for `&dyn CrateGraphService`.

## PSI / stubs
- `RsPathPsiOrStub`, `RsMetaItemPsiOrStub`, `RsMetaItemArgsPsiOrStub` are implemented for
  `PsiNode<RsPath>` / `PsiNode<RsMetaItem>` / `PsiNode<RsMetaItemArgs>` (in `psi::ext`) and for
  `RsStubNode<'_>` (in `stubs::stub_implementations`). `has_eq` / `value` of meta items live only
  on `RsMetaItemPsiOrStub` (removed from `RsMetaItemExt` to avoid ambiguous methods).
- `AnyRsMod` converts into `AnyRsItemsOwner` via `From`.
- `UnaryOperator` has a single definition in `types::consts::const_` (re-exported by
  `psi::ext` and `stubs::stub_implementations`); `RsConstContextKind` lives in `psi::ext`
  (re-exported by `utils::rs_diagnostic`).

## Macros
- `ProcMacroExpansionError` is defined once in `macros::proc` and re-exported by
  `macros::errors`.
- `RsMacroDataWithHash<*>` is `RsMacroDataWithHash<RsMacroData>`.
- `MacroExpander::expand_macro_as_text_with_err` takes `db: &RoverDb`; `BuiltinMacroExpander`
  uses the argument rather than its stored `Weak<RoverDb>`.
- `FragmentKind` round-trips through its ordinal (`From<FragmentKind> for u8`,
  `TryFrom<u8>`).

## Types
- `RsInferenceContext` does not own an `ImplLookup`, so `normalize`-style methods take the
  lookup explicitly; `ExtensionsRsTypeReferenceExt::norm_type_rs_inference_context` takes
  `(ctx, lookup)`.
- `RsInferenceData::get_binding_type` takes `db`.

## resolve2
- `PerNsHashMap` values hold `Weak<ModData>` for the containing and root modules (`ModData`
  owns the map).
