use super::ProtocolOp;

pub(super) const OPS: &[ProtocolOp] = &[
    ("get", &[("key", "Binary")], "Option<Binary>"),
    ("put", &[("key", "Binary"), ("value", "Binary")], "Option<Binary>"),
    ("erase", &[("key", "Binary")], "Option<Binary>"),
    ("entries", &[], "Vec<{Binary, Binary}>"),
    ("erase_all", &[], "Vec<{Binary, Binary}>"),
    ("size", &[], "u64"),
];
