use super::{command, needs_more_input, Kind, Session, Token};
use celc_lexer::{tokenize, tokenize_into};
use std::ops::Range;

/// Byte ranges of complete requests in one editable draft. The lexer owns the
/// distinction between punctuation, decimal literals, strings and comments.
pub(super) struct Frames {
    pub requests: Vec<Range<usize>>,
    pub tail: usize,
}

fn declaration_with_methods(tokens: &[Token]) -> bool {
    tokens.iter().find(|t| !matches!(&t.kind, Kind::Ident(s) if s == "pub"))
        .is_some_and(|t| matches!(&t.kind, Kind::Ident(s) if matches!(s.as_str(), "actor" | "impl" | "trait")))
}

pub(super) fn aborts_draft(source: &str, session: &Session) -> bool {
    let source = source.trim_end_matches(['\r', '\n']);
    let (prefix, last) = source.rsplit_once('\n').unwrap_or(("", source));
    let last = last.trim();
    last == ":abort"
        || ((last.starts_with("abort") || last.starts_with("user_default"))
            && tokenize(last)
                .ok()
                .as_deref()
                .and_then(|tokens| command(tokens, session))
                == Some(("abort", None))
            && tokenize(prefix).is_ok())
}

pub(super) fn frames(source: &str, session: &Session) -> Frames {
    let mut requests = Vec::new();
    let mut start = 0;
    let mut tokens = Vec::new();
    let errors = tokenize_into(source, &mut tokens).err().unwrap_or_default();
    let mut first = 0;
    let mut braces = 0usize;
    let mut conditional = false;
    let mut inside_methods = declaration_with_methods(&tokens);
    let mut method_body = false;
    let is_group = |first: usize| {
        tokens.get(first).is_some_and(|t| {
            t.kind == Kind::Keyword("begin")
                && source[t.span.end..]
                    .split('\n')
                    .next()
                    .is_some_and(|s| s.trim().is_empty())
        })
    };
    let mut grouped = is_group(first);
    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Symbol("{") => braces += 1,
            Kind::Symbol("}") => braces = braces.saturating_sub(1),
            Kind::Symbol("->") if inside_methods && braces == 1 => method_body = true,
            Kind::Symbol(".") => {
                if tokens.get(i + 1).is_some_and(|next| {
                    token.span.end == next.span.start && matches!(next.kind, Kind::Ident(_))
                }) {
                    continue;
                }
                // A method inside an Actor/impl has its own period. Its
                // enclosing declaration is submitted as a single request.
                if method_body && braces == 1 {
                    method_body = false;
                    continue;
                }
                if grouped {
                    if !matches!(
                        i.checked_sub(1).map(|n| &tokens[n].kind),
                        Some(Kind::Keyword("end"))
                    ) {
                        continue;
                    }
                    // An inner function or case can also end on a line with 'end.'.
                    let mut group = tokens[first..=i].to_vec();
                    group.push(Token {
                        kind: Kind::Eof,
                        span: token.span.end..token.span.end,
                    });
                    if needs_more_input(&group) {
                        continue;
                    }
                }
                if tokens[first].kind == Kind::Symbol("-")
                    && matches!(tokens.get(first + 1).map(|t| &t.kind),
                    Some(Kind::Ident(s)) if matches!(s.as_str(), "ifdef" | "ifndef"))
                {
                    let at_endif = matches!(i.checked_sub(1).map(|n| &tokens[n].kind),
                        Some(Kind::Ident(s)) if s == "endif");
                    if conditional && !at_endif {
                        continue;
                    }
                    let mut form = tokens[first..=i].to_vec();
                    form.push(Token {
                        kind: Kind::Eof,
                        span: token.span.end..token.span.end,
                    });
                    conditional = session
                        .conditional_tokens(&form)
                        .is_err_and(|err| err.incomplete);
                    if conditional {
                        continue;
                    }
                }
                requests.push(start..token.span.end);
                start = token.span.end;
                first = i + 1;
                braces = 0;
                inside_methods = declaration_with_methods(&tokens[first..]);
                method_body = false;
                grouped = is_group(first);
            }
            _ => {}
        }
    }

    let rest = &tokens[first..];
    let mut remaining_errors = errors.iter().filter(|e| e.span.end > start).peekable();
    if remaining_errors.peek().is_some() {
        if remaining_errors.any(|e| !e.message.starts_with("unterminated")) {
            requests.push(start..source.len());
            start = source.len();
        }
    } else if rest.iter().all(|t| t.kind == Kind::Eof) {
        start = source.len();
    } else if !conditional && !grouped && !needs_more_input(rest) {
        // Preserve old single-line commands, e.g. a const ending in ';'.
        requests.push(start..source.len());
        start = source.len();
    }
    Frames {
        requests,
        tail: start,
    }
}

/// Commands used to control the shell itself remain line-oriented.
pub(super) fn line_command(source: &str, session: &Session) -> bool {
    let text = source.trim();
    !text.contains('\n')
        && (text.starts_with(':')
            || (text.ends_with(';')
                && tokenize(text)
                    .ok()
                    .as_deref()
                    .and_then(|tokens| command(tokens, session))
                    .is_some()))
}

pub(super) fn legacy_body(source: &str) -> Option<&str> {
    let (header, body) = source.trim().split_once('\n')?;
    if header.trim() != ":begin" {
        return None;
    }
    let (body, end) = body
        .trim_end()
        .rsplit_once('\n')
        .unwrap_or(("", body.trim()));
    (end.trim() == ":end").then_some(body)
}

pub(super) fn in_legacy_block(source: &str) -> bool {
    source
        .trim_start()
        .lines()
        .next()
        .is_some_and(|s| s.trim() == ":begin")
}

pub(super) fn ready(source: &str, session: &Session) -> bool {
    if source.len() > celc_lexer::MAX_SOURCE_BYTES {
        return true;
    }
    if aborts_draft(source, session) {
        return true;
    }
    if in_legacy_block(source) {
        return legacy_body(source).is_some();
    }
    if line_command(source, session) {
        return true;
    }
    let parts = frames(source, session);
    !parts.requests.is_empty() || parts.tail == source.len()
}

pub(super) fn group_body(source: &str) -> &str {
    if source.contains("begin") {
        if let Ok(tokens) = tokenize(source) {
            if let [first, .., end, dot, _] = tokens.as_slice() {
                if first.kind == Kind::Keyword("begin")
                    && source[first.span.end..]
                        .split('\n')
                        .next()
                        .is_some_and(|s| s.trim().is_empty())
                    && end.kind == Kind::Keyword("end")
                    && dot.kind == Kind::Symbol(".")
                {
                    return &source[first.span.end..end.span.start];
                }
            }
        }
    }
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(source: &str, expected: &[&str], tail: &str) {
        let session = Session::new(Default::default()).unwrap();
        let parts = frames(source, &session);
        let requests: Vec<_> = parts
            .requests
            .iter()
            .map(|range| source[range.clone()].trim())
            .collect();
        assert_eq!(requests, expected);
        assert_eq!(source[parts.tail..].trim(), tail);
    }

    #[test]
    fn splits_complete_requests_even_after_errors() {
        check(
            "(1 + . 2. 0xff_. 3. value +",
            &["(1 + .", "2.", "0xff_.", "3."],
            "value +",
        );
        check("if x -> . 42.", &["if x -> .", "42."], "");
        check(" . ", &["."], "");
        check("actor A { . 42.", &["actor A { .", "42."], "");
    }

    #[test]
    fn keeps_dots_in_language_tokens_and_paths() {
        let first = r#"{3.14, xs[0..2], a.field, std.lists.len(xs), "a.b", 'x.y', c'.'}."#;
        check(
            &format!("{first} /* . /* . */ */ 2. // .\n"),
            &[first, "/* . /* . */ */ 2."],
            "",
        );
        check("1. /* open.\n", &["1."], "/* open.");
    }

    #[test]
    fn groups_nested_declarations_and_conditionals() {
        let actor = "actor Worker { Answer(): i64 -> 42. }.";
        let group = "begin\nfirst(): i64 -> 1.\nsecond(): i64 -> 2.\nend.";
        let conditional = "-ifdef(DEBUG).\n-define(X, 1).\n-else.\n-define(X, 2).\n-endif.";
        for source in [actor, group, conditional] {
            check(&format!("{source} 42."), &[source, "42."], "");
        }
        let unfinished = "begin\nfirst(): i64 ->\ncase 1 of 1 -> 1\nend.";
        check(unfinished, &[], unfinished);
    }
}
