//! Errors of patterns, `let` declarations and match arm guards.

use rover_base::bundle::RsBundle;
use rover_core::lang_core::compiler_feature::CompilerFeature;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::*;
use rover_core::resolve::ref_::RsPathReferenceImplExt;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsExpr, RsLetDecl, RsLetElseBranch, RsMatchArmGuard, RsOrPat, RsPat, RsPatBinding, RsPatBox,
    RsPatField, RsPatRange, RsPatRest, RsPatStruct, RsPatTup, RsPatTupleStruct,
    RsValueParameterList,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::fixes::replace_with_inclusive_range_fix::ReplaceWithInclusiveRangeFix;
use crate::framework::annotator::{ide_fix, token_key};

use super::{Checker, field_name, is_kind, node_element, psi_of};

impl Checker<'_, '_> {
    pub(super) fn check_rs_pat_tup(&mut self, pattern: &PsiNode<RsPatTup>) {
        let Some(pat) = pattern.cast::<RsPat>() else {
            return;
        };
        if is_top_level(self.db, &pat) {
            self.check_repeated_pat_identifiers(&pat.syntax(self.db));
        }
    }

    pub(super) fn check_or_pat(&mut self, or_pat: &PsiNode<RsOrPat>) {
        let db = self.db;
        let parent = or_pat.context(db);
        let parent_parent = parent.as_ref().and_then(|it| it.context(db));
        let in_match_arm = is_kind(parent.as_ref(), SyntaxKind::MATCH_ARM);
        let in_condition = is_kind(parent.as_ref(), SyntaxKind::LET_EXPR)
            && is_kind(parent_parent.as_ref(), SyntaxKind::CONDITION);
        if !in_match_arm && !in_condition {
            self.check_feature(
                CompilerFeature::or_patterns(),
                node_element(or_pat, db),
                &RsBundle::message("or.patterns.syntax", &[]),
            );
        }

        let Some(pat) = or_pat.cast::<RsPat>() else {
            return;
        };
        if is_top_level(db, &pat) {
            for pat in or_pat.syntax_node(db).pat_list() {
                self.check_repeated_pat_identifiers(pat.syntax());
            }
        }
    }

    pub(super) fn check_rs_pat_struct(&mut self, pat_struct: &PsiNode<RsPatStruct>) {
        let db = self.db;
        let Some(declaration) = pat_struct
            .syntax_node(db)
            .path()
            .map(PsiNode::new)
            .and_then(|path| path.reference(db))
            .and_then(|it| it.deep_resolve(db))
            .and_then(|it| it.cast::<AnyRsFieldsOwner>())
        else {
            return;
        };
        let Some(pat) = pat_struct.cast::<RsPat>() else {
            return;
        };
        let declaration_fields = declaration.fields(db);
        let declaration_field_names: Vec<Option<SmolStr>> = declaration_fields
            .iter()
            .map(|it| field_name(db, it))
            .collect();
        let body_fields: Vec<PsiNode<RsPatField>> = pat_struct
            .syntax_node(db)
            .pat_field_list()
            .map(PsiNode::new)
            .filter(|it: &PsiNode<RsPatField>| it.exists_after_expansion_self(db))
            .collect();
        let extra_fields: Vec<&PsiNode<RsPatField>> = body_fields
            .iter()
            .filter(|it| {
                let name = it.pat_field_kind(db).field_name(db);
                !declaration_field_names.contains(&Some(name))
            })
            .collect();

        let is_union = matches!(
            &declaration,
            AnyRsFieldsOwner::StructItem(item) if item.struct_kind(db) == RsStructKind::Union
        );
        if is_union {
            for field in extra_fields {
                self.add(RsDiagnostic::new(
                    field.node_key(),
                    RsDiagnosticKind::ExtraFieldInStructPattern {
                        extra_field: field.clone(),
                        kind_name: SmolStr::new_static("union"),
                    },
                ));
            }
            if body_fields.is_empty() {
                self.add(RsDiagnostic::new(
                    pat.node_key(),
                    RsDiagnosticKind::MissingFieldsInUnionPattern { pat: pat.clone() },
                ));
            } else if body_fields.len() > 1 {
                self.add(RsDiagnostic::new(
                    pat.node_key(),
                    RsDiagnosticKind::TooManyFieldsInUnionPattern { pat: pat.clone() },
                ));
            }
        } else {
            for field in extra_fields {
                self.add(RsDiagnostic::new(
                    field.node_key(),
                    RsDiagnosticKind::ExtraFieldInStructPattern {
                        extra_field: field.clone(),
                        kind_name: SmolStr::new_static("struct"),
                    },
                ));
            }

            let body_field_names: Vec<SmolStr> = body_fields
                .iter()
                .map(|it| it.pat_field_kind(db).field_name(db))
                .collect();
            let missing_fields: Vec<PsiNode<RsNode>> = declaration_fields
                .iter()
                .filter(|it| {
                    field_name(db, it).is_none_or(|name| !body_field_names.contains(&name))
                })
                .map(|it| it.psi())
                .collect();
            if !missing_fields.is_empty() && pat_struct.syntax_node(db).pat_rest().is_none() {
                self.add(RsDiagnostic::new(
                    pat.node_key(),
                    RsDiagnosticKind::MissingFieldsInStructPattern {
                        pat: pat.clone(),
                        declaration: declaration.psi(),
                        missing_fields,
                    },
                ));
            }

            self.check_repeated_pat_struct_fields(&body_fields);
        }

        if is_top_level(db, &pat) {
            self.check_repeated_pat_identifiers(&pat.syntax(db));
        }
    }

    fn check_repeated_pat_struct_fields(&mut self, pats: &[PsiNode<RsPatField>]) {
        let db = self.db;
        let mut visited_fields = FxHashSet::default();
        for pat in pats {
            let node = pat.syntax_node(db);
            let name = if let Some(binding) = node.pat_binding() {
                match binding.identifier() {
                    Some(identifier) => SmolStr::new(identifier.text()),
                    None => SmolStr::default(),
                }
            } else if let Some(field_full) = node.pat_field_full() {
                let Some(identifier) = field_full.identifier() else {
                    continue;
                };
                SmolStr::new(identifier.text())
            } else {
                continue;
            };

            if visited_fields.contains(&name) {
                self.add(RsDiagnostic::new(
                    pat.node_key(),
                    RsDiagnosticKind::RepeatedFieldInStructPattern {
                        repeated_field: pat.clone(),
                        name,
                    },
                ));
            } else {
                visited_fields.insert(name);
            }
        }
    }

    fn check_repeated_pat_identifiers(&mut self, top_pattern: &SyntaxNode) {
        self.collect_pat_identifiers(top_pattern, FxHashSet::default());
    }

    /// Reports the bindings of `pattern` repeating `identifiers` or each other and returns the
    /// identifiers bound so far.
    fn collect_pat_identifiers(
        &mut self,
        pattern: &SyntaxNode,
        mut identifiers: FxHashSet<SmolStr>,
    ) -> FxHashSet<SmolStr> {
        self.visit_pat_identifiers(pattern, &mut identifiers);
        identifiers
    }

    fn visit_pat_identifiers(&mut self, node: &SyntaxNode, visited: &mut FxHashSet<SmolStr>) {
        let db = self.db;
        if let Some(field) = psi_of::<PsiNode<RsPatField>>(node)
            && !field.exists_after_expansion_self(db)
        {
            return;
        }
        if let Some(binding) = psi_of::<PsiNode<RsPatBinding>>(node) {
            let resolved = binding.reference(db).and_then(|it| it.resolve(db));
            if resolved
                .as_ref()
                .is_none_or(|it| it.kind() == SyntaxKind::NAMED_FIELD_DECL)
            {
                let name = binding
                    .syntax_node(db)
                    .identifier()
                    .map(|it| SmolStr::new(it.text()))
                    .unwrap_or_default();
                if visited.contains(&name) {
                    self.add(RsDiagnostic::new(
                        binding.node_key(),
                        RsDiagnosticKind::RepeatedIdentifierInPattern {
                            repeated_identifier: binding.clone(),
                            name,
                        },
                    ));
                } else {
                    visited.insert(name);
                }
            }
        } else if let Some(or_pat) = RsOrPat::cast(node.clone()) {
            // Assumes that all the branches bind the same identifiers
            let mut visited_in_branches = FxHashSet::default();
            for pat in or_pat.pat_list() {
                visited_in_branches
                    .extend(self.collect_pat_identifiers(pat.syntax(), visited.clone()));
            }
            visited.extend(visited_in_branches);
        } else {
            for child in node.children() {
                self.visit_pat_identifiers(&child, visited);
            }
        }
    }

    pub(super) fn check_rs_pat_tuple_struct(
        &mut self,
        pat_tuple_struct: &PsiNode<RsPatTupleStruct>,
    ) {
        let db = self.db;
        let node = pat_tuple_struct.syntax_node(db);
        let Some(declaration) = node
            .path()
            .map(PsiNode::new)
            .and_then(|path| path.reference(db))
            .and_then(|it| it.deep_resolve(db))
            .and_then(|it| it.cast::<AnyRsFieldsOwner>())
        else {
            return;
        };
        let Some(pat) = pat_tuple_struct.cast::<RsPat>() else {
            return;
        };

        let declaration_fields_amount = declaration.fields(db).len();
        // Rest is non-binding, meaning it is accepted even if all fields are already bound
        let body_fields_amount = node
            .pat_list()
            .filter(|it| !matches!(it, RsPat::PatRest(_)))
            .count();
        if body_fields_amount < declaration_fields_amount && pat_tuple_struct.pat_rest(db).is_none()
        {
            self.add(RsDiagnostic::new(
                pat.node_key(),
                RsDiagnosticKind::MissingFieldsInTuplePattern {
                    pat: pat.clone(),
                    declaration: declaration.psi(),
                    expected_amount: declaration_fields_amount,
                    actual_amount: body_fields_amount,
                },
            ));
        } else if body_fields_amount > declaration_fields_amount {
            self.add(RsDiagnostic::new(
                pat.node_key(),
                RsDiagnosticKind::ExtraFieldInTupleStructPattern {
                    pat_tuple_struct: pat_tuple_struct.clone(),
                    extra_fields_amount: body_fields_amount,
                    expected_amount: declaration_fields_amount,
                },
            ));
        }

        if is_top_level(db, &pat) {
            self.check_repeated_pat_identifiers(&pat.syntax(db));
        }
    }

    pub(super) fn check_pat_box(&mut self, box_: &PsiNode<RsPatBox>) {
        let Some(token) = box_.syntax_node(self.db).box_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::box_patterns(),
            SyntaxElement::Token(token),
            &RsBundle::message("box.pattern.syntax", &[]),
        );
    }

    pub(super) fn check_pat_field(&mut self, field: &PsiNode<RsPatField>) {
        let Some(box_) = field.syntax_node(self.db).box_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::box_patterns(),
            SyntaxElement::Token(box_),
            &RsBundle::message("box.pattern.syntax", &[]),
        );
    }

    pub(super) fn check_pat_binding(&mut self, binding: &PsiNode<RsPatBinding>) {
        if let Some(list) = binding.ancestor_strict::<PsiNode<RsValueParameterList>>(self.db) {
            self.check_duplicates(binding, Some(list.upcast()), true);
        }
    }

    pub(super) fn check_pat_rest(&mut self, pat_rest: &PsiNode<RsPatRest>) {
        let db = self.db;
        let parent = pat_rest.parent(db);
        let in_slice = is_kind(parent.as_ref(), SyntaxKind::PAT_SLICE)
            || (is_kind(parent.as_ref(), SyntaxKind::PAT_IDENT)
                && is_kind(
                    parent.as_ref().and_then(|it| it.parent(db)).as_ref(),
                    SyntaxKind::PAT_SLICE,
                ));
        if in_slice {
            self.check_feature(
                CompilerFeature::slice_patterns(),
                node_element(pat_rest, db),
                &RsBundle::message("subslice.patterns", &[]),
            );
        }
    }

    pub(super) fn check_pat_range(&mut self, range: &PsiNode<RsPatRange>) {
        let db = self.db;
        let start = range.start(db);
        let end = range.end(db);
        if range.is_exclusive(db) && end.is_some() {
            self.check_feature_with_fixes(
                CompilerFeature::exclusive_range_pattern(),
                node_element(range, db),
                &RsBundle::message("exclusive.range.patterns", &[]),
                vec![ide_fix(ReplaceWithInclusiveRangeFix::new(
                    db,
                    range.clone(),
                ))],
                Vec::new(),
            );
        }

        if start.is_none() && end.is_some() {
            self.check_feature(
                CompilerFeature::half_open_range_patterns(),
                node_element(range, db),
                &RsBundle::message("half.open.range.patterns", &[]),
            );
        }

        let dotdot = range.syntax_node(db).dotdot();
        let Some(op) = range.op(db).filter(|op| Some(op) != dotdot.as_ref()) else {
            return;
        };
        if start.is_some() && end.is_none() {
            self.add(RsDiagnostic::new(
                token_key(&op),
                RsDiagnosticKind::InclusiveRangeWithNoEndError,
            ));
        }
    }

    pub(super) fn check_let_decl(&mut self, let_decl: &PsiNode<RsLetDecl>) {
        let db = self.db;
        let Some(pat) = let_decl.syntax_node(db).pat().map(PsiNode::new) else {
            return;
        };
        if let_decl.syntax_node(db).let_else_branch().is_some() && pat.is_irrefutable(db) {
            self.check_feature(
                CompilerFeature::irrefutable_let_patterns(),
                node_element(&pat, db),
                &RsBundle::message("irrefutable.let.pattern", &[]),
            );
        }
    }

    pub(super) fn check_let_else_branch(&mut self, else_branch: &PsiNode<RsLetElseBranch>) {
        self.check_feature(
            CompilerFeature::let_else(),
            node_element(else_branch, self.db),
            &RsBundle::message("let.else", &[]),
        );
    }

    pub(super) fn check_match_arm_guard(&mut self, guard: &PsiNode<RsMatchArmGuard>) {
        let Some(RsExpr::LetExpr(expr)) = guard.syntax_node(self.db).expr() else {
            return;
        };
        let Some(let_) = expr.let_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::if_let_guard(),
            SyntaxElement::Token(let_),
            &RsBundle::message("if.let.guard", &[]),
        );
    }
}

fn is_top_level(db: &RoverDb, pat: &PsiNode<RsPat>) -> bool {
    pat.descendant_of_type_strict::<PsiNode<RsPatBinding>>(db)
        .is_some_and(|binding| binding.top_level_pattern(db) == *pat)
}
