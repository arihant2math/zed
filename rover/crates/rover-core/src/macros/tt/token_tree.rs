//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/tt/TokenTree.kt

use std::fmt::Write;

use rover_syntax::literal::MacroBraces;
use smol_str::SmolStr;

/// A kind of AST used to communicate with Rust procedural macros.
///
/// A procedural macro (defined in terms of [`TokenTree`]s) is a function that accepts a
/// [`TokenTree`] and returns a [`TokenTree`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TokenTree {
    Leaf(Leaf),
    Subtree(Subtree),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Leaf {
    Literal(Literal),
    Punct(Punct),
    Ident(Ident),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Literal {
    pub text: SmolStr,
    pub id: TokenId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Punct {
    pub char: char,
    pub spacing: Spacing,
    pub id: TokenId,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ident {
    pub text: SmolStr,
    pub id: TokenId,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Subtree {
    pub delimiter: Option<Delimiter>,
    pub token_trees: Vec<TokenTree>,
}

/// The id of a token: its index in a [`super::TokenMap`]. `-1` means an unmapped token;
/// tokens generated from a macro definition body have negative ids.
pub type TokenId = i32;

/// Whether there is a space **after** a [`Punct`]. The last token is always [`Spacing::Alone`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spacing {
    Alone,
    Joint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Delimiter {
    pub id: TokenId,
    pub kind: MacroBraces,
}

impl Leaf {
    pub fn id(&self) -> TokenId {
        match self {
            Leaf::Literal(it) => it.id,
            Leaf::Punct(it) => it.id,
            Leaf::Ident(it) => it.id,
        }
    }
}

impl Subtree {
    pub fn new(delimiter: Option<Delimiter>, token_trees: Vec<TokenTree>) -> Subtree {
        Subtree {
            delimiter,
            token_trees,
        }
    }

    pub fn to_debug_string(&self) -> String {
        let mut sb = String::new();
        self.debug_print(&mut sb, 0);
        sb
    }

    fn debug_print(&self, sb: &mut String, level: usize) {
        sb.push_str(&"  ".repeat(level));
        match self.delimiter {
            None => sb.push_str("SUBTREE $"),
            Some(delimiter) => {
                let _ = write!(
                    sb,
                    "SUBTREE {}{} {}",
                    delimiter.kind.open_text(),
                    delimiter.kind.close_text(),
                    delimiter.id
                );
            }
        }
        for token_tree in &self.token_trees {
            sb.push('\n');
            token_tree.debug_print(sb, level + 1);
        }
    }
}

impl TokenTree {
    pub fn to_debug_string(&self) -> String {
        let mut sb = String::new();
        self.debug_print(&mut sb, 0);
        sb
    }

    fn debug_print(&self, sb: &mut String, level: usize) {
        match self {
            TokenTree::Leaf(leaf) => {
                sb.push_str(&"  ".repeat(level));
                leaf.debug_print(sb);
            }
            TokenTree::Subtree(subtree) => subtree.debug_print(sb, level),
        }
    }
}

impl Leaf {
    fn debug_print(&self, sb: &mut String) {
        let _ = match self {
            Leaf::Literal(it) => write!(sb, "LITERAL {} {}", it.text, it.id),
            Leaf::Punct(it) => {
                let spacing = match it.spacing {
                    Spacing::Alone => "alone",
                    Spacing::Joint => "joint",
                };
                write!(sb, "PUNCT   {} [{spacing}] {}", it.char, it.id)
            }
            Leaf::Ident(it) => write!(sb, "IDENT   {} {}", it.text, it.id),
        };
    }
}

impl From<Leaf> for TokenTree {
    fn from(leaf: Leaf) -> TokenTree {
        TokenTree::Leaf(leaf)
    }
}

impl From<Subtree> for TokenTree {
    fn from(subtree: Subtree) -> TokenTree {
        TokenTree::Subtree(subtree)
    }
}

impl From<Literal> for Leaf {
    fn from(it: Literal) -> Leaf {
        Leaf::Literal(it)
    }
}

impl From<Punct> for Leaf {
    fn from(it: Punct) -> Leaf {
        Leaf::Punct(it)
    }
}

impl From<Ident> for Leaf {
    fn from(it: Ident) -> Leaf {
        Leaf::Ident(it)
    }
}
