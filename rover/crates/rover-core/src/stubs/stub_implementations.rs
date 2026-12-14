//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/StubImplementations.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/RsPlaceholderStub.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/RsStubElementType.kt
//!
//! The payloads of the stubs of Rust files. A stub tree stores one [`RsStubPayload`] per stub;
//! the stubs of element types that need no data beyond their kind are
//! [`RsStubPayload::Placeholder`]s.

use std::sync::LazyLock;

use regex::Regex;
use rover_base::ids::StubId;
use rover_base::stdext::HashCode;
use rover_base::text::{TextRange, TextSize};
use rover_db::stubs::{StubNodeData, StubPayload, StubPayloads, StubTree};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::generated::nodes::{RsExpr, RsPat};
use rover_syntax::literal::{MacroBraces, RsLiteralKind, RsLiteralKindKind};
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_type::RS_BINARY_OPS;
use smol_str::SmolStr;

use crate::psi::builtin_attributes::{RS_BUILTIN_ATTRIBUTES, RS_BUILTIN_TOOL_ATTRIBUTES};
use crate::psi::ext::unsafe_wrapper_keyword;
use crate::stubs::common::{RsMetaItemArgsPsiOrStub, RsMetaItemPsiOrStub, RsPathPsiOrStub};
use crate::stubs::stub_interfaces::{
    CommonStubAttrFlags, FileStubAttrFlags, FunctionStubAttrFlags, ImplStubAttrFlags,
    Macro2StubAttrFlags, MacroStubAttrFlags, ModStubAttrFlags, RsAttrProcMacroOwnerStub,
    RsAttributeOwnerStub, RsNamedStub, RsProcMacroStubInfo, StubAttrFlagsKind,
    UseItemStubAttrFlags, base_path, child_of_kind, children_of_kind, extract_flags,
    extract_flags_of, flatten_cfg_attrs, has_token, identifier_name, meta_item_args_list,
    meta_item_attribute_name, meta_item_name, node_path_kind_token, path_reference_name,
    raw_outer_meta_items, set, token_text, traversed_raw_attributes, unescape_identifier,
};
use rover_db::RoverDb;

/// When a stub is created for a node of a stubbed element type, IntelliJ's
/// `IStubElementType.shouldCreateStub`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StubCreationRule {
    Always,
    /// `createStubIfParentIsStub`: the parent has a stub (or is the file).
    IfParentIsStub,
    /// Macro calls in modules, files and members, and in stubbed blocks, macro expressions and
    /// macro types.
    MacroCall,
    /// Inner attributes of function bodies and of stubbed parents.
    InnerAttr,
    /// Function bodies with items, stubbed blocks and blocks with items.
    Block,
    /// Statements of stubbed expressions and attributed statements containing items.
    Stmt,
    /// Expressions in item signatures and initializers, but not in function bodies.
    Expr,
    /// `EMPTY_STMT` exists only to give `RsStmt` a stub type.
    Never,
}

/// The stub creation rule of `kind`, or `None` if `kind` is not a stubbed element type. The
/// equivalent of the element type `factory`.
pub fn stub_creation_rule(kind: SyntaxKind) -> Option<StubCreationRule> {
    let rule = match kind {
        EXTERN_CRATE_ITEM | USE_ITEM | STRUCT_ITEM | ENUM_ITEM | ENUM_VARIANT | MOD_DECL_ITEM
        | MOD_ITEM | TRAIT_ITEM | IMPL_ITEM | TRAIT_ALIAS | FUNCTION | CONSTANT | TYPE_ALIAS
        | FOREIGN_MOD_ITEM | NAMED_FIELD_DECL | ALIAS | USE_SPECK | TYPE_PARAMETER
        | CONST_PARAMETER | SELF_PARAMETER | MACRO | MACRO_2 | VIS => StubCreationRule::Always,

        ENUM_BODY
        | MEMBERS
        | TRAIT_ALIAS_BOUNDS
        | BLOCK_FIELDS
        | TUPLE_FIELDS
        | TUPLE_FIELD_DECL
        | USE_GROUP
        | PATH
        | TYPE_QUAL
        | TRAIT_REF
        | TYPE_REFERENCE
        | ARRAY_TYPE
        | REF_LIKE_TYPE
        | FN_POINTER_TYPE
        | TUPLE_TYPE
        | PAREN_TYPE
        | UNIT_TYPE
        | NEVER_TYPE
        | INFER_TYPE
        | PATH_TYPE
        | FOR_IN_TYPE
        | TRAIT_TYPE
        | MACRO_TYPE
        | VALUE_PARAMETER_LIST
        | VALUE_PARAMETER
        | VARIADIC
        | TYPE_PARAMETER_LIST
        | LIFETIME
        | LIFETIME_PARAMETER
        | FOR_LIFETIMES
        | TYPE_ARGUMENT_LIST
        | ASSOC_TYPE_BINDING
        | TYPE_PARAM_BOUNDS
        | POLYBOUND
        | BOUND
        | WHERE_CLAUSE
        | WHERE_PRED
        | RET_TYPE
        | INCLUDE_MACRO_ARGUMENT
        | CONCAT_MACRO_ARGUMENT
        | ENV_MACRO_ARGUMENT
        | OUTER_ATTR
        | META_ITEM
        | META_ITEM_ARGS
        | BINARY_OP
        | INC
        | DEC
        | VIS_RESTRICTION
        | DEFAULT_PARAMETER_VALUE => StubCreationRule::IfParentIsStub,

        MACRO_CALL => StubCreationRule::MacroCall,
        INNER_ATTR => StubCreationRule::InnerAttr,
        BLOCK => StubCreationRule::Block,
        EXPR_STMT | LET_DECL => StubCreationRule::Stmt,
        EMPTY_STMT => StubCreationRule::Never,

        ARRAY_EXPR | BINARY_EXPR | BLOCK_EXPR | BREAK_EXPR | CALL_EXPR | CAST_EXPR | CONT_EXPR
        | DOT_EXPR | FOR_EXPR | IF_EXPR | LET_EXPR | INDEX_EXPR | LAMBDA_EXPR | LIT_EXPR
        | LOOP_EXPR | MACRO_EXPR | MATCH_EXPR | PAREN_EXPR | PATH_EXPR | RANGE_EXPR | RET_EXPR
        | YIELD_EXPR | STRUCT_LITERAL | TRY_EXPR | TUPLE_EXPR | UNARY_EXPR | UNIT_EXPR
        | WHILE_EXPR | UNDERSCORE_EXPR | PREFIX_INC_EXPR | POSTFIX_INC_EXPR | POSTFIX_DEC_EXPR => {
            StubCreationRule::Expr
        }

        _ => return None,
    };
    Some(rule)
}

/// The data of a stub.
#[derive(Debug, Clone, PartialEq)]
pub enum RsStubPayload {
    File(RsFileStub),
    /// `RsPlaceholderStub`: the stub of an element type without stubbed data.
    Placeholder,
    ExternCrateItem(Box<RsExternCrateItemStub>),
    UseItem(RsUseItemStub),
    UseSpeck(RsUseSpeckStub),
    StructItem(Box<RsStructItemStub>),
    EnumItem(Box<RsEnumItemStub>),
    EnumVariant(RsEnumVariantStub),
    ModDeclItem(RsModDeclItemStub),
    ModItem(Box<RsModItemStub>),
    TraitItem(Box<RsTraitItemStub>),
    ImplItem(RsImplItemStub),
    TraitAlias(Box<RsTraitAliasStub>),
    Function(Box<RsFunctionStub>),
    Constant(Box<RsConstantStub>),
    TypeAlias(Box<RsTypeAliasStub>),
    ForeignMod(Box<RsForeignModStub>),
    NamedFieldDecl(RsNamedFieldDeclStub),
    Alias(RsAliasStub),
    Path(RsPathStub),
    TypeParameter(RsTypeParameterStub),
    ConstParameter(RsConstParameterStub),
    ValueParameter(RsValueParameterStub),
    SelfParameter(RsSelfParameterStub),
    RefLikeType(RsRefLikeTypeStub),
    FnPointerType(RsFnPointerTypeStub),
    TraitType(RsTraitTypeStub),
    PathType(RsPathTypeStub),
    ArrayType(RsArrayTypeStub),
    Lifetime(RsLifetimeStub),
    LifetimeParameter(RsLifetimeParameterStub),
    Macro(Box<RsMacroStub>),
    Macro2(Box<RsMacro2Stub>),
    MacroCall(Box<RsMacroCallStub>),
    InnerAttr(RsInnerAttrStub),
    MetaItem(RsMetaItemStub),
    MetaItemArgs(RsMetaItemArgsStub),
    BinaryOp(RsBinaryOpStub),
    ExprStmt(RsExprStmtStub),
    LetDecl(RsLetDeclStub),
    BlockExpr(RsBlockExprStub),
    LitExpr(RsLitExprStub),
    UnaryExpr(RsUnaryExprStub),
    Polybound(RsPolyboundStub),
    Vis(RsVisStub),
}

impl StubPayload for RsStubPayload {
    /// The payloads made of a few flags, which repeat in every tree.
    fn is_shareable(&self) -> bool {
        matches!(
            self,
            RsStubPayload::Placeholder
                | RsStubPayload::UseSpeck(_)
                | RsStubPayload::SelfParameter(_)
                | RsStubPayload::RefLikeType(_)
                | RsStubPayload::TraitType(_)
                | RsStubPayload::PathType(_)
                | RsStubPayload::ArrayType(_)
                | RsStubPayload::InnerAttr(_)
                | RsStubPayload::MetaItem(_)
                | RsStubPayload::MetaItemArgs(_)
                | RsStubPayload::ExprStmt(_)
                | RsStubPayload::LetDecl(_)
                | RsStubPayload::BlockExpr(_)
                | RsStubPayload::UnaryExpr(_)
                | RsStubPayload::Polybound(_)
                | RsStubPayload::Vis(_)
        )
    }
}

impl RsStubPayload {
    /// The name of a named stub.
    pub fn name(&self) -> Option<&str> {
        self.as_named()?.name()
    }

    pub fn as_named(&self) -> Option<&dyn RsNamedStub> {
        Some(match self {
            RsStubPayload::ExternCrateItem(stub) => &**stub,
            RsStubPayload::StructItem(stub) => &**stub,
            RsStubPayload::EnumItem(stub) => &**stub,
            RsStubPayload::EnumVariant(stub) => stub,
            RsStubPayload::ModDeclItem(stub) => stub,
            RsStubPayload::ModItem(stub) => &**stub,
            RsStubPayload::TraitItem(stub) => &**stub,
            RsStubPayload::TraitAlias(stub) => &**stub,
            RsStubPayload::Function(stub) => &**stub,
            RsStubPayload::Constant(stub) => &**stub,
            RsStubPayload::TypeAlias(stub) => &**stub,
            RsStubPayload::NamedFieldDecl(stub) => stub,
            RsStubPayload::Alias(stub) => stub,
            RsStubPayload::TypeParameter(stub) => stub,
            RsStubPayload::ConstParameter(stub) => stub,
            RsStubPayload::Lifetime(stub) => stub,
            RsStubPayload::LifetimeParameter(stub) => stub,
            RsStubPayload::Macro(stub) => &**stub,
            RsStubPayload::Macro2(stub) => &**stub,
            _ => return None,
        })
    }

    pub fn as_attribute_owner(&self) -> Option<&dyn RsAttributeOwnerStub> {
        Some(match self {
            RsStubPayload::File(stub) => stub,
            RsStubPayload::EnumVariant(stub) => stub,
            RsStubPayload::ModDeclItem(stub) => stub,
            RsStubPayload::NamedFieldDecl(stub) => stub,
            RsStubPayload::TypeParameter(stub) => stub,
            RsStubPayload::ConstParameter(stub) => stub,
            RsStubPayload::ValueParameter(stub) => stub,
            RsStubPayload::SelfParameter(stub) => stub,
            _ => {
                return self
                    .as_attr_proc_macro_owner()
                    .map(|stub| stub as &dyn RsAttributeOwnerStub);
            }
        })
    }

    pub fn as_attr_proc_macro_owner(&self) -> Option<&dyn RsAttrProcMacroOwnerStub> {
        Some(match self {
            RsStubPayload::ExternCrateItem(stub) => &**stub,
            RsStubPayload::UseItem(stub) => stub,
            RsStubPayload::StructItem(stub) => &**stub,
            RsStubPayload::EnumItem(stub) => &**stub,
            RsStubPayload::ModItem(stub) => &**stub,
            RsStubPayload::TraitItem(stub) => &**stub,
            RsStubPayload::ImplItem(stub) => stub,
            RsStubPayload::TraitAlias(stub) => &**stub,
            RsStubPayload::Function(stub) => &**stub,
            RsStubPayload::Constant(stub) => &**stub,
            RsStubPayload::TypeAlias(stub) => &**stub,
            RsStubPayload::ForeignMod(stub) => &**stub,
            RsStubPayload::Macro(stub) => &**stub,
            RsStubPayload::Macro2(stub) => &**stub,
            RsStubPayload::MacroCall(stub) => &**stub,
            _ => return None,
        })
    }

    /// Creates the payload of the stub of `node`, a node of a stubbed element type,
    /// `RsStubElementType.createStub`. `function_body_may_have_stubs` is the
    /// [`crate::stubs::stub_builder::BlockMayHaveStubsHeuristic`] verdict on the body of a
    /// function.
    pub fn create(node: &SyntaxNode, function_body_may_have_stubs: bool) -> RsStubPayload {
        let Some(kind) = SyntaxKind::from_raw(node.kind()) else {
            return RsStubPayload::Placeholder;
        };
        match kind {
            EXTERN_CRATE_ITEM => {
                let flags = extract_flags_of(node, StubAttrFlagsKind::Mod);
                let name = identifier_name(node).or_else(|| token_text(node, SELF));
                RsStubPayload::ExternCrateItem(Box::new(RsExternCrateItemStub {
                    name,
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                }))
            }
            USE_ITEM => {
                let flags = extract_flags_of(node, StubAttrFlagsKind::UseItem);
                RsStubPayload::UseItem(RsUseItemStub {
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                })
            }
            USE_SPECK => RsStubPayload::UseSpeck(RsUseSpeckStub {
                is_star_import: has_token(node, MUL),
                has_colon_colon: has_token(node, COLONCOLON),
            }),
            STRUCT_ITEM => {
                let mut flags = extract_flags_of(node, StubAttrFlagsKind::Common);
                set(
                    &mut flags,
                    RsStructItemStub::IS_UNION_MASK,
                    has_token(node, UNION),
                );
                RsStubPayload::StructItem(Box::new(RsStructItemStub {
                    name: identifier_name(node),
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                }))
            }
            ENUM_ITEM => {
                let flags = extract_flags_of(node, StubAttrFlagsKind::Common);
                RsStubPayload::EnumItem(Box::new(RsEnumItemStub {
                    name: identifier_name(node),
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                }))
            }
            ENUM_VARIANT => RsStubPayload::EnumVariant(RsEnumVariantStub {
                name: identifier_name(node),
                flags: extract_flags_of(node, StubAttrFlagsKind::Common),
            }),
            MOD_DECL_ITEM => RsStubPayload::ModDeclItem(RsModDeclItemStub {
                name: identifier_name(node),
                flags: extract_flags_of(node, StubAttrFlagsKind::Mod),
            }),
            MOD_ITEM => {
                let flags = extract_flags_of(node, StubAttrFlagsKind::Mod);
                RsStubPayload::ModItem(Box::new(RsModItemStub {
                    name: identifier_name(node),
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                }))
            }
            TRAIT_ITEM => {
                let mut flags = extract_flags_of(node, StubAttrFlagsKind::Common);
                set(
                    &mut flags,
                    RsTraitItemStub::UNSAFE_MASK,
                    has_token(node, UNSAFE),
                );
                set(
                    &mut flags,
                    RsTraitItemStub::AUTO_MASK,
                    has_token(node, AUTO),
                );
                RsStubPayload::TraitItem(Box::new(RsTraitItemStub {
                    name: identifier_name(node),
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                }))
            }
            IMPL_ITEM => {
                let mut flags = extract_flags_of(node, StubAttrFlagsKind::Impl);
                set(
                    &mut flags,
                    RsImplItemStub::NEGATIVE_IMPL_MASK,
                    has_token(node, EXCL),
                );
                RsStubPayload::ImplItem(RsImplItemStub {
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                })
            }
            TRAIT_ALIAS => {
                let flags = extract_flags_of(node, StubAttrFlagsKind::Common);
                RsStubPayload::TraitAlias(Box::new(RsTraitAliasStub {
                    name: identifier_name(node),
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                }))
            }
            FUNCTION => RsStubPayload::Function(Box::new(RsFunctionStub::create(
                node,
                function_body_may_have_stubs,
            ))),
            CONSTANT => {
                let mut flags = extract_flags_of(node, StubAttrFlagsKind::Common);
                set(
                    &mut flags,
                    RsConstantStub::IS_MUT_MASK,
                    has_token(node, MUT),
                );
                set(
                    &mut flags,
                    RsConstantStub::IS_CONST_MASK,
                    has_token(node, CONST),
                );
                set(
                    &mut flags,
                    RsConstantStub::IS_SAFE_MASK,
                    has_token(node, SAFE),
                );
                RsStubPayload::Constant(Box::new(RsConstantStub {
                    name: identifier_name(node),
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                }))
            }
            TYPE_ALIAS => {
                let flags = extract_flags_of(node, StubAttrFlagsKind::Common);
                RsStubPayload::TypeAlias(Box::new(RsTypeAliasStub {
                    name: identifier_name(node),
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                }))
            }
            FOREIGN_MOD_ITEM => {
                let mut flags = extract_flags_of(node, StubAttrFlagsKind::Common);
                set(
                    &mut flags,
                    RsForeignModStub::UNSAFE_MASK,
                    has_token(node, UNSAFE),
                );
                RsStubPayload::ForeignMod(Box::new(RsForeignModStub {
                    flags,
                    proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
                    abi: extern_abi_name(node),
                }))
            }
            NAMED_FIELD_DECL => RsStubPayload::NamedFieldDecl(RsNamedFieldDeclStub {
                name: identifier_name(node),
                flags: extract_flags_of(node, StubAttrFlagsKind::Common),
            }),
            ALIAS => RsStubPayload::Alias(RsAliasStub {
                name: identifier_name(node).or_else(|| token_text(node, UNDERSCORE)),
            }),
            PATH => {
                let kind_token = node_path_kind_token(node);
                RsStubPayload::Path(RsPathStub {
                    reference_name: path_reference_name(node),
                    has_colon_colon: has_token(node, COLONCOLON),
                    kind: match kind_token.map(|(kind, _)| kind) {
                        Some(IDENTIFIER) => PathKind::Identifier,
                        Some(SELF) => PathKind::Self_,
                        Some(SUPER) => PathKind::Super,
                        Some(CSELF) => PathKind::CSelf,
                        Some(CRATE) => PathKind::Crate,
                        _ => PathKind::Malformed,
                    },
                    start_offset: node.text_range().start(),
                })
            }
            TYPE_PARAMETER => RsStubPayload::TypeParameter(RsTypeParameterStub {
                name: identifier_name(node),
                flags: extract_flags_of(node, StubAttrFlagsKind::Common),
            }),
            CONST_PARAMETER => RsStubPayload::ConstParameter(RsConstParameterStub {
                name: identifier_name(node),
                flags: extract_flags_of(node, StubAttrFlagsKind::Common),
            }),
            VALUE_PARAMETER => RsStubPayload::ValueParameter(RsValueParameterStub {
                pat_text: node
                    .children()
                    .find(|child| RsPat::can_cast(child.kind()))
                    .map(|pat| SmolStr::new(pat_presentable_text(&pat))),
                flags: extract_flags_of(node, StubAttrFlagsKind::Common),
            }),
            SELF_PARAMETER => {
                let mut flags = extract_flags_of(node, StubAttrFlagsKind::Common);
                set(
                    &mut flags,
                    RsSelfParameterStub::IS_MUT_MASK,
                    has_token(node, MUT),
                );
                set(
                    &mut flags,
                    RsSelfParameterStub::IS_REF_MASK,
                    has_token(node, AND),
                );
                set(
                    &mut flags,
                    RsSelfParameterStub::IS_EXPLICIT_TYPE_MASK,
                    has_token(node, COLON),
                );
                RsStubPayload::SelfParameter(RsSelfParameterStub { flags })
            }
            REF_LIKE_TYPE => RsStubPayload::RefLikeType(RsRefLikeTypeStub {
                is_mut: has_token(node, MUT),
                is_ref: has_token(node, AND),
                is_pointer: has_token(node, MUL),
            }),
            FN_POINTER_TYPE => RsStubPayload::FnPointerType(RsFnPointerTypeStub {
                abi_name: child_of_kind(node, EXTERN_ABI).and_then(|abi| abi_literal(&abi)),
                is_unsafe: has_token(node, UNSAFE),
                is_extern: child_of_kind(node, EXTERN_ABI).is_some(),
            }),
            TRAIT_TYPE => RsStubPayload::TraitType(RsTraitTypeStub {
                is_impl: has_token(node, IMPL),
            }),
            PATH_TYPE => RsStubPayload::PathType(RsPathTypeStub),
            ARRAY_TYPE => RsStubPayload::ArrayType(RsArrayTypeStub {
                is_slice: !node.children().any(|child| RsExpr::can_cast(child.kind())),
            }),
            LIFETIME => RsStubPayload::Lifetime(RsLifetimeStub {
                name: token_text(node, QUOTE_IDENTIFIER),
            }),
            LIFETIME_PARAMETER => RsStubPayload::LifetimeParameter(RsLifetimeParameterStub {
                name: token_text(node, QUOTE_IDENTIFIER),
            }),
            MACRO => RsStubPayload::Macro(Box::new(RsMacroStub::create(node))),
            MACRO_2 => RsStubPayload::Macro2(Box::new(RsMacro2Stub::create(node))),
            MACRO_CALL => RsStubPayload::MacroCall(Box::new(RsMacroCallStub::create(node))),
            INNER_ATTR => RsStubPayload::InnerAttr(RsInnerAttrStub),
            META_ITEM => RsStubPayload::MetaItem(RsMetaItemStub {
                has_eq: has_token(node, EQ),
                is_unsafe: unsafe_wrapper_keyword(node).is_some(),
            }),
            META_ITEM_ARGS => RsStubPayload::MetaItemArgs(RsMetaItemArgsStub),
            BINARY_OP => RsStubPayload::BinaryOp(RsBinaryOpStub {
                op: node
                    .children_with_tokens()
                    .find_map(|child| {
                        let token = child.into_token()?;
                        RS_BINARY_OPS
                            .contains(token.kind())
                            .then(|| SmolStr::new(token.text()))
                    })
                    .unwrap_or_else(|| SmolStr::new(node.text())),
            }),
            EXPR_STMT => RsStubPayload::ExprStmt(RsExprStmtStub {
                has_semicolon: has_token(node, SEMICOLON),
            }),
            LET_DECL => RsStubPayload::LetDecl(RsLetDeclStub),
            BLOCK_EXPR => RsStubPayload::BlockExpr(RsBlockExprStub {
                is_unsafe: has_token(node, UNSAFE),
                is_async: has_token(node, ASYNC),
                is_try: has_token(node, TRY),
                is_const: has_token(node, CONST),
            }),
            LIT_EXPR => RsStubPayload::LitExpr(RsLitExprStub {
                kind: RsStubLiteralKind::of_lit_expr(node),
            }),
            UNARY_EXPR => match unary_operator(node) {
                Some(operator_type) => RsStubPayload::UnaryExpr(RsUnaryExprStub { operator_type }),
                None => {
                    tracing::error!("Unknown unary operator type: `{}`", node.text());
                    RsStubPayload::Placeholder
                }
            },
            POLYBOUND => RsStubPayload::Polybound(RsPolyboundStub {
                has_q: has_token(node, Q),
                has_const: child_of_kind(node, TILDE_CONST).is_some(),
            }),
            VIS => RsStubPayload::Vis(RsVisStub {
                kind: if has_token(node, CRATE) {
                    RsVisStubKind::Crate
                } else if child_of_kind(node, VIS_RESTRICTION).is_some() {
                    RsVisStubKind::Restricted
                } else {
                    RsVisStubKind::Pub
                },
            }),
            _ => RsStubPayload::Placeholder,
        }
    }
}

macro_rules! named_stub {
    ($($stub:ident),* $(,)?) => {
        $(
            impl RsNamedStub for $stub {
                fn name(&self) -> Option<&str> {
                    self.name.as_deref()
                }
            }
        )*
    };
}

macro_rules! attribute_owner_stub {
    ($($stub:ident),* $(,)?) => {
        $(
            impl RsAttributeOwnerStub for $stub {
                fn attr_flags(&self) -> u32 {
                    self.flags
                }
            }
        )*
    };
}

macro_rules! attr_proc_macro_owner_stub {
    ($($stub:ident),* $(,)?) => {
        $(
            attribute_owner_stub!($stub);

            impl RsAttrProcMacroOwnerStub for $stub {
                fn proc_macro_info(&self) -> Option<&RsProcMacroStubInfo> {
                    self.proc_macro_info.as_deref()
                }
            }
        )*
    };
}

named_stub!(
    RsExternCrateItemStub,
    RsStructItemStub,
    RsEnumItemStub,
    RsEnumVariantStub,
    RsModDeclItemStub,
    RsModItemStub,
    RsTraitItemStub,
    RsTraitAliasStub,
    RsFunctionStub,
    RsConstantStub,
    RsTypeAliasStub,
    RsNamedFieldDeclStub,
    RsAliasStub,
    RsTypeParameterStub,
    RsConstParameterStub,
    RsLifetimeStub,
    RsLifetimeParameterStub,
    RsMacroStub,
    RsMacro2Stub,
);

attribute_owner_stub!(
    RsEnumVariantStub,
    RsModDeclItemStub,
    RsNamedFieldDeclStub,
    RsTypeParameterStub,
    RsConstParameterStub,
    RsValueParameterStub,
    RsSelfParameterStub,
);

attr_proc_macro_owner_stub!(
    RsExternCrateItemStub,
    RsUseItemStub,
    RsStructItemStub,
    RsEnumItemStub,
    RsModItemStub,
    RsTraitItemStub,
    RsImplItemStub,
    RsTraitAliasStub,
    RsFunctionStub,
    RsConstantStub,
    RsTypeAliasStub,
    RsForeignModStub,
    RsMacroStub,
    RsMacro2Stub,
    RsMacroCallStub,
);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFileStub {
    pub flags: u32,
}

impl RsFileStub {
    pub fn create(root: &SyntaxNode) -> RsFileStub {
        RsFileStub {
            flags: extract_flags_of(root, StubAttrFlagsKind::File),
        }
    }

    pub fn may_have_stdlib_attributes(&self) -> bool {
        self.flags & FileStubAttrFlags::MAY_HAVE_STDLIB_ATTRIBUTES != 0
    }

    pub fn may_have_recursion_limit_attribute(&self) -> bool {
        self.flags & FileStubAttrFlags::MAY_HAVE_RECURSION_LIMIT != 0
    }

    pub fn may_have_macro_use(&self) -> bool {
        self.flags & ModStubAttrFlags::MAY_HAVE_MACRO_USE != 0
    }
}

impl RsAttributeOwnerStub for RsFileStub {
    fn attr_flags(&self) -> u32 {
        self.flags
    }

    fn may_have_custom_derive(&self) -> bool {
        false
    }

    fn may_have_custom_attrs(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsExternCrateItemStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsExternCrateItemStub {
    pub fn may_have_macro_use(&self) -> bool {
        self.flags & ModStubAttrFlags::MAY_HAVE_MACRO_USE != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsUseItemStub {
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsUseItemStub {
    pub fn may_have_prelude_import(&self) -> bool {
        self.flags & UseItemStubAttrFlags::MAY_HAVE_PRELUDE_IMPORT != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsUseSpeckStub {
    pub is_star_import: bool,
    /// Distinguishes `use {aaa, bbb};` and `use ::{aaa, bbb};`.
    pub has_colon_colon: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsStructItemStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsStructItemStub {
    const IS_UNION_MASK: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;

    pub fn is_union(&self) -> bool {
        self.flags & Self::IS_UNION_MASK != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsEnumItemStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsEnumVariantStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsModDeclItemStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
}

impl RsModDeclItemStub {
    pub fn may_have_macro_use(&self) -> bool {
        self.flags & ModStubAttrFlags::MAY_HAVE_MACRO_USE != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsModItemStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsModItemStub {
    pub fn may_have_macro_use(&self) -> bool {
        self.flags & ModStubAttrFlags::MAY_HAVE_MACRO_USE != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsTraitItemStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsTraitItemStub {
    const UNSAFE_MASK: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;
    const AUTO_MASK: u32 = 1 << (CommonStubAttrFlags::NEXT_BIT + 1);

    pub fn is_unsafe(&self) -> bool {
        self.flags & Self::UNSAFE_MASK != 0
    }

    pub fn is_auto(&self) -> bool {
        self.flags & Self::AUTO_MASK != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsImplItemStub {
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsImplItemStub {
    const NEGATIVE_IMPL_MASK: u32 = 1 << ImplStubAttrFlags::NEXT_BIT;

    pub fn may_be_reservation_impl(&self) -> bool {
        self.flags & ImplStubAttrFlags::MAY_BE_RESERVATION_IMPL != 0
    }

    pub fn is_negative_impl(&self) -> bool {
        self.flags & Self::NEGATIVE_IMPL_MASK != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsTraitAliasStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFunctionStub {
    pub name: Option<SmolStr>,
    pub abi_name: Option<SmolStr>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsFunctionStub {
    const ABSTRACT_MASK: u32 = 1 << FunctionStubAttrFlags::NEXT_BIT;
    const CONST_MASK: u32 = 1 << (FunctionStubAttrFlags::NEXT_BIT + 1);
    const UNSAFE_MASK: u32 = 1 << (FunctionStubAttrFlags::NEXT_BIT + 2);
    const EXTERN_MASK: u32 = 1 << (FunctionStubAttrFlags::NEXT_BIT + 3);
    const VARIADIC_MASK: u32 = 1 << (FunctionStubAttrFlags::NEXT_BIT + 4);
    const ASYNC_MASK: u32 = 1 << (FunctionStubAttrFlags::NEXT_BIT + 5);
    const HAS_SELF_PARAMETER_MASK: u32 = 1 << (FunctionStubAttrFlags::NEXT_BIT + 6);
    /// The shift of the two bits holding the preferred braces.
    const PREFERRED_BRACES: u32 = FunctionStubAttrFlags::NEXT_BIT + 7;
    const SAFE_MASK: u32 = 1 << (FunctionStubAttrFlags::NEXT_BIT + 9);

    fn create(node: &SyntaxNode, body_may_have_stubs: bool) -> RsFunctionStub {
        let block = child_of_kind(node, BLOCK);
        let use_inner_attrs = block
            .as_ref()
            .is_some_and(|block| !block.green().is_unparsed_lazy() || body_may_have_stubs);
        let attrs = if use_inner_attrs {
            traversed_raw_attributes(node, true)
        } else {
            flatten_cfg_attrs(raw_outer_meta_items(node), true)
        };
        let mut flags = extract_flags(attrs, StubAttrFlagsKind::Function);
        let value_parameter_list = child_of_kind(node, VALUE_PARAMETER_LIST);
        set(&mut flags, Self::ABSTRACT_MASK, block.is_none());
        set(&mut flags, Self::CONST_MASK, has_token(node, CONST));
        set(&mut flags, Self::UNSAFE_MASK, has_token(node, UNSAFE));
        set(&mut flags, Self::SAFE_MASK, has_token(node, SAFE));
        set(
            &mut flags,
            Self::EXTERN_MASK,
            child_of_kind(node, EXTERN_ABI).is_some(),
        );
        set(
            &mut flags,
            Self::VARIADIC_MASK,
            value_parameter_list
                .as_ref()
                .is_some_and(|list| child_of_kind(list, VARIADIC).is_some()),
        );
        set(&mut flags, Self::ASYNC_MASK, has_token(node, ASYNC));
        set(
            &mut flags,
            Self::HAS_SELF_PARAMETER_MASK,
            value_parameter_list
                .as_ref()
                .is_some_and(|list| child_of_kind(list, SELF_PARAMETER).is_some()),
        );
        let name = derive_proc_macro_name(node).or_else(|| identifier_name(node));
        let preferred_braces = if flags & FunctionStubAttrFlags::MAY_BE_PROC_MACRO_DEF != 0 {
            guess_preferred_braces(node, name.as_deref())
        } else {
            MacroBraces::Parens
        };
        flags |= (preferred_braces as u32) << Self::PREFERRED_BRACES;
        RsFunctionStub {
            name,
            abi_name: child_of_kind(node, EXTERN_ABI)
                .or_else(|| {
                    let parent = node
                        .parent()
                        .filter(|it| it.kind() == FOREIGN_MOD_ITEM.raw())?;
                    child_of_kind(&parent, EXTERN_ABI)
                })
                .and_then(|abi| abi_literal(&abi)),
            flags,
            proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
        }
    }

    pub fn is_abstract(&self) -> bool {
        self.flags & Self::ABSTRACT_MASK != 0
    }

    pub fn is_const(&self) -> bool {
        self.flags & Self::CONST_MASK != 0
    }

    pub fn is_unsafe(&self) -> bool {
        self.flags & Self::UNSAFE_MASK != 0
    }

    /// Whether the function is a `safe fn` of an `unsafe extern` block.
    pub fn is_safe(&self) -> bool {
        self.flags & Self::SAFE_MASK != 0
    }

    pub fn is_extern(&self) -> bool {
        self.flags & Self::EXTERN_MASK != 0
    }

    pub fn is_variadic(&self) -> bool {
        self.flags & Self::VARIADIC_MASK != 0
    }

    pub fn is_async(&self) -> bool {
        self.flags & Self::ASYNC_MASK != 0
    }

    /// Stored because method resolution checks it for every candidate.
    pub fn has_self_parameters(&self) -> bool {
        self.flags & Self::HAS_SELF_PARAMETER_MASK != 0
    }

    pub fn may_be_proc_macro_def(&self) -> bool {
        self.flags & FunctionStubAttrFlags::MAY_BE_PROC_MACRO_DEF != 0
    }

    /// The braces a proc macro defined by the function is called with in its docs.
    pub fn preferred_braces(&self) -> MacroBraces {
        match (self.flags >> Self::PREFERRED_BRACES) & 3 {
            1 => MacroBraces::Bracks,
            2 => MacroBraces::Braces,
            _ => MacroBraces::Parens,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsConstantStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsConstantStub {
    const IS_MUT_MASK: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;
    const IS_CONST_MASK: u32 = 1 << (CommonStubAttrFlags::NEXT_BIT + 1);
    const IS_SAFE_MASK: u32 = 1 << (CommonStubAttrFlags::NEXT_BIT + 2);

    pub fn is_mut(&self) -> bool {
        self.flags & Self::IS_MUT_MASK != 0
    }

    pub fn is_const(&self) -> bool {
        self.flags & Self::IS_CONST_MASK != 0
    }

    /// Whether the item is a `safe static` of an `unsafe extern` block.
    pub fn is_safe(&self) -> bool {
        self.flags & Self::IS_SAFE_MASK != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsTypeAliasStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsForeignModStub {
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
    pub abi: Option<SmolStr>,
}

impl RsForeignModStub {
    const UNSAFE_MASK: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;

    /// Whether the block is an `unsafe extern` block.
    pub fn is_unsafe(&self) -> bool {
        self.flags & Self::UNSAFE_MASK != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsNamedFieldDeclStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsAliasStub {
    pub name: Option<SmolStr>,
}

/// The kind of the last segment of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathKind {
    Identifier,
    Self_,
    Super,
    CSelf,
    Crate,
    Malformed,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsPathStub {
    pub reference_name: Option<SmolStr>,
    pub has_colon_colon: bool,
    pub kind: PathKind,
    pub start_offset: TextSize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsTypeParameterStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsConstParameterStub {
    pub name: Option<SmolStr>,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsValueParameterStub {
    /// A short presentation of the pattern, `RsValueParameter.patText`.
    pub pat_text: Option<SmolStr>,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsSelfParameterStub {
    pub flags: u32,
}

impl RsSelfParameterStub {
    const IS_MUT_MASK: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;
    const IS_REF_MASK: u32 = 1 << (CommonStubAttrFlags::NEXT_BIT + 1);
    const IS_EXPLICIT_TYPE_MASK: u32 = 1 << (CommonStubAttrFlags::NEXT_BIT + 2);

    pub fn is_mut(&self) -> bool {
        self.flags & Self::IS_MUT_MASK != 0
    }

    pub fn is_ref(&self) -> bool {
        self.flags & Self::IS_REF_MASK != 0
    }

    pub fn is_explicit_type(&self) -> bool {
        self.flags & Self::IS_EXPLICIT_TYPE_MASK != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsRefLikeTypeStub {
    pub is_mut: bool,
    pub is_ref: bool,
    pub is_pointer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFnPointerTypeStub {
    pub abi_name: Option<SmolStr>,
    pub is_unsafe: bool,
    pub is_extern: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsTraitTypeStub {
    pub is_impl: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsPathTypeStub;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsArrayTypeStub {
    pub is_slice: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsLifetimeStub {
    pub name: Option<SmolStr>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsLifetimeParameterStub {
    pub name: Option<SmolStr>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMacroStub {
    pub name: Option<SmolStr>,
    pub macro_body: Option<Box<str>>,
    pub body_hash: Option<HashCode>,
    pub preferred_braces: MacroBraces,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsMacroStub {
    fn create(node: &SyntaxNode) -> RsMacroStub {
        let flags = extract_flags_of(node, StubAttrFlagsKind::Macro);
        // The first identifier is `macro_rules` itself.
        let name = node
            .children_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .filter(|token| token.kind() == IDENTIFIER.raw())
            .nth(1)
            .map(|token| unescape_identifier(token.text()));
        let macro_body = child_of_kind(node, MACRO_BODY).map(|body| body.text());
        RsMacroStub {
            body_hash: macro_body.as_deref().map(HashCode::compute),
            macro_body: macro_body.map(String::into_boxed_str),
            preferred_braces: guess_preferred_braces(node, name.as_deref()),
            name,
            flags,
            proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
        }
    }

    pub fn may_have_macro_export(&self) -> bool {
        self.flags & MacroStubAttrFlags::MAY_HAVE_MACRO_EXPORT != 0
    }

    pub fn may_have_macro_export_local_inner_macros(&self) -> bool {
        self.flags & MacroStubAttrFlags::MAY_HAVE_MACRO_EXPORT_LOCAL_INNER_MACROS != 0
    }

    pub fn may_have_rustc_builtin_macro(&self) -> bool {
        self.flags & MacroStubAttrFlags::MAY_HAVE_RUSTC_BUILTIN_MACRO != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMacro2Stub {
    pub name: Option<SmolStr>,
    pub macro_body: Box<str>,
    pub body_hash: HashCode,
    pub preferred_braces: MacroBraces,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsMacro2Stub {
    fn create(node: &SyntaxNode) -> RsMacro2Stub {
        let flags = extract_flags_of(node, StubAttrFlagsKind::Macro2);
        let name = identifier_name(node);
        let body = prepare_macro2_body(node);
        RsMacro2Stub {
            body_hash: HashCode::compute(&body),
            macro_body: body.into_boxed_str(),
            preferred_braces: guess_preferred_braces(node, name.as_deref()),
            name,
            flags,
            proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
        }
    }

    pub fn may_have_rustc_builtin_macro(&self) -> bool {
        self.flags & Macro2StubAttrFlags::MAY_HAVE_RUSTC_BUILTIN_MACRO != 0
    }
}

/// `RsMacro2.prepareMacroBody`: the body of a `macro` in the `macro_rules!` syntax.
fn prepare_macro2_body(node: &SyntaxNode) -> String {
    let pattern = child_of_kind(node, MACRO_PATTERN_CONTENTS);
    let expansion = child_of_kind(node, MACRO_EXPANSION_CONTENTS);
    match (pattern, expansion) {
        (Some(pattern), Some(expansion)) => {
            format!("{{({}) => {{{}}}}}", pattern.text(), expansion.text())
        }
        _ => {
            let mut body = String::from("{");
            for case in children_of_kind(node, MACRO_CASE) {
                body.push_str(&case.text());
            }
            body.push('}');
            body
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMacroCallStub {
    pub macro_body: Option<Box<str>>,
    pub body_hash: Option<HashCode>,
    pub body_start_offset: Option<TextSize>,
    pub flags: u32,
    pub proc_macro_info: Option<Box<RsProcMacroStubInfo>>,
}

impl RsMacroCallStub {
    fn create(node: &SyntaxNode) -> RsMacroCallStub {
        let flags = extract_flags_of(node, StubAttrFlagsKind::Common);
        let argument = node.children().find(|child| {
            matches!(
                SyntaxKind::from_raw(child.kind()),
                Some(
                    MACRO_ARGUMENT
                        | FORMAT_MACRO_ARGUMENT
                        | ASSERT_MACRO_ARGUMENT
                        | EXPR_MACRO_ARGUMENT
                        | VEC_MACRO_ARGUMENT
                        | CONCAT_MACRO_ARGUMENT
                        | ENV_MACRO_ARGUMENT
                        | ASM_MACRO_ARGUMENT
                )
            )
        });
        // The argument text without its braces.
        let body = argument.map(|argument| {
            let text = argument.text();
            let open_len = text.chars().next().map_or(0, char::len_utf8);
            let close_len = match text.chars().count() {
                0 | 1 => 0,
                _ => text.chars().next_back().map_or(0, char::len_utf8),
            };
            let body = text[open_len..text.len() - close_len].to_owned();
            (
                body,
                argument.text_range().start() + TextSize::new(open_len as u32),
            )
        });
        let (macro_body, body_start_offset) = match body {
            Some((body, start)) => (Some(body), Some(start)),
            None => (None, None),
        };
        RsMacroCallStub {
            body_hash: macro_body.as_deref().map(HashCode::compute),
            macro_body: macro_body.map(String::into_boxed_str),
            body_start_offset,
            flags,
            proc_macro_info: RsProcMacroStubInfo::extract_text_and_offset(flags, node),
        }
    }

    /// `RsMacroCallStub.bodyTextRange`
    pub fn body_text_range(&self) -> Option<TextRange> {
        let start = self.body_start_offset?;
        let body = self.macro_body.as_deref()?;
        Some(TextRange::at(start, TextSize::of(body)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsInnerAttrStub;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMetaItemStub {
    pub has_eq: bool,
    pub is_unsafe: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMetaItemArgsStub;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsBinaryOpStub {
    pub op: SmolStr,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsExprStmtStub {
    pub has_semicolon: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsLetDeclStub;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsBlockExprStub {
    pub is_unsafe: bool,
    pub is_async: bool,
    pub is_try: bool,
    pub is_const: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RsLitExprStub {
    pub kind: Option<RsStubLiteralKind>,
}

/// The value of a literal expression.
#[derive(Debug, Clone, PartialEq)]
pub enum RsStubLiteralKind {
    Boolean(bool),
    Char {
        value: Option<SmolStr>,
        is_byte: bool,
    },
    String {
        value: Option<Box<str>>,
        is_byte: bool,
        is_c_str: bool,
    },
    /// `ty` is the integer type suffix, like `u8`.
    Integer {
        value: Option<i64>,
        ty: Option<&'static str>,
    },
    /// `ty` is the float type suffix, `f32` or `f64`.
    Float {
        value: Option<f64>,
        ty: Option<&'static str>,
    },
}

impl RsStubLiteralKind {
    /// `RsLitExpr.stubKind`
    pub fn of_lit_expr(lit: &SyntaxNode) -> Option<RsStubLiteralKind> {
        let literal = lit
            .children_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .find_map(|token| RsLiteralKind::from_syntax_token(&token))?;
        Some(match literal.kind {
            RsLiteralKindKind::Boolean => RsStubLiteralKind::Boolean(literal.boolean_value()?),
            RsLiteralKindKind::Char { is_byte } => RsStubLiteralKind::Char {
                value: literal.text_value().map(SmolStr::from),
                is_byte,
            },
            RsLiteralKindKind::String { is_byte, is_c_str } => RsStubLiteralKind::String {
                value: literal.text_value().map(String::into_boxed_str),
                is_byte,
                is_c_str,
            },
            RsLiteralKindKind::Integer => RsStubLiteralKind::Integer {
                value: literal.integer_value(),
                ty: literal_suffix_type(&literal, INTEGER_TYPES),
            },
            RsLiteralKindKind::Float => RsStubLiteralKind::Float {
                value: literal.float_value(),
                ty: literal_suffix_type(&literal, FLOAT_TYPES),
            },
        })
    }

    pub fn string_value(&self) -> Option<&str> {
        match self {
            RsStubLiteralKind::String { value, .. } => value.as_deref(),
            _ => None,
        }
    }
}

/// The names of the integer types, `TyInteger.NAMES`.
pub const INTEGER_TYPES: &[&str] = &[
    "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
];

/// The names of the float types, `TyFloat.NAMES`.
pub const FLOAT_TYPES: &[&str] = &["f32", "f64"];

/// `TyInteger.fromSuffixedLiteral` / `TyFloat.fromSuffixedLiteral`, as the type name.
fn literal_suffix_type(literal: &RsLiteralKind, types: &[&'static str]) -> Option<&'static str> {
    let suffix = literal.suffix()?;
    types.iter().copied().find(|ty| *ty == suffix)
}

pub use crate::types::consts::const_::UnaryOperator;

/// `RsUnaryExpr.operatorType`
fn unary_operator(node: &SyntaxNode) -> Option<UnaryOperator> {
    Some(if has_token(node, RAW) {
        if has_token(node, CONST) {
            UnaryOperator::RawRefConst
        } else if has_token(node, MUT) {
            UnaryOperator::RawRefMut
        } else {
            return None;
        }
    } else if has_token(node, MUT) {
        UnaryOperator::RefMut
    } else if has_token(node, AND) {
        UnaryOperator::Ref
    } else if has_token(node, MUL) {
        UnaryOperator::Deref
    } else if has_token(node, MINUS) {
        UnaryOperator::Minus
    } else if has_token(node, EXCL) {
        UnaryOperator::Not
    } else if has_token(node, BOX) {
        UnaryOperator::Box
    } else {
        return None;
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsUnaryExprStub {
    pub operator_type: UnaryOperator,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsPolyboundStub {
    /// `?Sized`
    pub has_q: bool,
    /// `~const Trait`
    pub has_const: bool,
}

/// The kind of a visibility modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsVisStubKind {
    Pub,
    Crate,
    Restricted,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsVisStub {
    pub kind: RsVisStubKind,
}

/// The string literal of an `extern "abi"`.
fn abi_literal(extern_abi: &SyntaxNode) -> Option<SmolStr> {
    let lit = child_of_kind(extern_abi, LIT_EXPR)?;
    RsStubLiteralKind::of_lit_expr(&lit)?
        .string_value()
        .map(SmolStr::new)
}

/// `RsForeignModItem.abi`
fn extern_abi_name(node: &SyntaxNode) -> Option<SmolStr> {
    child_of_kind(node, EXTERN_ABI).and_then(|abi| abi_literal(&abi))
}

/// `RsPat.presentableText`
fn pat_presentable_text(pat: &SyntaxNode) -> String {
    let pats = |node: &SyntaxNode| -> Vec<String> {
        node.children()
            .filter(|child| RsPat::can_cast(child.kind()))
            .map(|child| pat_presentable_text(&child))
            .collect()
    };
    let path_text = |node: &SyntaxNode| {
        child_of_kind(node, PATH)
            .map(|path| path.text())
            .unwrap_or_default()
    };
    match SyntaxKind::from_raw(pat.kind()) {
        Some(PAT_TUP) => format!("({})", pats(pat).join(", ")),
        Some(PAT_SLICE) => format!("[{}]", pats(pat).join(", ")),
        Some(PAT_STRUCT) => {
            let fields: Vec<String> = children_of_kind(pat, PAT_FIELD)
                .map(|field| {
                    child_of_kind(&field, PAT_BINDING)
                        .or_else(|| child_of_kind(&field, PAT_FIELD_FULL))
                        .and_then(|it| token_text(&it, IDENTIFIER))
                        .map(String::from)
                        .unwrap_or_default()
                })
                .collect();
            format!("{} {{{}}}", path_text(pat), fields.join(", "))
        }
        Some(PAT_TUPLE_STRUCT) => format!("{}({})", path_text(pat), pats(pat).join(", ")),
        Some(PAT_IDENT) => child_of_kind(pat, PAT_BINDING)
            .and_then(|binding| token_text(&binding, IDENTIFIER))
            .map(String::from)
            .unwrap_or_default(),
        _ => pat.text(),
    }
}

/// The name of a custom derive, `Foo` in `#[proc_macro_derive(Foo)]`, which is the name of the
/// function (`RsFunctionImplMixin.getDeriveProcMacroNameIdentifier`). `None` if it cannot be
/// determined without resolve whether the function is a proc macro.
fn derive_proc_macro_name(function: &SyntaxNode) -> Option<SmolStr> {
    let mut derive = None;
    for meta_item in raw_outer_meta_items(function) {
        if can_be_attr_proc_macro(&meta_item) {
            return None;
        }
        if meta_item_name(&meta_item).as_deref() == Some("proc_macro_derive") {
            if derive.is_some() {
                return None;
            }
            derive = Some(meta_item);
        }
    }
    let first_arg = meta_item_args_list(&derive?).into_iter().next()?;
    identifier_name(&child_of_kind(&first_arg, PATH)?)
}

/// Whether `meta_item` is `cfg_attr` or can be an attribute proc macro call, judging by its
/// syntax only (`RsProcMacroPsiUtil.canBeProcMacroAttributeCallWithoutContextCheck`).
fn can_be_attr_proc_macro(meta_item: &SyntaxNode) -> bool {
    match meta_item_attribute_name(meta_item) {
        Some(name) => name == "cfg_attr" || !RS_BUILTIN_ATTRIBUTES.contains_key(&name),
        None => child_of_kind(meta_item, PATH)
            .and_then(|path| path_reference_name(&base_path(&path)))
            .is_some_and(|base| !RS_BUILTIN_TOOL_ATTRIBUTES.contains(&base.as_str())),
    }
}

/// `RsDocAndAttributeOwner.guessPreferredBraces`: the braces the outer docs of a macro
/// definition use most often to call the macro.
fn guess_preferred_braces(owner: &SyntaxNode, name: Option<&str>) -> MacroBraces {
    static MACRO_CALL_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[^A-Za-z0-9_])(?:r#)?(?P<name>[A-Za-z0-9_]+)(?-u:\s)*!(?-u:\s)*(?P<brace>[({\[])")
            .expect("invariant: the pattern is valid")
    });

    let documentation = outer_documentation(owner);
    if documentation.is_empty() {
        return MacroBraces::Parens;
    }
    let mut counts = [0usize; 3];
    for captures in MACRO_CALL_PATTERN.captures_iter(&documentation) {
        if captures.name("name").map(|it| it.as_str()) != name {
            continue;
        }
        let braces = match captures.name("brace").map(|it| it.as_str()) {
            Some("(") => MacroBraces::Parens,
            Some("[") => MacroBraces::Bracks,
            _ => MacroBraces::Braces,
        };
        counts[braces as usize] += 1;
    }
    let mut best: Option<(MacroBraces, usize)> = None;
    for braces in [
        MacroBraces::Parens,
        MacroBraces::Bracks,
        MacroBraces::Braces,
    ] {
        let count = counts[braces as usize];
        if count > 0 && best.is_none_or(|(_, best_count)| count > best_count) {
            best = Some((braces, count));
        }
    }
    best.map_or(MacroBraces::Parens, |(braces, _)| braces)
}

/// The outer documentation of `owner`, `documentation(withInner = false)`: its leading outer doc
/// comments and `#[doc = "..."]` attributes without decorations, joined by newlines.
fn outer_documentation(owner: &SyntaxNode) -> String {
    let mut lines: Vec<String> = Vec::new();
    for child in owner.children_with_tokens() {
        let kind = SyntaxKind::from_raw(child.kind());
        match (kind, &child) {
            (Some(OUTER_ATTR), SyntaxElement::Node(attr)) => {
                let Some(meta) = child_of_kind(attr, META_ITEM) else {
                    continue;
                };
                if meta_item_name(&meta).as_deref() != Some("doc") {
                    continue;
                }
                let value = child_of_kind(&meta, LIT_EXPR)
                    .and_then(|lit| RsStubLiteralKind::of_lit_expr(&lit))
                    .and_then(|kind| kind.string_value().map(str::to_owned));
                if let Some(value) = value {
                    lines.extend(value.lines().map(str::to_owned));
                }
            }
            (Some(OUTER_EOL_DOC_COMMENT), _) => {
                let text = child.text();
                lines.extend(text.lines().map(|line| {
                    line.trim_start()
                        .strip_prefix("///")
                        .unwrap_or(line)
                        .to_owned()
                }));
            }
            (Some(OUTER_BLOCK_DOC_COMMENT), _) => {
                let text = child.text();
                let text = text.strip_prefix("/**").unwrap_or(&text);
                let text = text.strip_suffix("*/").unwrap_or(text);
                lines.extend(text.lines().map(|line| {
                    let trimmed = line.trim_start();
                    trimmed.strip_prefix('*').unwrap_or(trimmed).to_owned()
                }));
            }
            (
                Some(
                    WHITE_SPACE
                    | EOL_COMMENT
                    | BLOCK_COMMENT
                    | INNER_EOL_DOC_COMMENT
                    | INNER_BLOCK_DOC_COMMENT,
                ),
                _,
            ) => {}
            _ => break,
        }
    }
    lines.join("\n")
}

/// A stub of a Rust stub tree, with access to its payload and to the other stubs of the tree.
#[derive(Clone, Copy)]
pub struct RsStubNode<'a> {
    tree: &'a StubTree,
    payloads: StubPayloads<'a, RsStubPayload>,
    id: StubId,
}

impl<'a> RsStubNode<'a> {
    /// The stub `id` of `tree`, or `None` if `tree` is not a Rust stub tree or has no such stub.
    pub fn new(tree: &'a StubTree, id: StubId) -> Option<RsStubNode<'a>> {
        let payloads = tree.payloads::<RsStubPayload>()?;
        (payloads.len() == tree.len() && (id.0 as usize) < payloads.len()).then_some(RsStubNode {
            tree,
            payloads,
            id,
        })
    }

    /// The file stub of `tree`.
    pub fn root(tree: &'a StubTree) -> Option<RsStubNode<'a>> {
        RsStubNode::new(tree, StubTree::ROOT)
    }

    fn with_id(&self, id: StubId) -> RsStubNode<'a> {
        RsStubNode { id, ..*self }
    }

    pub fn tree(&self) -> &'a StubTree {
        self.tree
    }

    pub fn id(&self) -> StubId {
        self.id
    }

    pub fn data(&self) -> &'a StubNodeData {
        self.tree.node(self.id)
    }

    pub fn kind(&self) -> SyntaxKind {
        SyntaxKind::from_raw(self.data().kind()).unwrap_or(ERROR)
    }

    pub fn ptr(&self) -> SyntaxNodePtr {
        self.data().ptr
    }

    pub fn text_range(&self) -> TextRange {
        self.ptr().range
    }

    pub fn payload(&self) -> &'a RsStubPayload {
        self.payloads
            .get(self.id)
            .expect("invariant: the stub has a payload")
    }

    /// The name of a named stub.
    pub fn name(&self) -> Option<&'a str> {
        self.payload().name()
    }

    pub fn parent(&self) -> Option<RsStubNode<'a>> {
        self.data().parent().map(|id| self.with_id(id))
    }

    pub fn children(
        &self,
    ) -> impl DoubleEndedIterator<Item = RsStubNode<'a>> + ExactSizeIterator + use<'a> {
        let this = *self;
        self.data().children().map(move |id| this.with_id(id))
    }

    /// `findChildStubByType`
    pub fn find_child_by_kind(&self, kind: SyntaxKind) -> Option<RsStubNode<'a>> {
        self.children().find(|child| child.kind() == kind)
    }

    pub fn children_of_kind(
        &self,
        kind: SyntaxKind,
    ) -> impl Iterator<Item = RsStubNode<'a>> + use<'a> {
        self.children().filter(move |child| child.kind() == kind)
    }

    /// The stub and its ancestors, innermost first, `stubAncestors`.
    pub fn ancestors(&self) -> impl Iterator<Item = RsStubNode<'a>> + use<'a> {
        std::iter::successors(Some(*self), RsStubNode::parent)
    }

    /// The stub and its descendants in preorder.
    pub fn descendants(&self) -> impl Iterator<Item = RsStubNode<'a>> + use<'a> {
        let this = *self;
        self.tree
            .descendants(self.id)
            .map(move |id| this.with_id(id))
    }

    /// The meta items of the attributes of an attribute owner stub,
    /// `RsAttributeOwnerStub.rawMetaItems`. Inner attributes of functions are taken from the body
    /// block stub and those of traits and impls from the members stub.
    pub fn raw_meta_items(&self) -> Vec<RsStubNode<'a>> {
        let attrs: Vec<RsStubNode<'a>> = match self.kind() {
            FUNCTION | IMPL_ITEM | TRAIT_ITEM => {
                let holder_kind = if self.kind() == FUNCTION {
                    BLOCK
                } else {
                    MEMBERS
                };
                let inner = self
                    .find_child_by_kind(holder_kind)
                    .map(|holder| holder.children_of_kind(INNER_ATTR).collect::<Vec<_>>())
                    .unwrap_or_default();
                self.children_of_kind(OUTER_ATTR).chain(inner).collect()
            }
            _ => self
                .children()
                .filter(|child| matches!(child.kind(), OUTER_ATTR | INNER_ATTR))
                .collect(),
        };
        attrs
            .iter()
            .filter_map(|attr| attr.find_child_by_kind(META_ITEM))
            .collect()
    }

    /// The meta items of the outer attributes, `RsAttributeOwnerStub.rawOuterMetaItems`.
    pub fn raw_outer_meta_items(&self) -> Vec<RsStubNode<'a>> {
        self.children_of_kind(OUTER_ATTR)
            .filter_map(|attr| attr.find_child_by_kind(META_ITEM))
            .collect()
    }

    /// The raw meta items with the attributes under `cfg_attr` flattened,
    /// `getTraversedRawAttributes`.
    pub fn traversed_raw_attributes(&self, with_cfg_attr_attribute: bool) -> Vec<RsStubNode<'a>> {
        let mut result = Vec::new();
        for meta in self.raw_meta_items() {
            if meta.meta_item_name() == Some("cfg_attr") {
                if with_cfg_attr_attribute {
                    result.push(meta);
                }
                result.extend(meta.meta_item_args_list().into_iter().skip(1));
            } else {
                result.push(meta);
            }
        }
        result
    }

    /// The path child, `RsUseSpeckStub.path`, `RsPathStub.path`, `RsMacroCallStub.path`,
    /// `RsMetaItemStub.path`.
    pub fn path(&self) -> Option<RsStubNode<'a>> {
        self.find_child_by_kind(PATH)
    }

    pub fn path_stub(&self) -> Option<&'a RsPathStub> {
        match self.payload() {
            RsStubPayload::Path(stub) => Some(stub),
            _ => None,
        }
    }

    /// The innermost qualifier of a path stub, `basePath()`.
    pub fn base_path(&self) -> RsStubNode<'a> {
        let mut path = *self;
        while let Some(qualifier) = path.path() {
            path = qualifier;
        }
        path
    }

    /// `RsExternCrateItemStub.alias`, `RsUseSpeckStub.alias`
    pub fn alias(&self) -> Option<RsStubNode<'a>> {
        self.find_child_by_kind(ALIAS)
    }

    /// `RsUseItemStub.useSpeck`
    pub fn use_speck(&self) -> Option<RsStubNode<'a>> {
        self.find_child_by_kind(USE_SPECK)
    }

    /// `RsUseSpeckStub.useGroup`
    pub fn use_group(&self) -> Option<RsStubNode<'a>> {
        self.find_child_by_kind(USE_GROUP)
    }

    /// `RsStructItemStub.blockFields`, `RsEnumVariantStub.blockFields`
    pub fn block_fields(&self) -> Option<RsStubNode<'a>> {
        self.find_child_by_kind(BLOCK_FIELDS)
    }

    /// `RsEnumItemStub.enumBody`
    pub fn enum_body(&self) -> Option<RsStubNode<'a>> {
        self.find_child_by_kind(ENUM_BODY)
    }

    /// `RsVisStub.visRestrictionPath`
    pub fn vis_restriction_path(&self) -> Option<RsStubNode<'a>> {
        self.find_child_by_kind(VIS_RESTRICTION)?.path()
    }

    /// `RsMetaItemStub.metaItemArgs`
    pub fn meta_item_args(&self) -> Option<RsStubNode<'a>> {
        self.find_child_by_kind(META_ITEM_ARGS)
    }

    /// `RsMetaItemArgsStub.metaItemList`
    pub fn meta_item_list(&self) -> Vec<RsStubNode<'a>> {
        self.children_of_kind(META_ITEM).collect()
    }

    /// `RsMetaItemPsiOrStub.metaItemArgsList`
    pub fn meta_item_args_list(&self) -> Vec<RsStubNode<'a>> {
        self.meta_item_args()
            .map(|args| args.meta_item_list())
            .unwrap_or_default()
    }

    /// The name of a meta item: the reference name of its path without `::`.
    pub fn meta_item_name(&self) -> Option<&'a str> {
        let path = self.path()?.path_stub()?;
        if path.has_colon_colon {
            return None;
        }
        path.reference_name.as_deref()
    }

    /// The string value of a `name = "value"` meta item, `RsMetaItemStub.value`.
    pub fn meta_item_value(&self) -> Option<&'a str> {
        match self.find_child_by_kind(LIT_EXPR)?.payload() {
            RsStubPayload::LitExpr(RsLitExprStub { kind: Some(kind) }) => kind.string_value(),
            _ => None,
        }
    }

    /// The first type reference child, `getStubChildOfType(RsTypeReference)`.
    pub fn type_reference(&self) -> Option<RsStubNode<'a>> {
        self.children()
            .find(|child| is_type_reference_kind(child.kind()))
    }
}

impl std::fmt::Debug for RsStubNode<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RsStubNode")
            .field("id", &self.id)
            .field("kind", &self.kind())
            .field("payload", self.payload())
            .finish()
    }
}

impl PartialEq for RsStubNode<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.tree, other.tree) && self.id == other.id
    }
}

impl Eq for RsStubNode<'_> {}

/// Whether `kind` is a type reference element type (a successor of `RsTypeReference`).
pub fn is_type_reference_kind(kind: SyntaxKind) -> bool {
    rover_syntax::token_type::RS_TYPES.contains(kind.raw())
}

impl<'a> RsPathPsiOrStub for RsStubNode<'a> {
    fn path(&self, _db: &RoverDb) -> Option<RsStubNode<'a>> {
        RsStubNode::path(self)
    }

    fn reference_name(&self, _db: &RoverDb) -> Option<SmolStr> {
        self.path_stub()?.reference_name.clone()
    }

    fn has_colon_colon(&self, _db: &RoverDb) -> bool {
        self.path_stub().is_some_and(|stub| stub.has_colon_colon)
    }

    fn kind(&self, _db: &RoverDb) -> PathKind {
        self.path_stub()
            .map_or(PathKind::Malformed, |stub| stub.kind)
    }
}

impl<'a> RsMetaItemPsiOrStub for RsStubNode<'a> {
    type Path = RsStubNode<'a>;
    type Args = RsStubNode<'a>;

    fn path(&self, _db: &RoverDb) -> Option<RsStubNode<'a>> {
        RsStubNode::path(self)
    }

    fn meta_item_args(&self, _db: &RoverDb) -> Option<RsStubNode<'a>> {
        RsStubNode::meta_item_args(self)
    }

    fn has_eq(&self, _db: &RoverDb) -> bool {
        matches!(
            self.payload(),
            RsStubPayload::MetaItem(RsMetaItemStub { has_eq: true, .. })
        )
    }

    fn is_unsafe(&self, _db: &RoverDb) -> bool {
        matches!(
            self.payload(),
            RsStubPayload::MetaItem(RsMetaItemStub {
                is_unsafe: true,
                ..
            })
        )
    }

    fn value(&self, _db: &RoverDb) -> Option<String> {
        self.meta_item_value().map(String::from)
    }
}

impl<'a> RsMetaItemArgsPsiOrStub for RsStubNode<'a> {
    type MetaItem = RsStubNode<'a>;

    fn meta_item_list(&self, _db: &RoverDb) -> Vec<RsStubNode<'a>> {
        RsStubNode::meta_item_list(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stub tree stores one payload per stub, so rare large stubs are boxed. Literal stubs
    /// are the largest unboxed ones.
    #[test]
    fn payload_size() {
        assert_eq!(size_of::<RsStubPayload>(), size_of::<RsLitExprStub>());
        assert!(size_of::<RsStubPayload>() <= 40);
    }
}
