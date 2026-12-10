//! IntelliJ-Rust's PSI interfaces and the extensions of the PSI element types: one trait per
//! interface, one `<FileStem>Ext` trait per extended element type, and the closed sets of
//! polymorphic elements (`AnyRs*`) of the interfaces.

/// Declares a closed set of polymorphic PSI elements: an enum of [`PsiNode`] handles that
/// compares and hashes by [`NodeKey`], with conversions from its variants and to
/// [`AnyRsElement`].
///
/// [`PsiNode`]: crate::psi::element::PsiNode
/// [`NodeKey`]: rover_syntax::ptr::NodeKey
/// [`AnyRsElement`]: crate::psi::element::AnyRsElement
macro_rules! any_rs_enum {
    (
        $d:tt $dispatch:ident;
        $(#[$meta:meta])*
        $name:ident {
            $($variant:ident($node:ty) = $kind:ident,)+
        }
    ) => {
        any_rs_enum! {
            $(#[$meta])*
            $name {
                $($variant($node) = $kind,)+
            }
        }

        /// Evaluates `body` with `it` bound to the handle of whichever variant `value` is.
        #[allow(unused_macros)]
        macro_rules! $dispatch {
            ($d value:expr, |$d it:ident| $d body:expr) => {
                match $d value {
                    $($name::$variant($d it) => $d body,)+
                }
            };
        }
    };
    (
        $(#[$meta:meta])*
        $name:ident {
            $($variant:ident($node:ty) = $kind:ident,)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone)]
        pub enum $name {
            $($variant($crate::psi::element::PsiNode<$node>),)+
        }

        impl $name {
            /// The kinds of the nodes in the set.
            pub const KINDS: rover_syntax::token_set::TokenSet = rover_syntax::token_set::TokenSet::new(&[
                $(rover_syntax::generated::SyntaxKind::$kind.raw(),)+
            ]);

            pub fn can_cast(kind: rover_syntax::green::RawSyntaxKind) -> bool {
                $name::KINDS.contains(kind)
            }

            pub fn node_key(&self) -> rover_syntax::ptr::NodeKey {
                match self {
                    $($name::$variant(node) => node.node_key(),)+
                }
            }

            pub fn is_stub_based(&self) -> bool {
                match self {
                    $($name::$variant(node) => node.is_stub_based(),)+
                }
            }

            /// The handle of the element as a `T`, e.g. a typed `PsiNode`.
            pub fn cast<T: $crate::psi::element::FromPsiNode>(&self) -> Option<T> {
                T::from_psi_node($crate::psi::element::PsiElement::psi(self))
            }
        }

        impl $crate::psi::element::PsiElement for $name {
            fn psi(&self) -> $crate::psi::element::PsiNode<$crate::psi::element::RsNode> {
                match self {
                    $($name::$variant(node) => node.upcast(),)+
                }
            }

            fn node_key(&self) -> rover_syntax::ptr::NodeKey {
                $name::node_key(self)
            }
        }

        impl $crate::psi::element::RsElement for $name {}

        impl $crate::psi::element::FromPsiNode for $name {
            fn from_psi_node(
                node: $crate::psi::element::PsiNode<$crate::psi::element::RsNode>,
            ) -> Option<$name> {
                Some(match rover_syntax::generated::SyntaxKind::from_raw(node.raw_kind())? {
                    $(rover_syntax::generated::SyntaxKind::$kind => $name::$variant(node.cast()?),)+
                    _ => return None,
                })
            }
        }

        $(
            impl From<$crate::psi::element::PsiNode<$node>> for $name {
                fn from(node: $crate::psi::element::PsiNode<$node>) -> $name {
                    $name::$variant(node)
                }
            }
        )+

        impl From<$name> for $crate::psi::element::AnyRsElement {
            fn from(element: $name) -> $crate::psi::element::AnyRsElement {
                <$crate::psi::element::AnyRsElement as $crate::psi::element::FromPsiNode>::from_psi_node(
                    $crate::psi::element::PsiElement::psi(&element),
                )
                .expect("invariant: every Rust PSI element is an AnyRsElement")
            }
        }

        impl rover_db::relocate::Relocate for $name {
            fn relocate(&self, relocation: &rover_db::relocate::TreeRelocation) -> Option<$name> {
                <$name as $crate::psi::element::FromPsiNode>::from_psi_node(
                    rover_db::relocate::Relocate::relocate(
                        &$crate::psi::element::PsiElement::psi(self),
                        relocation,
                    )?,
                )
            }
        }

        impl PartialEq for $name {
            fn eq(&self, other: &$name) -> bool {
                self.node_key() == other.node_key()
            }
        }

        impl Eq for $name {}

        impl std::hash::Hash for $name {
            fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
                self.node_key().hash(state);
            }
        }
    };
}

pub mod cfg_utils;
pub use self::cfg_utils::*;
pub mod psi_element;
pub use self::psi_element::*;
pub mod rs_abstractable;
pub use self::rs_abstractable::*;
pub mod rs_alias;
pub use self::rs_alias::*;
pub mod rs_array_expr;
pub use self::rs_array_expr::*;
pub mod rs_array_type;
pub use self::rs_array_type::*;
pub mod rs_assoc_type_binding;
pub use self::rs_assoc_type_binding::*;
pub mod rs_attr;
pub use self::rs_attr::*;
pub mod rs_attr_proc_macro_owner;
pub use self::rs_attr_proc_macro_owner::*;
pub mod rs_binary_op;
pub use self::rs_binary_op::*;
pub mod rs_block;
pub use self::rs_block::*;
pub mod rs_block_expr;
pub use self::rs_block_expr::*;
pub mod rs_break_expr;
pub use self::rs_break_expr::*;
pub mod rs_constant;
pub use self::rs_constant::*;
pub mod rs_cont_expr;
pub use self::rs_cont_expr::*;
pub mod rs_conts_parameter;
pub use self::rs_conts_parameter::*;
pub mod rs_doc_and_attribute_owner;
pub use self::rs_doc_and_attribute_owner::*;
pub mod rs_element;
pub use self::rs_element::*;
pub mod rs_enum_item;
pub use self::rs_enum_item::*;
pub mod rs_enum_variant;
pub use self::rs_enum_variant::*;
pub mod rs_env_macro_argument;
pub use self::rs_env_macro_argument::*;
pub mod rs_expr;
pub use self::rs_expr::*;
pub mod rs_extern_crate_item;
pub use self::rs_extern_crate_item::*;
pub mod rs_field_decl;
pub use self::rs_field_decl::*;
pub mod rs_field_lookup;
pub use self::rs_field_lookup::*;
pub mod rs_fields_owner;
pub use self::rs_fields_owner::*;
pub mod rs_fn_pointer_type;
pub use self::rs_fn_pointer_type::*;
pub mod rs_foreign_mod_item;
pub use self::rs_foreign_mod_item::*;
pub mod rs_function;
pub use self::rs_function::*;
pub mod rs_function_or_lambda;
pub use self::rs_function_or_lambda::*;
pub mod rs_generic_declaration;
pub use self::rs_generic_declaration::*;
pub mod rs_generic_parameter;
pub use self::rs_generic_parameter::*;
pub mod rs_impl_item;
pub use self::rs_impl_item::*;
pub mod rs_index_expr;
pub use self::rs_index_expr::*;
pub mod rs_inference_context_owner;
pub use self::rs_inference_context_owner::*;
pub mod rs_item_element;
pub use self::rs_item_element::*;
pub mod rs_items_owner;
pub use self::rs_items_owner::*;
pub mod rs_label;
pub use self::rs_label::*;
pub mod rs_label_decl;
pub use self::rs_label_decl::*;
pub mod rs_label_reference_owner;
pub use self::rs_label_reference_owner::*;
pub mod rs_labeled_expression;
pub use self::rs_labeled_expression::*;
pub mod rs_lambda_expr;
pub use self::rs_lambda_expr::*;
pub mod rs_let_expr;
pub use self::rs_let_expr::*;
pub mod rs_lifetime;
pub use self::rs_lifetime::*;
pub mod rs_lifetime_parameter;
pub use self::rs_lifetime_parameter::*;
pub mod rs_lit_expr;
pub use self::rs_lit_expr::*;
pub mod rs_looplike_expr;
pub use self::rs_looplike_expr::*;
pub mod rs_macro;
pub use self::rs_macro::*;
pub mod rs_macro2;
pub use self::rs_macro2::*;
pub mod rs_macro_binding;
pub use self::rs_macro_binding::*;
pub mod rs_macro_body_ident;
pub use self::rs_macro_body_ident::*;
pub mod rs_macro_body_quote_ident;
pub use self::rs_macro_body_quote_ident::*;
pub mod rs_macro_call;
pub use self::rs_macro_call::*;
pub mod rs_macro_definition_base;
pub use self::rs_macro_definition_base::*;
pub mod rs_macro_reference;
pub use self::rs_macro_reference::*;
pub mod rs_match_arm;
pub use self::rs_match_arm::*;
pub mod rs_match_arm_guard;
pub use self::rs_match_arm_guard::*;
pub mod rs_match_expr;
pub use self::rs_match_expr::*;
pub mod rs_members;
pub use self::rs_members::*;
pub mod rs_meta_item;
pub use self::rs_meta_item::*;
pub mod rs_method_call;
pub use self::rs_method_call::*;
pub mod rs_method_or_field;
pub use self::rs_method_or_field::*;
pub mod rs_method_or_path;
pub use self::rs_method_or_path::*;
pub mod rs_mod;
pub use self::rs_mod::*;
pub mod rs_mod_decl_item;
pub use self::rs_mod_decl_item::*;
pub mod rs_mod_item;
pub use self::rs_mod_item::*;
pub mod rs_modification_tracker_owner;
pub use self::rs_modification_tracker_owner::*;
pub mod rs_named_element;
pub use self::rs_named_element::*;
pub mod rs_named_field_decl;
pub use self::rs_named_field_decl::*;
pub mod rs_pat;
pub use self::rs_pat::*;
pub mod rs_pat_binding;
pub use self::rs_pat_binding::*;
pub mod rs_pat_field;
pub use self::rs_pat_field::*;
pub mod rs_pat_field_full;
pub use self::rs_pat_field_full::*;
pub mod rs_pat_range;
pub use self::rs_pat_range::*;
pub mod rs_pat_tuple_struct;
pub use self::rs_pat_tuple_struct::*;
pub mod rs_path;
pub use self::rs_path::*;
pub mod rs_path_reference_element;
pub use self::rs_path_reference_element::*;
pub mod rs_polybound;
pub use self::rs_polybound::*;
pub mod rs_precise_capturing;
pub use self::rs_precise_capturing::*;
pub mod rs_possible_macro_call;
pub use self::rs_possible_macro_call::*;
pub mod rs_qualified_named_element;
pub use self::rs_qualified_named_element::*;
pub mod rs_range_expr;
pub use self::rs_range_expr::*;
pub mod rs_ref_like_type;
pub use self::rs_ref_like_type::*;
pub mod rs_reference_element;
pub use self::rs_reference_element::*;
pub mod rs_self_parameter;
pub use self::rs_self_parameter::*;
pub mod rs_stmt;
pub use self::rs_stmt::*;
pub mod rs_struct_item;
pub use self::rs_struct_item::*;
pub mod rs_struct_literal_field;
pub use self::rs_struct_literal_field::*;
pub mod rs_struct_or_enum_item_element;
pub use self::rs_struct_or_enum_item_element::*;
pub mod rs_trait_alias;
pub use self::rs_trait_alias::*;
pub mod rs_trait_item;
pub use self::rs_trait_item::*;
pub mod rs_trait_or_impl;
pub use self::rs_trait_or_impl::*;
pub mod rs_trait_ref;
pub use self::rs_trait_ref::*;
pub mod rs_trait_type;
pub use self::rs_trait_type::*;
pub mod rs_tuple_field_decl;
pub use self::rs_tuple_field_decl::*;
pub mod rs_type_alias;
pub use self::rs_type_alias::*;
pub mod rs_type_argument_list;
pub use self::rs_type_argument_list::*;
pub mod rs_type_declaration_element;
pub use self::rs_type_declaration_element::*;
pub mod rs_type_param_bounds;
pub use self::rs_type_param_bounds::*;
pub mod rs_type_parameter;
pub use self::rs_type_parameter::*;
pub mod rs_type_parameter_list;
pub use self::rs_type_parameter_list::*;
pub mod rs_type_reference;
pub use self::rs_type_reference::*;
pub mod rs_unary_expr;
pub use self::rs_unary_expr::*;
pub mod rs_unsafety_owner;
pub use self::rs_unsafety_owner::*;
pub mod rs_use_group;
pub use self::rs_use_group::*;
pub mod rs_use_item;
pub use self::rs_use_item::*;
pub mod rs_use_speck;
pub use self::rs_use_speck::*;
pub mod rs_value_parameter;
pub use self::rs_value_parameter::*;
pub mod rs_visibility;
pub use self::rs_visibility::*;
