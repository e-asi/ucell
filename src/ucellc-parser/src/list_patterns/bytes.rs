use super::seg_spec::{SegKind, SegSize, SegSpec};
use super::*;

enum BytePattern {
    Binding(String),
    Literal(u8),
}

enum MatchSegment {
    LiteralBytes(Vec<u8>),
    LiteralInt { signed_val: i64, unsigned_val: Option<u64>, spec: SegSpec },
    Binding { name: String, spec: SegSpec },
}

pub(crate) struct BinaryPattern {
    prefix: Vec<BytePattern>,
    tail: Option<String>,
    segments: Option<Vec<MatchSegment>>,
    id: String,
}

impl Parser<'_> {
    pub(super) fn binary_pattern(&mut self) -> Result<BinaryPattern, Diagnostic> {
        let id = self.binding_id();
        self.expect("<<")?;
        let mut prefix = Vec::new();
        let mut tail = None;
        let mut segments = Vec::new();
        let mut is_segmented = false;

        if !self.eat(">>") {
            loop {
                match self.current().kind.clone() {
                    Kind::String(text) => {
                        self.advance();
                        let (spec, saw_spec) = self.parse_binary_seg_spec(true)?;
                        if spec.kind != SegKind::Utf8 {
                            return self.fail("string segment in binary pattern must use /utf8");
                        }
                        if saw_spec { is_segmented = true; }
                        let raw: Vec<u8> = text.bytes().collect();
                        prefix.extend(raw.iter().copied().map(BytePattern::Literal));
                        segments.push(MatchSegment::LiteralBytes(raw));
                    }
                    Kind::Integer(_) | Kind::UnsignedInteger(_) | Kind::WideInteger(_) | Kind::Symbol("-") => {
                        let neg = self.eat("-");
                        let (signed_val, unsigned_val) = match self.current().kind {
                            Kind::Integer(v) => {
                                self.advance();
                                if neg {
                                    let Some(n) = v.checked_neg() else {
                                        return self.fail("integer literal overflow");
                                    };
                                    (n, None)
                                } else {
                                    (v, u64::try_from(v).ok())
                                }
                            }
                            Kind::UnsignedInteger(v) => {
                                self.advance();
                                if neg {
                                    if v == i64::MAX as u64 + 1 {
                                        (i64::MIN, None)
                                    } else {
                                        return self.fail("signed integer literal out of i64 range");
                                    }
                                } else {
                                    (v as i64, Some(v))
                                }
                            }
                            _ => return self.fail("expected integer literal in binary pattern"),
                        };
                        let (spec, saw_spec) = self.parse_binary_seg_spec(false)?;
                        if spec.kind == SegKind::Binary {
                            return self.fail("integer literal cannot use /binary in binary pattern");
                        }
                        if spec.kind == SegKind::Utf8 {
                            let Some(cp) = (!neg).then_some(unsigned_val).flatten().and_then(|v| u32::try_from(v).ok()).and_then(char::from_u32) else {
                                return self.fail("invalid Unicode scalar value for /utf8 binary pattern literal");
                            };
                            let mut buf = [0u8; 4];
                            let raw = cp.encode_utf8(&mut buf).as_bytes().to_vec();
                            is_segmented = true;
                            segments.push(MatchSegment::LiteralBytes(raw));
                        } else if !saw_spec && spec.is_plain_u8() {
                            if neg || unsigned_val.is_none_or(|v| v > 255) {
                                return self.fail("binary pattern byte must be an integer from 0 to 255");
                            }
                            let byte = unsigned_val.unwrap() as u8;
                            prefix.push(BytePattern::Literal(byte));
                            segments.push(MatchSegment::LiteralBytes(vec![byte]));
                        } else {
                            if spec.kind == SegKind::Integer && !spec.signed && neg {
                                return self.fail("negative literal requires /signed in binary pattern");
                            }
                            is_segmented = true;
                            segments.push(MatchSegment::LiteralInt { signed_val, unsigned_val, spec });
                        }
                    }
                    Kind::Ident(ref name) if !matches!(name.as_str(), "true" | "false") => {
                        let name = self.binding_name()?;
                        let (spec, saw_spec) = self.parse_binary_seg_spec(false)?;
                        if spec.kind == SegKind::Binary && spec.size.is_none() {
                            tail = Some(name.clone());
                            segments.push(MatchSegment::Binding { name, spec });
                            self.expect(">>")?;
                            break;
                        }
                        if !saw_spec && spec.is_plain_u8() {
                            prefix.push(BytePattern::Binding(name.clone()));
                        } else {
                            is_segmented = true;
                        }
                        segments.push(MatchSegment::Binding { name, spec });
                    }
                    _ => return self.fail("expected a byte, UTF-8 string, binding, or binary segment"),
                }
                if self.eat(">>") { break; }
                self.expect(",")?;
            }
        }

        Ok(BinaryPattern {
            prefix,
            tail,
            segments: is_segmented.then_some(segments),
            id,
        })
    }
}

fn offset(value: usize) -> Expr {
    Expr::UnsignedInteger(value as u64)
}

fn byte_at(subject: &str, position: usize) -> Expr {
    call(MATCH_INDEXED_ITEM, vec![Expr::Variable(subject.into()), offset(position)])
}

fn byte_at_expr(subject: &str, pos: Expr) -> Expr {
    call(MATCH_INDEXED_ITEM, vec![Expr::Variable(subject.into()), pos])
}

fn add_u64(base: Expr, delta: usize) -> Expr {
    if delta == 0 {
        base
    } else {
        binary("+", base, offset(delta))
    }
}

fn decode_unsigned(subject: &str, pos: Expr, byte_count: usize, little: bool) -> Expr {
    let mut expr: Option<Expr> = None;
    for i in 0..byte_count {
        let b = byte_at_expr(subject, add_u64(pos.clone(), i));
        let shift = if little { i * 8 } else { (byte_count - 1 - i) * 8 };
        let term = if shift == 0 {
            b
        } else {
            binary("bsl", b, Expr::UnsignedInteger(shift as u64))
        };
        expr = Some(match expr {
            None => term,
            Some(acc) => binary("bor", acc, term),
        });
    }
    expr.unwrap_or(Expr::UnsignedInteger(0))
}

fn decode_signed(subject: &str, pos: Expr, bits: usize, little: bool) -> Expr {
    call(
        "std::binary::read_i64",
        vec![
            call("clone", vec![Expr::Variable(subject.into())]),
            pos,
            Expr::UnsignedInteger(bits as u64),
            Expr::Boolean(little),
        ],
    )
}

fn decode_float(subject: &str, pos: Expr, bits: usize, little: bool) -> Expr {
    call(
        "std::binary::read_f64",
        vec![
            call("clone", vec![Expr::Variable(subject.into())]),
            pos,
            Expr::UnsignedInteger(bits as u64),
            Expr::Boolean(little),
        ],
    )
}

fn seg_byte_len(spec: &SegSpec) -> Option<Expr> {
    if let Some(bytes) = spec.fixed_byte_width() {
        return Some(offset(bytes));
    }
    if spec.kind == SegKind::Binary {
        if let Some(SegSize::Var(var)) = &spec.size {
            let factor = (spec.unit / 8) as u64;
            return Some(if factor == 1 {
                Expr::Variable(var.clone())
            } else {
                binary("*", Expr::Variable(var.clone()), Expr::UnsignedInteger(factor))
            });
        }
    }
    None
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
        if self.segments.is_some() {
            return true;
        }
        self.tail.is_none() || !self.prefix.is_empty()
    }

    pub(super) fn visit_bindings<'a>(&'a self, visit: &mut (impl FnMut(&'a str) + ?Sized)) {
        if let Some(segs) = &self.segments {
            for seg in segs {
                if let MatchSegment::Binding { name, .. } = seg {
                    visit(name);
                }
            }
            return;
        }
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
        if self.segments.is_some() {
            return ElementTest::BinarySegmented(&self.id);
        }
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
        let Some(segs) = &self.segments else {
            let (name, body) = self.source(subject, "test");
            let typed = call(MATCH_SHAPE, vec![Expr::Variable(name.clone()), Expr::String("Binary".into())]);
            let length = call("len", vec![typed]);
            let length_check = binary(if self.tail.is_some() { ">=" } else { "==" }, length, offset(self.prefix.len()));
            let result = match literal_tests(&self.prefix, &name, 0) {
                Some(test) => binary("&&", length_check, test),
                None => length_check,
            };
            return if body.is_empty() { result } else { scoped(body, result) };
        };

        let (name, mut body) = self.source(subject, "test");
        let typed = call(MATCH_SHAPE, vec![Expr::Variable(name.clone()), Expr::String("Binary".into())]);
        let len_var = format!("{PREFIX}_{}_len", self.id);
        body.push(binding(len_var.clone(), call("len", vec![typed])));

        // Compute the static fixed-width prefix before the first dynamic segment (Var binary or Utf8).
        let mut static_prefix_bytes = 0usize;
        let mut first_dynamic_idx = segs.len();
        for (idx, seg) in segs.iter().enumerate() {
            match seg {
                MatchSegment::LiteralBytes(raw) => static_prefix_bytes += raw.len(),
                MatchSegment::LiteralInt { spec, .. } => static_prefix_bytes += spec.fixed_byte_width().unwrap_or(1),
                MatchSegment::Binding { spec, .. } => match spec.kind {
                    SegKind::Integer | SegKind::Float => static_prefix_bytes += spec.fixed_byte_width().unwrap_or(1),
                    SegKind::Binary => {
                        if let Some(bytes) = spec.fixed_byte_width() {
                            static_prefix_bytes += bytes;
                        } else {
                            first_dynamic_idx = idx;
                            break;
                        }
                    }
                    SegKind::Utf8 => {
                        first_dynamic_idx = idx;
                        break;
                    }
                },
            }
        }

        // Fast path: all segments are fixed-width + optional trailing unsized tail.
        let tail_only_after_static = first_dynamic_idx == segs.len()
            || (first_dynamic_idx + 1 == segs.len()
                && matches!(
                    &segs[first_dynamic_idx],
                    MatchSegment::Binding { spec: SegSpec { kind: SegKind::Binary, size: None, .. }, .. }
                ));
        if tail_only_after_static {
            let has_tail = first_dynamic_idx < segs.len();
            let mut cond = binary(
                if has_tail { ">=" } else { "==" },
                Expr::Variable(len_var),
                offset(static_prefix_bytes),
            );
            let mut pos = 0usize;
            for seg in &segs[..first_dynamic_idx] {
                match seg {
                    MatchSegment::LiteralBytes(raw) => {
                        for (i, &b) in raw.iter().enumerate() {
                            let cmp = binary("==", byte_at(&name, pos + i), Expr::UnsignedInteger(u64::from(b)));
                            cond = binary("&&", cond, cmp);
                        }
                        pos += raw.len();
                    }
                    MatchSegment::LiteralInt { signed_val, unsigned_val, spec } => {
                        let byte_count = spec.fixed_byte_width().unwrap_or(1);
                        let bits = spec.fixed_bit_width().unwrap_or(8);
                        let decoded = if spec.signed {
                            decode_signed(&name, offset(pos), bits, spec.little)
                        } else {
                            decode_unsigned(&name, offset(pos), byte_count, spec.little)
                        };
                        let expected = if spec.signed {
                            Expr::Integer(*signed_val)
                        } else {
                            Expr::UnsignedInteger(unsigned_val.unwrap_or(*signed_val as u64))
                        };
                        cond = binary("&&", cond, binary("==", decoded, expected));
                        pos += byte_count;
                    }
                    MatchSegment::Binding { spec, .. } => {
                        pos += spec.fixed_byte_width().unwrap_or(1);
                    }
                }
            }
            return scoped(body, cond);
        }

        let pos_var = format!("{PREFIX}_{}_pos", self.id);
        let ok_var = format!("{PREFIX}_{}_ok", self.id);
        body.push(Statement::Let {
            name: pos_var.clone(),
            ty: Some(Type { name: "u64".into(), arguments: vec![] }),
            value: offset(static_prefix_bytes),
        });

        // Collect variable names referenced as `SegSize::Var` by later segments
        let mut needed_size_vars: HashSet<&str> = HashSet::new();
        for seg in segs {
            if let MatchSegment::Binding { spec: SegSpec { size: Some(SegSize::Var(v)), .. }, .. } = seg {
                needed_size_vars.insert(v.as_str());
            }
        }

        // Fold the entire static prefix into ONE bounds check + flat literal checks + size var decodes.
        let mut prefix_ok = binary(">=", Expr::Variable(len_var.clone()), offset(static_prefix_bytes));
        let mut static_pos = 0usize;
        let mut prefix_size_inits = Vec::new();
        for seg in &segs[..first_dynamic_idx] {
            match seg {
                MatchSegment::LiteralBytes(raw) => {
                    for (i, &b) in raw.iter().enumerate() {
                        let cmp = binary("==", byte_at(&name, static_pos + i), Expr::UnsignedInteger(u64::from(b)));
                        prefix_ok = binary("&&", prefix_ok, cmp);
                    }
                    static_pos += raw.len();
                }
                MatchSegment::LiteralInt { signed_val, unsigned_val, spec } => {
                    let byte_count = spec.fixed_byte_width().unwrap_or(1);
                    let bits = spec.fixed_bit_width().unwrap_or(8);
                    let decoded = if spec.signed {
                        decode_signed(&name, offset(static_pos), bits, spec.little)
                    } else {
                        decode_unsigned(&name, offset(static_pos), byte_count, spec.little)
                    };
                    let expected = if spec.signed {
                        Expr::Integer(*signed_val)
                    } else {
                        Expr::UnsignedInteger(unsigned_val.unwrap_or(*signed_val as u64))
                    };
                    prefix_ok = binary("&&", prefix_ok, binary("==", decoded, expected));
                    static_pos += byte_count;
                }
                MatchSegment::Binding { name: bname, spec } => {
                    let byte_count = spec.fixed_byte_width().unwrap_or(1);
                    if spec.kind == SegKind::Integer && !spec.signed && needed_size_vars.contains(bname.as_str()) {
                        body.push(Statement::Let {
                            name: bname.clone(),
                            ty: Some(Type { name: "u64".into(), arguments: vec![] }),
                            value: Expr::UnsignedInteger(0),
                        });
                        prefix_size_inits.push(Statement::Expr(binary(
                            "=",
                            Expr::Variable(bname.clone()),
                            decode_unsigned(&name, offset(static_pos), byte_count, spec.little),
                        )));
                    }
                    static_pos += byte_count;
                }
            }
        }
        body.push(binding(ok_var.clone(), prefix_ok));
        if !prefix_size_inits.is_empty() {
            body.push(Statement::If {
                condition: Expr::Variable(ok_var.clone()),
                then_body: prefix_size_inits,
                else_body: Vec::new(),
            });
        }

        let mut has_tail = false;
        for (idx, seg) in segs.iter().enumerate().skip(first_dynamic_idx) {
            match seg {
                MatchSegment::LiteralBytes(raw) => {
                    let count = raw.len();
                    let mut then_body = Vec::new();
                    for (i, &b) in raw.iter().enumerate() {
                        let cmp = binary("==", byte_at_expr(&name, add_u64(Expr::Variable(pos_var.clone()), i)), Expr::UnsignedInteger(u64::from(b)));
                        then_body.push(Statement::Expr(binary("=", Expr::Variable(ok_var.clone()), binary("&&", Expr::Variable(ok_var.clone()), cmp))));
                    }
                    then_body.push(Statement::Expr(binary("=", Expr::Variable(pos_var.clone()), add_u64(Expr::Variable(pos_var.clone()), count))));
                    body.push(Statement::If {
                        condition: binary("&&", Expr::Variable(ok_var.clone()), binary("<=", add_u64(Expr::Variable(pos_var.clone()), count), Expr::Variable(len_var.clone()))),
                        then_body,
                        else_body: vec![Statement::Expr(binary("=", Expr::Variable(ok_var.clone()), Expr::Boolean(false)))],
                    });
                }
                MatchSegment::LiteralInt { signed_val, unsigned_val, spec } => {
                    let byte_count = spec.fixed_byte_width().unwrap_or(1);
                    let bits = spec.fixed_bit_width().unwrap_or(8);
                    let decoded = if spec.signed {
                        decode_signed(&name, Expr::Variable(pos_var.clone()), bits, spec.little)
                    } else {
                        decode_unsigned(&name, Expr::Variable(pos_var.clone()), byte_count, spec.little)
                    };
                    let expected = if spec.signed {
                        Expr::Integer(*signed_val)
                    } else {
                        Expr::UnsignedInteger(unsigned_val.unwrap_or(*signed_val as u64))
                    };
                    body.push(Statement::If {
                        condition: binary("&&", Expr::Variable(ok_var.clone()), binary("<=", add_u64(Expr::Variable(pos_var.clone()), byte_count), Expr::Variable(len_var.clone()))),
                        then_body: vec![
                            Statement::Expr(binary("=", Expr::Variable(ok_var.clone()), binary("==", decoded, expected))),
                            Statement::Expr(binary("=", Expr::Variable(pos_var.clone()), add_u64(Expr::Variable(pos_var.clone()), byte_count))),
                        ],
                        else_body: vec![Statement::Expr(binary("=", Expr::Variable(ok_var.clone()), Expr::Boolean(false)))],
                    });
                }
                MatchSegment::Binding { name: bname, spec } => {
                    match spec.kind {
                        SegKind::Utf8 => {
                            let tmp = format!("{PREFIX}_{}_utf8_{idx}", self.id);
                            body.push(Statement::If {
                                condition: Expr::Variable(ok_var.clone()),
                                then_body: vec![Statement::Match {
                                    scrutinee: call("std::binary::read_utf8_char", vec![call("clone", vec![Expr::Variable(name.clone())]), Expr::Variable(pos_var.clone())]),
                                    arms: vec![
                                        MatchArm {
                                            pattern: Pattern::Variant { name: "Some".into(), binding: Some(tmp.clone()) },
                                            body: vec![Statement::Expr(binary(
                                                "=",
                                                Expr::Variable(pos_var.clone()),
                                                binary("+", Expr::Variable(pos_var.clone()), Expr::Field { base: Box::new(Expr::Variable(tmp)), name: tuple_field(2, 1) }),
                                            ))],
                                        },
                                        MatchArm {
                                            pattern: Pattern::Variant { name: "None".into(), binding: None },
                                            body: vec![Statement::Expr(binary("=", Expr::Variable(ok_var.clone()), Expr::Boolean(false)))],
                                        },
                                    ],
                                }],
                                else_body: Vec::new(),
                            });
                        }
                        SegKind::Binary if spec.size.is_none() => {
                            has_tail = true;
                        }
                        _ => {
                            let seg_len = seg_byte_len(spec).unwrap_or(offset(1));
                            let rem = binary("-", Expr::Variable(len_var.clone()), Expr::Variable(pos_var.clone()));
                            // Overflow-safe bounds check: avoid `pos + seg_len` and `var * factor` overflow.
                            let fits = match (&spec.kind, &spec.size) {
                                (SegKind::Binary, Some(SegSize::Var(var))) => {
                                    let factor = (spec.unit / 8) as u64;
                                    if factor <= 1 {
                                        binary("<=", Expr::Variable(var.clone()), rem)
                                    } else {
                                        binary("<=", Expr::Variable(var.clone()), binary("/", rem, Expr::UnsignedInteger(factor)))
                                    }
                                }
                                _ => binary("<=", seg_len.clone(), rem),
                            };
                            let mut then_body = Vec::new();
                            if spec.kind == SegKind::Integer && !spec.signed && needed_size_vars.contains(bname.as_str()) {
                                let byte_count = spec.fixed_byte_width().unwrap_or(1);
                                body.push(Statement::Let {
                                    name: bname.clone(),
                                    ty: Some(Type { name: "u64".into(), arguments: vec![] }),
                                    value: Expr::UnsignedInteger(0),
                                });
                                then_body.push(Statement::Expr(binary(
                                    "=",
                                    Expr::Variable(bname.clone()),
                                    decode_unsigned(&name, Expr::Variable(pos_var.clone()), byte_count, spec.little),
                                )));
                            }
                            then_body.push(Statement::Expr(binary(
                                "=",
                                Expr::Variable(pos_var.clone()),
                                binary("+", Expr::Variable(pos_var.clone()), seg_len),
                            )));
                            body.push(Statement::If {
                                condition: binary("&&", Expr::Variable(ok_var.clone()), fits),
                                then_body,
                                else_body: vec![Statement::Expr(binary("=", Expr::Variable(ok_var.clone()), Expr::Boolean(false)))],
                            });
                        }
                    }
                }
            }
        }

        let final_expr = if has_tail {
            Expr::Variable(ok_var)
        } else {
            binary("&&", Expr::Variable(ok_var), binary("==", Expr::Variable(pos_var), Expr::Variable(len_var)))
        };
        scoped(body, final_expr)
    }

    pub(super) fn capture<'a>(&'a self, capture: &mut Capture<'a>, subject: Expr, phase: &str) {
        let Some(segs) = &self.segments else {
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
            return;
        };

        let (name, body) = self.source(subject, phase);
        capture.body.extend(body);
        let pos_var = format!("{PREFIX}_{}_{phase}_pos", self.id);
        let mut static_pos: Option<usize> = Some(0);
        let mut pos_var_declared = false;

        for (idx, seg) in segs.iter().enumerate() {
            let cur_pos = match static_pos {
                Some(p) => offset(p),
                None => Expr::Variable(pos_var.clone()),
            };
            match seg {
                MatchSegment::LiteralBytes(raw) => {
                    if let Some(p) = &mut static_pos {
                        *p += raw.len();
                    } else {
                        capture.body.push(Statement::Expr(binary("=", Expr::Variable(pos_var.clone()), add_u64(Expr::Variable(pos_var.clone()), raw.len()))));
                    }
                }
                MatchSegment::LiteralInt { spec, .. } => {
                    let bytes = spec.fixed_byte_width().unwrap_or(1);
                    if let Some(p) = &mut static_pos {
                        *p += bytes;
                    } else {
                        capture.body.push(Statement::Expr(binary("=", Expr::Variable(pos_var.clone()), add_u64(Expr::Variable(pos_var.clone()), bytes))));
                    }
                }
                MatchSegment::Binding { name: bname, spec } => {
                    match spec.kind {
                        SegKind::Integer => {
                            let byte_count = spec.fixed_byte_width().unwrap_or(1);
                            let bits = spec.fixed_bit_width().unwrap_or(8);
                            if bname != "_" {
                                let val = if spec.signed {
                                    decode_signed(&name, cur_pos, bits, spec.little)
                                } else {
                                    decode_unsigned(&name, cur_pos, byte_count, spec.little)
                                };
                                capture.capture(bname, val);
                            }
                            if let Some(p) = &mut static_pos {
                                *p += byte_count;
                            } else {
                                capture.body.push(Statement::Expr(binary("=", Expr::Variable(pos_var.clone()), add_u64(Expr::Variable(pos_var.clone()), byte_count))));
                            }
                        }
                        SegKind::Float => {
                            let byte_count = spec.fixed_byte_width().unwrap_or(8);
                            let bits = spec.fixed_bit_width().unwrap_or(64);
                            if bname != "_" {
                                let val = decode_float(&name, cur_pos, bits, spec.little);
                                capture.capture(bname, val);
                            }
                            if let Some(p) = &mut static_pos {
                                *p += byte_count;
                            } else {
                                capture.body.push(Statement::Expr(binary("=", Expr::Variable(pos_var.clone()), add_u64(Expr::Variable(pos_var.clone()), byte_count))));
                            }
                        }
                        SegKind::Utf8 => {
                            if let Some(p) = static_pos.take() {
                                if !pos_var_declared {
                                    capture.body.push(Statement::Let {
                                        name: pos_var.clone(),
                                        ty: Some(Type { name: "u64".into(), arguments: vec![] }),
                                        value: offset(p),
                                    });
                                    pos_var_declared = true;
                                }
                            }
                            let tmp = format!("{PREFIX}_{}_{phase}_utf8_{idx}", self.id);
                            let cp_var = format!("{PREFIX}_{}_{phase}_cp_{idx}", self.id);
                            capture.body.push(Statement::Let {
                                name: cp_var.clone(),
                                ty: Some(Type { name: "u64".into(), arguments: vec![] }),
                                value: Expr::UnsignedInteger(0),
                            });
                            capture.body.push(Statement::Match {
                                scrutinee: call("std::binary::read_utf8_char", vec![call("clone", vec![Expr::Variable(name.clone())]), Expr::Variable(pos_var.clone())]),
                                arms: vec![
                                    MatchArm {
                                        pattern: Pattern::Variant { name: "Some".into(), binding: Some(tmp.clone()) },
                                        body: vec![
                                            Statement::Expr(binary("=", Expr::Variable(cp_var.clone()), Expr::Field { base: Box::new(Expr::Variable(tmp.clone())), name: tuple_field(2, 0) })),
                                            Statement::Expr(binary("=", Expr::Variable(pos_var.clone()), binary("+", Expr::Variable(pos_var.clone()), Expr::Field { base: Box::new(Expr::Variable(tmp)), name: tuple_field(2, 1) }))),
                                        ],
                                    },
                                    MatchArm {
                                        pattern: Pattern::Variant { name: "None".into(), binding: None },
                                        body: Vec::new(),
                                    },
                                ],
                            });
                            capture.capture(bname, Expr::Variable(cp_var));
                        }
                        SegKind::Binary => {
                            if let Some(fixed_bytes) = spec.fixed_byte_width() {
                                if bname != "_" {
                                    let end_expr = add_u64(cur_pos.clone(), fixed_bytes);
                                    let sliced = call("binary_slice", vec![Expr::Variable(name.clone()), cur_pos, end_expr]);
                                    capture.capture(bname, sliced);
                                }
                                if let Some(p) = &mut static_pos {
                                    *p += fixed_bytes;
                                } else {
                                    capture.body.push(Statement::Expr(binary("=", Expr::Variable(pos_var.clone()), add_u64(Expr::Variable(pos_var.clone()), fixed_bytes))));
                                }
                            } else if let Some(seg_len) = seg_byte_len(spec) {
                                let end_var = format!("{PREFIX}_{}_{phase}_end_{idx}", self.id);
                                capture.body.push(binding(end_var.clone(), binary("+", cur_pos.clone(), seg_len)));
                                if bname != "_" {
                                    let sliced = call("binary_slice", vec![Expr::Variable(name.clone()), cur_pos, Expr::Variable(end_var.clone())]);
                                    capture.capture(bname, sliced);
                                }
                                static_pos = None;
                                if !pos_var_declared {
                                    capture.body.push(Statement::Let {
                                        name: pos_var.clone(),
                                        ty: Some(Type { name: "u64".into(), arguments: vec![] }),
                                        value: Expr::Variable(end_var),
                                    });
                                    pos_var_declared = true;
                                } else {
                                    capture.body.push(Statement::Expr(binary("=", Expr::Variable(pos_var.clone()), Expr::Variable(end_var))));
                                }
                            } else if bname != "_" {
                                let rest = call(
                                    "binary_slice",
                                    vec![Expr::Variable(name.clone()), cur_pos, call("len", vec![Expr::Variable(name.clone())])],
                                );
                                capture.capture(bname, rest);
                            }
                        }
                    }
                }
            }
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
        if pattern.segments.is_some() {
            return true;
        }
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
