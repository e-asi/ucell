use super::ProtocolOp;
pub(super) const OPS: &[ProtocolOp] = &[
    (
        "new",
        &[("max_entries", "u64"), ("max_bytes", "u64")],
        "u64",
    ),
    ("close", &[("table", "u64")], "bool"),
    ("len", &[("table", "u64")], "u64"),
    ("used_bytes", &[("table", "u64")], "u64"),
    ("clear", &[("table", "u64")], "u64"),
    (
        "set_access",
        &[("table", "u64"), ("mode", "String")],
        "bool",
    ),
    (
        "register_name",
        &[("table", "u64"), ("name", "String")],
        "bool",
    ),
    ("whereis", &[("name", "String")], "Option<u64>"),
    ("self_id", &[], "u64"),
    ("owner_id", &[("table", "u64")], "u64"),
    ("set_heir", &[("table", "u64"), ("heir", "u64")], "bool"),
    ("give_away", &[("table", "u64"), ("new_owner", "u64")], "bool"),
    (
        "zadd",
        &[("table", "u64"), ("member", "Binary"), ("score", "f64")],
        "bool",
    ),
    (
        "zincrby",
        &[("table", "u64"), ("member", "Binary"), ("delta", "f64")],
        "f64",
    ),
    (
        "zscore",
        &[("table", "u64"), ("member", "Binary")],
        "Option<f64>",
    ),
    ("zrem", &[("table", "u64"), ("member", "Binary")], "bool"),
    (
        "zrank",
        &[("table", "u64"), ("member", "Binary")],
        "Option<u64>",
    ),
    (
        "zrevrank",
        &[("table", "u64"), ("member", "Binary")],
        "Option<u64>",
    ),
    (
        "zrange",
        &[("table", "u64"), ("start", "u64"), ("stop", "u64")],
        "Vec<{Binary,f64}>",
    ),
    (
        "zrevrange",
        &[("table", "u64"), ("start", "u64"), ("stop", "u64")],
        "Vec<{Binary,f64}>",
    ),
    (
        "zrange_by_score",
        &[
            ("table", "u64"),
            ("min_score", "f64"),
            ("max_score", "f64"),
            ("limit", "u64"),
        ],
        "Vec<{Binary,f64}>",
    ),
];
