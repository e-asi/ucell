use super::*;

enum BytePattern {
    Binding(String),
    Literal(u8),
}

pub(crate) struct BinaryPattern {
    prefix: Vec<BytePattern>,
    tail: Option<String>,
    id: String,
}

impl Parser<'_> {
    pub(super) fn binary_pattern(&mut self) -> Result<BinaryPattern, Diagnostic> {
        let id = self.binding_id();
        self.expect("<<")?;
        let mut prefix = Vec::new();
        let mut tail = None;
        if !self.eat(">>") {
            loop {
                match self.current().kind.clone() {
                    Kind::String(text) => {
                        self.advance();
                        prefix.extend(text.bytes().map(BytePattern::Literal));
                    }
                    Kind::Integer(_) | Kind::UnsignedInteger(_) | Kind::WideInteger(_) | Kind::Symbol("-") => {
                        let Kind::Integer(value) = self.current().kind else {
                            return self.fail("binary pattern byte must be an integer from 0 to 255");
                        };
                        let Ok(byte) = u8::try_from(value) else {
                            return self.fail("binary pattern byte must be an integer from 0 to 255");
                        };
                        self.advance();
                        prefix.push(BytePattern::Literal(byte));
                    }
                    Kind::Ident(ref name) if !matches!(name.as_str(), "true" | "false") => {
                        let name = self.binding_name()?;
                        if self.eat("/") {
                            self.expect("binary")?;
                            tail = Some(name);
                            self.expect(">>")?;
                            break;
                        }
                        prefix.push(BytePattern::Binding(name));
                    }
                    _ => return self.fail("expected a byte, UTF-8 string, binding, or final name/binary"),
                }
                if self.eat(">>") { break; }
                self.expect(",")?;
            }
        }
        Ok(BinaryPattern { prefix, tail, id })
    }
}

fn offset(value: usize) -> Expr {
    Expr::UnsignedInteger(value as u64)
}

fn byte_at(subject: &str, position: usize) -> Expr {
    call(MATCH_INDEXED_ITEM, vec![Expr::Variable(subject.into()), offset(position)])
}

// Keep the predicate shallow even when a UTF-8 segment represents many bytes.
fn literal_tests(bytes: &[BytePattern], subject: &str, start: usize) -> Option<Expr> {
    match bytes {
        [] | [BytePattern::Binding(_)] => None,
        [BytePattern::Literal(byte)] => Some(binary("==", byte_at(subject, start), Expr::UnsignedInteger(u64::from(*byte)))),
        _ => {
            let middle = bytes.len() / 2;
            let left = literal_tests(&bytes[..middle], subject, start);
            let right = literal_tests(&bytes[middle..], subject, start + middle);
            match (left, right) {
                (Some(left), Some(right)) => Some(binary("&&", left, right)),
                (left, right) => left.or(right),
            }
        }
    }
}

impl BinaryPattern {
    pub(super) fn constrained(&self) -> bool {
        self.tail.is_none() || !self.prefix.is_empty()
    }

    pub(super) fn visit_bindings<'a>(&'a self, visit: &mut (impl FnMut(&'a str) + ?Sized)) {
        for byte in &self.prefix {
            if let BytePattern::Binding(name) = byte { visit(name); }
        }
        if let Some(name) = &self.tail { visit(name); }
    }

    pub(super) fn binds(&self) -> bool {
        let mut binds = false;
        self.visit_bindings(&mut |name| binds |= name != "_");
        binds
    }

    pub(super) fn test_key(&self) -> ElementTest<'_> {
        let bytes = self.prefix.iter().map(|byte| match byte {
            BytePattern::Binding(_) => None,
            BytePattern::Literal(byte) => Some(*byte),
        }).collect();
        ElementTest::Binary { bytes, exact: self.tail.is_none() }
    }

    fn source(&self, subject: Expr, phase: &str) -> (String, Vec<Statement>) {
        if let Expr::Variable(name) = subject { return (name, Vec::new()); }
        let name = format!("{PREFIX}_{}_{phase}_binary", self.id);
        let body = vec![binding(name.clone(), subject)];
        (name, body)
    }

    pub(super) fn test(&self, subject: Expr) -> Expr {
        let (name, body) = self.source(subject, "test");
        let typed = call(MATCH_SHAPE, vec![Expr::Variable(name.clone()), Expr::String("Binary".into())]);
        let length = call("len", vec![typed]);
        let length_check = binary(if self.tail.is_some() { ">=" } else { "==" }, length, offset(self.prefix.len()));
        let result = match literal_tests(&self.prefix, &name, 0) {
            Some(test) => binary("&&", length_check, test),
            None => length_check,
        };
        if body.is_empty() { result } else { scoped(body, result) }
    }

    pub(super) fn capture<'a>(&'a self, capture: &mut Capture<'a>, subject: Expr, phase: &str) {
        let (name, body) = self.source(subject, phase);
        capture.body.extend(body);
        for (position, byte) in self.prefix.iter().enumerate() {
            if let BytePattern::Binding(binding) = byte {
                capture.capture(binding, byte_at(&name, position));
            }
        }
        if let Some(tail) = &self.tail {
            capture.capture(tail, call(MATCH_INDEXED_TAIL, vec![Expr::Variable(name), offset(self.prefix.len())]));
        }
    }
}

/// Track exact lengths and a covered suffix of all possible lengths. Literal
/// bytes and repeated names restrict a pattern beyond its length.
#[derive(Default)]
pub(super) struct BinaryCoverage {
    exact: HashSet<usize>,
    from: Option<usize>,
}

impl BinaryCoverage {
    pub(super) fn add(&mut self, pattern: &BinaryPattern, repeated: bool) -> bool {
        let length = pattern.prefix.len();
        let tail = pattern.tail.is_some();
        if self.from.is_some_and(|from| length >= from) || !tail && self.exact.contains(&length) {
            return false;
        }
        if !repeated && !pattern.prefix.iter().any(|byte| matches!(byte, BytePattern::Literal(_))) {
            if tail {
                self.from = Some(length);
            } else {
                self.exact.insert(length);
            }
            if let Some(from) = &mut self.from {
                while *from > 0 && self.exact.remove(&(*from - 1)) { *from -= 1; }
            }
        }
        true
    }

    pub(super) fn complete(&self) -> bool {
        self.from == Some(0)
    }
}
