//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnElideLifetimesIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::types::regions::Region;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsFunction, RsLifetime, RsPathType, RsRefLikeType, RsSelfParameter, RsTypeReference,
};
use rover_syntax::red::{SyntaxNode, SyntaxToken};

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Names the elided lifetimes of a function signature: `fn foo(x: &i32) -> &i32` becomes
/// `fn foo<'a>(x: &'a i32) -> &'a i32`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnElideLifetimesIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LifetimeContext {
    pub fn_: PsiNode<RsFunction>,
    pub inputs: Vec<PotentialLifetimeRef>,
    pub output: Option<PotentialLifetimeRef>,
    pub self_: Option<PotentialLifetimeRef>,
}

/// A part of a signature that may have elided lifetimes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PotentialLifetimeRef {
    Self_ {
        self_: PsiNode<RsSelfParameter>,
    },
    RefLike {
        ref_: PsiNode<RsRefLikeType>,
    },
    PathType {
        path_type: PsiNode<RsPathType>,
        type_: Ty,
    },
}

impl PotentialLifetimeRef {
    pub fn element(&self) -> AnyRsElement {
        todo!()
    }

    /// The early-bound lifetime parameters of the type a path type refers to; empty for the
    /// other kinds.
    pub fn type_lifetimes(&self, db: &RoverDb) -> Vec<Region> {
        todo!()
    }

    /// The lifetimes written for each lifetime the element may have, `None` where elided.
    pub fn lifetimes(&self, db: &RoverDb) -> Vec<Option<PsiNode<RsLifetime>>> {
        todo!()
    }
}

impl RsElementBaseIntentionAction for UnElideLifetimesIntention {
    type Ctx = LifetimeContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.un.elide.lifetimes", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<LifetimeContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: LifetimeContext) {
        todo!()
    }
}

/// `'a`, `'b`, ..., `'z`, `'a1`, `'b1`, ...
fn name_generator() -> impl Iterator<Item = String> {
    let abc_size = u32::from(b'z' - b'a' + 1);
    (0u32..).map(move |it| {
        let letter = char::from_u32(u32::from('a') + it % abc_size)
            .expect("invariant: a letter between 'a' and 'z'");
        let index = it / abc_size;
        if index == 0 {
            format!("'{letter}")
        } else {
            format!("'{letter}{index}")
        }
    })
}

fn is_potential_lifetime_adt(db: &RoverDb, ref_: &PsiNode<RsTypeReference>) -> bool {
    todo!()
}

fn parse_potential_lifetime_type(
    db: &RoverDb,
    ref_: &PsiNode<RsTypeReference>,
) -> Option<PotentialLifetimeRef> {
    todo!()
}

/// `None` if a parameter has a `#[cfg]` attribute, which the intention doesn't handle.
fn get_lifetime_context(db: &RoverDb, fn_: &PsiNode<RsFunction>) -> Option<LifetimeContext> {
    todo!()
}

/// Replaces the element of `ref_` with a copy having the lifetimes `names`; returns the
/// replacement.
fn add_lifetime_parameter(
    ctx: &mut ActionContext<'_>,
    ref_: &PotentialLifetimeRef,
    names: &[String],
) -> SyntaxNode {
    todo!()
}
