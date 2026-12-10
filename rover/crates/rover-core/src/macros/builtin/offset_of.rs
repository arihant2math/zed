//! The built-in `core::mem::offset_of!(Container, field.nested.0)` macro.

use std::ops::Range;

use rover_syntax::generated::SyntaxKind;
use rover_syntax::lexer::RsLexer;

use crate::macros::builtin::cfg_macros::top_level_comma;
use crate::macros::{MappedText, MutableMappedText};

/// The name of the closure parameter the fields are accessed on in the expansion.
const CONTAINER_BINDING: &str = "__rover_offset_of_container";

/// Expands `offset_of!(Container, field.nested)` to a block that accesses the fields on a
/// reference to the container type, so that the container type and the fields are resolved
/// and type checked like in a field access expression:
///
/// ```text
/// { let _ = |container: &Container| { let _ = &container.field.nested; }; }
/// ```
///
/// The value of the macro (a `usize`) is not modeled by the expansion.
pub(super) fn expand_offset_of(text: &str) -> Option<MappedText> {
    let mut tokens: Vec<(SyntaxKind, Range<usize>)> = RsLexer::new(text)
        .map(|token| {
            let start = u32::from(token.range.start()) as usize;
            let end = u32::from(token.range.end()) as usize;
            (token.kind, start..end)
        })
        .filter(|(kind, _)| !kind.is_trivia())
        .collect();
    if tokens
        .last()
        .is_some_and(|(kind, _)| *kind == SyntaxKind::COMMA)
    {
        tokens.pop();
    }

    let mut separator = None;
    let mut pos = 0;
    while let Some(comma) = top_level_comma(&tokens, pos) {
        separator = Some(comma);
        pos = comma + 1;
    }
    let separator = separator?;
    let (container, fields) = (&tokens[..separator], &tokens[separator + 1..]);
    if container.is_empty() || !is_field_path(fields) {
        return None;
    }
    let container = container.first()?.1.start..container.last()?.1.end;
    let fields = fields.first()?.1.start..fields.last()?.1.end;

    let mut expansion = MutableMappedText::new(text.len() + 2 * CONTAINER_BINDING.len() + 32);
    expansion.append_unmapped(&format!("{{ let _ = |{CONTAINER_BINDING}: &"));
    expansion.append_mapped(
        &text[container.clone()],
        u32::try_from(container.start).ok()?,
    );
    expansion.append_unmapped(&format!("| {{ let _ = &{CONTAINER_BINDING}."));
    expansion.append_mapped(&text[fields.clone()], u32::try_from(fields.start).ok()?);
    expansion.append_unmapped("; }; }");
    Some(expansion.into_mapped_text())
}

/// Whether `tokens` are field names or tuple indices separated by dots: `a.b.0`. `0.1` is
/// lexed as a single float literal.
fn is_field_path(tokens: &[(SyntaxKind, Range<usize>)]) -> bool {
    !tokens.is_empty()
        && tokens.iter().enumerate().all(|(index, (kind, _))| {
            if index % 2 == 1 {
                *kind == SyntaxKind::DOT
            } else {
                matches!(
                    kind,
                    SyntaxKind::IDENTIFIER
                        | SyntaxKind::INTEGER_LITERAL
                        | SyntaxKind::FLOAT_LITERAL
                )
            }
        })
        && tokens.len() % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(body: &str) -> Option<(String, Vec<&str>)> {
        let expansion = expand_offset_of(body)?;
        let mapped = expansion
            .ranges
            .ranges()
            .iter()
            .map(|range| {
                let start = range.src_offset as usize;
                &body[start..start + range.length as usize]
            })
            .collect();
        Some((expansion.text, mapped))
    }

    #[test]
    fn expands_nested_fields() {
        assert_eq!(
            expand("Header, payload.len"),
            Some((
                "{ let _ = |__rover_offset_of_container: &Header| \
                 { let _ = &__rover_offset_of_container.payload.len; }; }"
                    .to_owned(),
                vec!["Header", "payload.len"]
            ))
        );
    }

    #[test]
    fn expands_generic_containers_and_tuple_fields() {
        let (text, mapped) = expand("Pair<u8, (u16, u32)>, second.0.1 ,").unwrap();
        assert_eq!(mapped, vec!["Pair<u8, (u16, u32)>", "second.0.1"]);
        assert!(text.contains("&Pair<u8, (u16, u32)>|"));
        assert_eq!(expand("Self, 0").unwrap().1, vec!["Self", "0"]);
    }

    #[test]
    fn rejects_malformed_calls() {
        assert_eq!(expand("Header"), None);
        assert_eq!(expand(", len"), None);
        assert_eq!(expand("Header, "), None);
        assert_eq!(expand("Header, a..b"), None);
        assert_eq!(expand("Header, a.b."), None);
        assert_eq!(expand("Header, a + b"), None);
    }
}
