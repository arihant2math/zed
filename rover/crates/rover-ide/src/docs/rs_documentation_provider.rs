//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/docs/RsDocumentationProvider.kt

use std::cell::RefCell;
use std::sync::LazyLock;

use parking_lot::RwLock;
use rover_base::openapiext::Testmark;
use rover_base::openapiext::utils::UtilsStringExt;
use rover_base::stdext::collections::CollectionsIteratorExt;
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::util::AutoInjectedCrates;
use rover_core::crate_::{CrateGraphServiceExt, CrateRef};
use rover_core::doc::psi::RsDocComment;
use rover_core::doc::{
    RsDocPipelineRsDocAndAttributeOwnerExt, RsDocPipelineRsDocCommentExt, RsDocRenderMode,
};
use rover_core::presentation::{PresentationInfoExt, TypeRenderingExt, UtilsExt};
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsNode,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsDocAndAttributeOwner, AnyRsFieldDecl, AnyRsGenericDeclaration,
    AnyRsQualifiedNamedElement, Item, PsiElementSyntaxElementExt, QueryAttributes,
    RsAbstractableExt, RsAbstractableOwner, RsArrayTypeExt, RsConstantExt, RsDocAndAttributeOwner,
    RsDocAndAttributeOwnerExt, RsElementExt, RsFunctionExt, RsGenericDeclaration,
    RsGenericDeclarationExt, RsMacroExt, RsModExt, RsNamedElement, RsPathExt, RsQualifiedName,
    RsRefLikeTypeExt, RsReferenceElement, RsReferenceElementBase, RsTraitRefExt,
    RsTypeParameterExt, RsTypeParameterListExt, RsTypeReferenceExt, RsUnsafetyOwner, RsVisibility,
    RsVisibilityOwner, RsVisible,
};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_file::RsFile;
use rover_core::resolve::Namespaces;
use rover_core::resolve::ref_::RsPathReferenceImplExt;
use rover_core::types::ExtensionsRsPatBindingExt;
use rover_core::types::ty::TyPrimitive;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayType, RsAssocTypeBinding, RsConstParameter, RsConstant, RsEnumVariant, RsFnPointerType,
    RsFunction, RsImplItem, RsLifetimeParamBounds, RsLifetimeParameter, RsMacro2, RsMetaItem,
    RsModItem, RsNamedFieldDecl, RsPatBinding, RsPath, RsPathType, RsPolybound, RsRefLikeType,
    RsRetType, RsTraitItem, RsTraitRef, RsTupleType, RsTypeAlias, RsTypeArgumentList,
    RsTypeParamBounds, RsTypeParameter, RsTypeParameterList, RsTypeQual, RsTypeReference,
    RsValueParameter, RsValueParameterList, RsVariadic, RsWherePred,
};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rustc_hash::FxHashSet;

const PSI_ELEMENT_PROTOCOL: &str = "psi_element://";

const DEFINITION_START: &str = "<div class='definition'><pre>";
const DEFINITION_END: &str = "</pre></div>";
const CONTENT_START: &str = "<div class='content'>";
const CONTENT_END: &str = "</div>";

/// Quick documentation, quick navigation info and external documentation links of Rust
/// elements.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDocumentationProvider;

impl RsDocumentationProvider {
    pub const STD_DOC_HOST: &'static str = "https://doc.rust-lang.org";

    /// The HTML quick documentation of `element`, `None` if there is nothing to show.
    pub fn generate_doc(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        _original_element: Option<&SyntaxElement>,
    ) -> Option<String> {
        let mut buffer = String::new();
        match psi_of(element) {
            Some(psi) => {
                if let Some(parameter) = psi.cast::<RsTypeParameter>() {
                    definition(&mut buffer, |buffer| {
                        self.generate_doc_rs_type_parameter(db, &parameter, buffer)
                    });
                } else if let Some(parameter) = psi.cast::<RsConstParameter>() {
                    definition(&mut buffer, |buffer| {
                        self.generate_doc_rs_const_parameter(db, &parameter, buffer)
                    });
                } else if let Some(owner) = AnyRsDocAndAttributeOwner::from_psi_node(psi.clone()) {
                    self.generate_doc_rs_doc_and_attribute_owner(db, &owner, &mut buffer);
                } else if let Some(binding) = psi.cast::<RsPatBinding>() {
                    definition(&mut buffer, |buffer| {
                        self.generate_doc_rs_pat_binding(db, &binding, buffer)
                    });
                } else if let Some(path) = psi.cast::<RsPath>() {
                    self.generate_doc_rs_path(db, &path, &mut buffer);
                } else {
                    self.generate_custom_doc(db, element, &mut buffer);
                }
            }
            None => self.generate_custom_doc(db, element, &mut buffer),
        }
        (!buffer.is_empty()).then_some(buffer)
    }

    /// The short HTML description of `element` shown on hover with a modifier pressed.
    pub fn get_quick_navigate_info(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        _original_element: Option<&SyntaxElement>,
    ) -> Option<String> {
        let psi = psi_of(element)?;
        let mut buffer = String::new();
        if let Some(binding) = psi.cast::<RsPatBinding>() {
            self.generate_doc_rs_pat_binding(db, &binding, &mut buffer);
        } else if let Some(parameter) = psi.cast::<RsTypeParameter>() {
            self.generate_doc_rs_type_parameter(db, &parameter, &mut buffer);
        } else if let Some(parameter) = psi.cast::<RsConstParameter>() {
            self.generate_doc_rs_const_parameter(db, &parameter, &mut buffer);
        } else if psi.kind() == SyntaxKind::CONSTANT || AnyRsMod::can_cast(psi.raw_kind()) {
            push_quick_documentation_text(db, &psi, &mut buffer);
        } else if AnyRsItemElement::can_cast(psi.raw_kind()) || psi.kind() == SyntaxKind::MACRO {
            let owner = AnyRsDocAndAttributeOwner::from_psi_node(psi)?;
            header(db, &owner, &mut buffer);
            owner.signature(db, &mut buffer);
        } else if AnyRsNamedElement::can_cast(psi.raw_kind()) {
            push_quick_documentation_text(db, &psi, &mut buffer);
        } else {
            return None;
        }
        Some(buffer)
    }

    /// Passes every doc comment of `file` to `sink`, for rendered documentation view.
    pub fn collect_doc_comments(
        &self,
        db: &RoverDb,
        file: &RsFile,
        mut sink: impl FnMut(PsiNode<RsDocComment>),
    ) {
        for node in file.syntax_node(db).syntax().descendants() {
            if let Some(comment) = RsDocComment::cast(node) {
                sink(PsiNode::new(comment));
            }
        }
    }

    fn generate_doc_rs_doc_and_attribute_owner(
        &self,
        db: &RoverDb,
        element: &AnyRsDocAndAttributeOwner,
        buffer: &mut String,
    ) {
        definition(buffer, |buffer| {
            header(db, element, buffer);
            element.signature(db, buffer);
        });
        let mut text =
            element.documentation_as_html(db, &element.psi(), RsDocRenderMode::QuickDocPopup);
        if text.as_deref().is_none_or(str::is_empty)
            && let Some(abstractable) = AnyRsAbstractable::from_psi_node(element.psi())
            && abstractable.owner(db).is_trait_impl()
        {
            // Show documentation of the corresponding trait item if own documentation is empty
            let Some(super_element) = abstractable.super_item(db) else {
                return;
            };
            text = super_element.documentation_as_html(
                db,
                &super_element.psi(),
                RsDocRenderMode::QuickDocPopup,
            );
        }
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return;
        };
        buffer.push('\n');
        content(buffer, |buffer| buffer.push_str(&text));
    }

    fn generate_doc_rs_pat_binding(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsPatBinding>,
        buffer: &mut String,
    ) {
        let Some(presentation_info) = element.presentation_info(db) else {
            return;
        };
        let type_ = element
            .type_(db)
            .render(
                db,
                None,
                usize::MAX,
                "<unknown>",
                "<anonymous>",
                "'<unknown>",
                "<unknown>",
                "{integer}",
                "{float}",
                &FxHashSet::default(),
                true,
                false,
                true,
                true,
            )
            .escaped();
        if let Some(presentation_type) = &presentation_info.type_ {
            buffer.push_str(presentation_type);
        }
        buffer.push(' ');
        b(buffer, |buffer| buffer.push_str(&presentation_info.name));
        buffer.push_str(": ");
        buffer.push_str(&type_);
    }

    fn generate_doc_rs_type_parameter(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsTypeParameter>,
        buffer: &mut String,
    ) {
        let Some(name) = element.name(db) else {
            return;
        };
        buffer.push_str("type parameter ");
        b(buffer, |buffer| buffer.push_str(&name));
        let type_bounds = RsTypeParameterExt::bounds(element, db);
        if !type_bounds.is_empty() {
            type_bounds
                .iter()
                .join_to_with_buffer(buffer, " + ", ": ", "", |bound, buffer| {
                    bound.generate(db, buffer)
                });
        }
        if let Some(type_reference) = element.type_reference(db) {
            type_reference.generate_with(db, buffer, " = ", "");
        }
    }

    fn generate_doc_rs_const_parameter(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsConstParameter>,
        buffer: &mut String,
    ) {
        let Some(name) = element.name(db) else {
            return;
        };
        buffer.push_str("const parameter ");
        b(buffer, |buffer| buffer.push_str(&name));
        if let Some(type_reference) = element.type_reference(db) {
            type_reference.generate_with(db, buffer, ": ", "");
        }
        if let Some(expr) = element.expr(db) {
            expr.generate_with(db, buffer, " = ", "");
        }
    }

    /// The documentation of a primitive type, taken from `primitive_docs.rs` of `std`.
    fn generate_doc_rs_path(&self, db: &RoverDb, element: &PsiNode<RsPath>, buffer: &mut String) {
        let Some(primitive) = TyPrimitive::from_path(db, element, true, None) else {
            return;
        };
        let Some(primitive_docs) = self.find_file_in_std_crate(db, "primitive_docs.rs") else {
            return;
        };
        let name = primitive.name();
        let Some(item) = find_doc_item(db, &primitive_docs, |attributes| {
            attributes.has_attribute_with_value(db, "rustc_doc_primitive", name)
                // BACKCOMPAT: Rust 1.71. Before it, primitives were marked with
                // `#[doc(primitive = "primitive_name")]`
                || attributes.has_attribute_with_key_value(db, "doc", "primitive", name)
        }) else {
            return;
        };

        definition(buffer, |builder| {
            builder.push_str(AutoInjectedCrates::STD);
            builder.push('\n');
            builder.push_str("primitive type ");
            b(builder, |builder| builder.push_str(name));
        });
        let text =
            item.documentation_as_html(db, &element.upcast(), RsDocRenderMode::QuickDocPopup);
        content(buffer, |buffer| {
            buffer.push_str(text.as_deref().unwrap_or_default())
        });
    }

    /// The documentation of a keyword, taken from `keyword_docs.rs` of `std`.
    fn generate_custom_doc(&self, db: &RoverDb, element: &SyntaxElement, buffer: &mut String) {
        if !element.is_keyword_like(db) {
            return;
        }
        let Some(keyword_docs) = self.find_file_in_std_crate(db, "keyword_docs.rs") else {
            return;
        };
        let keyword_name = element.text();
        let Some(item) = find_doc_item(db, &keyword_docs, |attributes| {
            attributes.has_attribute_with_key_value(db, "doc", "keyword", &keyword_name)
        }) else {
            return;
        };

        definition(buffer, |builder| {
            builder.push_str(AutoInjectedCrates::STD);
            builder.push('\n');
            builder.push_str("keyword ");
            b(builder, |builder| builder.push_str(&keyword_name));
        });
        // Keyword pages live at the root of `std`, so relative links are resolved against the
        // crate root page of `std`.
        let context = std_crate(db)
            .and_then(|crate_| crate_.root_mod(db))
            .map_or_else(|| item.psi(), |root| root.psi_node().upcast());
        let text = item.documentation_as_html(db, &context, RsDocRenderMode::QuickDocPopup);
        content(buffer, |buffer| {
            buffer.push_str(text.as_deref().unwrap_or_default())
        });
    }

    /// The element a documentation link refers to: either an `RsQualifiedName` link or a path
    /// resolved in the context of `context`.
    pub fn get_documentation_element_for_link(
        &self,
        db: &RoverDb,
        link: &str,
        context: &SyntaxElement,
    ) -> Option<SyntaxElement> {
        let element = psi_of(context)
            .and_then(AnyRsElement::from_psi_node)
            .or_else(|| {
                let parent = PsiNode::new(RsNode::from(context.parent()?));
                AnyRsElement::from_psi_node(parent)
            })?;
        let target = match RsQualifiedName::from_string(link) {
            None => RsCodeFragmentFactory::new(db)
                .create_path(
                    link,
                    &element,
                    PathParsingMode::Type,
                    Namespaces::TYPES_N_VALUES,
                )?
                .reference(db)?
                .resolve_type_alias_to_impl(db)?
                .psi(),
            Some(qualified_name) => qualified_name.find_psi_element(db, &element)?.psi(),
        };
        Some(SyntaxElement::Node(target.syntax(db)))
    }

    /// The URLs of the external documentation of `element` at `doc.rust-lang.org` or the
    /// configured documentation host of dependencies.
    pub fn get_url_for(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        _original_element: Option<&SyntaxElement>,
    ) -> Vec<String> {
        let psi = psi_of(element);
        let owner = psi
            .clone()
            .and_then(AnyRsDocAndAttributeOwner::from_psi_node);
        let named = psi
            .clone()
            .and_then(AnyRsQualifiedNamedElement::from_psi_node);
        let (qualified_name, origin) = match (owner, named) {
            (Some(owner), Some(named)) if self.has_external_documentation(db, &owner) => (
                RsQualifiedName::from_rs_qualified_named_element(db, &named),
                owner.containing_crate(db).origin(),
            ),
            _ => {
                let qualified_name = match &psi {
                    Some(psi) => RsQualifiedName::from_psi_element(db, psi),
                    None => keyword_qualified_name(db, element),
                };
                let Some(qualified_name) = qualified_name else {
                    return Vec::new();
                };
                (Some(qualified_name), PackageOrigin::Stdlib)
            }
        };

        let base_url = get_external_documentation_base_url();
        let page_prefix = match origin {
            PackageOrigin::Stdlib => RsDocumentationProvider::STD_DOC_HOST.to_owned(),
            PackageOrigin::Dependency | PackageOrigin::StdlibDependency => {
                let Some(pkg) = psi.and_then(|psi| psi.containing_cargo_package(db)) else {
                    return Vec::new();
                };
                // Packages without source don't have documentation at docs.rs
                if pkg.source().is_none() {
                    RsDocumentationProviderTestmarks::PKG_WITHOUT_SOURCE.hit();
                    return Vec::new();
                }
                format!("{base_url}{}/{}", pkg.name(), pkg.version())
            }
            PackageOrigin::Workspace => {
                RsDocumentationProviderTestmarks::NON_DEPENDENCY.hit();
                return Vec::new();
            }
        };

        let Some(page_path) = qualified_name.map(|it| it.to_url_path()) else {
            return Vec::new();
        };
        vec![format!("{page_prefix}/{page_path}")]
    }

    /// Shows the documentation of keywords like `self` or `super` themselves unless they are part
    /// of a path: then the documentation of the item the path refers to is wanted.
    pub fn get_custom_documentation_element(
        &self,
        db: &RoverDb,
        context_element: &SyntaxToken,
    ) -> Option<SyntaxElement> {
        let is_in_path = context_element
            .parent()
            .is_some_and(|parent| RsPath::can_cast(parent.kind()));
        let context_element = SyntaxElement::Token(context_element.clone());
        (context_element.is_keyword_like(db) && !is_in_path).then_some(context_element)
    }

    pub fn generate_rendered_doc(
        &self,
        db: &RoverDb,
        comment: &PsiNode<RsDocComment>,
    ) -> Option<String> {
        comment.documentation_as_html(db, RsDocRenderMode::InlineDocComment)
    }

    /// Whether `element` is documented at its external documentation host: it is neither
    /// `#[doc(hidden)]` nor private, and it is reachable through public modules.
    fn has_external_documentation(
        &self,
        db: &RoverDb,
        element: &AnyRsDocAndAttributeOwner,
    ) -> bool {
        // items with #[doc(hidden)] attribute don't have external documentation
        if element.query_attributes(db).is_doc_hidden(db) {
            RsDocumentationProviderTestmarks::DOC_HIDDEN.hit();
            return false;
        }

        // private items don't have external documentation
        if let Some(abstractable) = AnyRsAbstractable::from_psi_node(element.psi()) {
            match abstractable.owner(db) {
                RsAbstractableOwner::Trait(trait_) => {
                    return self.has_external_documentation(db, &trait_.into());
                }
                RsAbstractableOwner::Impl { impl_, is_inherent } => {
                    return if is_inherent {
                        abstractable.visibility(db) == RsVisibility::Public
                    } else {
                        impl_
                            .trait_ref(db)
                            .and_then(|trait_ref| trait_ref.resolve_to_trait(db))
                            .is_some_and(|trait_| {
                                self.has_external_documentation(db, &trait_.into())
                            })
                    };
                }
                RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => {}
            }
        } else if visibility(db, element).is_some_and(|it| it != RsVisibility::Public) {
            return false;
        }

        // macros without #[macro_export] are not public and don't have external documentation
        if let AnyRsDocAndAttributeOwner::Macro(macro_) = element {
            return RsDocumentationProviderTestmarks::NOT_EXPORTED_MACRO
                .hit_on_false(macro_.has_macro_export(db));
        }
        // TODO: take into account the real path of the item for the user, i.e. reexports,
        // instead of the path of the resolved item
        element.containing_mod(db).is_some_and(|mod_| {
            mod_.super_mods(db)
                .iter()
                .all(|super_mod| super_mod.is_public(db))
        })
    }

    /// The file `name` next to the crate root of `std`, or of `core` where newer
    /// toolchains keep it and `std` includes it from.
    fn find_file_in_std_crate(&self, db: &RoverDb, name: &str) -> Option<RsFile> {
        [AutoInjectedCrates::STD, AutoInjectedCrates::CORE]
            .into_iter()
            .find_map(|crate_name| {
                let root_mod = stdlib_crate(db, crate_name)?.root_mod(db)?;
                let vfs = db.vfs();
                let file = vfs.file(root_mod.file_id()?)?.parent()?.find_child(name)?;
                RsFile::from_file_id(db, file.file_id())
            })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsDocumentationProviderTestmarks;

impl RsDocumentationProviderTestmarks {
    pub const DOC_HIDDEN: Testmark = Testmark::new("DocHidden");
    pub const NOT_EXPORTED_MACRO: Testmark = Testmark::new("NotExportedMacro");
    pub const PKG_WITHOUT_SOURCE: Testmark = Testmark::new("PkgWithoutSource");
    pub const NON_DEPENDENCY: Testmark = Testmark::new("NonDependency");
}

pub const EXTERNAL_DOCUMENTATION_URL_SETTING_KEY: &str = "org.rust.external.doc.url";

const DEFAULT_EXTERNAL_DOCUMENTATION_URL: &str = "https://docs.rs/";

static EXTERNAL_DOCUMENTATION_URL: LazyLock<RwLock<String>> =
    LazyLock::new(|| RwLock::new(DEFAULT_EXTERNAL_DOCUMENTATION_URL.to_owned()));

thread_local! {
    static EXTERNAL_DOCUMENTATION_URL_OVERRIDE: RefCell<Option<String>> =
        const { RefCell::new(None) };
}

/// Sets the advanced setting [`EXTERNAL_DOCUMENTATION_URL_SETTING_KEY`].
pub fn set_external_documentation_url(url: String) {
    *EXTERNAL_DOCUMENTATION_URL.write() = url;
}

/// Returns the base URL used for creating external code and crate documentation links.
pub fn get_external_documentation_base_url() -> String {
    let url = EXTERNAL_DOCUMENTATION_URL_OVERRIDE
        .with_borrow(Clone::clone)
        .unwrap_or_else(|| EXTERNAL_DOCUMENTATION_URL.read().clone());
    if url.ends_with('/') {
        url
    } else {
        format!("{url}/")
    }
}

/// Runs `action` with `url` as the external documentation base URL of the current thread, so
/// that tests running in parallel do not observe each other's URLs.
pub fn with_external_documentation_base_url(url: &str, action: impl FnOnce()) {
    struct Restore(Option<String>);

    impl Drop for Restore {
        fn drop(&mut self) {
            let original = self.0.take();
            EXTERNAL_DOCUMENTATION_URL_OVERRIDE.set(original);
        }
    }

    let _restore = Restore(EXTERNAL_DOCUMENTATION_URL_OVERRIDE.replace(Some(url.to_owned())));
    action();
}

pub trait RsDocumentationProviderExt {
    /// Appends the HTML signature of the declaration, e.g. `pub fn <b>foo</b>(x: i32)`, with
    /// the lines of its where clause separated by `<br>`.
    fn signature(&self, db: &RoverDb, builder: &mut String);
}

impl<T: RsDocAndAttributeOwner + ?Sized> RsDocumentationProviderExt for T {
    fn signature(&self, db: &RoverDb, builder: &mut String) {
        let psi = self.psi();
        let raw_lines = if let Some(field) = psi.cast::<RsNamedFieldDecl>() {
            field
                .presentation_info(db)
                .map(|info| info.signature_text)
                .into_iter()
                .collect()
        } else if let Some(function) = psi.cast::<RsFunction>() {
            let mut buffer = String::new();
            push_modifiers(
                &mut buffer,
                &declaration_modifiers(db, &function.clone().into()),
            );
            push_name(db, &mut buffer, &psi);
            if let Some(type_parameter_list) = function.type_parameter_list(db) {
                type_parameter_list.generate(db, &mut buffer);
            }
            if let Some(value_parameter_list) = function.value_parameter_list(db) {
                value_parameter_list.generate(db, &mut buffer);
            }
            if let Some(ret_type) = function.ret_type(db) {
                ret_type.generate(db, &mut buffer);
            }
            let mut lines = vec![buffer];
            lines.extend(documentation_text(db, &function.where_preds(db)));
            lines
        } else if let Some(constant) = psi.cast::<RsConstant>() {
            let mut buffer = String::new();
            push_modifiers(
                &mut buffer,
                &declaration_modifiers(db, &constant.clone().into()),
            );
            push_name(db, &mut buffer, &psi);
            if let Some(type_reference) = constant.type_reference(db) {
                type_reference.generate_with(db, &mut buffer, ": ", "");
            }
            if let Some(expr) = constant.expr(db) {
                expr.generate_with(db, &mut buffer, " = ", "");
            }
            vec![buffer]
        } else if matches!(
            psi.kind(),
            SyntaxKind::STRUCT_ITEM
                | SyntaxKind::ENUM_ITEM
                | SyntaxKind::TRAIT_ITEM
                | SyntaxKind::TYPE_ALIAS
        ) {
            match (
                named_element_name(db, &psi),
                AnyRsItemElement::from_psi_node(psi.clone()),
                AnyRsGenericDeclaration::from_psi_node(psi.clone()),
            ) {
                (Some(name), Some(item), Some(declaration)) => {
                    let mut buffer = String::new();
                    push_modifiers(&mut buffer, &declaration_modifiers(db, &item));
                    b(&mut buffer, |buffer| buffer.push_str(&name));
                    if let Some(type_parameter_list) = declaration.type_parameter_list(db) {
                        type_parameter_list.generate(db, &mut buffer);
                    }
                    if let Some(type_reference) = psi
                        .cast::<RsTypeAlias>()
                        .and_then(|alias| alias.type_reference(db))
                    {
                        type_reference.generate_with(db, &mut buffer, " = ", "");
                    }
                    let mut lines = vec![buffer];
                    lines.extend(documentation_text(db, &declaration.where_preds(db)));
                    lines
                }
                _ => Vec::new(),
            }
        } else if psi.kind() == SyntaxKind::MACRO {
            let name = named_element_name(db, &psi).unwrap_or_default();
            vec![format!("macro <b>{name}</b>")]
        } else if let Some(macro_) = psi.cast::<RsMacro2>() {
            let mut buffer = String::new();
            push_modifiers(&mut buffer, &declaration_modifiers(db, &macro_.into()));
            push_name(db, &mut buffer, &psi);
            vec![buffer]
        } else if let Some(impl_) = psi.cast::<RsImplItem>() {
            declaration_text_rs_impl_item(db, &impl_)
        } else {
            Vec::new()
        };
        builder.push_str(&raw_lines.join("<br>"));
    }
}

/// Appends the lines locating the element: its module, or its impl or trait for members.
fn header(db: &RoverDb, owner: &AnyRsDocAndAttributeOwner, buffer: &mut String) {
    let raw_lines: Vec<String> = match owner {
        AnyRsDocAndAttributeOwner::NamedFieldDecl(field) => field
            .parent(db)
            .and_then(|parent| parent.parent(db))
            .and_then(AnyRsDocAndAttributeOwner::from_psi_node)
            .and_then(|owner| owner.presentable_qualified_name(db))
            .into_iter()
            .collect(),
        AnyRsDocAndAttributeOwner::StructItem(_)
        | AnyRsDocAndAttributeOwner::EnumItem(_)
        | AnyRsDocAndAttributeOwner::TraitItem(_)
        | AnyRsDocAndAttributeOwner::Macro(_)
        | AnyRsDocAndAttributeOwner::Macro2(_) => presentable_qualified_mod_name(db, owner)
            .into_iter()
            .collect(),
        _ => match AnyRsAbstractable::from_psi_node(owner.psi()) {
            Some(abstractable) => match abstractable.owner(db) {
                RsAbstractableOwner::Foreign | RsAbstractableOwner::Free => {
                    presentable_qualified_mod_name(db, owner)
                        .into_iter()
                        .collect()
                }
                RsAbstractableOwner::Impl { impl_, .. } => {
                    let mut lines: Vec<String> = presentable_qualified_mod_name(db, owner)
                        .into_iter()
                        .collect();
                    lines.extend(declaration_text_rs_impl_item(db, &impl_));
                    lines
                }
                RsAbstractableOwner::Trait(trait_) => declaration_text_rs_trait_item(db, &trait_),
            },
            None => owner.presentable_qualified_name(db).into_iter().collect(),
        },
    };
    buffer.push_str(&raw_lines.join("<br>"));
    if !raw_lines.is_empty() {
        buffer.push('\n');
    }
}

fn declaration_text_rs_impl_item(db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> Vec<String> {
    let Some(type_reference) = impl_.type_reference(db) else {
        return Vec::new();
    };

    let mut buffer = String::from("impl");
    if let Some(type_parameter_list) = impl_.type_parameter_list(db) {
        type_parameter_list.generate(db, &mut buffer);
    }
    buffer.push(' ');
    if let Some(trait_ref) = impl_.trait_ref(db) {
        trait_ref.generate(db, &mut buffer);
        buffer.push_str(" for ");
    }
    type_reference.generate(db, &mut buffer);
    let mut lines = vec![buffer];
    lines.extend(documentation_text(db, &impl_.where_preds(db)));
    lines
}

fn declaration_text_rs_trait_item(db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> Vec<String> {
    let Some(name) = trait_.presentable_qualified_name(db) else {
        return Vec::new();
    };
    let mut buffer = name;
    if let Some(type_parameter_list) = trait_.type_parameter_list(db) {
        type_parameter_list.generate(db, &mut buffer);
    }
    let mut lines = vec![buffer];
    lines.extend(documentation_text(db, &trait_.where_preds(db)));
    lines
}

fn declaration_modifiers(db: &RoverDb, item: &AnyRsItemElement) -> Vec<String> {
    let mut modifiers = Vec::new();
    if let Some(vis) = RsVisibilityOwner::vis(item, db) {
        modifiers.push(vis.text(db));
    }
    match item {
        AnyRsItemElement::Function(function) => {
            if function.is_async(db) {
                modifiers.push("async".to_owned());
            }
            if RsFunctionExt::is_const(function, db) {
                modifiers.push("const".to_owned());
            }
            if RsUnsafetyOwner::is_unsafe(function, db) {
                modifiers.push("unsafe".to_owned());
            }
            if function.is_actually_extern(db) {
                modifiers.push("extern".to_owned());
                if let Some(abi) = function.literal_abi_name(db) {
                    modifiers.push(format!("\"{abi}\""));
                }
            }
            modifiers.push("fn".to_owned());
        }
        AnyRsItemElement::StructItem(_) => modifiers.push("struct".to_owned()),
        AnyRsItemElement::EnumItem(_) => modifiers.push("enum".to_owned()),
        AnyRsItemElement::Constant(constant) => {
            let keyword = if RsConstantExt::is_const(constant, db) {
                "const"
            } else {
                "static"
            };
            modifiers.push(keyword.to_owned());
        }
        AnyRsItemElement::TypeAlias(_) => modifiers.push("type".to_owned()),
        AnyRsItemElement::TraitItem(trait_) => {
            if RsUnsafetyOwner::is_unsafe(trait_, db) {
                modifiers.push("unsafe".to_owned());
            }
            modifiers.push("trait".to_owned());
        }
        AnyRsItemElement::Macro2(_) => modifiers.push("macro".to_owned()),
        _ => tracing::error!("unexpected item kind {:?}", item.kind()),
    }
    modifiers
}

/// The lines of a where clause: `where` followed by one indented line per predicate.
fn documentation_text(db: &RoverDb, where_preds: &[PsiNode<RsWherePred>]) -> Vec<String> {
    if where_preds.is_empty() {
        return Vec::new();
    }
    let predicates = where_preds.iter().filter_map(|predicate| {
        let mut buffer = String::new();
        if let Some(lifetime) = predicate.lifetime(db) {
            lifetime.generate(db, &mut buffer);
            if let Some(bounds) = predicate.syntax_node(db).lifetime_param_bounds() {
                PsiNode::new(bounds).generate(db, &mut buffer);
            }
        } else if let Some(type_reference) = predicate.type_reference(db) {
            type_reference.generate(db, &mut buffer);
            if let Some(bounds) = predicate.type_param_bounds(db) {
                bounds.generate(db, &mut buffer);
            }
        } else {
            return None;
        }
        Some(format!("&nbsp;&nbsp;&nbsp;&nbsp;{buffer},"))
    });
    std::iter::once("where".to_owned())
        .chain(predicates)
        .collect()
}

fn presentable_qualified_mod_name(
    db: &RoverDb,
    owner: &AnyRsDocAndAttributeOwner,
) -> Option<String> {
    let qualified_name = owner.presentable_qualified_name(db)?;
    let Some(name) = named_element_name(db, &owner.psi()) else {
        return Some(qualified_name);
    };
    let suffix = format!("::{name}");
    Some(match qualified_name.strip_suffix(&suffix) {
        Some(mod_name) => mod_name.to_owned(),
        None => qualified_name,
    })
}

fn generate_documentation(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    buffer: &mut String,
    prefix: &str,
    suffix: &str,
) {
    buffer.push_str(prefix);
    if let Some(path) = element.cast::<RsPath>() {
        generate_path_documentation(db, &path, buffer);
    } else if let Some(binding) = element.cast::<RsAssocTypeBinding>() {
        if let Some(path) = binding.path(db) {
            path.generate(db, buffer);
        }
        if let Some(type_reference) = binding.type_reference(db) {
            type_reference.generate_with(db, buffer, " = ", "");
        }
    } else if let Some(trait_ref) = element.cast::<RsTraitRef>() {
        if let Some(path) = trait_ref.path(db) {
            path.generate(db, buffer);
        }
    } else if let Some(bounds) = element.cast::<RsLifetimeParamBounds>() {
        bounds
            .syntax_node(db)
            .lifetime_list()
            .map(PsiNode::new)
            .join_to_with_buffer(buffer, " + ", ": ", "", |lifetime, buffer| {
                lifetime.generate(db, buffer)
            });
    } else if let Some(bounds) = element.cast::<RsTypeParamBounds>() {
        let polybounds = bounds.polybound_list(db);
        if !polybounds.is_empty() {
            polybounds
                .iter()
                .join_to_with_buffer(buffer, " + ", ": ", "", |polybound, buffer| {
                    polybound.generate(db, buffer)
                });
        }
    } else if let Some(polybound) = element.cast::<RsPolybound>() {
        // TODO: support `for` lifetimes
        if polybound.syntax_node(db).q().is_some() {
            buffer.push('?');
        }
        if let Some(bound) = polybound.bound(db) {
            match bound.lifetime(db) {
                Some(lifetime) => lifetime.generate(db, buffer),
                None => {
                    if let Some(trait_ref) = bound.trait_ref(db) {
                        trait_ref.generate(db, buffer);
                    }
                }
            }
        }
    } else if let Some(arguments) = element.cast::<RsTypeArgumentList>() {
        let mut items: Vec<PsiNode<RsNode>> = arguments
            .lifetime_list(db)
            .iter()
            .map(PsiNode::upcast)
            .chain(
                arguments
                    .type_reference_list(db)
                    .iter()
                    .map(PsiNode::upcast),
            )
            .chain(arguments.expr_list(db).iter().map(PsiNode::upcast))
            .chain(
                arguments
                    .assoc_type_binding_list(db)
                    .iter()
                    .map(PsiNode::upcast),
            )
            .collect();
        items.sort_by_key(|item| item.text_range().start());
        items
            .iter()
            .join_to_with_buffer(buffer, ", ", "&lt;", "&gt;", |item, buffer| {
                item.generate(db, buffer)
            });
    } else if let Some(parameters) = element.cast::<RsTypeParameterList>() {
        parameters
            .get_generic_parameters(db, true, true, true)
            .iter()
            .join_to_with_buffer(buffer, ", ", "&lt;", "&gt;", |parameter, buffer| {
                parameter.psi().generate(db, buffer)
            });
    } else if let Some(parameters) = element.cast::<RsValueParameterList>() {
        parameters
            .self_parameter(db)
            .map(|it| it.upcast())
            .into_iter()
            .chain(
                parameters
                    .value_parameter_list(db)
                    .iter()
                    .map(PsiNode::upcast),
            )
            .chain(parameters.variadic(db).map(|it| it.upcast()))
            .join_to_with_buffer(buffer, ", ", "(", ")", |parameter, buffer| {
                parameter.generate(db, buffer)
            });
    } else if let Some(parameter) = element.cast::<RsLifetimeParameter>() {
        let node = parameter.syntax_node(db);
        if let Some(quote_identifier) = node.quote_identifier() {
            buffer.push_str(&quote_identifier.text().escaped());
        }
        if let Some(bounds) = node.lifetime_param_bounds() {
            PsiNode::new(bounds).generate(db, buffer);
        }
    } else if let Some(parameter) = element.cast::<RsTypeParameter>() {
        if let Some(name) = parameter.name(db) {
            buffer.push_str(&name);
        }
        if let Some(bounds) = parameter.type_param_bounds(db) {
            bounds.generate(db, buffer);
        }
        if let Some(type_reference) = parameter.type_reference(db) {
            type_reference.generate_with(db, buffer, " = ", "");
        }
    } else if let Some(parameter) = element.cast::<RsConstParameter>() {
        buffer.push_str("const ");
        if let Some(name) = parameter.name(db) {
            buffer.push_str(&name);
        }
        if let Some(type_reference) = parameter.type_reference(db) {
            type_reference.generate_with(db, buffer, ": ", "");
        }
    } else if let Some(parameter) = element.cast::<RsValueParameter>() {
        if let Some(pat) = parameter.syntax_node(db).pat() {
            PsiNode::new(pat).generate_with(db, buffer, "", ": ");
        }
        if let Some(type_reference) = parameter.type_reference(db) {
            type_reference.generate(db, buffer);
        }
    } else if let Some(variadic) = element.cast::<RsVariadic>() {
        let node = variadic.syntax_node(db);
        if let Some(pat) = node.pat() {
            PsiNode::new(pat).generate_with(db, buffer, "", ": ");
        }
        if let Some(dotdotdot) = node.dotdotdot() {
            buffer.push_str(dotdotdot.text());
        }
    } else if let Some(type_reference) = element.cast::<RsTypeReference>() {
        generate_type_reference_documentation(db, &type_reference, buffer);
    } else if let Some(ret_type) = element.cast::<RsRetType>() {
        if let Some(type_reference) = ret_type.type_reference(db) {
            type_reference.generate_with(db, buffer, " -&gt; ", "");
        }
    } else if let Some(type_qual) = element.cast::<RsTypeQual>() {
        buffer.push_str("&lt;");
        if let Some(type_reference) = type_qual.type_reference(db) {
            type_reference.generate(db, buffer);
        }
        if let Some(trait_ref) = type_qual.trait_ref(db) {
            trait_ref.generate_with(db, buffer, " as ", "");
        }
        buffer.push_str("&gt;::");
    } else {
        buffer.push_str(&element.text(db).escaped());
    }
    buffer.push_str(suffix);
}

fn generate_path_documentation(db: &RoverDb, element: &PsiNode<RsPath>, buffer: &mut String) {
    if let Some(path) = element.path(db) {
        buffer.push_str(&path.text(db).escaped());
        buffer.push_str("::");
    }
    if let Some(type_qual) = element.type_qual(db) {
        type_qual.generate(db, buffer);
    }

    let name = element.reference_name(db).unwrap_or_default();
    if is_link_needed(db, element) {
        create_link(buffer, &link(db, element), &name);
    } else {
        buffer.push_str(&name);
    }

    if let Some(type_argument_list) = element.type_argument_list(db) {
        type_argument_list.generate(db, buffer);
    } else if let Some(value_parameter_list) = element.value_parameter_list(db) {
        value_parameter_list.generate(db, buffer);
        if let Some(ret_type) = element.ret_type(db) {
            ret_type.generate(db, buffer);
        }
    }
}

fn generate_type_reference_documentation(
    db: &RoverDb,
    element: &PsiNode<RsTypeReference>,
    buffer: &mut String,
) {
    let type_element = element.skip_parens(db);
    match type_element.kind() {
        SyntaxKind::UNIT_TYPE => buffer.push_str("()"),
        SyntaxKind::NEVER_TYPE => buffer.push('!'),
        SyntaxKind::INFER_TYPE => buffer.push('_'),
        SyntaxKind::PATH_TYPE => {
            let path = type_element
                .cast::<RsPathType>()
                .and_then(|path_type| path_type.path(db));
            if let Some(path) = path {
                if path.has_cself(db) {
                    buffer.push_str("Self");
                } else {
                    path.generate(db, buffer);
                }
            }
        }
        SyntaxKind::TUPLE_TYPE => {
            let types = type_element
                .cast::<RsTupleType>()
                .map(|tuple| tuple.type_reference_list(db))
                .unwrap_or_default();
            types
                .iter()
                .join_to_with_buffer(buffer, ", ", "(", ")", |type_reference, buffer| {
                    type_reference.generate(db, buffer)
                });
        }
        SyntaxKind::ARRAY_TYPE => {
            let Some(array) = type_element.cast::<RsArrayType>() else {
                return;
            };
            buffer.push('[');
            if let Some(type_reference) = array.type_reference(db) {
                type_reference.generate(db, buffer);
            }
            if !array.is_slice(db) {
                buffer.push_str("; ");
                // Try to render raw text of expression when array size cannot be inferred.
                // It may be useful when array size is defined with const generic
                match array.array_size(db) {
                    Some(size) => buffer.push_str(&size.to_string()),
                    None => match array.expr(db) {
                        Some(expr) => buffer.push_str(&expr.text(db).escaped()),
                        None => buffer.push_str("<unknown>"),
                    },
                }
            }
            buffer.push(']');
        }
        SyntaxKind::REF_LIKE_TYPE => {
            let Some(ref_like) = type_element.cast::<RsRefLikeType>() else {
                return;
            };
            let is_mut = ref_like.mutability(db).is_mut();
            if ref_like.is_ref(db) {
                buffer.push_str("&amp;");
                if let Some(lifetime) = ref_like.lifetime(db) {
                    lifetime.generate_with(db, buffer, "", " ");
                }
                if is_mut {
                    buffer.push_str("mut ");
                }
            } else {
                buffer.push('*');
                buffer.push_str(if is_mut { "mut " } else { "const " });
            }
            if let Some(type_reference) = ref_like.type_reference(db) {
                type_reference.generate(db, buffer);
            }
        }
        SyntaxKind::FN_POINTER_TYPE => {
            let Some(fn_pointer) = type_element.cast::<RsFnPointerType>() else {
                return;
            };
            // TODO: handle abi
            buffer.push_str("fn");
            if let Some(value_parameter_list) = fn_pointer.value_parameter_list(db) {
                value_parameter_list.generate(db, buffer);
            }
            if let Some(ret_type) = fn_pointer.ret_type(db) {
                ret_type.generate(db, buffer);
            }
        }
        _ => buffer.push_str(&element.text(db).escaped()),
    }
}

/// Whether the path should be rendered as a link: it resolves to something other than a type
/// parameter.
fn is_link_needed(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    // If links to type parameters turn out to be useful, just check the element for `None`
    path.reference(db)
        .and_then(|reference| reference.resolve(db))
        .is_some_and(|element| element.kind() != SyntaxKind::TYPE_PARAMETER)
}

// TODO: use RsQualifiedName scheme
fn link(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
    let prefix = match path.path(db) {
        Some(qualifier) => Some(format!("{}::", qualifier.text(db).escaped())),
        None => path
            .type_qual(db)
            .map(|type_qual| type_qual.text(db).escaped()),
    };
    let reference_name = path.reference_name(db).unwrap_or_default();
    match prefix {
        Some(prefix) => format!("{prefix}{reference_name}"),
        None => reference_name.to_string(),
    }
}

fn create_link(buffer: &mut String, ref_text: &str, text: &str) {
    buffer.push_str("<a href=\"");
    buffer.push_str(PSI_ELEMENT_PROTOCOL);
    buffer.push_str(ref_text);
    buffer.push_str("\">");
    buffer.push_str(text);
    buffer.push_str("</a>");
}

fn definition(buffer: &mut String, block: impl FnOnce(&mut String)) {
    buffer.push_str(DEFINITION_START);
    block(buffer);
    buffer.push_str(DEFINITION_END);
}

fn content(buffer: &mut String, block: impl FnOnce(&mut String)) {
    buffer.push_str(CONTENT_START);
    block(buffer);
    buffer.push_str(CONTENT_END);
}

fn b(buffer: &mut String, action: impl FnOnce(&mut String)) {
    buffer.push_str("<b>");
    action(buffer);
    buffer.push_str("</b>");
}

/// Renders PSI elements of signatures into documentation HTML.
trait GenerateDocumentation {
    fn generate_with(&self, db: &RoverDb, buffer: &mut String, prefix: &str, suffix: &str);

    fn generate(&self, db: &RoverDb, buffer: &mut String) {
        self.generate_with(db, buffer, "", "");
    }
}

impl<N: AstNode> GenerateDocumentation for PsiNode<N> {
    fn generate_with(&self, db: &RoverDb, buffer: &mut String, prefix: &str, suffix: &str) {
        generate_documentation(db, &self.upcast(), buffer, prefix, suffix);
    }
}

/// The PSI handle of a syntax node, `None` for tokens.
fn psi_of(element: &SyntaxElement) -> Option<PsiNode<RsNode>> {
    match element {
        SyntaxElement::Node(node) => Some(PsiNode::new(RsNode::from(node.clone()))),
        SyntaxElement::Token(_) => None,
    }
}

fn named_element_name(db: &RoverDb, psi: &PsiNode<RsNode>) -> Option<String> {
    AnyRsNamedElement::from_psi_node(psi.clone())?
        .name(db)
        .map(|name| name.to_string())
}

fn push_quick_documentation_text(db: &RoverDb, psi: &PsiNode<RsNode>, buffer: &mut String) {
    if let Some(info) = AnyRsNamedElement::from_psi_node(psi.clone())
        .and_then(|element| element.presentation_info(db))
    {
        buffer.push_str(&info.quick_documentation_text());
    }
}

/// Appends the modifiers separated and followed by a space.
fn push_modifiers(buffer: &mut String, modifiers: &[String]) {
    buffer.push_str(&modifiers.join(" "));
    buffer.push(' ');
}

fn push_name(db: &RoverDb, buffer: &mut String, psi: &PsiNode<RsNode>) {
    let name = named_element_name(db, psi).unwrap_or_default();
    b(buffer, |buffer| buffer.push_str(&name));
}

/// The visibility of the elements that have one, IntelliJ-Rust's `RsVisible`.
fn visibility(db: &RoverDb, element: &AnyRsDocAndAttributeOwner) -> Option<RsVisibility> {
    let psi = element.psi();
    if let Some(mod_) = AnyRsMod::from_psi_node(psi.clone()) {
        return Some(mod_.visibility(db));
    }
    if let Some(item) = AnyRsItemElement::from_psi_node(psi.clone()) {
        return Some(item.visibility(db));
    }
    if let Some(field) = AnyRsFieldDecl::from_psi_node(psi.clone()) {
        return Some(field.visibility(db));
    }
    psi.cast::<RsEnumVariant>()
        .map(|variant| variant.visibility(db))
}

/// The top level item of `file` carrying the documentation of a primitive type or a keyword:
/// a module, or `const _: () = ();` in newer toolchains.
fn find_doc_item(
    db: &RoverDb,
    file: &RsFile,
    predicate: impl Fn(&QueryAttributes<PsiNode<RsMetaItem>>) -> bool,
) -> Option<AnyRsDocAndAttributeOwner> {
    file.syntax_node(db)
        .syntax()
        .children()
        .filter(|it| RsModItem::can_cast(it.kind()) || RsConstant::can_cast(it.kind()))
        .filter_map(|it| AnyRsDocAndAttributeOwner::from_psi_node(PsiNode::new(RsNode::from(it))))
        .find(|item| predicate(&item.query_attributes(db)))
}

fn std_crate(db: &RoverDb) -> Option<CrateRef> {
    stdlib_crate(db, AutoInjectedCrates::STD)
}

fn stdlib_crate(db: &RoverDb, name: &str) -> Option<CrateRef> {
    db.crate_graph()
        .top_sorted_crates(db)
        .iter()
        .find(|crate_| crate_.origin() == PackageOrigin::Stdlib && crate_.norm_name() == name)
        .cloned()
}

/// The qualified name of a keyword token, which links to its page in `std`.
fn keyword_qualified_name(db: &RoverDb, element: &SyntaxElement) -> Option<RsQualifiedName> {
    element.is_keyword_like(db).then(|| RsQualifiedName {
        crate_name: AutoInjectedCrates::STD.to_owned(),
        mod_segments: Vec::new(),
        parent_item: Item::keyword(element.text()),
        child_items: Vec::new(),
    })
}
