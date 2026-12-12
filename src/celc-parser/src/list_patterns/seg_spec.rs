//! Shared Erlang-style byte-aligned binary segment specifiers (`Value:Size/TypeSpecifierList`)
//! for both binary construction (`<<...>>`) and binary pattern matching (`<<...>> = bin`).

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SegKind {
    Integer,
    Float,
    Binary,
    Utf8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SegSize {
    Const(usize),
    Var(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SegSpec {
    pub kind: SegKind,
    pub size: Option<SegSize>,
    pub signed: bool,
    pub little: bool,
    pub unit: usize,
}

impl SegSpec {
    pub(crate) fn is_plain_u8(&self) -> bool {
        self.kind == SegKind::Integer
            && self.size == Some(SegSize::Const(8))
            && !self.signed
            && !self.little
            && self.unit == 1
    }

    pub(crate) fn fixed_bit_width(&self) -> Option<usize> {
        match (&self.kind, &self.size) {
            (SegKind::Integer | SegKind::Float, Some(SegSize::Const(n))) => n.checked_mul(self.unit),
            _ => None,
        }
    }

    pub(crate) fn fixed_byte_width(&self) -> Option<usize> {
        match (&self.kind, &self.size) {
            (SegKind::Integer | SegKind::Float | SegKind::Binary, Some(SegSize::Const(n))) => {
                let bits = n.checked_mul(self.unit)?;
                (bits % 8 == 0).then_some(bits / 8)
            }
            _ => None,
        }
    }
}

pub(crate) fn is_float_literal_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Float(_) => true,
        Expr::Group(inner) => is_float_literal_expr(inner),
        Expr::Unary { operator, operand } if operator == "-" => is_float_literal_expr(operand),
        _ => false,
    }
}

pub(super) fn float_literal_expr(value: f64) -> Expr {
    if value.is_sign_negative() {
        Expr::Unary { operator: "-".into(), operand: Box::new(Expr::Float(format!("{:?}", -value))) }
    } else {
        Expr::Float(format!("{value:?}"))
    }
}

pub(crate) fn is_seg_spec_keyword(word: &str) -> bool {
    matches!(
        word,
        "integer" | "float" | "binary" | "bytes" | "utf8" | "signed" | "unsigned" | "big" | "little" | "native" | "unit"
    )
}

impl Parser<'_> {
    /// Parse optional `:Size` and `/TypeSpecifierList` after a binary segment value/pattern.
    pub(crate) fn parse_binary_seg_spec(&mut self, is_string_literal: bool) -> Result<(SegSpec, bool), Diagnostic> {
        let mut saw_spec = false;
        let mut raw_size: Option<SegSize> = None;

        if self.eat(":") {
            saw_spec = true;
            raw_size = Some(match self.current().kind.clone() {
                Kind::Integer(n) if n >= 1 => {
                    self.advance();
                    SegSize::Const(n as usize)
                }
                Kind::UnsignedInteger(n) if n >= 1 && n <= usize::MAX as u64 => {
                    self.advance();
                    SegSize::Const(n as usize)
                }
                Kind::Ident(name) => {
                    self.advance();
                    SegSize::Var(name)
                }
                _ => return self.fail("binary segment size must be a positive integer or variable name"),
            });
        }

        let mut kind: Option<SegKind> = None;
        let mut signed: Option<bool> = None;
        let mut little: Option<bool> = None;
        let mut unit: Option<usize> = None;

        if self.eat("/") {
            saw_spec = true;
            loop {
                let word = match self.current().kind.clone() {
                    Kind::Ident(name) => {
                        self.advance();
                        name
                    }
                    _ => return self.fail("expected binary type specifier after '/'"),
                };
                match word.as_str() {
                    "integer" => {
                        if kind.replace(SegKind::Integer).is_some() {
                            return self.fail("duplicate binary segment type specifier");
                        }
                    }
                    "float" => {
                        if kind.replace(SegKind::Float).is_some() {
                            return self.fail("duplicate binary segment type specifier");
                        }
                    }
                    "binary" | "bytes" => {
                        if kind.replace(SegKind::Binary).is_some() {
                            return self.fail("duplicate binary segment type specifier");
                        }
                    }
                    "utf8" => {
                        if kind.replace(SegKind::Utf8).is_some() {
                            return self.fail("duplicate binary segment type specifier");
                        }
                    }
                    "unsigned" => {
                        if signed.replace(false).is_some() {
                            return self.fail("duplicate binary segment signedness specifier");
                        }
                    }
                    "signed" => {
                        if signed.replace(true).is_some() {
                            return self.fail("duplicate binary segment signedness specifier");
                        }
                    }
                    "big" => {
                        if little.replace(false).is_some() {
                            return self.fail("duplicate binary segment endianness specifier");
                        }
                    }
                    "little" => {
                        if little.replace(true).is_some() {
                            return self.fail("duplicate binary segment endianness specifier");
                        }
                    }
                    "native" => {
                        if little.replace(cfg!(target_endian = "little")).is_some() {
                            return self.fail("duplicate binary segment endianness specifier");
                        }
                    }
                    "unit" => {
                        self.expect(":")?;
                        let u = match self.current().kind {
                            Kind::Integer(n) if (1..=256).contains(&n) => {
                                self.advance();
                                n as usize
                            }
                            Kind::UnsignedInteger(n) if (1..=256).contains(&n) => {
                                self.advance();
                                n as usize
                            }
                            _ => return self.fail("binary segment unit must be an integer in 1..=256"),
                        };
                        if unit.replace(u).is_some() {
                            return self.fail("duplicate binary segment unit specifier");
                        }
                    }
                    other => {
                        return self.fail(format!("unsupported binary segment specifier '{other}'"));
                    }
                }
                if !self.eat("-") {
                    break;
                }
            }
        }

        let resolved_kind = kind.unwrap_or(if is_string_literal { SegKind::Utf8 } else { SegKind::Integer });
        let resolved_unit = match resolved_kind {
            SegKind::Integer | SegKind::Float => unit.unwrap_or(1),
            SegKind::Binary => unit.unwrap_or(8),
            SegKind::Utf8 => {
                if unit.is_some() {
                    return self.fail("utf8 binary segment cannot specify unit");
                }
                if raw_size.is_some() {
                    return self.fail("utf8 binary segment cannot specify size");
                }
                8
            }
        };

        let resolved_size = match resolved_kind {
            SegKind::Integer => {
                let sz = raw_size.unwrap_or(SegSize::Const(8));
                let SegSize::Const(n) = sz else {
                    return self.fail("integer binary segment requires a constant byte-aligned size (8, 16, 32, or 64 bits)");
                };
                let bits = n.saturating_mul(resolved_unit);
                if !matches!(bits, 8 | 16 | 32 | 64) {
                    return self.fail("integer binary segment must be 8, 16, 32, or 64 bits");
                }
                Some(SegSize::Const(n))
            }
            SegKind::Float => {
                let sz = raw_size.unwrap_or(SegSize::Const(64));
                let SegSize::Const(n) = sz else {
                    return self.fail("float binary segment requires a constant 32 or 64 bit size");
                };
                let bits = n.saturating_mul(resolved_unit);
                if !matches!(bits, 32 | 64) {
                    return self.fail("float binary segment must be 32 or 64 bits");
                }
                Some(SegSize::Const(n))
            }
            SegKind::Binary => {
                match &raw_size {
                    Some(SegSize::Const(n)) if (n.saturating_mul(resolved_unit)) % 8 != 0 => {
                        return self.fail("binary segment bit size must be divisible by 8");
                    }
                    Some(SegSize::Var(_)) if resolved_unit % 8 != 0 => {
                        return self.fail("variable-size binary segment unit must be divisible by 8");
                    }
                    _ => {}
                }
                raw_size
            }
            SegKind::Utf8 => None,
        };

        Ok((
            SegSpec {
                kind: resolved_kind,
                size: resolved_size,
                signed: signed.unwrap_or(false),
                little: little.unwrap_or(false),
                unit: resolved_unit,
            },
            saw_spec,
        ))
    }

    /// Parse the Value expression of a binary construction segment without letting `/`
    /// consume a trailing `/TypeSpecifierList` or `:` conflict with `:Size`.
    pub(crate) fn binary_segment_value(&mut self) -> Result<Expr, Diagnostic> {
        let next = self.tokens.get(self.pos + 1).map(|t| &t.kind);
        let next2 = self.tokens.get(self.pos + 2).map(|t| &t.kind);
        let next3 = self.tokens.get(self.pos + 3).map(|t| &t.kind);
        // `var:Size` where `Size` is an identifier (e.g. `body:len/binary`), NOT `mod:func(...)`.
        if matches!(
            (&self.current().kind, next, next2, next3),
            (Kind::Ident(_), Some(Kind::Symbol(":")), Some(Kind::Ident(_)), t3)
                if !matches!(t3, Some(Kind::Symbol("(")))
        ) {
            let Kind::Ident(name) = self.current().kind.clone() else { unreachable!() };
            self.advance();
            return Ok(Expr::Variable(name));
        }
        // Parse primary + postfix chain (`.field`, `(args)`, `[idx]`) with precedence 20
        // (above `*`/`/`/`%` at 14..15, below postfix at 30).
        let lhs = self.expression(20)?;
        let is_seg_slash = self.at("/")
            && matches!(
                self.tokens.get(self.pos + 1).map(|t| &t.kind),
                Some(Kind::Ident(word)) if is_seg_spec_keyword(word)
            );
        if self.at(":") || is_seg_slash {
            return Ok(lhs);
        }
        self.expression_tail(lhs, 0, false)
    }

    fn try_const_int_expr(expr: &Expr) -> Option<i128> {
        match expr {
            Expr::Integer(n) => Some(*n as i128),
            Expr::UnsignedInteger(n) => Some(*n as i128),
            Expr::Group(inner) => Self::try_const_int_expr(inner),
            Expr::Unary { operator, operand } if operator == "-" => {
                Self::try_const_int_expr(operand).and_then(|v| v.checked_neg())
            }
            _ => None,
        }
    }

    fn try_const_segment_bytes(value: &Expr, spec: &SegSpec, saw_spec: bool) -> Option<Vec<u8>> {
        match spec.kind {
            SegKind::Integer => {
                let val = Self::try_const_int_expr(value)?;
                if !saw_spec && spec.is_plain_u8() {
                    if (0..=255).contains(&val) {
                        return Some(vec![val as u8]);
                    }
                    return None;
                }
                let bits = spec.fixed_bit_width()?;
                if bits == 0 || bits % 8 != 0 || bits > 128 {
                    return None;
                }
                let byte_count = bits / 8;
                let mut out = Vec::with_capacity(byte_count);
                if spec.little {
                    for b in 0..byte_count {
                        out.push(((val >> (b * 8)) & 0xff) as u8);
                    }
                } else {
                    for b in (0..byte_count).rev() {
                        out.push(((val >> (b * 8)) & 0xff) as u8);
                    }
                }
                Some(out)
            }
            SegKind::Utf8 => match value {
                Expr::String(s) => Some(s.as_bytes().to_vec()),
                _ => None,
            },
            _ => None,
        }
    }

    fn bytes_to_literal_expr(bytes: Vec<u8>) -> Expr {
        Expr::BinaryLiteral(bytes.into_iter().map(|b| Expr::UnsignedInteger(u64::from(b))).collect())
    }

    /// Lower a segmented binary construction `<<seg1, seg2, ...>>` into a `wrap_expr_block`
    /// building a `Binary` with `binary_new`, `binary_push`, and `binary_extend`.
    pub(crate) fn lower_segmented_binary(&mut self, segments: Vec<(Expr, SegSpec, bool)>) -> Expr {
        if segments.len() == 1 {
            let (word, spec, saw_spec) = &segments[0];
            if let Some(bytes) = Self::try_const_segment_bytes(word, spec, *saw_spec) {
                return Self::bytes_to_literal_expr(bytes);
            }
            if spec.kind == SegKind::Integer && spec.fixed_bit_width() == Some(64) {
                let operator = if spec.little { PACK_WORD_LE } else { PACK_WORD_BE };
                let (word, _, _) = segments.into_iter().next().expect("single integer segment");
                return Expr::Unary { operator: operator.into(), operand: Box::new(word) };
            }
        }

        // Coalesce consecutive constant segments into single byte runs.
        enum SegmentChunk {
            Const(Vec<u8>),
            Dynamic(Expr, SegSpec, bool),
        }
        let mut chunks: Vec<SegmentChunk> = Vec::with_capacity(segments.len());
        for (value, spec, saw_spec) in segments {
            if let Some(bytes) = Self::try_const_segment_bytes(&value, &spec, saw_spec) {
                if let Some(SegmentChunk::Const(prev)) = chunks.last_mut() {
                    prev.extend_from_slice(&bytes);
                } else {
                    chunks.push(SegmentChunk::Const(bytes));
                }
            } else {
                chunks.push(SegmentChunk::Dynamic(value, spec, saw_spec));
            }
        }
        if matches!(chunks.as_slice(), [SegmentChunk::Const(_)]) {
            if let SegmentChunk::Const(bytes) = chunks.pop().unwrap() {
                return Self::bytes_to_literal_expr(bytes);
            }
        }

        let id = self.binding_id();
        let acc = format!("__cel_bin_build_{id}");
        let mut iter = chunks.into_iter().peekable();
        // Appendable Binary Optimization (matching Erlang BEAM):
        // - Unsized `var/binary`: reuse `var` directly so CowBinary appends in-place in O(1).
        // - Leading constant run: initialize directly from folded `BinaryLiteral`.
        // - Leading 64-bit integer: initialize directly via `PACK_WORD_BE/LE`.
        let init_val = match iter.peek() {
            Some(SegmentChunk::Dynamic(_, SegSpec { kind: SegKind::Binary, size: None, .. }, _)) => {
                match iter.next().expect("peeked") {
                    SegmentChunk::Dynamic(value, _, _) => value,
                    _ => unreachable!(),
                }
            }
            Some(SegmentChunk::Const(_)) => match iter.next().expect("peeked") {
                SegmentChunk::Const(bytes) => Self::bytes_to_literal_expr(bytes),
                _ => unreachable!(),
            },
            Some(SegmentChunk::Dynamic(_, spec, _))
                if spec.kind == SegKind::Integer && spec.fixed_bit_width() == Some(64) =>
            {
                match iter.next().expect("peeked") {
                    SegmentChunk::Dynamic(word, spec, _) => {
                        let operator = if spec.little { PACK_WORD_LE } else { PACK_WORD_BE };
                        Expr::Unary { operator: operator.into(), operand: Box::new(word) }
                    }
                    _ => unreachable!(),
                }
            }
            _ => call("binary_new", vec![]),
        };
        let mut stmts = vec![Statement::Let {
            name: acc.clone(),
            ty: Some(Type { name: "Binary".into(), arguments: vec![] }),
            value: init_val,
        }];

        for (idx, chunk) in iter.enumerate() {
            let (value, spec, saw_spec) = match chunk {
                SegmentChunk::Const(bytes) => {
                    if !bytes.is_empty() {
                        stmts.push(Statement::Expr(call(
                            "binary_extend",
                            vec![Expr::Variable(acc.clone()), Self::bytes_to_literal_expr(bytes)],
                        )));
                    }
                    continue;
                }
                SegmentChunk::Dynamic(value, spec, saw_spec) => (value, spec, saw_spec),
            };
            match spec.kind {
                SegKind::Utf8 => {
                    if let Expr::String(_) = value {
                        stmts.push(Statement::Expr(call(
                            "binary_extend",
                            vec![Expr::Variable(acc.clone()), call("std::text::encode_utf8", vec![value])],
                        )));
                    } else {
                        stmts.push(Statement::Expr(call(
                            "binary_extend",
                            vec![Expr::Variable(acc.clone()), call("std::binary::encode_utf8_char", vec![value])],
                        )));
                    }
                }
                SegKind::Float => {
                    use crate::float::{literal_value, FloatKind, FloatValue};
                    let bits = spec.fixed_bit_width().unwrap_or(64) as u64;
                    // The encoder takes f64; widen an already rounded f32 literal exactly.
                    let value = if bits == 32 {
                        match literal_value(FloatKind::F32, &value) {
                            Some(FloatValue::F32(bits)) => float_literal_expr(f64::from(f32::from_bits(bits))),
                            _ => value,
                        }
                    } else { value };
                    stmts.push(Statement::Expr(call(
                        "binary_extend",
                        vec![
                            Expr::Variable(acc.clone()),
                            call(
                                "std::binary::encode_float",
                                vec![value, Expr::UnsignedInteger(bits), Expr::Boolean(spec.little)],
                            ),
                        ],
                    )));
                }
                SegKind::Binary => {
                    let chunk = match &spec.size {
                        None => value,
                        Some(SegSize::Const(n)) => {
                            let bytes = (n * spec.unit) / 8;
                            call("binary_slice", vec![value, Expr::UnsignedInteger(0), Expr::UnsignedInteger(bytes as u64)])
                        }
                        Some(SegSize::Var(var)) => {
                            let factor = (spec.unit / 8) as u64;
                            let byte_len = if factor == 1 {
                                Expr::Variable(var.clone())
                            } else {
                                Expr::Binary {
                                    operator: "*".into(),
                                    left: Box::new(Expr::Variable(var.clone())),
                                    right: Box::new(Expr::UnsignedInteger(factor)),
                                }
                            };
                            call("binary_slice", vec![value, Expr::UnsignedInteger(0), byte_len])
                        }
                    };
                    stmts.push(Statement::Expr(call(
                        "binary_extend",
                        vec![Expr::Variable(acc.clone()), chunk],
                    )));
                }
                SegKind::Integer => {
                    // Bare default 8-bit elements without `:Size`/`/Spec` preserve strict 0..=255 range checks,
                    // matching standalone `<<300>>`. Explicit `:Size` or `/Spec` truncates high bits per Erlang.
                    if !saw_spec && spec.is_plain_u8() {
                        stmts.push(Statement::Expr(call(
                            "binary_push",
                            vec![Expr::Variable(acc.clone()), value],
                        )));
                        continue;
                    }
                    let bits = spec.fixed_bit_width().unwrap_or(8);
                    if bits == 64 {
                        let operator = if spec.little { PACK_WORD_LE } else { PACK_WORD_BE };
                        let packed = Expr::Unary { operator: operator.into(), operand: Box::new(value) };
                        stmts.push(Statement::Expr(call(
                            "binary_extend",
                            vec![Expr::Variable(acc.clone()), packed],
                        )));
                        continue;
                    }
                    let byte_count = bits / 8;
                    let tmp = format!("__cel_bin_seg_{id}_{idx}");
                    stmts.push(Statement::Let { name: tmp.clone(), ty: None, value });
                    let shifts: Vec<u64> = if spec.little {
                        (0..byte_count).map(|b| (b * 8) as u64).collect()
                    } else {
                        (0..byte_count).rev().map(|b| (b * 8) as u64).collect()
                    };
                    for (bidx, shift) in shifts.into_iter().enumerate() {
                        let shifted = if shift == 0 {
                            Expr::Variable(tmp.clone())
                        } else {
                            Expr::Binary {
                                operator: "bsr".into(),
                                left: Box::new(Expr::Variable(tmp.clone())),
                                right: Box::new(Expr::Integer(shift as i64)),
                            }
                        };
                        let masked = Expr::Binary {
                            operator: "band".into(),
                            left: Box::new(shifted),
                            right: Box::new(Expr::Integer(255)),
                        };
                        let btmp = format!("__cel_bin_b_{id}_{idx}_{bidx}");
                        stmts.push(Statement::Let { name: btmp.clone(), ty: None, value: masked });
                        stmts.push(Statement::Expr(call(
                            "binary_push",
                            vec![Expr::Variable(acc.clone()), Expr::Variable(btmp)],
                        )));
                    }
                }
            }
        }

        stmts.push(Statement::Expr(Expr::Variable(acc)));
        Self::wrap_expr_block(stmts)
    }
}
