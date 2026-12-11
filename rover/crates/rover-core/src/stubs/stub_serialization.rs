//! The binary encoding of Rust stub trees for the persistent stub cache, the counterpart of
//! `RsStubElementType.serialize`/`deserialize`.

use rover_base::stdext::HashCode;
use rover_base::text::TextSize;
use rover_db::persistent::{ByteReader, ByteWriter};
use rover_db::stubs::{StubTree, StubTreeCodec};
use rover_syntax::literal::MacroBraces;
use smol_str::SmolStr;

use crate::stubs::stub_implementations::*;
use crate::stubs::stub_interfaces::RsProcMacroStubInfo;

/// The version of the encoding, a part of the fingerprint of persistent stub caches. Must be
/// bumped whenever the encoding or the stub builder changes.
pub const STUB_SERIALIZATION_VERSION: u32 = 1;

/// The codec of stub trees with [`RsStubPayload`]s.
pub const RS_STUB_TREE_CODEC: StubTreeCodec = StubTreeCodec {
    encode: encode_stub_tree,
    decode: decode_stub_tree,
};

pub fn encode_stub_tree(tree: &StubTree, out: &mut ByteWriter) -> Option<()> {
    let payloads = tree.payloads::<RsStubPayload>()?;
    tree.write_nodes(out);
    for payload in payloads {
        write_payload(out, payload);
    }
    Some(())
}

pub fn decode_stub_tree(input: &mut ByteReader<'_>) -> Option<StubTree> {
    let nodes = StubTree::read_nodes(input)?;
    let payloads = (0..nodes.len()).map_while(|_| read_payload(input));
    StubTree::from_parts(nodes, payloads)
}

fn write_payload(out: &mut ByteWriter, payload: &RsStubPayload) {
    match payload {
        RsStubPayload::File(stub) => {
            out.write_u8(0);
            out.write_u32(stub.flags);
        }
        RsStubPayload::Placeholder => out.write_u8(1),
        RsStubPayload::ExternCrateItem(stub) => {
            out.write_u8(2);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::UseItem(stub) => {
            out.write_u8(3);
            write_item(out, None, stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::UseSpeck(stub) => {
            out.write_u8(4);
            out.write_bool(stub.is_star_import);
            out.write_bool(stub.has_colon_colon);
        }
        RsStubPayload::StructItem(stub) => {
            out.write_u8(5);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::EnumItem(stub) => {
            out.write_u8(6);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::EnumVariant(stub) => {
            out.write_u8(7);
            write_named(out, stub.name.as_deref(), stub.flags);
        }
        RsStubPayload::ModDeclItem(stub) => {
            out.write_u8(8);
            write_named(out, stub.name.as_deref(), stub.flags);
        }
        RsStubPayload::ModItem(stub) => {
            out.write_u8(9);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::TraitItem(stub) => {
            out.write_u8(10);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::ImplItem(stub) => {
            out.write_u8(11);
            write_item(out, None, stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::TraitAlias(stub) => {
            out.write_u8(12);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::Function(stub) => {
            out.write_u8(13);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
            out.write_opt_str(stub.abi_name.as_deref());
        }
        RsStubPayload::Constant(stub) => {
            out.write_u8(14);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::TypeAlias(stub) => {
            out.write_u8(15);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
        }
        RsStubPayload::ForeignMod(stub) => {
            out.write_u8(16);
            write_item(out, None, stub.flags, &stub.proc_macro_info);
            out.write_opt_str(stub.abi.as_deref());
        }
        RsStubPayload::NamedFieldDecl(stub) => {
            out.write_u8(17);
            write_named(out, stub.name.as_deref(), stub.flags);
        }
        RsStubPayload::Alias(stub) => {
            out.write_u8(18);
            out.write_opt_str(stub.name.as_deref());
        }
        RsStubPayload::Path(stub) => {
            out.write_u8(19);
            out.write_opt_str(stub.reference_name.as_deref());
            out.write_bool(stub.has_colon_colon);
            out.write_u8(match stub.kind {
                PathKind::Identifier => 0,
                PathKind::Self_ => 1,
                PathKind::Super => 2,
                PathKind::CSelf => 3,
                PathKind::Crate => 4,
                PathKind::Malformed => 5,
            });
            out.write_u32(u32::from(stub.start_offset));
        }
        RsStubPayload::TypeParameter(stub) => {
            out.write_u8(20);
            write_named(out, stub.name.as_deref(), stub.flags);
        }
        RsStubPayload::ConstParameter(stub) => {
            out.write_u8(21);
            write_named(out, stub.name.as_deref(), stub.flags);
        }
        RsStubPayload::ValueParameter(stub) => {
            out.write_u8(22);
            write_named(out, stub.pat_text.as_deref(), stub.flags);
        }
        RsStubPayload::SelfParameter(stub) => {
            out.write_u8(23);
            out.write_u32(stub.flags);
        }
        RsStubPayload::RefLikeType(stub) => {
            out.write_u8(24);
            out.write_bool(stub.is_mut);
            out.write_bool(stub.is_ref);
            out.write_bool(stub.is_pointer);
        }
        RsStubPayload::FnPointerType(stub) => {
            out.write_u8(25);
            out.write_opt_str(stub.abi_name.as_deref());
            out.write_bool(stub.is_unsafe);
            out.write_bool(stub.is_extern);
        }
        RsStubPayload::TraitType(stub) => {
            out.write_u8(26);
            out.write_bool(stub.is_impl);
        }
        RsStubPayload::PathType(RsPathTypeStub) => out.write_u8(27),
        RsStubPayload::ArrayType(stub) => {
            out.write_u8(28);
            out.write_bool(stub.is_slice);
        }
        RsStubPayload::Lifetime(stub) => {
            out.write_u8(29);
            out.write_opt_str(stub.name.as_deref());
        }
        RsStubPayload::LifetimeParameter(stub) => {
            out.write_u8(30);
            out.write_opt_str(stub.name.as_deref());
        }
        RsStubPayload::Macro(stub) => {
            out.write_u8(31);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
            out.write_opt_str(stub.macro_body.as_deref());
            write_opt_hash(out, stub.body_hash);
            write_braces(out, stub.preferred_braces);
        }
        RsStubPayload::Macro2(stub) => {
            out.write_u8(32);
            write_item(out, stub.name.as_deref(), stub.flags, &stub.proc_macro_info);
            out.write_str(&stub.macro_body);
            out.write_bytes(stub.body_hash.as_bytes());
            write_braces(out, stub.preferred_braces);
        }
        RsStubPayload::MacroCall(stub) => {
            out.write_u8(33);
            write_item(out, None, stub.flags, &stub.proc_macro_info);
            out.write_opt_str(stub.macro_body.as_deref());
            write_opt_hash(out, stub.body_hash);
            match stub.body_start_offset {
                Some(offset) => {
                    out.write_bool(true);
                    out.write_u32(u32::from(offset));
                }
                None => out.write_bool(false),
            }
        }
        RsStubPayload::InnerAttr(RsInnerAttrStub) => out.write_u8(34),
        RsStubPayload::MetaItem(stub) => {
            out.write_u8(35);
            out.write_bool(stub.has_eq);
            out.write_bool(stub.is_unsafe);
        }
        RsStubPayload::MetaItemArgs(RsMetaItemArgsStub) => out.write_u8(36),
        RsStubPayload::BinaryOp(stub) => {
            out.write_u8(37);
            out.write_str(&stub.op);
        }
        RsStubPayload::ExprStmt(stub) => {
            out.write_u8(38);
            out.write_bool(stub.has_semicolon);
        }
        RsStubPayload::LetDecl(RsLetDeclStub) => out.write_u8(39),
        RsStubPayload::BlockExpr(stub) => {
            out.write_u8(40);
            out.write_bool(stub.is_unsafe);
            out.write_bool(stub.is_async);
            out.write_bool(stub.is_try);
            out.write_bool(stub.is_const);
        }
        RsStubPayload::LitExpr(stub) => {
            out.write_u8(41);
            write_literal(out, stub.kind.as_ref());
        }
        RsStubPayload::UnaryExpr(stub) => {
            out.write_u8(42);
            out.write_u8(match stub.operator_type {
                UnaryOperator::Ref => 0,
                UnaryOperator::RefMut => 1,
                UnaryOperator::Deref => 2,
                UnaryOperator::Minus => 3,
                UnaryOperator::Not => 4,
                UnaryOperator::Box => 5,
                UnaryOperator::RawRefConst => 6,
                UnaryOperator::RawRefMut => 7,
            });
        }
        RsStubPayload::Polybound(stub) => {
            out.write_u8(43);
            out.write_bool(stub.has_q);
            out.write_bool(stub.has_const);
        }
        RsStubPayload::Vis(stub) => {
            out.write_u8(44);
            out.write_u8(match stub.kind {
                RsVisStubKind::Pub => 0,
                RsVisStubKind::Crate => 1,
                RsVisStubKind::Restricted => 2,
            });
        }
    }
}

fn read_payload(input: &mut ByteReader<'_>) -> Option<RsStubPayload> {
    Some(match input.read_u8()? {
        0 => RsStubPayload::File(RsFileStub {
            flags: input.read_u32()?,
        }),
        1 => RsStubPayload::Placeholder,
        2 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::ExternCrateItem(Box::new(RsExternCrateItemStub {
                name,
                flags,
                proc_macro_info,
            }))
        }
        3 => {
            let (_, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::UseItem(RsUseItemStub {
                flags,
                proc_macro_info,
            })
        }
        4 => RsStubPayload::UseSpeck(RsUseSpeckStub {
            is_star_import: input.read_bool()?,
            has_colon_colon: input.read_bool()?,
        }),
        5 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::StructItem(Box::new(RsStructItemStub {
                name,
                flags,
                proc_macro_info,
            }))
        }
        6 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::EnumItem(Box::new(RsEnumItemStub {
                name,
                flags,
                proc_macro_info,
            }))
        }
        7 => {
            let (name, flags) = read_named(input)?;
            RsStubPayload::EnumVariant(RsEnumVariantStub { name, flags })
        }
        8 => {
            let (name, flags) = read_named(input)?;
            RsStubPayload::ModDeclItem(RsModDeclItemStub { name, flags })
        }
        9 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::ModItem(Box::new(RsModItemStub {
                name,
                flags,
                proc_macro_info,
            }))
        }
        10 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::TraitItem(Box::new(RsTraitItemStub {
                name,
                flags,
                proc_macro_info,
            }))
        }
        11 => {
            let (_, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::ImplItem(RsImplItemStub {
                flags,
                proc_macro_info,
            })
        }
        12 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::TraitAlias(Box::new(RsTraitAliasStub {
                name,
                flags,
                proc_macro_info,
            }))
        }
        13 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::Function(Box::new(RsFunctionStub {
                name,
                abi_name: read_opt_smol_str(input)?,
                flags,
                proc_macro_info,
            }))
        }
        14 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::Constant(Box::new(RsConstantStub {
                name,
                flags,
                proc_macro_info,
            }))
        }
        15 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::TypeAlias(Box::new(RsTypeAliasStub {
                name,
                flags,
                proc_macro_info,
            }))
        }
        16 => {
            let (_, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::ForeignMod(Box::new(RsForeignModStub {
                flags,
                proc_macro_info,
                abi: read_opt_smol_str(input)?,
            }))
        }
        17 => {
            let (name, flags) = read_named(input)?;
            RsStubPayload::NamedFieldDecl(RsNamedFieldDeclStub { name, flags })
        }
        18 => RsStubPayload::Alias(RsAliasStub {
            name: read_opt_smol_str(input)?,
        }),
        19 => RsStubPayload::Path(RsPathStub {
            reference_name: read_opt_smol_str(input)?,
            has_colon_colon: input.read_bool()?,
            kind: match input.read_u8()? {
                0 => PathKind::Identifier,
                1 => PathKind::Self_,
                2 => PathKind::Super,
                3 => PathKind::CSelf,
                4 => PathKind::Crate,
                5 => PathKind::Malformed,
                _ => return None,
            },
            start_offset: TextSize::new(input.read_u32()?),
        }),
        20 => {
            let (name, flags) = read_named(input)?;
            RsStubPayload::TypeParameter(RsTypeParameterStub { name, flags })
        }
        21 => {
            let (name, flags) = read_named(input)?;
            RsStubPayload::ConstParameter(RsConstParameterStub { name, flags })
        }
        22 => {
            let (pat_text, flags) = read_named(input)?;
            RsStubPayload::ValueParameter(RsValueParameterStub { pat_text, flags })
        }
        23 => RsStubPayload::SelfParameter(RsSelfParameterStub {
            flags: input.read_u32()?,
        }),
        24 => RsStubPayload::RefLikeType(RsRefLikeTypeStub {
            is_mut: input.read_bool()?,
            is_ref: input.read_bool()?,
            is_pointer: input.read_bool()?,
        }),
        25 => RsStubPayload::FnPointerType(RsFnPointerTypeStub {
            abi_name: read_opt_smol_str(input)?,
            is_unsafe: input.read_bool()?,
            is_extern: input.read_bool()?,
        }),
        26 => RsStubPayload::TraitType(RsTraitTypeStub {
            is_impl: input.read_bool()?,
        }),
        27 => RsStubPayload::PathType(RsPathTypeStub),
        28 => RsStubPayload::ArrayType(RsArrayTypeStub {
            is_slice: input.read_bool()?,
        }),
        29 => RsStubPayload::Lifetime(RsLifetimeStub {
            name: read_opt_smol_str(input)?,
        }),
        30 => RsStubPayload::LifetimeParameter(RsLifetimeParameterStub {
            name: read_opt_smol_str(input)?,
        }),
        31 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::Macro(Box::new(RsMacroStub {
                name,
                macro_body: input.read_opt_str()?.map(Box::from),
                body_hash: read_opt_hash(input)?,
                preferred_braces: read_braces(input)?,
                flags,
                proc_macro_info,
            }))
        }
        32 => {
            let (name, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::Macro2(Box::new(RsMacro2Stub {
                name,
                macro_body: Box::from(input.read_str()?),
                body_hash: read_hash(input)?,
                preferred_braces: read_braces(input)?,
                flags,
                proc_macro_info,
            }))
        }
        33 => {
            let (_, flags, proc_macro_info) = read_item(input)?;
            RsStubPayload::MacroCall(Box::new(RsMacroCallStub {
                macro_body: input.read_opt_str()?.map(Box::from),
                body_hash: read_opt_hash(input)?,
                body_start_offset: if input.read_bool()? {
                    Some(TextSize::new(input.read_u32()?))
                } else {
                    None
                },
                flags,
                proc_macro_info,
            }))
        }
        34 => RsStubPayload::InnerAttr(RsInnerAttrStub),
        35 => RsStubPayload::MetaItem(RsMetaItemStub {
            has_eq: input.read_bool()?,
            is_unsafe: input.read_bool()?,
        }),
        36 => RsStubPayload::MetaItemArgs(RsMetaItemArgsStub),
        37 => RsStubPayload::BinaryOp(RsBinaryOpStub {
            op: SmolStr::new(input.read_str()?),
        }),
        38 => RsStubPayload::ExprStmt(RsExprStmtStub {
            has_semicolon: input.read_bool()?,
        }),
        39 => RsStubPayload::LetDecl(RsLetDeclStub),
        40 => RsStubPayload::BlockExpr(RsBlockExprStub {
            is_unsafe: input.read_bool()?,
            is_async: input.read_bool()?,
            is_try: input.read_bool()?,
            is_const: input.read_bool()?,
        }),
        41 => RsStubPayload::LitExpr(RsLitExprStub {
            kind: read_literal(input)?,
        }),
        42 => RsStubPayload::UnaryExpr(RsUnaryExprStub {
            operator_type: match input.read_u8()? {
                0 => UnaryOperator::Ref,
                1 => UnaryOperator::RefMut,
                2 => UnaryOperator::Deref,
                3 => UnaryOperator::Minus,
                4 => UnaryOperator::Not,
                5 => UnaryOperator::Box,
                6 => UnaryOperator::RawRefConst,
                7 => UnaryOperator::RawRefMut,
                _ => return None,
            },
        }),
        43 => RsStubPayload::Polybound(RsPolyboundStub {
            has_q: input.read_bool()?,
            has_const: input.read_bool()?,
        }),
        44 => RsStubPayload::Vis(RsVisStub {
            kind: match input.read_u8()? {
                0 => RsVisStubKind::Pub,
                1 => RsVisStubKind::Crate,
                2 => RsVisStubKind::Restricted,
                _ => return None,
            },
        }),
        _ => return None,
    })
}

fn write_named(out: &mut ByteWriter, name: Option<&str>, flags: u32) {
    out.write_opt_str(name);
    out.write_u32(flags);
}

fn read_named(input: &mut ByteReader<'_>) -> Option<(Option<SmolStr>, u32)> {
    Some((read_opt_smol_str(input)?, input.read_u32()?))
}

fn write_item(
    out: &mut ByteWriter,
    name: Option<&str>,
    flags: u32,
    proc_macro_info: &Option<Box<RsProcMacroStubInfo>>,
) {
    write_named(out, name, flags);
    match proc_macro_info {
        Some(info) => {
            out.write_bool(true);
            out.write_str(&info.stubbed_text);
            write_opt_hash(out, info.stubbed_text_hash);
            out.write_u32(u32::from(info.end_of_attrs_offset));
            out.write_u32(u32::from(info.start_offset));
        }
        None => out.write_bool(false),
    }
}

type ItemData = (Option<SmolStr>, u32, Option<Box<RsProcMacroStubInfo>>);

fn read_item(input: &mut ByteReader<'_>) -> Option<ItemData> {
    let (name, flags) = read_named(input)?;
    let proc_macro_info = if input.read_bool()? {
        Some(Box::new(RsProcMacroStubInfo {
            stubbed_text: Box::from(input.read_str()?),
            stubbed_text_hash: read_opt_hash(input)?,
            end_of_attrs_offset: TextSize::new(input.read_u32()?),
            start_offset: TextSize::new(input.read_u32()?),
        }))
    } else {
        None
    };
    Some((name, flags, proc_macro_info))
}

fn read_opt_smol_str(input: &mut ByteReader<'_>) -> Option<Option<SmolStr>> {
    Some(input.read_opt_str()?.map(SmolStr::new))
}

fn write_opt_hash(out: &mut ByteWriter, hash: Option<HashCode>) {
    match hash {
        Some(hash) => {
            out.write_bool(true);
            out.write_bytes(hash.as_bytes());
        }
        None => out.write_bool(false),
    }
}

fn read_hash(input: &mut ByteReader<'_>) -> Option<HashCode> {
    HashCode::from_byte_array(input.read_bytes(HashCode::ARRAY_LEN)?)
}

fn read_opt_hash(input: &mut ByteReader<'_>) -> Option<Option<HashCode>> {
    if input.read_bool()? {
        read_hash(input).map(Some)
    } else {
        Some(None)
    }
}

fn write_braces(out: &mut ByteWriter, braces: MacroBraces) {
    out.write_u8(match braces {
        MacroBraces::Parens => 0,
        MacroBraces::Bracks => 1,
        MacroBraces::Braces => 2,
    });
}

fn read_braces(input: &mut ByteReader<'_>) -> Option<MacroBraces> {
    Some(match input.read_u8()? {
        0 => MacroBraces::Parens,
        1 => MacroBraces::Bracks,
        2 => MacroBraces::Braces,
        _ => return None,
    })
}

fn write_literal(out: &mut ByteWriter, kind: Option<&RsStubLiteralKind>) {
    let write_suffix = |out: &mut ByteWriter, ty: Option<&str>| out.write_opt_str(ty);
    match kind {
        None => out.write_u8(0),
        Some(RsStubLiteralKind::Boolean(value)) => {
            out.write_u8(1);
            out.write_bool(*value);
        }
        Some(RsStubLiteralKind::Char { value, is_byte }) => {
            out.write_u8(2);
            out.write_opt_str(value.as_deref());
            out.write_bool(*is_byte);
        }
        Some(RsStubLiteralKind::String {
            value,
            is_byte,
            is_c_str,
        }) => {
            out.write_u8(3);
            out.write_opt_str(value.as_deref());
            out.write_bool(*is_byte);
            out.write_bool(*is_c_str);
        }
        Some(RsStubLiteralKind::Integer { value, ty }) => {
            out.write_u8(4);
            match value {
                Some(value) => {
                    out.write_bool(true);
                    out.write_i64(*value);
                }
                None => out.write_bool(false),
            }
            write_suffix(out, *ty);
        }
        Some(RsStubLiteralKind::Float { value, ty }) => {
            out.write_u8(5);
            match value {
                Some(value) => {
                    out.write_bool(true);
                    out.write_f64(*value);
                }
                None => out.write_bool(false),
            }
            write_suffix(out, *ty);
        }
    }
}

fn read_literal(input: &mut ByteReader<'_>) -> Option<Option<RsStubLiteralKind>> {
    let read_suffix =
        |input: &mut ByteReader<'_>, types: &[&'static str]| match input.read_opt_str()? {
            Some(suffix) => types.iter().copied().find(|ty| *ty == suffix).map(Some),
            None => Some(None),
        };
    Some(Some(match input.read_u8()? {
        0 => return Some(None),
        1 => RsStubLiteralKind::Boolean(input.read_bool()?),
        2 => RsStubLiteralKind::Char {
            value: read_opt_smol_str(input)?,
            is_byte: input.read_bool()?,
        },
        3 => RsStubLiteralKind::String {
            value: input.read_opt_str()?.map(Box::from),
            is_byte: input.read_bool()?,
            is_c_str: input.read_bool()?,
        },
        4 => RsStubLiteralKind::Integer {
            value: if input.read_bool()? {
                Some(input.read_i64()?)
            } else {
                None
            },
            ty: read_suffix(input, INTEGER_TYPES)?,
        },
        5 => RsStubLiteralKind::Float {
            value: if input.read_bool()? {
                Some(input.read_f64()?)
            } else {
                None
            },
            ty: read_suffix(input, FLOAT_TYPES)?,
        },
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use rover_syntax::parser::parse_file_with_origin;
    use rover_syntax::red::TreeOrigin;

    use super::*;
    use crate::stubs::stub_builder::RsStubBuilder;

    const SOURCE: &str = r#"
        #![no_std]
        #![recursion_limit = "256"]
        extern crate alloc as a;
        pub(crate) use foo::{bar::*, baz as qux};
        use ::{x, y};
        #[derive(Debug, Clone)]
        pub struct S<'a, T: ?Sized + ~const Tr, const N: usize = 3> where T: 'a {
            #[cfg(unix)] pub field: &'a mut T,
            other: [u8; N],
        }
        pub union U { a: *const u8, b: fn(u8) -> u8 }
        enum E { A = 1 + 2, B(i64), C { x: f64 } }
        mod m;
        #[my_attr] mod inline { fn f() {} }
        pub unsafe auto trait Tr: Sized { type Item; const C: u32 = -1; fn m(&mut self, (a, b): (u8, u8)); }
        trait Alias = Tr + Send;
        impl<T> !Send for S<'static, T> {}
        pub const extern "C" fn ext(x: u8, ...) -> impl Fn() + 'static { || {} }
        async unsafe fn g() { let x = { struct Local; }; }
        const K: &str = "text";
        static mut M: u8 = b'x';
        static F: f32 = 1.5f32;
        static I: u64 = 0xFFu64;
        static B: bool = true;
        static CS: &core::ffi::CStr = c"c";
        type T2 = dyn Fn(u8) -> !;
        unsafe extern "C" { safe fn foreign(); }
        macro_rules! mac { ($x:expr) => { $x }; }
        pub macro m2($x:expr) { $x }
        mac!(1);
        #[cfg(test)] mac! { 2 }
        fn body() -> [u8; { let x = 1; x + 2 }] { [0; 3] }
        fn ptrs(_: &raw const u8, _: *mut u8) { let r = &raw mut *p; }
        const NEG: i32 = !-1;
    "#;

    #[test]
    fn stub_tree_round_trip() {
        let file = parse_file_with_origin(SOURCE, TreeOrigin::synthetic());
        let tree = RsStubBuilder::build(&file.syntax_node());
        let payloads = tree.payloads::<RsStubPayload>().unwrap();
        for tag in 0..=44 {
            assert!(
                payloads.iter().any(|it| payload_tag(it) == tag),
                "no payload with tag {tag}"
            );
        }

        let mut out = ByteWriter::new();
        encode_stub_tree(&tree, &mut out).unwrap();
        let bytes = out.finish();
        let mut input = ByteReader::new(&bytes);
        let decoded = decode_stub_tree(&mut input).unwrap();
        assert!(input.is_empty());
        assert_eq!(decoded.nodes(), tree.nodes());
        assert_eq!(decoded.payloads::<RsStubPayload>(), Some(payloads));

        for len in [0, 1, bytes.len() / 3, bytes.len() - 1] {
            assert!(decode_stub_tree(&mut ByteReader::new(&bytes[..len])).is_none());
        }
    }

    fn payload_tag(payload: &RsStubPayload) -> u8 {
        let mut out = ByteWriter::new();
        write_payload(&mut out, payload);
        out.finish()[0]
    }
}
