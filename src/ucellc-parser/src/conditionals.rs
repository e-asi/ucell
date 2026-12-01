//! Select source forms before the language parser sees either branch.
use super::{macros, starts_receive_block, Diagnostic, Kind, MacroDefinitions, Token};
use std::{borrow::Cow, collections::HashSet, ops::Range};

const MAX_DEPTH: usize = 64;

pub struct ConditionalError {
    pub diagnostic: Diagnostic,
    pub incomplete: bool,
}

impl ConditionalError {
    fn new(span: Range<usize>, message: impl Into<String>, incomplete: bool) -> Self {
        Self { diagnostic: Diagnostic { span, message: message.into() }, incomplete }
    }
}

#[derive(Clone, Copy)]
enum Directive {
    IfDefined,
    IfNotDefined,
    Else,
    End,
}

fn directive(tokens: &[Token]) -> Option<Directive> {
    let [
        Token { kind: Kind::Symbol("-"), span: dash },
        Token { kind, span },
        ..
    ] = tokens else { return None };
    if dash.end != span.start { return None; }
    let name=match kind{
        Kind::Ident(name)=>name.as_str(),
        Kind::Keyword("else")=>"else",
        _=>return None,
    };
    match name {
        "ifdef" => Some(Directive::IfDefined),
        "ifndef" => Some(Directive::IfNotDefined),
        "else" => Some(Directive::Else),
        "endif" => Some(Directive::End),
        _ => None,
    }
}

impl Directive {
    fn header(self, tokens: &[Token]) -> Result<(&str, usize), ConditionalError> {
        let check = |index: usize, valid: fn(&Kind) -> bool, expected| {
            let token = &tokens[index.min(tokens.len() - 1)];
            if valid(&token.kind) { Ok(token) } else {
                Err(ConditionalError::new(token.span.clone(), expected, token.kind == Kind::Eof))
            }
        };
        let name = if matches!(self, Self::IfDefined | Self::IfNotDefined) {
            check(2, |kind| *kind == Kind::Symbol("("), "expected ( after conditional directive")?;
            let token = check(3, |kind| matches!(kind, Kind::Ident(_)), "expected macro name in conditional directive")?;
            check(4, |kind| *kind == Kind::Symbol(")"), "expected ) after macro name")?;
            let Kind::Ident(name) = &token.kind else { unreachable!() };
            name
        } else { "" };
        let period = if matches!(self, Self::IfDefined | Self::IfNotDefined) { 5 } else { 2 };
        check(period, |kind| *kind == Kind::Symbol("."), "expected . after conditional directive")?;
        Ok((name, period + 1))
    }
}

struct Branch {
    span: Range<usize>,
    parent_active: bool,
    matches: bool,
    saw_else: bool,
}

impl Branch {
    fn active(&self) -> bool { self.parent_active && self.matches != self.saw_else }
}

/// Skip unselected forms while retaining the original byte spans. In a
/// synthetic snippet the user source starts after the wrapper's opening brace.
pub fn select_conditionals<'a>(
    tokens: &'a [Token], macros: &MacroDefinitions, source_start: usize,
) -> Result<Cow<'a, [Token]>, ConditionalError> {
    if !tokens.windows(2).any(|pair| directive(pair).is_some()) {
        return Ok(Cow::Borrowed(tokens));
    }
    let mut names: HashSet<&str> = macros.defined_names().collect();
    let mut branches: Vec<Branch> = Vec::new();
    let mut closers = Vec::new();
    let mut selected = Vec::new();
    let mut index = 0;
    while let Some(token) = tokens.get(index) {
        if token.kind == Kind::Eof { selected.push(token.clone()); break; }
        if token.span.start < source_start {
            selected.push(token.clone());
            index += 1;
            continue;
        }
        let active = branches.last().is_none_or(Branch::active);
        let remaining = &tokens[index..];
        if let Some(directive) = directive(remaining) {
            let header = directive.header(remaining);
            if closers.is_empty() {
                let (name, count) = header?;
                let span = token.span.start..remaining[count - 1].span.end;
                match directive {
                    Directive::IfDefined | Directive::IfNotDefined => {
                        if branches.len() == MAX_DEPTH {
                            return Err(ConditionalError::new(span, "conditional directives exceed 64 nesting levels", false));
                        }
                        let defined = macros::builtin(name) || names.contains(name);
                        let matches = defined == matches!(directive, Directive::IfDefined);
                        branches.push(Branch { span, parent_active: active, matches, saw_else: false });
                    }
                    Directive::Else => {
                        let Some(branch) = branches.last_mut() else {
                            return Err(ConditionalError::new(span, "-else. without an open conditional", false));
                        };
                        if branch.saw_else {
                            return Err(ConditionalError::new(span, "duplicate -else. in conditional", false));
                        }
                        branch.saw_else = true;
                    }
                    Directive::End => {
                        if branches.pop().is_none() {
                            return Err(ConditionalError::new(span, "-endif. without an open conditional", false));
                        }
                    }
                }
                index += count;
                continue;
            } else if header.is_ok() {
                return Err(ConditionalError::new(token.span.clone(), "conditional directives must be at the top level", false));
            }
        }
        if active {
            if closers.is_empty() { names.extend(macros::definition_name(remaining)); }
            if starts_receive_block(remaining) { closers.push("end"); }
            match token.kind {
                Kind::Symbol("(") => closers.push(")"),
                Kind::Symbol("[") => closers.push("]"),
                Kind::Symbol("{") => closers.push("}"),
                Kind::Symbol("<<") => closers.push(">>"),
                Kind::Keyword("case" | "if" | "begin" | "else") => closers.push("end"),
                Kind::Symbol(close @ (")" | "]" | "}" | ">>")) | Kind::Keyword(close @ "end")
                    if closers.last() == Some(&close) => { closers.pop(); }
                _ => {}
            }
            selected.push(token.clone());
        }
        index += 1;
    }
    if let Some(branch) = branches.last() {
        return Err(ConditionalError::new(branch.span.clone(), "conditional is missing -endif.", true));
    }
    Ok(Cow::Owned(selected))
}
