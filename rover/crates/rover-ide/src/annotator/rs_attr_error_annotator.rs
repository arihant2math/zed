//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsAttrErrorAnnotator.kt

use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::stdext::UtilsI64Ext;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::lang_core::rs_psi_pattern::RsPsiPattern;
use rover_core::psi::builtin_attributes::{
    AttributeDuplicates, AttributeInfo, AttributeTemplate, RS_BUILTIN_ATTRIBUTES,
};
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{
    AnyRsAttr, AnyRsDocAndAttributeOwner, AttributeTemplateType, CfgUtilsExt,
    RsDocAndAttributeOwnerExt, RsElementExt, RsElementPsiElementExt, RsLitExprExt, RsMetaItemExt,
    RsMetaItemRsMetaItemPsiOrStubExt, RsMod, unsafe_wrapper_keyword,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::stubs::common::RsMetaItemPsiOrStub;
use rover_core::types::ty::ty::TyInteger;
use rover_core::utils::rs_diagnostic::{
    FixDescriptor, IdeFix, RsDiagnostic, RsDiagnosticKind, RsDiagnosticRsElementExt, Severity,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsEnumItem, RsInnerAttr, RsMetaItem, RsPath, RsStructItem};
use rover_syntax::literal::{RsLitExprExt as RsSyntaxLitExprExt, RsLiteralKindKind};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::fixes::add_attr_parentheses_fix::AddAttrParenthesesFix;
use crate::fixes::convert_malformed_cfg_not_pattern_to_cfg_all_pattern_fix::ConvertMalformedCfgNotPatternToCfgAllPatternFix;
use crate::fixes::convert_to_unsuffixed_integer_fix::ConvertToUnsuffixedIntegerFix;
use crate::fixes::name_suggestion_fix::{ElementFactory, NameSuggestionFix};
use crate::fixes::remove_attr_fix::RemoveAttrFix;
use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::fixes::remove_meta_item_fix::RemoveMetaItemFix;
use crate::fixes::remove_repr_value_fix::RemoveReprValueFix;
use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{
    AnnotationHolder, HighlightSeverity, ProblemHighlightType, RsAnnotationHolder,
};

/// Reports malformed and misused built-in attributes: `deprecated`, `feature`, `cfg`,
/// `cfg_attr`, `repr` and `derive` checks, attribute templates, delimiters, literal suffixes and
/// duplicated attributes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAttrErrorAnnotator;

impl AnnotatorBase for RsAttrErrorAnnotator {
    const NAME: &'static str = "RsAttrErrorAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        let SyntaxElement::Node(node) = element else {
            return;
        };

        if let Some(meta_item) = RsMetaItem::cast(node.clone()) {
            let meta_item = PsiNode::new(meta_item);
            let mut context = ProcessingContext::new();
            if !meta_item.is_root_meta_item(db, Some(&mut context)) {
                return;
            }

            check_meta_bad_delim(db, &meta_item, holder);
            check_attr_template_compatible(db, &meta_item, holder);
            check_literal_suffix(db, &meta_item, holder);
            check_unsafe_attribute(db, &meta_item, holder);

            let Some(name) = meta_item.name(db) else {
                return;
            };
            match name.as_str() {
                "deprecated" => check_deprecated_attr(db, &meta_item, holder),
                "feature" => check_feature_attribute(
                    db,
                    &meta_item,
                    &mut RsAnnotationHolder::new(holder),
                    &context,
                ),
                "cfg" | "cfg_attr" => {
                    check_root_cfg_predicate(db, &meta_item, &mut RsAnnotationHolder::new(holder))
                }
                "repr" => check_repr_attr(
                    db,
                    &meta_item,
                    &mut RsAnnotationHolder::new(holder),
                    &context,
                ),
                "derive" => check_derive_attr(db, &meta_item, &mut RsAnnotationHolder::new(holder)),
                _ => {}
            }
            return;
        }

        if let Some(owner) =
            AnyRsDocAndAttributeOwner::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
        {
            check_rs_doc_and_attribute_owner(db, &owner, holder);
        }
    }
}

/// A quick fix shared by the diagnostic that carries it as a [`FixDescriptor`] and the
/// annotation created from the diagnostic.
struct SharedFix(Arc<dyn LocalQuickFix>);

impl LocalQuickFix for SharedFix {
    fn name(&self) -> String {
        self.0.name()
    }

    fn family_name(&self) -> String {
        self.0.family_name()
    }

    fn apply(&self, ctx: &mut crate::framework::action::ActionContext<'_>) {
        self.0.apply(ctx)
    }

    fn starts_in_write_action(&self) -> bool {
        self.0.starts_in_write_action()
    }

    fn available_in_batch_mode(&self) -> bool {
        self.0.available_in_batch_mode()
    }

    fn supports_macros(&self) -> bool {
        self.0.supports_macros()
    }
}

fn ide_fix(fix: impl LocalQuickFix + 'static) -> FixDescriptor {
    FixDescriptor::Ide(IdeFix(Arc::new(SharedFix(Arc::new(fix)))))
}

fn token_key(token: &SyntaxToken) -> NodeKey {
    NodeKey::new(
        token.tree_id(),
        SyntaxNodePtr {
            raw_kind: token.kind(),
            range: token.text_range(),
        },
    )
}

/// Annotates the range of `diagnostic` with its message, severity and fixes. `extra_fixes` are
/// the fixes of the diagnostic that are computed from the code.
fn add_to_holder(
    db: &RoverDb,
    holder: &mut AnnotationHolder,
    diagnostic: RsDiagnostic,
    extra_fixes: Vec<Box<dyn LocalQuickFix>>,
) {
    let prepared = diagnostic.prepare(db);
    let (severity, highlight_type) = match prepared.severity {
        Severity::Info => (
            HighlightSeverity::Information,
            ProblemHighlightType::Information,
        ),
        Severity::Warn => (HighlightSeverity::Warning, ProblemHighlightType::Warning),
        Severity::Error => (HighlightSeverity::Error, ProblemHighlightType::GenericError),
        Severity::UnknownSymbol => (
            HighlightSeverity::Error,
            ProblemHighlightType::LikeUnknownSymbol,
        ),
    };

    let mut builder = holder
        .new_annotation(severity, prepared.message())
        .tooltip(prepared.full_description())
        .range(diagnostic.text_range())
        .highlight_type(highlight_type);
    if let Some(text_attributes) = prepared.text_attributes {
        builder = builder.text_attributes(text_attributes);
    }
    for quick_fix in &prepared.fixes {
        let FixDescriptor::Ide(IdeFix(fix)) = &quick_fix.fix else {
            continue;
        };
        if let Some(SharedFix(fix)) = fix.downcast_ref::<SharedFix>() {
            builder = builder.with_fix(Box::new(SharedFix(Arc::clone(fix))));
        }
    }
    for fix in extra_fixes {
        builder = builder.with_fix(fix);
    }
    builder.create();
}

/// Like [`add_to_holder`], skipping diagnostics of `element` if it does not exist after
/// expansion and `check_exists_after_expansion` is set.
fn add_to_rs_holder(
    db: &RoverDb,
    holder: &mut RsAnnotationHolder<'_>,
    element: &impl PsiElement,
    diagnostic: RsDiagnostic,
    extra_fixes: Vec<Box<dyn LocalQuickFix>>,
    check_exists_after_expansion: bool,
) {
    if !check_exists_after_expansion || element.exists_after_expansion(db) {
        add_to_holder(db, holder.holder, diagnostic, extra_fixes);
    }
}

fn check_deprecated_attr(
    db: &RoverDb,
    element: &PsiNode<RsMetaItem>,
    holder: &mut AnnotationHolder,
) {
    if element.template_type(db) != AttributeTemplateType::List {
        return;
    }
    let mut used_args: FxHashSet<SmolStr> = FxHashSet::default();
    for arg in element.meta_item_args_list(db) {
        let Some(arg_name) = arg.name(db) else {
            continue;
        };
        let kind = match arg_name.as_str() {
            // "suggestion" argument is used only in compiler development
            "since" | "note" | "suggestion" => {
                if !arg.has_eq(db) {
                    RsDiagnosticKind::IncorrectItemInDeprecatedAttr
                } else if used_args.insert(arg_name.clone()) {
                    continue;
                } else {
                    RsDiagnosticKind::MultipleItemsInDeprecatedAttr {
                        item_name: arg_name,
                    }
                }
            }
            _ => RsDiagnosticKind::UnknownItemInDeprecatedAttr {
                item_name: arg_name,
            },
        };
        add_to_holder(
            db,
            holder,
            RsDiagnostic::new(arg.node_key(), kind),
            Vec::new(),
        );
    }
}

fn check_rs_doc_and_attribute_owner(
    db: &RoverDb,
    element: &AnyRsDocAndAttributeOwner,
    holder: &mut AnnotationHolder,
) {
    let mut duplicates: IndexMap<SmolStr, Vec<PsiNode<RsMetaItem>>> = IndexMap::new();
    for item in element.query_attributes(db).meta_items {
        if let Some(name) = item.name(db)
            && RS_BUILTIN_ATTRIBUTES.contains_key(&name)
        {
            duplicates.entry(name).or_default().push(item);
        }
    }

    for (name, entries) in &duplicates {
        if entries.len() == 1 {
            continue;
        }
        let Some(AttributeInfo::BuiltinAttributeInfo(attr_info)) = RS_BUILTIN_ATTRIBUTES.get(name)
        else {
            continue;
        };
        let (first, last) = (&entries[0], &entries[entries.len() - 1]);
        let diagnostic = match attr_info.duplicates {
            AttributeDuplicates::DuplicatesOk => continue,

            AttributeDuplicates::WarnFollowing => unused_attribute(db, first, last, false),

            AttributeDuplicates::WarnFollowingWordOnly => {
                let word_style_args: Vec<_> = entries
                    .iter()
                    .filter(|it| it.template_type(db) == AttributeTemplateType::Word)
                    .collect();
                if word_style_args.len() <= 1 {
                    continue;
                }
                unused_attribute(
                    db,
                    word_style_args[0],
                    word_style_args[word_style_args.len() - 1],
                    false,
                )
            }

            AttributeDuplicates::ErrorFollowing => multiple_attributes(db, first, last, name),

            AttributeDuplicates::ErrorPreceding => multiple_attributes(db, last, first, name),

            AttributeDuplicates::FutureWarnFollowing => unused_attribute(db, first, last, true),

            AttributeDuplicates::FutureWarnPreceding => unused_attribute(db, last, first, true),
        };
        add_to_holder(db, holder, diagnostic, Vec::new());
    }
}

/// The fix deleting the attribute `item` is a root of, or `item` itself.
fn remove_attribute_fix(db: &RoverDb, item: &PsiNode<RsMetaItem>) -> FixDescriptor {
    let syntax = item.syntax(db);
    let target = match syntax.parent() {
        Some(parent) if AnyRsAttr::can_cast(parent.kind()) => parent,
        _ => syntax,
    };
    ide_fix(RemoveElementFix::with_element_text(SyntaxElement::Node(
        target,
    )))
}

fn unused_attribute(
    db: &RoverDb,
    element: &PsiNode<RsMetaItem>,
    to_remove: &PsiNode<RsMetaItem>,
    is_future_warning: bool,
) -> RsDiagnostic {
    RsDiagnostic::new(
        element.node_key(),
        RsDiagnosticKind::UnusedAttribute {
            fix: remove_attribute_fix(db, to_remove),
            is_future_warning,
        },
    )
}

fn multiple_attributes(
    db: &RoverDb,
    element: &PsiNode<RsMetaItem>,
    to_remove: &PsiNode<RsMetaItem>,
    name: &SmolStr,
) -> RsDiagnostic {
    RsDiagnostic::new(
        element.node_key(),
        RsDiagnosticKind::MultipleAttributes {
            name: name.clone(),
            fix: remove_attribute_fix(db, to_remove),
        },
    )
}

fn check_literal_suffix(
    db: &RoverDb,
    meta_item: &PsiNode<RsMetaItem>,
    holder: &mut AnnotationHolder,
) {
    let Some(name) = meta_item.name(db) else {
        return;
    };
    if !RS_BUILTIN_ATTRIBUTES.contains_key(&name) {
        return;
    }
    let Some(args) = meta_item.meta_item_args(db) else {
        return;
    };
    let Some(file) = meta_item.containing_file(db) else {
        return;
    };
    for expr in args.lit_expr_list(db) {
        let Some(kind) = expr.syntax_node(db).kind() else {
            continue;
        };
        if kind.kind == RsLiteralKindKind::Boolean {
            continue;
        }
        let Some(suffix) = kind.suffix() else {
            continue;
        };
        let text = expr.text(db);
        let edited_text = text.strip_suffix(suffix).unwrap_or(&text).to_owned();
        let Some(fix) = SubstituteTextFix::replace(
            db,
            RsBundle::message("intention.name.remove.suffix", &[]),
            &file,
            expr.text_range(),
            edited_text,
        ) else {
            continue;
        };
        let kind = RsDiagnosticKind::AttributeSuffixedLiteral { fix: ide_fix(fix) };
        add_to_holder(
            db,
            holder,
            RsDiagnostic::new(expr.node_key(), kind),
            Vec::new(),
        );
    }
}

/// Builtin attributes that must be wrapped in `unsafe(...)`, like `#[unsafe(no_mangle)]`.
const UNSAFE_ATTRIBUTES: &[&str] = &[
    "export_name",
    "ffi_const",
    "ffi_pure",
    "link_section",
    "naked",
    "no_mangle",
];

/// Unsafe attributes that may be used without `unsafe(...)` before Edition 2024.
const UNSAFE_SINCE_EDITION_2024_ATTRIBUTES: &[&str] = &["export_name", "link_section", "no_mangle"];

fn check_unsafe_attribute(
    db: &RoverDb,
    meta_item: &PsiNode<RsMetaItem>,
    holder: &mut AnnotationHolder,
) {
    let Some(name) = meta_item.name(db) else {
        return;
    };
    let Some(file) = meta_item.containing_file(db) else {
        return;
    };
    let syntax = meta_item.syntax(db);
    let Some(keyword) = unsafe_wrapper_keyword(&syntax) else {
        if !UNSAFE_SINCE_EDITION_2024_ATTRIBUTES.contains(&name.as_str())
            || !meta_item.is_at_least_edition_2024(db)
        {
            return;
        }
        let Some(fix) = SubstituteTextFix::replace(
            db,
            RsBundle::message("intention.name.wrap.attribute.in.unsafe", &[]),
            &file,
            meta_item.text_range(),
            format!("unsafe({})", meta_item.text(db)),
        ) else {
            return;
        };
        let target = meta_item
            .path(db)
            .map_or_else(|| meta_item.node_key(), |path| path.node_key());
        let kind = RsDiagnosticKind::UnsafeAttributeWithoutUnsafe { fix: ide_fix(fix) };
        add_to_holder(db, holder, RsDiagnostic::new(target, kind), Vec::new());
        return;
    };

    if UNSAFE_ATTRIBUTES.contains(&name.as_str()) || !RS_BUILTIN_ATTRIBUTES.contains_key(&name) {
        return;
    }
    let Some(closing_paren) = std::iter::successors(syntax.next_sibling_or_token(), |it| {
        it.next_sibling_or_token()
    })
    .find(|it| it.kind() == SyntaxKind::RPAREN.raw()) else {
        return;
    };
    let wrapper_range = keyword.text_range().cover(closing_paren.text_range());
    let Some(fix) = SubstituteTextFix::replace(
        db,
        RsBundle::message("intention.name.remove.unsafe.from.attribute", &[]),
        &file,
        wrapper_range,
        meta_item.text(db),
    ) else {
        return;
    };
    let kind = RsDiagnosticKind::NotAnUnsafeAttribute {
        name,
        fix: ide_fix(fix),
    };
    add_to_holder(
        db,
        holder,
        RsDiagnostic::new(token_key(&keyword), kind),
        Vec::new(),
    );
}

fn check_attr_template_compatible(
    db: &RoverDb,
    meta_item: &PsiNode<RsMetaItem>,
    holder: &mut AnnotationHolder,
) {
    let Some(name) = meta_item.name(db) else {
        return;
    };
    let Some(AttributeInfo::BuiltinAttributeInfo(attr_info)) = RS_BUILTIN_ATTRIBUTES.get(&name)
    else {
        return;
    };
    let template = &attr_info.template;
    let is_error = match meta_item.template_type(db) {
        AttributeTemplateType::List => template.list.is_none(),
        AttributeTemplateType::NameValueStr => template.name_value_str.is_none(),
        AttributeTemplateType::Word => !template.word,
    };
    if is_error {
        emit_malformed_attribute(db, meta_item, &name, template, holder);
    }
}

fn emit_malformed_attribute(
    db: &RoverDb,
    meta_item: &PsiNode<RsMetaItem>,
    name: &str,
    template: &AttributeTemplate,
    holder: &mut AnnotationHolder,
) {
    let inner = match meta_item.context(db) {
        Some(context) if RsInnerAttr::can_cast(context.raw_kind()) => "!",
        _ => "",
    };
    let mut first = true;
    let mut suggestions = String::new();
    if template.word {
        first = false;
        suggestions.push_str(&format!("#{inner}[{name}]"));
    }
    if let Some(list) = &template.list {
        if !first {
            suggestions.push_str(" or ");
        }
        first = false;
        suggestions.push_str(&format!("#{inner}[{name}({list})]"));
    }
    if let Some(name_value_str) = &template.name_value_str {
        if !first {
            suggestions.push_str(" or ");
        }
        suggestions.push_str(&format!("#{inner}[{name} = \"{name_value_str}\"]"));
    }
    let msg = if first {
        RsBundle::message("tooltip.must.be.form", &[])
    } else {
        RsBundle::message("tooltip.following.are.possible.correct.uses", &[])
    };
    let kind = RsDiagnosticKind::MalformedAttributeInput {
        name: SmolStr::new(name),
        suggestions: format!("{msg} {suggestions}"),
    };
    add_to_holder(
        db,
        holder,
        RsDiagnostic::new(meta_item.node_key(), kind),
        Vec::new(),
    );
}

/// Replaces the last opening and the first closing square or curly bracket of `text` with
/// parentheses.
fn set_paren(text: &str) -> Option<String> {
    let left_idx = text.rfind(['[', '{'])?;
    let right_idx = text.find([']', '}'])?;
    let mut result = text.to_owned();
    result.replace_range(left_idx..=left_idx, "(");
    result.replace_range(right_idx..=right_idx, ")");
    Some(result)
}

fn check_meta_bad_delim(
    db: &RoverDb,
    element: &PsiNode<RsMetaItem>,
    holder: &mut AnnotationHolder,
) {
    // When the wrong delimiter is used, RsMetaItem is not fully parsed, and we can't easily retrieve an attribute name
    // With the same reason we can't check the expression in cfg_attr(condition, expression)

    let compact_tt_tokens: Vec<SyntaxToken> = element
        .syntax_node(db)
        .compact_tt()
        .map(|compact_tt| {
            compact_tt
                .syntax()
                .children_with_tokens()
                .filter_map(SyntaxElement::into_token)
                .collect()
        })
        .unwrap_or_default();

    // element.path is used when cfg_attr is supplied
    let name = match element.path(db) {
        Some(path) => path.text(db),
        None => {
            let Some(identifier) = compact_tt_tokens
                .iter()
                .find(|it| it.kind() == SyntaxKind::IDENTIFIER.raw())
            else {
                return;
            };
            identifier.text().to_owned()
        }
    };
    if !RS_BUILTIN_ATTRIBUTES.contains_key(name.as_str()) {
        return;
    }
    let Some(open_delim) = compact_tt_tokens.iter().find(|it| {
        [SyntaxKind::EQ, SyntaxKind::LBRACE, SyntaxKind::LBRACK]
            .map(SyntaxKind::raw)
            .contains(&it.kind())
    }) else {
        return;
    };
    if open_delim.kind() == SyntaxKind::EQ.raw() {
        return;
    }
    let Some(closing_delim) = compact_tt_tokens.iter().rev().find(|it| {
        [SyntaxKind::RBRACE, SyntaxKind::RBRACK]
            .map(SyntaxKind::raw)
            .contains(&it.kind())
    }) else {
        return;
    };
    let braces = open_delim.kind() == SyntaxKind::LBRACE.raw()
        && closing_delim.kind() == SyntaxKind::RBRACE.raw();
    let brackets = open_delim.kind() == SyntaxKind::LBRACK.raw()
        && closing_delim.kind() == SyntaxKind::RBRACK.raw();
    if !braces && !brackets {
        return;
    }

    let Some(fixed_text) = set_paren(&element.text(db)) else {
        return;
    };
    let Some(file) = element.containing_file(db) else {
        return;
    };
    let Some(fix) = SubstituteTextFix::replace(
        db,
        RsBundle::message("intention.name.replace.brackets", &[]),
        &file,
        element.text_range(),
        fixed_text,
    ) else {
        return;
    };
    let diagnostic = RsDiagnostic::with_end_element(
        token_key(open_delim),
        Some(token_key(closing_delim)),
        RsDiagnosticKind::WrongMetaDelimiters { fix: ide_fix(fix) },
    );
    add_to_holder(db, holder, diagnostic, Vec::new());
}

fn check_feature_attribute(
    db: &RoverDb,
    item: &PsiNode<RsMetaItem>,
    holder: &mut RsAnnotationHolder<'_>,
    context: &ProcessingContext,
) {
    // outer feature attributes are ignored by the compiler
    let Some(attr) = context.get(&RsPsiPattern::META_ITEM_ATTR) else {
        return;
    };
    if !RsInnerAttr::can_cast(attr.kind()) {
        return;
    }
    let Some(path) = item.path(db) else {
        return;
    };
    // feature attributes in non-crate root modules are ignored by the compiler
    if !item
        .containing_mod(db)
        .is_some_and(|containing_mod| containing_mod.is_crate_root(db))
    {
        return;
    }
    let meta_item_list = item
        .meta_item_args(db)
        .map(|args| args.meta_item_list(db))
        .unwrap_or_default();
    // #![feature()] can be written even in stable channel
    if meta_item_list.is_empty() {
        return;
    }

    let is_item_in_attr = item.syntax(db).parent().as_ref() == Some(&*attr);

    for meta_item in &meta_item_list {
        let Some(feature_name) = meta_item.name(db) else {
            continue;
        };
        let Some(feature) = CompilerFeature::find(&feature_name) else {
            continue;
        };
        if feature.availability(db, item) == FeatureAvailability::Removed {
            let is_available =
                meta_item_list.len() > 1 || meta_item_list.len() == 1 && is_item_in_attr;
            let quick_fix = is_available.then(|| ide_fix(RemoveMetaItemFix::new(db, meta_item)));
            let diagnostic = RsDiagnostic::new(
                meta_item.node_key(),
                RsDiagnosticKind::FeatureAttributeHasBeenRemoved {
                    feature_name,
                    quick_fix,
                },
            );
            add_to_rs_holder(db, holder, meta_item, diagnostic, Vec::new(), true);
        }
    }

    let Some(version) = item
        .cargo_project(db)
        .and_then(|project| project.rustc_info().and_then(|info| info.version.clone()))
    else {
        return;
    };
    // we should annotate `feature` attribute if only we are sure that unstable features are not available
    if item.are_unstable_features_available(db, &version) {
        return;
    }

    let Some(channel_name) = version.channel.channel() else {
        return;
    };

    let quick_fix = if is_item_in_attr {
        AnyRsAttr::from_psi_node(PsiNode::new(RsNode::from((*attr).clone())))
            .map(|attr| ide_fix(RemoveAttrFix::new(db, &attr)))
    } else {
        None
    };
    let diagnostic = RsDiagnostic::new(
        path.node_key(),
        RsDiagnosticKind::FeatureAttributeInNonNightlyChannel {
            channel_name: SmolStr::new(channel_name),
            quick_fix,
        },
    );
    add_to_rs_holder(db, holder, &path, diagnostic, Vec::new(), true);
}

fn check_root_cfg_predicate(
    db: &RoverDb,
    element: &PsiNode<RsMetaItem>,
    holder: &mut RsAnnotationHolder<'_>,
) {
    let Some(item) = element
        .meta_item_args(db)
        .and_then(|args| args.meta_item_list(db).into_iter().next())
    else {
        return;
    };
    check_cfg_predicate(db, holder, &item);
}

fn check_cfg_predicate(
    db: &RoverDb,
    holder: &mut RsAnnotationHolder<'_>,
    item: &PsiNode<RsMetaItem>,
) {
    let Some(item_name) = item.name(db) else {
        return;
    };
    let Some(args) = item.meta_item_args(db) else {
        return;
    };
    match item_name.as_str() {
        "all" | "any" => {
            for meta_item in args.meta_item_list(db) {
                check_cfg_predicate(db, holder, &meta_item);
            }
        }
        "not" => {
            let meta_item_list = args.meta_item_list(db);
            if let [parameter] = meta_item_list.as_slice() {
                check_cfg_predicate(db, holder, parameter);
            } else {
                let fixes =
                    ConvertMalformedCfgNotPatternToCfgAllPatternFix::create_if_compatible(db, item)
                        .map(ide_fix)
                        .into_iter()
                        .collect();
                let diagnostic = RsDiagnostic::new(
                    item.node_key(),
                    RsDiagnosticKind::CfgNotPatternIsMalformed { fixes },
                );
                add_to_rs_holder(db, holder, item, diagnostic, Vec::new(), true);
            }
        }
        "version" => { /* version is currently experimental */ }
        _ => {
            let Some(path) = item.path(db) else {
                return;
            };
            let valid_names = ["all", "any", "not"].map(String::from);
            let factory: ElementFactory<RsPath> = Arc::new(|name| {
                RsPsiFactory::new()
                    .try_create_path(name, PathParsingMode::Type)
                    .unwrap_or_else(|| panic!("invariant: `{name}` is a valid path"))
            });
            let fixes =
                NameSuggestionFix::create_applicable(&path, &item_name, &valid_names, 1, factory)
                    .into_iter()
                    .map(ide_fix)
                    .collect();
            let diagnostic = RsDiagnostic::new(
                path.node_key(),
                RsDiagnosticKind::UnknownCfgPredicate {
                    name: item_name,
                    fixes,
                },
            );
            add_to_rs_holder(db, holder, &path, diagnostic, Vec::new(), false);
        }
    }
}

fn check_derive_attr(
    db: &RoverDb,
    element: &PsiNode<RsMetaItem>,
    holder: &mut RsAnnotationHolder<'_>,
) {
    let Some(args) = element.meta_item_args(db) else {
        return;
    };
    let Some(file) = element.containing_file(db) else {
        return;
    };
    for arg in args.lit_expr_list(db) {
        let fixes = arg
            .string_value(db)
            .and_then(|string_value| {
                SubstituteTextFix::replace(
                    db,
                    RsBundle::message("intention.name.remove.quotes", &[]),
                    &file,
                    arg.text_range(),
                    string_value,
                )
            })
            .map(ide_fix)
            .into_iter()
            .collect();
        let diagnostic = RsDiagnostic::new(
            arg.node_key(),
            RsDiagnosticKind::LiteralValueInsideDeriveError { fixes },
        );
        add_to_rs_holder(db, holder, &arg, diagnostic, Vec::new(), true);
    }
}

fn check_repr_attr(
    db: &RoverDb,
    element: &PsiNode<RsMetaItem>,
    holder: &mut RsAnnotationHolder<'_>,
    context: &ProcessingContext,
) {
    let Some(args) = element.meta_item_args(db) else {
        return;
    };
    let Some(owner) = element.owner(db) else {
        return;
    };
    for arg in args.meta_item_list(db) {
        check_repr_arg(db, &arg, &owner, holder);
    }

    // E0084: Enum with no variants can't have `repr` attribute
    let Some(enum_item) = owner.cast::<PsiNode<RsEnumItem>>() else {
        return;
    };
    // Not using `enum.variants` to avoid false positive for enum without body
    let has_no_variants = enum_item
        .enum_body(db)
        .is_some_and(|body| body.enum_variant_list(db).is_empty());
    if !has_no_variants {
        return;
    }
    let Some(attr) = context.get(&RsPsiPattern::META_ITEM_ATTR) else {
        return;
    };
    let attr_psi = PsiNode::new(RsNode::from((*attr).clone()));
    let remove_fix = AnyRsAttr::from_psi_node(attr_psi.clone())
        .map(|attr| Box::new(RemoveAttrFix::new(db, &attr)) as Box<dyn LocalQuickFix>);
    let diagnostic = RsDiagnostic::repr_for_empty_enum_error(db, attr_psi);
    add_to_rs_holder(
        db,
        holder,
        element,
        diagnostic,
        remove_fix.into_iter().collect(),
        true,
    );
}

fn check_repr_arg(
    db: &RoverDb,
    repr_arg: &PsiNode<RsMetaItem>,
    owner: &AnyRsDocAndAttributeOwner,
    holder: &mut RsAnnotationHolder<'_>,
) {
    let Some(repr_name) = repr_arg.name(db) else {
        return;
    };

    if repr_name == "align" {
        check_repr_align(db, repr_arg, holder);
    }

    check_repr_arg_is_correctly_applied(db, &repr_name, owner, repr_arg, holder);
}

fn check_repr_arg_is_correctly_applied(
    db: &RoverDb,
    repr_name: &SmolStr,
    owner: &AnyRsDocAndAttributeOwner,
    repr_arg: &PsiNode<RsMetaItem>,
    holder: &mut RsAnnotationHolder<'_>,
) {
    let is_struct = RsStructItem::can_cast(owner.raw_kind());
    let is_enum = RsEnumItem::can_cast(owner.raw_kind());
    let name = repr_name.as_str();
    let error_text = match name {
        "C" | "transparent" | "align" => {
            if is_struct || is_enum {
                return;
            }
            RsBundle::message(
                "inspection.message.attribute.should.be.applied.to.struct.enum.or.union",
                &[&name],
            )
        }

        _ if TyInteger::NAMES.contains(&name) => {
            if is_enum {
                return;
            }
            RsBundle::message(
                "inspection.message.attribute.should.be.applied.to.enum",
                &[&name],
            )
        }

        "packed" | "simd" => {
            if is_struct {
                return;
            }
            RsBundle::message(
                "inspection.message.attribute.should.be.applied.to.struct.or.union",
                &[&name],
            )
        }

        _ => {
            let diagnostic = RsDiagnostic::new(
                repr_arg.node_key(),
                RsDiagnosticKind::UnrecognizedReprAttribute {
                    repr_name: repr_name.clone(),
                },
            );
            let fix = RemoveReprValueFix::new(SyntaxElement::Node(repr_arg.syntax(db)));
            add_to_rs_holder(db, holder, repr_arg, diagnostic, vec![Box::new(fix)], true);
            return;
        }
    };

    let diagnostic = RsDiagnostic::new(
        repr_arg.node_key(),
        RsDiagnosticKind::ReprAttrUnsupportedItem { error_text },
    );
    let fix = RemoveReprValueFix::new(SyntaxElement::Node(repr_arg.syntax(db)));
    add_to_rs_holder(db, holder, repr_arg, diagnostic, vec![Box::new(fix)], true);
}

fn check_repr_align(
    db: &RoverDb,
    align: &PsiNode<RsMetaItem>,
    holder: &mut RsAnnotationHolder<'_>,
) {
    let args = align.meta_item_args(db).map(|args| args.lit_expr_list(db));
    let has_eq = align.has_eq(db);

    let diagnostic = match args {
        None if !has_eq => RsDiagnostic::new(
            align.node_key(),
            RsDiagnosticKind::InvalidReprAlign {
                message: RsBundle::message("inspection.message.align.needs.argument", &[]),
                fixes: vec![ide_fix(AddAttrParenthesesFix::new(
                    align.clone(),
                    "align".to_owned(),
                ))],
            },
        ),

        None => RsDiagnostic::new(
            align.node_key(),
            RsDiagnosticKind::IncorrectlyDeclaredAlignRepresentationHint {
                message: RsBundle::message(
                    "inspection.message.incorrect.repr.align.attribute.format",
                    &[],
                ),
                fixes: Vec::new(),
            },
        ),

        Some(args) => {
            check_repr_align_args(db, &args, align, holder);
            return;
        }
    };
    add_to_rs_holder(db, holder, align, diagnostic, Vec::new(), true);
}

fn check_repr_align_args(
    db: &RoverDb,
    args: &[PsiNode<rover_syntax::generated::nodes::RsLitExpr>],
    align: &PsiNode<RsMetaItem>,
    holder: &mut RsAnnotationHolder<'_>,
) {
    let invalid_align = |message: String, fixes: Vec<FixDescriptor>| {
        RsDiagnostic::new(
            align.node_key(),
            RsDiagnosticKind::InvalidReprAlign { message, fixes },
        )
    };

    let [arg] = args else {
        let diagnostic = RsDiagnostic::new(
            align.node_key(),
            RsDiagnosticKind::IncorrectlyDeclaredAlignRepresentationHint {
                message: RsBundle::message(
                    "inspection.message.align.takes.exactly.one.argument.in.parentheses",
                    &[],
                ),
                fixes: Vec::new(),
            },
        );
        add_to_rs_holder(db, holder, align, diagnostic, Vec::new(), true);
        return;
    };

    let is_unsuffixed_integer = arg
        .syntax_node(db)
        .kind()
        .is_some_and(|kind| kind.kind == RsLiteralKindKind::Integer && kind.suffix().is_none());
    if !is_unsuffixed_integer {
        let text_template = RsBundle::message("intention.name.change.to1", &[&"align(%s)"]);
        let fixes = ConvertToUnsuffixedIntegerFix::create_if_compatible(db, arg, &text_template)
            .map(ide_fix)
            .into_iter()
            .collect();
        let diagnostic = invalid_align(
            RsBundle::message(
                "inspection.message.align.argument.must.be.unsuffixed.integer",
                &[],
            ),
            fixes,
        );
        add_to_rs_holder(db, holder, align, diagnostic, Vec::new(), true);
        return;
    }

    let Some(value) = arg.integer_value(db) else {
        return;
    };
    if !value.is_power_of_two() {
        let diagnostic = invalid_align(
            RsBundle::message("inspection.message.align.argument.must.be.power.two", &[]),
            Vec::new(),
        );
        add_to_rs_holder(db, holder, align, diagnostic, Vec::new(), true);
        return;
    }

    if value > (1 << 29) {
        let diagnostic = invalid_align(
            RsBundle::message(
                "inspection.message.align.argument.must.not.be.larger.than",
                &[],
            ),
            Vec::new(),
        );
        add_to_rs_holder(db, holder, align, diagnostic, Vec::new(), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_brackets_with_parentheses() {
        assert_eq!(
            set_paren("allow { foo_lint }").as_deref(),
            Some("allow ( foo_lint )")
        );
        assert_eq!(
            set_paren("allow [ foo_lint ]").as_deref(),
            Some("allow ( foo_lint )")
        );
        assert_eq!(set_paren("allow"), None);
    }
}
