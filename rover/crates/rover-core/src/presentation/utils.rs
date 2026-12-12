//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/Utils.kt

use rover_base::colors::RsColor;
use rover_base::constants::{LIB_RS_FILE, MAIN_RS_FILE, MOD_RS_FILE};
use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem, RsFunction, RsImplItem, RsMacro2,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPatBinding, RsSelfParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTupleFieldDecl, RsTypeAlias, RsTypeReference,
};

use crate::macros::RsExpandedElementPsiElementExt;
use crate::presentation::{RsPsiRendererRsTypeReferenceExt, TypeRenderingExt};
use crate::psi::element::{AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiNode, RsElement, RsNode};
use crate::psi::ext::*;
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::types::extensions::ExtensionsPsiElementExt;
use crate::types::infer::RsInferenceData;
use crate::types::substitution::Substitution;
use crate::types::ty::Ty;

/// How an element is shown in navigation popups and the structure view, IntelliJ's
/// `PresentationData`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PresentationData {
    pub presentable_text: Option<String>,
    pub location_string: Option<String>,
    pub icon: Option<RsIcon>,
    pub text_attributes: Option<RsColor>,
}

impl PresentationData {
    pub fn new(
        presentable_text: Option<String>,
        location_string: Option<String>,
        icon: Option<RsIcon>,
        text_attributes: Option<RsColor>,
    ) -> PresentationData {
        PresentationData {
            presentable_text,
            location_string,
            icon,
            text_attributes,
        }
    }
}

const ICON_FLAG_VISIBILITY: u32 = 0x0002;

/// The presentation of an element in navigation lists: its name and the module it lives in.
pub fn get_presentation(db: &RoverDb, psi: &(impl RsElement + ?Sized)) -> PresentationData {
    let location = {
        let module = psi.containing_mod(db);
        let name = module
            .as_ref()
            .and_then(|module| {
                module
                    .qualified_name(db)
                    .or_else(|| module.mod_name(db).map(|name| name.to_string()))
            })
            .or_else(|| match psi.containing_file(db)? {
                RsFileBase::File(file) => file.name(db),
                RsFileBase::CodeFragment(_) => None,
            })
            .unwrap_or_default();
        format!("(in {name})")
    };

    let name = presentable_name(db, psi);
    PresentationData::new(name, Some(location), element_icon(db, &psi.psi(), 0), None)
}

/// The presentation of an element in the structure view: its name followed by its signature.
pub fn get_presentation_for_structure(
    db: &RoverDb,
    psi: &(impl RsElement + ?Sized),
) -> PresentationData {
    let mut presentation = get_presentation_for_structure_without_text_attributes(db, psi);
    presentation.text_attributes = structure_text_attributes(db, psi);
    presentation
}

/// [`get_presentation_for_structure`] without the text attributes, which take a cfg evaluation
/// and a macro expansion lookup to compute.
pub fn get_presentation_for_structure_without_text_attributes(
    db: &RoverDb,
    psi: &(impl RsElement + ?Sized),
) -> PresentationData {
    fn comma_list(xs: &[String]) -> String {
        format!("({})", xs.join(", "))
    }

    let stub_only_text = |type_reference: PsiNode<RsTypeReference>| {
        type_reference.get_stub_only_text(db, &Substitution::empty(), true, true)
    };

    let node = psi.psi();
    let mut presentation = presentable_name(db, psi).unwrap_or_else(|| "null".to_owned());
    match node.kind() {
        SyntaxKind::FUNCTION => {
            if let Some(function) = node.cast::<RsFunction>() {
                let params: Vec<String> = function
                    .value_parameters(db)
                    .iter()
                    .filter_map(|param| param.type_reference(db))
                    .map(stub_only_text)
                    .collect();
                presentation.push_str(&comma_list(&params));

                if let Some(ret) = function.ret_type(db).and_then(|ret| ret.type_reference(db)) {
                    presentation.push_str(&format!(" -> {}", stub_only_text(ret)));
                }
            }
        }
        SyntaxKind::CONSTANT => {
            if let Some(type_reference) = node
                .cast::<RsConstant>()
                .and_then(|it| it.type_reference(db))
            {
                presentation.push_str(&format!(": {}", stub_only_text(type_reference)));
            }
        }
        SyntaxKind::NAMED_FIELD_DECL => {
            if let Some(type_reference) = node
                .cast::<RsNamedFieldDecl>()
                .and_then(|it| it.type_reference(db))
            {
                presentation.push_str(&format!(": {}", stub_only_text(type_reference)));
            }
        }
        SyntaxKind::PAT_BINDING => {
            if let Some(binding) = node.cast::<RsPatBinding>()
                && let Some(inference) = psi.inference(db)
            {
                let ty = inference.get_binding_type(db, &binding);
                presentation.push_str(&format!(": {}", ty_to_string(db, &ty)));
            }
        }
        SyntaxKind::ENUM_VARIANT => {
            if let Some(fields) = node
                .cast::<RsEnumVariant>()
                .and_then(|it| it.tuple_fields(db))
            {
                let types: Vec<String> = fields
                    .tuple_field_decl_list(db)
                    .iter()
                    .filter_map(|field| field.type_reference(db))
                    .map(stub_only_text)
                    .collect();
                presentation.push_str(&comma_list(&types));
            }
        }
        _ => {}
    }

    let icon = element_icon(db, &node, ICON_FLAG_VISIBILITY);
    PresentationData::new(Some(presentation), None, icon, None)
}

fn structure_text_attributes(db: &RoverDb, psi: &(impl RsElement + ?Sized)) -> Option<RsColor> {
    if AnyRsDocAndAttributeOwner::from_psi_node(psi.psi())
        .is_some_and(|owner| !owner.is_enabled_by_cfg_self_or_in_attr_proc_macro_body(db))
    {
        Some(RsColor::CfgDisabledCode)
    } else if psi.is_expanded_from_macro(db) {
        Some(RsColor::GeneratedItem)
    } else {
        None
    }
}

fn presentable_name(db: &RoverDb, psi: &(impl RsElement + ?Sized)) -> Option<String> {
    let node = psi.psi();
    if node.kind() == SyntaxKind::FUNCTION {
        let function = node.cast::<RsFunction>()?;
        return function.function_name(db).map(|name| name.to_string());
    }
    if let Some(named) = AnyRsNamedElement::from_psi_node(node.clone()) {
        return named.name(db).map(|name| name.to_string());
    }
    if node.kind() == SyntaxKind::IMPL_ITEM {
        let impl_ = node.cast::<RsImplItem>()?;
        let type_ = impl_.type_reference(db)?.text(db);
        let trait_ = impl_.trait_ref(db).map(|trait_ref| trait_ref.text(db));
        let mut result = String::new();
        if let Some(trait_) = trait_ {
            if impl_.is_negative_impl(db) {
                result.push('!');
            }
            result.push_str(&format!("{trait_} for "));
        }
        result.push_str(&type_);
        result.push_str(&type_parameter_bounds(db, &impl_));
        return Some(result);
    }
    None
}

fn type_parameter_bounds(db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> String {
    let all_bounds: Vec<String> = impl_
        .type_parameters(db)
        .iter()
        .filter_map(|param| {
            let name = param.name(db)?;
            let bounds: Vec<String> = param
                .bounds(db)
                .iter()
                .filter_map(|bound| {
                    let name = bound
                        .bound(db)?
                        .trait_ref(db)?
                        .path(db)?
                        .reference_name(db)?;
                    Some(if bound.has_q(db) {
                        format!("?{name}")
                    } else {
                        name.to_string()
                    })
                })
                .collect();
            if bounds.is_empty() {
                None
            } else {
                Some(format!("{name}: {}", bounds.join(" + ")))
            }
        })
        .collect();
    if all_bounds.is_empty() {
        String::new()
    } else {
        format!(" where {}", all_bounds.join(", "))
    }
}

fn ty_to_string(db: &RoverDb, ty: &Ty) -> String {
    ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &Default::default(),
        true,
        false,
        false,
        false,
    )
}

/// The icon of the element, IntelliJ's `PsiElement.getIcon`.
fn element_icon(db: &RoverDb, psi: &PsiNode<RsNode>, flags: u32) -> Option<RsIcon> {
    let icon = match psi.kind() {
        SyntaxKind::FILE => file_icon(db, RsFile::new(psi.cast()?)),
        SyntaxKind::CONSTANT => RsAbstractable::icon(&psi.cast::<RsConstant>()?, db, flags, true),
        SyntaxKind::FUNCTION => RsAbstractable::icon(&psi.cast::<RsFunction>()?, db, flags, true),
        SyntaxKind::TYPE_ALIAS => {
            RsAbstractable::icon(&psi.cast::<RsTypeAlias>()?, db, flags, true)
        }
        SyntaxKind::ENUM_ITEM => psi.cast::<RsEnumItem>()?.icon(db, flags),
        SyntaxKind::ENUM_VARIANT => psi.cast::<RsEnumVariant>()?.icon(db, flags),
        SyntaxKind::EXTERN_CRATE_ITEM => psi.cast::<RsExternCrateItem>()?.icon(db, flags),
        SyntaxKind::IMPL_ITEM => psi.cast::<RsImplItem>()?.icon(db, flags),
        SyntaxKind::MACRO => RsIcons::MACRO,
        SyntaxKind::MACRO_2 => {
            psi.cast::<RsMacro2>()?
                .icon_with_visibility(db, flags, RsIcons::MACRO2)
        }
        SyntaxKind::MOD_DECL_ITEM => psi.cast::<RsModDeclItem>()?.icon(db, flags),
        SyntaxKind::MOD_ITEM => psi.cast::<RsModItem>()?.icon(db, flags),
        SyntaxKind::NAMED_FIELD_DECL => psi.cast::<RsNamedFieldDecl>()?.icon(db, flags),
        SyntaxKind::PAT_BINDING => psi.cast::<RsPatBinding>()?.icon(db, flags),
        SyntaxKind::SELF_PARAMETER => psi.cast::<RsSelfParameter>()?.icon(db, flags),
        SyntaxKind::STRUCT_ITEM => psi.cast::<RsStructItem>()?.icon(db, flags),
        SyntaxKind::TRAIT_ALIAS => psi.cast::<RsTraitAlias>()?.icon(db, flags),
        SyntaxKind::TRAIT_ITEM => psi.cast::<RsTraitItem>()?.icon(db, flags),
        SyntaxKind::TUPLE_FIELD_DECL => psi.cast::<RsTupleFieldDecl>()?.icon(db, flags),
        _ => return None,
    };
    Some(icon)
}

fn file_icon(db: &RoverDb, file: RsFile) -> RsIcon {
    let name = file.name(db);
    match name.as_deref() {
        Some(MOD_RS_FILE) => RsIcons::MOD_RS,
        Some(MAIN_RS_FILE | LIB_RS_FILE) if file.psi_node().is_crate_root(db) => RsIcons::MAIN_RS,
        _ => RsIcons::RUST_FILE,
    }
}

pub trait UtilsExt {
    /// The qualified name of the element if it has one, falling back to its module name or plain
    /// name.
    fn presentable_qualified_name(&self, db: &RoverDb) -> Option<String>;
}

impl<T: RsDocAndAttributeOwner + ?Sized> UtilsExt for T {
    fn presentable_qualified_name(&self, db: &RoverDb) -> Option<String> {
        let psi = self.psi();
        if let Some(qualified_name) = AnyRsQualifiedNamedElement::from_psi_node(psi.clone())
            .and_then(|element| element.qualified_name(db))
        {
            return Some(qualified_name);
        }
        if let Some(module) = AnyRsMod::from_psi_node(psi.clone()) {
            return module.mod_name(db).map(|name| name.to_string());
        }
        AnyRsNamedElement::from_psi_node(psi)?
            .name(db)
            .map(|name| name.to_string())
    }
}
