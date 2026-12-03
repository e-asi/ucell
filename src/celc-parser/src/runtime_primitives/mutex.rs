pub(super) const OPS: &[super::ProtocolOp] = &[
    ("new", &[], "u64"),
    ("try_lock", &[("handle", "u64")], "bool"),
    (
        "lock_timeout",
        &[("handle", "u64"), ("timeout_ms", "u64")],
        "bool",
    ),
    ("unlock", &[("handle", "u64")], "bool"),
    ("holder", &[("handle", "u64")], "Option<u64>"),
    ("close", &[("handle", "u64")], "bool"),
];
