#!/usr/bin/env python3
"""Extract intellij-rust Kotlin test fixtures into JSON.

Usage: extract.py [INTELLIJ_RUST_ROOT] [OUTPUT_DIR]

Every `*.kt` file under a `src/test/kotlin` directory of the intellij-rust checkout is parsed
with a small Kotlin tokenizer and declaration parser. For each file a JSON document describing
its classes, test methods and the calls they make (with string literals fully evaluated) is
written to OUTPUT_DIR, mirroring the source layout. `INDEX.md` summarizes the result.
"""

import collections
import json
import os
import re
import shutil
import sys

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
DEFAULT_SOURCE = os.path.expanduser("~/src/intellij-rust")
DEFAULT_OUTPUT = os.path.normpath(os.path.join(SCRIPT_DIR, "..", "..", "testdata", "intellij"))

ID, STR, CHAR, NUM, OP = "id", "str", "char", "num", "op"

OPERATORS = sorted(
    """=== !== ..< ?. ?: :: -> == != <= >= && || ++ -- += -= *= /= %= .. !!
    ( ) [ ] { } < > , ; : . = + - * / % ! ? @ & | ^ ~ # \\""".split(),
    key=len,
    reverse=True,
)
OPENERS = {"(": ")", "[": "]", "{": "}"}
CLOSERS = set(OPENERS.values())

MODIFIERS = {
    "abstract", "actual", "annotation", "const", "crossinline", "data", "enum", "expect",
    "external", "final", "infix", "inline", "inner", "internal", "lateinit", "noinline", "open",
    "operator", "out", "override", "private", "protected", "public", "reified", "sealed",
    "suspend", "tailrec", "vararg", "value",
}

# Tokens which, when they end a line, mean the expression continues on the next line.
CONTINUES_AFTER = {
    "=", "+", "-", "*", "/", "%", "&&", "||", ".", "?.", "?:", ",", "->", "==", "!=", "===",
    "!==", "<=", ">=", "..", "..<", "::", "+=", "-=", "*=", "/=", "%=",
}
# Tokens which, when they start a line, continue the expression from the previous line.
CONTINUES_BEFORE = {".", "?.", "?:", "&&", "||", "::", "->"}
CONTINUES_BEFORE_KEYWORDS = {"else", "catch", "finally", "as"}


class Token:
    __slots__ = ("kind", "value", "start", "end", "nl")

    def __init__(self, kind, value, start, end, nl):
        self.kind = kind
        self.value = value
        self.start = start
        self.end = end
        self.nl = nl

    def is_op(self, *values):
        return self.kind == OP and self.value in values

    def is_id(self, *values):
        return self.kind == ID and (not values or self.value in values)

    def __repr__(self):
        return f"{self.kind}:{self.value!r}"


class LexError(Exception):
    pass


NUMBER_RE = re.compile(
    r"0[xX][0-9a-fA-F_]+[uUL]*|0[bB][01_]+[uUL]*"
    r"|[0-9][0-9_]*(?:\.[0-9][0-9_]*)?(?:[eE][+-]?[0-9]+)?[fFdDuUL]*"
)
IDENT_RE = re.compile(r"[^\W\d]\w*")
ESCAPES = {"t": "\t", "b": "\b", "n": "\n", "r": "\r", "'": "'", '"': '"', "\\": "\\", "$": "$"}


class Lexer:
    def __init__(self, src):
        self.src = src
        self.pos = 0

    def tokens(self, in_template=False):
        src = self.src
        out = []
        depth = 0
        newline = True
        while self.pos < len(src):
            c = src[self.pos]
            start = self.pos
            if c == "\n":
                newline = True
                self.pos += 1
                continue
            if c in " \t\r\f\ufeff":
                self.pos += 1
                continue
            if src.startswith("//", start):
                end = src.find("\n", start)
                self.pos = len(src) if end < 0 else end
                continue
            if src.startswith("/*", start):
                self.skip_block_comment()
                continue
            if c == '"':
                parts = self.raw_string() if src.startswith('"""', start) else self.string()
                tok = Token(STR, parts, start, self.pos, newline)
            elif c == "'":
                tok = Token(CHAR, self.char(), start, self.pos, newline)
            elif c == "`":
                end = src.find("`", start + 1)
                if end < 0:
                    raise LexError(f"unterminated identifier at {start}")
                self.pos = end + 1
                tok = Token(ID, src[start + 1:end], start, self.pos, newline)
            elif c.isdigit():
                m = NUMBER_RE.match(src, start)
                self.pos = m.end()
                tok = Token(NUM, m.group(), start, self.pos, newline)
            elif c.isalpha() or c == "_":
                m = IDENT_RE.match(src, start)
                self.pos = m.end()
                tok = Token(ID, m.group(), start, self.pos, newline)
            else:
                op = next((op for op in OPERATORS if src.startswith(op, start)), None)
                if op is None:
                    raise LexError(f"unexpected character {c!r} at {start}")
                if in_template:
                    if op == "{":
                        depth += 1
                    elif op == "}":
                        if depth == 0:
                            self.pos += 1
                            return out
                        depth -= 1
                self.pos += len(op)
                tok = Token(OP, op, start, self.pos, newline)
            out.append(tok)
            newline = False
        if in_template:
            raise LexError("unterminated string template")
        return out

    def skip_block_comment(self):
        depth = 0
        while self.pos < len(self.src):
            if self.src.startswith("/*", self.pos):
                depth += 1
                self.pos += 2
            elif self.src.startswith("*/", self.pos):
                depth -= 1
                self.pos += 2
                if depth == 0:
                    return
            else:
                self.pos += 1
        raise LexError("unterminated block comment")

    def template(self, parts, text):
        """Handles a `$` at self.pos; returns the pending text buffer."""
        src = self.src
        nxt = src[self.pos + 1:self.pos + 2]
        if nxt == "{":
            parts.append(("text", "".join(text)))
            self.pos += 2
            parts.append(("expr", self.tokens(in_template=True)))
            return []
        m = IDENT_RE.match(src, self.pos + 1) if nxt else None
        if m:
            parts.append(("text", "".join(text)))
            parts.append(("ref", m.group()))
            self.pos = m.end()
            return []
        text.append("$")
        self.pos += 1
        return text

    def raw_string(self):
        src = self.src
        self.pos += 3
        parts, text = [], []
        while self.pos < len(src):
            c = src[self.pos]
            if c == '"' and src.startswith('"""', self.pos):
                run = self.pos
                while run < len(src) and src[run] == '"':
                    run += 1
                text.append('"' * (run - self.pos - 3))
                self.pos = run
                parts.append(("text", "".join(text)))
                return [p for p in parts if p != ("text", "")]
            if c == "$":
                text = self.template(parts, text)
                continue
            text.append(c)
            self.pos += 1
        raise LexError("unterminated raw string")

    def escape(self):
        src = self.src
        c = src[self.pos + 1:self.pos + 2]
        if c == "u":
            self.pos += 6
            return chr(int(src[self.pos - 4:self.pos], 16))
        if c not in ESCAPES:
            raise LexError(f"bad escape \\{c} at {self.pos}")
        self.pos += 2
        return ESCAPES[c]

    def string(self):
        src = self.src
        self.pos += 1
        parts, text = [], []
        while self.pos < len(src):
            c = src[self.pos]
            if c == '"':
                self.pos += 1
                parts.append(("text", "".join(text)))
                return [p for p in parts if p != ("text", "")]
            if c == "\\":
                text.append(self.escape())
            elif c == "$":
                text = self.template(parts, text)
            elif c == "\n":
                raise LexError("newline in string literal")
            else:
                text.append(c)
                self.pos += 1
        raise LexError("unterminated string")

    def char(self):
        self.pos += 1
        if self.src[self.pos] == "\\":
            value = self.escape()
        else:
            value = self.src[self.pos]
            self.pos += 1
        if self.src[self.pos:self.pos + 1] != "'":
            raise LexError(f"bad char literal at {self.pos}")
        self.pos += 1
        return value


# Kotlin stdlib string functions used on fixtures.

def kotlin_lines(text):
    return re.split(r"\r\n|\n|\r", text)


def is_blank(line):
    return all(c.isspace() for c in line)


def indent_width(line):
    return next((i for i, c in enumerate(line) if not c.isspace()), len(line))


def reindent(lines, cut):
    last = len(lines) - 1
    out = []
    for index, line in enumerate(lines):
        if (index == 0 or index == last) and is_blank(line):
            continue
        cut_line = cut(line)
        out.append(line if cut_line is None else cut_line)
    return "\n".join(out)


def trim_indent(text):
    lines = kotlin_lines(text)
    indent = min((indent_width(line) for line in lines if not is_blank(line)), default=0)
    return reindent(lines, lambda line: line[indent:])


def trim_margin(text, prefix="|"):
    def cut(line):
        first = indent_width(line)
        if first == len(line):
            return None
        if line.startswith(prefix, first):
            return line[first + len(prefix):]
        return None

    return reindent(kotlin_lines(text), cut)


def kotlin_trim_start(text):
    return text[indent_width(text):]


def kotlin_trim_end(text):
    end = len(text)
    while end > 0 and text[end - 1].isspace():
        end -= 1
    return text[:end]


class Unresolved(Exception):
    pass


class Literal:
    """A non-string Kotlin literal (number, boolean, null, char)."""

    __slots__ = ("value", "is_char")

    def __init__(self, value, is_char=False):
        self.value = value
        self.is_char = is_char

    def as_text(self):
        if self.is_char:
            return self.value
        if self.value is None:
            return "null"
        if isinstance(self.value, bool):
            return "true" if self.value else "false"
        return str(self.value)


class Symbol:
    """A static reference: `Enum.VARIANT`, `SomeObject.member`, `Type::class`, `CONSTANT`."""

    __slots__ = ("name",)

    def __init__(self, name):
        self.name = name


class Call:
    """A constructor or collection-builder call whose arguments are all constant."""

    __slots__ = ("callee", "type_args", "args")

    def __init__(self, callee, type_args, args):
        self.callee = callee
        self.type_args = type_args
        self.args = args


class Pair:
    __slots__ = ("first", "second")

    def __init__(self, first, second):
        self.first = first
        self.second = second


COLLECTION_BUILDERS = {
    "listOf", "setOf", "mapOf", "arrayOf", "emptyList", "emptySet", "emptyMap", "emptyArray",
    "mutableListOf", "mutableSetOf", "mutableMapOf", "hashSetOf", "hashMapOf", "linkedSetOf",
    "linkedMapOf", "arrayListOf", "intArrayOf", "listOfNotNull", "sequenceOf",
}


def is_static_name(name):
    return name[:1].isupper()


def as_text(value):
    if isinstance(value, str):
        return value
    if isinstance(value, Literal):
        return value.as_text()
    raise Unresolved("non-text template value")


def number_value(text):
    clean = text.replace("_", "").rstrip("uUL")
    try:
        if clean[:2] in ("0x", "0X"):
            return int(clean, 16)
        if clean[:2] in ("0b", "0B"):
            return int(clean, 2)
        if re.fullmatch(r"[0-9]+", clean):
            return int(clean)
        return float(clean.rstrip("fFdD"))
    except ValueError:
        raise Unresolved(text)


class Scope:
    """Name lookup for string templates and identifiers: locals, then class members, then file."""

    def __init__(self, lookup, parent=None):
        self.lookup = lookup
        self.parent = parent
        self.values = {}

    def get(self, name):
        scope = self
        while scope is not None:
            if name in scope.values:
                value = scope.values[name]
                if value is None:
                    raise Unresolved(name)
                return value
            value = scope.lookup(name) if scope.lookup else None
            if value is not None:
                return value
            scope = scope.parent
        raise Unresolved(name)


class Evaluator:
    """Evaluates constant Kotlin expressions over a token slice.

    Values are `str`, `Literal`, `Symbol`, `Call` and `Pair`; anything else raises `Unresolved`.
    """

    def __init__(self, toks, a, b, scope):
        self.toks = toks
        self.i = a
        self.end = b
        self.scope = scope

    @classmethod
    def evaluate(cls, toks, a, b, scope):
        if a >= b:
            raise Unresolved("empty")
        ev = cls(toks, a, b, scope)
        value = ev.infix()
        if ev.i != b:
            raise Unresolved("trailing tokens")
        return value

    def peek(self, offset=0):
        i = self.i + offset
        return self.toks[i] if i < self.end else None

    def infix(self):
        value = self.sum()
        while self.peek() is not None and self.peek().is_id("to"):
            self.i += 1
            value = Pair(value, self.sum())
        return value

    def sum(self):
        value = self.postfix()
        while self.peek() is not None and self.peek().is_op("+"):
            self.i += 1
            rhs = self.postfix()
            if not isinstance(value, str):
                raise Unresolved("non-string addition")
            value += as_text(rhs)
        return value

    def call_args(self):
        """Evaluates a parenthesized (or bracketed) argument list into `[(name or None, value)]`."""
        close = find_close(self.toks, self.i)
        if close >= self.end:
            raise Unresolved(")")
        args = []
        for a, b in split_commas(self.toks, self.i + 1, close):
            name = None
            if b - a >= 2 and self.toks[a].kind == ID and self.toks[a + 1].is_op("="):
                name = self.toks[a].value
                a += 2
            args.append((name, Evaluator.evaluate(self.toks, a, b, self.scope)))
        self.i = close + 1
        return args

    def postfix(self):
        value = self.primary()
        while self.peek() is not None and self.peek().is_op("."):
            name = self.peek(1)
            after = self.peek(2)
            if name is None or name.kind != ID or after is None or not after.is_op("("):
                raise Unresolved(".")
            self.i += 2
            args = self.call_args()
            if any(arg_name for arg_name, _ in args):
                raise Unresolved("named method argument")
            value = apply_method(value, name.value, [value for _, value in args])
        return value

    def primary(self):
        tok = self.peek()
        if tok is None:
            raise Unresolved("eof")
        if tok.kind == ID and tok.value not in ("true", "false", "null"):
            return self.name()
        self.i += 1
        if tok.kind == STR:
            return self.interpolate(tok.value)
        if tok.kind == CHAR:
            return Literal(tok.value, is_char=True)
        if tok.kind == NUM:
            return Literal(number_value(tok.value))
        if tok.kind == ID:
            return Literal({"true": True, "false": False, "null": None}[tok.value])
        if tok.is_op("-"):
            num = self.peek()
            if num is not None and num.kind == NUM:
                self.i += 1
                return Literal(-number_value(num.value))
            raise Unresolved("-")
        if tok.is_op("("):
            close = find_close(self.toks, self.i - 1)
            if close >= self.end:
                raise Unresolved(")")
            value = Evaluator.evaluate(self.toks, self.i, close, self.scope)
            self.i = close + 1
            return value
        if tok.is_op("["):
            self.i -= 1
            return Call("arrayOf", None, self.call_args())
        raise Unresolved(repr(tok))

    def name(self):
        toks = self.toks
        start = self.i
        nxt = self.peek(1)
        if nxt is None or not nxt.is_op("(", "<", "::"):
            try:
                value = self.scope.get(toks[start].value)
                self.i += 1
                return value
            except Unresolved:
                pass
        parts = [toks[start].value]
        self.i += 1
        while (self.peek() is not None and self.peek().is_op(".") and self.peek(1) is not None
               and self.peek(1).kind == ID):
            parts.append(self.peek(1).value)
            self.i += 2
        name = ".".join(parts)
        tok = self.peek()
        if tok is not None and tok.is_op("::"):
            member = self.peek(1)
            if member is not None and member.is_id("class"):
                self.i += 2
                return Symbol(f"{name}::class")
            raise Unresolved("::")
        type_args = None
        if tok is not None and tok.is_op("<"):
            after = type_args_end(toks, self.i, self.end)
            if after is None:
                raise Unresolved("<")
            type_args = [text_of(toks, x, y) for x, y in split_commas(toks, self.i + 1, after - 1)]
            self.i = after
            tok = self.peek()
        if tok is not None and tok.is_op("("):
            if not (is_static_name(name) or name in COLLECTION_BUILDERS):
                raise Unresolved(name)
            args = self.call_args()
            if self.peek() is not None and self.peek().is_op("{"):
                raise Unresolved("lambda")
            return Call(name, type_args, args)
        if type_args is None and is_static_name(name):
            return Symbol(name)
        raise Unresolved(name)

    def interpolate(self, parts):
        out = []
        for kind, value in parts:
            if kind == "text":
                out.append(value)
            elif kind == "ref":
                out.append(as_text(self.scope.get(value)))
            else:
                out.append(as_text(Evaluator.evaluate(value, 0, len(value), self.scope)))
        return "".join(out)


def text_of(toks, a, b):
    if a >= b:
        return ""
    return _SOURCES[id(toks)][toks[a].start:toks[b - 1].end]


def apply_method(value, name, args):
    if not isinstance(value, str):
        raise Unresolved(name)
    strings = [a for a in args if isinstance(a, str)]
    if name == "trimIndent" and not args:
        return trim_indent(value)
    if name == "trimMargin" and len(strings) == len(args) <= 1:
        return trim_margin(value, *strings)
    if name == "trim" and not args:
        return kotlin_trim_end(kotlin_trim_start(value))
    if name == "trimStart" and not args:
        return kotlin_trim_start(value)
    if name == "trimEnd" and not args:
        return kotlin_trim_end(value)
    if name == "replace" and len(args) == 2 and len(strings) == 2:
        return value.replace(args[0], args[1])
    if name == "replace" and len(args) == 2 and all(isinstance(a, Literal) and a.is_char for a in args):
        return value.replace(args[0].value, args[1].value)
    if name == "repeat" and len(args) == 1 and isinstance(args[0], Literal) and type(args[0].value) is int:
        return value * args[0].value
    raise Unresolved(name)


# Token-level navigation helpers.

def build_matches(toks):
    matches = {}
    stack = []
    for i, tok in enumerate(toks):
        if tok.kind != OP:
            continue
        if tok.value in OPENERS:
            stack.append(i)
        elif tok.value in CLOSERS:
            if not stack or OPENERS[toks[stack[-1]].value] != tok.value:
                raise LexError(f"unbalanced {tok.value} at {tok.start}")
            matches[stack.pop()] = i
    if stack:
        raise LexError(f"unclosed {toks[stack[-1]].value} at {toks[stack[-1]].start}")
    return matches


_MATCHES = {}
_SOURCES = {}


def find_close(toks, i):
    return _MATCHES[id(toks)][i]


def register(toks, src):
    """Records bracket matches and the source text for a token list and its template tokens."""
    _MATCHES[id(toks)] = build_matches(toks)
    _SOURCES[id(toks)] = src
    for tok in toks:
        if tok.kind == STR:
            for kind, value in tok.value:
                if kind == "expr":
                    register(value, src)


def skip_angle(toks, i, end):
    """Returns the index past a balanced `<...>` group of type arguments, or None."""
    depth = 0
    j = i
    while j < end:
        tok = toks[j]
        if tok.is_op("<"):
            depth += 1
        elif tok.is_op(">"):
            depth -= 1
            if depth == 0:
                return j + 1
        elif tok.is_op("(", "["):
            j = find_close(toks, j)
        elif not (tok.kind == ID or tok.is_op(",", ".", "?", "*", "->", ":", "@")):
            return None
        j += 1
    return None


def type_args_end(toks, i, end):
    """Like skip_angle, but only accepts `<...>` followed by something that makes it a call."""
    j = skip_angle(toks, i, end)
    if j is None:
        return None
    if j < end and (toks[j].is_op("(", "{", "::", ".") and not toks[j].nl):
        return j
    return None


def skip_type(toks, j, end):
    if j < end and toks[j].is_id("suspend"):
        j += 1
    while j < end and toks[j].is_op("@"):
        j += 2
    if j >= end:
        return j
    if toks[j].is_op("("):
        j = find_close(toks, j) + 1
        if j < end and toks[j].is_op("->"):
            return skip_type(toks, j + 1, end)
    else:
        j += 1
        while j + 1 < end and toks[j].is_op(".") and toks[j + 1].kind == ID:
            j += 2
        if j < end and toks[j].is_op("<"):
            j = skip_angle(toks, j, end) or j + 1
        if j + 1 < end and toks[j].is_op(".") and toks[j + 1].is_op("("):
            j = find_close(toks, j + 1) + 1
            if j < end and toks[j].is_op("->"):
                return skip_type(toks, j + 1, end)
    while j < end and toks[j].is_op("?"):
        j += 1
    return j


def expr_end(toks, i, end):
    """Index past the expression or statement starting at `i` (newline-sensitive)."""
    j = i
    while j < end:
        tok = toks[j]
        if tok.kind == OP:
            if tok.value in OPENERS:
                j = find_close(toks, j) + 1
                continue
            if tok.value in CLOSERS or tok.value == ";":
                return j
        if j > i and tok.nl and not continues(toks[j - 1], tok):
            return j
        j += 1
    return j


def continues(prev, tok):
    if prev.kind == OP and prev.value in CONTINUES_AFTER:
        return True
    if tok.kind == OP and tok.value in CONTINUES_BEFORE:
        return True
    return tok.kind == ID and tok.value in CONTINUES_BEFORE_KEYWORDS


def split_commas(toks, a, b):
    ranges = []
    start = j = a
    while j < b:
        tok = toks[j]
        if tok.kind == OP and tok.value in OPENERS:
            j = find_close(toks, j) + 1
            continue
        if tok.kind == ID and j + 1 < b and toks[j + 1].is_op("<"):
            after = type_args_end(toks, j + 1, b)
            if after is not None:
                j = after
                continue
        if tok.is_op(","):
            ranges.append((start, j))
            start = j + 1
        j += 1
    if start < b:
        ranges.append((start, b))
    return ranges


# Declarations.

class Annotation:
    def __init__(self, name, args):
        self.name = name
        self.args = args


class Decl:
    def __init__(self, kind, start, end):
        self.kind = kind
        self.start = start
        self.end = end
        self.annotations = []
        self.modifiers = []
        self.name = None


class FunDecl(Decl):
    params = None
    body = None
    expression_body = False


class PropertyDecl(Decl):
    initializer = None


class ClassDecl(Decl):
    keyword = "class"
    supertypes = ()
    members = ()


class Supertype:
    def __init__(self, name, args):
        self.name = name
        self.args = args


class Parser:
    def __init__(self, src, toks):
        self.src = src
        self.toks = toks
        self.package = None
        self.imports = {}

    def qualified_name(self, j, end):
        parts = [self.toks[j].value]
        j += 1
        while j + 1 < end and self.toks[j].is_op(".") and self.toks[j + 1].kind == ID:
            parts.append(self.toks[j + 1].value)
            j += 2
        return ".".join(parts), j

    def parse_file(self):
        toks = self.toks
        end = len(toks)
        i = 0
        decls = []
        while i < end:
            tok = toks[i]
            if tok.is_id("package"):
                self.package, i = self.qualified_name(i + 1, end)
            elif tok.is_id("import"):
                name, i = self.qualified_name(i + 1, end)
                if i < end and toks[i].is_op(".") and i + 1 < end and toks[i + 1].is_op("*"):
                    i += 2
                    continue
                alias = name.rsplit(".", 1)[-1]
                if i + 1 < end and toks[i].is_id("as"):
                    alias = toks[i + 1].value
                    i += 2
                self.imports[alias] = name
            elif tok.is_op("@") and i + 1 < end and toks[i + 1].is_id("file"):
                ann_end = self.parse_annotation(i, end)[1]
                i = ann_end
            else:
                decl, i = self.parse_decl(i, end)
                if decl is not None:
                    decls.append(decl)
        return decls

    def parse_annotation(self, i, end):
        toks = self.toks
        j = i + 1
        if j < end and toks[j].is_op("["):
            close = find_close(toks, j)
            anns = []
            k = j + 1
            while k < close:
                name, k = self.qualified_name(k, close)
                args = None
                if k < close and toks[k].is_op("("):
                    args = (k + 1, find_close(toks, k))
                    k = args[1] + 1
                anns.append(Annotation(name, args))
            return anns, close + 1
        if j + 2 < end and toks[j].kind == ID and toks[j + 1].is_op(":") and toks[j + 2].kind == ID:
            j += 2
        name, j = self.qualified_name(j, end)
        if j < end and toks[j].is_op("<"):
            j = skip_angle(toks, j, end) or j
        args = None
        if j < end and toks[j].is_op("(") and not toks[j].nl:
            args = (j + 1, find_close(toks, j))
            j = args[1] + 1
        return [Annotation(name, args)], j

    def parse_decl(self, i, end):
        toks = self.toks
        start = i
        annotations = []
        modifiers = []
        while i < end:
            tok = toks[i]
            if tok.is_op("@"):
                anns, i = self.parse_annotation(i, end)
                annotations.extend(anns)
            elif tok.kind == ID and tok.value in MODIFIERS and i + 1 < end and (
                    toks[i + 1].kind == ID or toks[i + 1].is_op("@")):
                modifiers.append(tok.value)
                i += 1
            elif tok.is_id("companion") and i + 1 < end and toks[i + 1].is_id("object"):
                modifiers.append("companion")
                i += 1
            else:
                break
        if i >= end:
            return None, end
        tok = toks[i]
        if tok.is_id("class", "interface", "object"):
            decl, i = self.parse_class(start, i, end)
        elif tok.is_id("fun") and i + 1 < end and toks[i + 1].is_id("interface"):
            decl, i = self.parse_class(start, i + 1, end)
        elif tok.is_id("fun"):
            decl, i = self.parse_fun(start, i, end)
        elif tok.is_id("val", "var"):
            decl, i = self.parse_property(start, i, end)
        elif tok.is_id("init") and i + 1 < end and toks[i + 1].is_op("{"):
            return None, find_close(toks, i + 1) + 1
        elif tok.is_op(";", ","):
            return None, i + 1
        else:
            return None, max(expr_end(toks, i, end), i + 1)
        decl.annotations = annotations
        decl.modifiers = modifiers
        return decl, i

    def parse_class(self, start, i, end):
        toks = self.toks
        decl = ClassDecl("class", start, end)
        decl.keyword = toks[i].value
        i += 1
        if i < end and toks[i].kind == ID and not toks[i].nl:
            decl.name = toks[i].value
            i += 1
        if i < end and toks[i].is_op("<"):
            i = skip_angle(toks, i, end) or i + 1
        while i < end and (toks[i].kind == ID and toks[i].value in MODIFIERS | {"constructor"}
                           or toks[i].is_op("@")):
            if toks[i].is_op("@"):
                i = self.parse_annotation(i, end)[1]
            else:
                i += 1
        if i < end and toks[i].is_op("(") and not toks[i].nl:
            i = find_close(toks, i) + 1
        supertypes = []
        if i < end and toks[i].is_op(":"):
            i += 1
            while i < end:
                type_start = i
                i = skip_type(toks, i, end)
                name = re.sub(r"<.*", "", text_of(toks, type_start, i)).strip()
                args = None
                if i < end and toks[i].is_op("(") and not toks[i].nl:
                    args = (i + 1, find_close(toks, i))
                    i = args[1] + 1
                supertypes.append(Supertype(name, args))
                if i < end and toks[i].is_id("by"):
                    i = expr_end(toks, i + 1, end)
                if i < end and toks[i].is_op(","):
                    i += 1
                    continue
                break
        if i < end and toks[i].is_id("where"):
            i += 1
            while i < end and not toks[i].is_op("{") and not toks[i].nl:
                i += 1
        decl.supertypes = supertypes
        if i < end and toks[i].is_op("{"):
            close = find_close(toks, i)
            decl.members = self.parse_members(i + 1, close)
            i = close + 1
        decl.end = i
        return decl, i

    def parse_members(self, i, end):
        members = []
        while i < end:
            decl, i = self.parse_decl(i, end)
            if decl is not None:
                members.append(decl)
        return members

    def parse_fun(self, start, i, end):
        toks = self.toks
        decl = FunDecl("fun", start, end)
        i += 1
        if i < end and toks[i].is_op("<"):
            i = skip_angle(toks, i, end) or i + 1
        while i < end and not toks[i].is_op("("):
            if toks[i].kind == ID:
                decl.name = toks[i].value
            elif toks[i].is_op("<"):
                i = (skip_angle(toks, i, end) or i + 1) - 1
            i += 1
        if i >= end:
            return decl, end
        close = find_close(toks, i)
        decl.params = (i + 1, close)
        i = close + 1
        if i < end and toks[i].is_op(":"):
            i = skip_type(toks, i + 1, end)
        if i < end and toks[i].is_id("where"):
            while i < end and not toks[i].is_op("=", "{"):
                i += 1
        if i < end and toks[i].is_op("="):
            body_end = expr_end(toks, i + 1, end)
            decl.body = (i + 1, body_end)
            decl.expression_body = True
            i = body_end
        elif i < end and toks[i].is_op("{"):
            close = find_close(toks, i)
            decl.body = (i + 1, close)
            i = close + 1
        decl.end = i
        return decl, i

    def parse_property(self, start, i, end):
        toks = self.toks
        decl = PropertyDecl(toks[i].value, start, end)
        i += 1
        if i < end and toks[i].is_op("<"):
            i = skip_angle(toks, i, end) or i + 1
        if i < end and toks[i].is_op("("):
            i = find_close(toks, i) + 1
        else:
            while i < end and toks[i].kind == ID:
                decl.name = toks[i].value
                i += 1
                if i + 1 < end and toks[i].is_op(".") and toks[i + 1].kind == ID:
                    i += 1
                else:
                    break
        if i < end and toks[i].is_op(":"):
            i = skip_type(toks, i + 1, end)
        if i < end and (toks[i].is_op("=") or toks[i].is_id("by")):
            init_end = expr_end(toks, i + 1, end)
            if toks[i].is_op("="):
                decl.initializer = (i + 1, init_end)
            i = init_end
        while i < end:
            j = i
            while j < end and toks[j].kind == ID and toks[j].value in MODIFIERS:
                j += 1
            if j < end and toks[j].is_id("get", "set") and j + 1 < end and toks[j + 1].is_op("("):
                j = find_close(toks, j + 1) + 1
                if j < end and toks[j].is_op(":"):
                    j = skip_type(toks, j + 1, end)
                if j < end and toks[j].is_op("="):
                    j = expr_end(toks, j + 1, end)
                elif j < end and toks[j].is_op("{"):
                    j = find_close(toks, j) + 1
                i = j
            elif j > i and j < end and toks[j].is_id("get", "set"):
                i = j + 1
            else:
                break
        decl.end = i
        return decl, i


# Model building.

TEST_ANNOTATIONS = {"Test", "org.junit.Test"}
CLASS_KIND_MODIFIERS = {"abstract", "open", "sealed", "data", "enum", "annotation", "inner"}


class SourceFile:
    def __init__(self, rel, src):
        self.rel = rel
        self.src = src
        self.toks = Lexer(src).tokens()
        register(self.toks, src)
        self.parser = Parser(src, self.toks)
        self.decls = self.parser.parse_file()
        self.package = self.parser.package
        self.imports = self.parser.imports
        self.classes = []
        self.top_level = []
        self.top_props = {}
        for decl in self.decls:
            if isinstance(decl, ClassDecl):
                self.collect_class(decl, None)
            else:
                self.top_level.append(decl)
                if isinstance(decl, PropertyDecl):
                    self.top_props[decl.name] = decl
        self.scope = Scope(self.make_lookup(self.top_props, None))

    def collect_class(self, decl, outer):
        if "companion" in decl.modifiers:
            return
        cls = ClassInfo(self, decl, outer)
        self.classes.append(cls)
        for member in decl.members:
            if isinstance(member, ClassDecl):
                self.collect_class(member, cls)

    def make_lookup(self, props, scope_fn):
        cache = {}
        active = set()

        def lookup(name):
            """The value of property `name`; None if it isn't declared, Unresolved if it isn't constant."""
            decl = props.get(name)
            if decl is None:
                return None
            if name not in cache:
                if decl.kind != "val" or decl.initializer is None or name in active:
                    raise Unresolved(name)
                active.add(name)
                try:
                    scope = scope_fn() if scope_fn else self.scope
                    cache[name] = Evaluator.evaluate(self.toks, *decl.initializer, scope)
                except Unresolved:
                    cache[name] = None
                finally:
                    active.discard(name)
            if cache[name] is None:
                raise Unresolved(name)
            return cache[name]

        return lookup

    def text(self, decl):
        return self.src[self.toks[decl.start].start:self.toks[decl.end - 1].end]


class ClassInfo:
    def __init__(self, source, decl, outer):
        self.source = source
        self.decl = decl
        self.name = decl.name if outer is None else f"{outer.name}.{decl.name}"
        self.simple_name = decl.name
        self.outer = outer
        self.props = {}
        self.funs = []
        self.companion_funs = []
        for member in decl.members:
            if isinstance(member, PropertyDecl):
                self.props.setdefault(member.name, member)
            elif isinstance(member, FunDecl):
                self.funs.append(member)
            elif isinstance(member, ClassDecl) and "companion" in member.modifiers:
                for inner in member.members:
                    if isinstance(inner, PropertyDecl):
                        self.props.setdefault(inner.name, inner)
                    elif isinstance(inner, FunDecl):
                        self.companion_funs.append(inner)
        self.superclass = next((s for s in decl.supertypes if s.args is not None), None)
        if self.superclass is None and decl.keyword == "interface" and decl.supertypes:
            self.superclass = decl.supertypes[0]
        self.ancestors = None
        self.scope = None

    @property
    def qualified(self):
        return f"{self.source.package}.{self.name}" if self.source.package else self.name

    def defined_funs(self):
        return {f.name for f in self.funs + self.companion_funs}


class Model:
    def __init__(self, files):
        self.by_qualified = {}
        self.by_simple = collections.defaultdict(list)
        for source in files:
            for cls in source.classes:
                self.by_qualified[cls.qualified] = cls
                self.by_simple[cls.simple_name].append(cls)
        for source in files:
            for cls in source.classes:
                self.ancestors(cls)
            for cls in source.classes:
                self.class_scope(cls)

    def resolve_class(self, name, source):
        if "." in name:
            if name in self.by_qualified:
                return self.by_qualified[name]
            head, _, rest = name.partition(".")
            if head in source.imports:
                return self.by_qualified.get(f"{source.imports[head]}.{rest}")
            return self.by_qualified.get(f"{source.package}.{name}")
        if name in source.imports:
            return self.by_qualified.get(source.imports[name])
        local = self.by_qualified.get(f"{source.package}.{name}")
        if local is not None:
            return local
        candidates = self.by_simple.get(name, [])
        return candidates[0] if len(candidates) == 1 else None

    def ancestors(self, cls):
        """List of (name, ClassInfo or None), nearest first."""
        if cls.ancestors is not None:
            return cls.ancestors
        cls.ancestors = []
        chain = []
        if cls.superclass is not None:
            parent = self.resolve_class(cls.superclass.name, cls.source)
            if parent is None or parent is cls:
                chain = [(cls.superclass.name, None)]
            else:
                chain = [(parent.name, parent)] + self.ancestors(parent)
        cls.ancestors = chain
        return chain

    def class_scope(self, cls):
        if cls.scope is not None:
            return cls.scope
        parent = cls.source.scope
        for _, ancestor in reversed(self.ancestors(cls)):
            if ancestor is not None:
                parent = Scope(ancestor.source.make_lookup(ancestor.props, lambda a=ancestor: self.class_scope(a)),
                               parent)
        cls.scope = Scope(None, parent)
        cls.scope.lookup = cls.source.make_lookup(cls.props, lambda: cls.scope)
        return cls.scope

    def resolve_callee(self, cls, callee):
        """Name of the class (own or ancestor) declaring `callee`, if any."""
        if "." in callee:
            return None
        if callee in cls.defined_funs():
            return cls.name
        for name, ancestor in self.ancestors(cls):
            if ancestor is not None and callee in ancestor.defined_funs():
                return name
        outer = cls.outer
        while outer is not None:
            if callee in outer.defined_funs():
                return outer.name
            outer = outer.outer
        return None


# JSON emission.

def describe_value(value):
    if isinstance(value, str):
        return {"kind": "string", "value": value}
    if isinstance(value, Symbol):
        return {"kind": "symbol", "name": value.name}
    if isinstance(value, Pair):
        return {"kind": "pair", "first": describe_value(value.first), "second": describe_value(value.second)}
    if isinstance(value, Call):
        out = {"kind": "call", "callee": value.callee}
        if value.type_args is not None:
            out["type_args"] = value.type_args
        out["args"] = [describe_named(name, describe_value(arg)) for name, arg in value.args]
        return out
    if value.is_char:
        return {"kind": "char", "value": value.value}
    return {"kind": "literal", "value": value.value}


def describe_named(name, value):
    return {"kind": "named", "name": name, "value": value} if name else value


def describe_args(source, a, b, scope):
    toks = source.toks
    args = []
    for start, stop in split_commas(toks, a, b):
        name = None
        if stop - start >= 2 and toks[start].kind == ID and toks[start + 1].is_op("="):
            name = toks[start].value
            start += 2
        if toks[start].is_op("*"):
            value = code_arg(source, start, stop)
        else:
            try:
                value = describe_value(Evaluator.evaluate(toks, start, stop, scope))
            except Unresolved:
                value = code_arg(source, start, stop)
        args.append(describe_named(name, value))
    return args


def code_arg(source, a, b):
    return {"kind": "code", "text": text_of(source.toks, a, b)}


def is_literal_arg(arg):
    if arg["kind"] == "named":
        return is_literal_arg(arg["value"])
    return arg["kind"] != "code"


def describe_annotations(source, annotations, scope):
    out = []
    for ann in annotations:
        entry = {"name": ann.name}
        if ann.args is not None:
            entry["args"] = describe_args(source, *ann.args, scope)
        out.append(entry)
    return out


def parse_call(source, a, b, scope):
    """Parses `callee<T>(args) { lambda }` spanning exactly [a, b), or returns None."""
    toks = source.toks
    j = a
    while j < b and toks[j].is_op("@"):
        j = source.parser.parse_annotation(j, b)[1]
    if j >= b or toks[j].kind != ID:
        return None
    callee, j = source.parser.qualified_name(j, b)
    call = {"callee": callee}
    if j < b and toks[j].is_op("<"):
        after = type_args_end(toks, j, b)
        if after is None:
            return None
        call["type_args"] = [text_of(toks, x, y) for x, y in split_commas(toks, j + 1, after - 1)]
        j = after
    args = []
    has_call = False
    if j < b and toks[j].is_op("("):
        close = find_close(toks, j)
        args = describe_args(source, j + 1, close, scope)
        j = close + 1
        has_call = True
    if j < b and toks[j].is_op("{"):
        close = find_close(toks, j)
        args.append(code_arg(source, j, close + 1))
        j = close + 1
        has_call = True
    if not has_call or j != b:
        return None
    call["args"] = args
    return call


def describe_method(model, cls, fun):
    source = cls.source
    toks = source.toks
    scope = Scope(None, model.class_scope(cls))
    method = {
        "name": fun.name,
        "annotations": describe_annotations(source, fun.annotations, model.class_scope(cls)),
        "calls": [],
    }
    literal = fun.body is not None
    statements = []
    if fun.body is not None:
        a, b = fun.body
        if fun.expression_body:
            statements.append((a, b))
        else:
            i = a
            while i < b:
                if toks[i].is_op(";"):
                    i += 1
                    continue
                j = max(expr_end(toks, i, b), i + 1)
                statements.append((i, j))
                i = j
    for a, b in statements:
        if toks[a].is_id("val", "var"):
            name = toks[a + 1].value if a + 1 < b and toks[a + 1].kind == ID else None
            k = a + 2
            if k < b and toks[k].is_op(":"):
                k = skip_type(toks, k + 1, b)
            if name is not None and toks[a].value == "val" and k < b and toks[k].is_op("="):
                try:
                    scope.values[name] = Evaluator.evaluate(toks, k + 1, b, scope)
                    continue
                except Unresolved:
                    pass
            for tok in toks[a + 1:b]:
                if tok.is_op(":", "=") or tok.is_id("by"):
                    break
                if tok.kind == ID:
                    scope.values[tok.value] = None
            literal = False
            continue
        call = parse_call(source, a, b, scope)
        if call is None:
            literal = False
            continue
        resolved = model.resolve_callee(cls, call["callee"])
        if resolved is not None:
            call["defined_in"] = resolved
        method["calls"].append(call)
        if not all(is_literal_arg(arg) for arg in call["args"]):
            literal = False
    literal = literal and bool(method["calls"])
    method["fully_literal"] = literal
    if not literal and fun.body is not None:
        method["body"] = source.text(fun)
    return method


def is_test_method(fun):
    if any(ann.name in TEST_ANNOTATIONS for ann in fun.annotations):
        return True
    return (fun.name is not None and fun.name.startswith("test") and fun.params is not None
            and fun.params[0] == fun.params[1] and fun.body is not None
            and not {"private", "protected", "internal"} & set(fun.modifiers))


def describe_class(model, cls):
    source = cls.source
    decl = cls.decl
    kind_modifiers = [m for m in decl.modifiers if m in CLASS_KIND_MODIFIERS]
    out = {
        "class": cls.name,
        "kind": " ".join(kind_modifiers + [decl.keyword]),
        "base_classes": [name for name, _ in model.ancestors(cls)],
    }
    superclass_args = cls.superclass.args if cls.superclass is not None else None
    if superclass_args is not None and superclass_args[0] < superclass_args[1]:
        out["base_class_args"] = describe_args(source, *superclass_args, source.scope)
    out["class_annotations"] = describe_annotations(source, decl.annotations, source.scope)
    methods, helpers = [], []
    for fun in cls.funs:
        if is_test_method(fun):
            methods.append(describe_method(model, cls, fun))
        else:
            helpers.append(source.text(fun))
    helpers.extend(source.text(fun) for fun in cls.companion_funs)
    out["methods"] = methods
    out["helpers"] = helpers
    properties = [source.text(p) for p in cls.props.values()]
    if properties:
        out["properties"] = properties
    return out


def primary_class(source):
    stem = os.path.splitext(os.path.basename(source.rel))[0]
    for cls in source.classes:
        if cls.name == stem:
            return cls
    return source.classes[0] if source.classes else None


def describe_file(model, source):
    out = {"file": source.rel, "package": source.package}
    primary = primary_class(source)
    if primary is not None:
        out.update(describe_class(model, primary))
    else:
        out.update({"class": None, "base_classes": [], "class_annotations": [], "methods": [], "helpers": []})
    others = [describe_class(model, cls) for cls in source.classes if cls is not primary]
    if others:
        out["other_classes"] = others
    if source.top_level:
        out["top_level"] = [source.text(decl) for decl in source.top_level]
    return out


def all_classes(doc):
    if doc.get("class") is not None:
        yield doc
    yield from doc.get("other_classes", ())


# Index.

def md_escape(text):
    return text.replace("|", "\\|").replace("\n", " ")


def arg_shape(args):
    def kind(arg):
        if arg["kind"] == "named":
            return f"{arg['name']}={kind(arg['value'])}"
        return arg["kind"]

    return "(" + ", ".join(kind(arg) for arg in args) + ")"


def write_index(docs, out_dir):
    total_methods = 0
    literal_methods = 0
    test_files = 0
    by_root = collections.Counter()
    literal_by_root = collections.Counter()
    uses = collections.Counter()
    literal_uses = collections.Counter()
    classes = collections.defaultdict(set)
    shapes = collections.defaultdict(collections.Counter)
    defined_in = collections.defaultdict(collections.Counter)
    examples = {}
    blockers = collections.Counter()
    for doc in docs:
        root = doc["file"].split("src/test/kotlin/")[0].rstrip("/") or "src"
        has_tests = False
        for cls in all_classes(doc):
            base = cls["base_classes"][0] if cls["base_classes"] else "-"
            for method in cls["methods"]:
                has_tests = True
                total_methods += 1
                by_root[root] += 1
                if method["fully_literal"]:
                    literal_methods += 1
                    literal_by_root[root] += 1
                for call in method["calls"]:
                    owner = cls["class"] if call.get("defined_in") == cls["class"] else base
                    key = (owner, call["callee"])
                    uses[key] += 1
                    defined_in[key][call.get("defined_in", "-")] += 1
                    classes[key].add(cls["class"])
                    shapes[key][arg_shape(call["args"])] += 1
                    example = f"{doc['file']}::{method['name']}"
                    literal = all(is_literal_arg(arg) for arg in call["args"])
                    if literal:
                        literal_uses[key] += 1
                    if key not in examples or literal and not examples[key][0]:
                        examples[key] = (literal, example)
                    for arg in call["args"]:
                        if not is_literal_arg(arg):
                            text = " ".join((arg["value"] if arg["kind"] == "named" else arg)["text"].split())
                            blockers[text if len(text) <= 60 else text[:57] + "..."] += 1
        test_files += has_tests

    def pct(part, whole):
        return f"{100.0 * part / whole:.1f}%" if whole else "n/a"

    lines = [
        "# intellij-rust test fixtures",
        "",
        "Generated by `rover/tools/fixtures/extract.py`; do not edit by hand.",
        "",
        "Each `*.json` file mirrors a Kotlin file under a `src/test/kotlin` directory of intellij-rust.",
        "Argument kinds: `string` (fully evaluated, including templates, concatenation, `trimIndent` and",
        "`trimMargin`), `literal` (number, boolean, null), `char`, `symbol` (static reference such as",
        "`Enum.VARIANT` or `Type::class`), `call` (constructor or collection builder with constant",
        "arguments), `pair` (`a to b`), `named` and `code` (raw Kotlin, including trailing lambdas).",
        "A test method is *fully literal* when its body consists only of calls (and local `val`s bound to",
        "constants) and no argument is `code`.",
        "",
        "## Coverage",
        "",
        f"- Kotlin files: {len(docs)}",
        f"- Files with test methods: {test_files}",
        f"- Test methods: {total_methods}",
        f"- Fully literal test methods: {literal_methods} ({pct(literal_methods, total_methods)})",
        "",
        "| Source root | Test methods | Fully literal |",
        "|---|---:|---:|",
    ]
    for root in sorted(by_root):
        lines.append(f"| `{root}` | {by_root[root]} | {pct(literal_by_root[root], by_root[root])} |")
    lines += [
        "",
        "## Drivers",
        "",
        "Calls made directly by test methods, keyed by the test class's immediate base class and the",
        "callee; when the test class declares the callee itself, the test class is used instead.",
        "*Defined in* is the class declaring the callee (`-`: outside the test sources, e.g. platform API).",
        "All pairs with at least 5 uses are listed; *Shapes* shows the most common argument kinds.",
        "",
        "| Base class | Callee | Uses | Literal | Classes | Defined in | Shapes | Example |",
        "|---|---|---:|---:|---:|---|---|---|",
    ]
    for (base, callee), count in sorted(uses.items(), key=lambda item: (-item[1], item[0])):
        if count < 5:
            break
        key = (base, callee)
        top_shapes = "<br>".join(f"`{md_escape(shape)}` x{n}" for shape, n in shapes[key].most_common(2))
        owners = ", ".join(name if name == "-" else f"`{name}`" for name in sorted(defined_in[key]))
        lines.append(
            f"| `{base}` | `{callee}` | {count} | {literal_uses[key]} | {len(classes[key])} | {owners} | "
            f"{top_shapes} | `{md_escape(examples[key][1])}` |"
        )
    lines += [
        "",
        "## Most frequent non-literal arguments",
        "",
        "| Uses | Argument |",
        "|---:|---|",
    ]
    for text, count in sorted(blockers.items(), key=lambda item: (-item[1], item[0]))[:30]:
        lines.append(f"| {count} | `{md_escape(text)}` |")
    lines.append("")
    with open(os.path.join(out_dir, "INDEX.md"), "w", encoding="utf-8") as out:
        out.write("\n".join(lines))
    return total_methods, literal_methods


def find_sources(root):
    found = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if not d.startswith("."))
        rel_dir = os.path.relpath(dirpath, root).replace(os.sep, "/")
        if not ("/src/test/kotlin" in f"/{rel_dir}/" or rel_dir.startswith("src/test/kotlin")):
            continue
        for name in sorted(filenames):
            if name.endswith(".kt"):
                found.append(f"{rel_dir}/{name}" if rel_dir != "." else name)
    return sorted(found)


def main(argv):
    source_root = argv[1] if len(argv) > 1 else DEFAULT_SOURCE
    out_dir = argv[2] if len(argv) > 2 else DEFAULT_OUTPUT
    sources = []
    for rel in find_sources(source_root):
        with open(os.path.join(source_root, rel), encoding="utf-8") as f:
            src = f.read()
        try:
            sources.append(SourceFile(rel, src))
        except LexError as error:
            raise SystemExit(f"{rel}: {error}")
    model = Model(sources)
    if os.path.isdir(out_dir):
        shutil.rmtree(out_dir)
    docs = []
    for source in sources:
        doc = describe_file(model, source)
        docs.append(doc)
        path = os.path.join(out_dir, source.rel[:-len(".kt")] + ".json")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as out:
            json.dump(doc, out, indent=1, ensure_ascii=False)
            out.write("\n")
    total, literal = write_index(docs, out_dir)
    print(f"{len(docs)} files, {total} test methods, {literal} fully literal "
          f"({100.0 * literal / max(total, 1):.1f}%) -> {out_dir}")


if __name__ == "__main__":
    main(sys.argv)
