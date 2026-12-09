//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/lexer/RsEscapesLexerTestCase.kt

use std::time::{SystemTime, UNIX_EPOCH};

use rover_syntax::generated::SyntaxKind;
use rover_syntax::lexer::{ESCAPABLE_LITERALS_TOKEN_SET, RsEscapesLexer, tokenize};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported("RsEscapesLexerTestCase", "test fuzzy", test_fuzzy);
}

/// `java.util.Random`: a xorshift generator seeded with the current time.
struct Random(u64);

impl Random {
    fn new() -> Random {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |it| it.as_nanos() as u64);
        Random(nanos | 1)
    }

    fn next_int(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

fn random_literal(random: &mut Random) -> String {
    let length = random.next_int(10);
    let chars: Vec<char> = "\\xu\"vnrt0'".chars().collect();
    (0..length)
        .map(|_| chars[random.next_int(chars.len())])
        .collect()
}

fn test_fuzzy(_ctx: &MethodContext<'_>) {
    let lexers = ESCAPABLE_LITERALS_TOKEN_SET.iter().map(|kind| {
        SyntaxKind::from_raw(kind)
            .and_then(RsEscapesLexer::of)
            .expect("an escapable literal kind")
    });
    let mut random = Random::new();
    for lexer in lexers {
        for _ in 0..10000 {
            let literal = random_literal(&mut random);
            tokenize(&literal, lexer.lexer()).for_each(drop);
        }
    }
}
