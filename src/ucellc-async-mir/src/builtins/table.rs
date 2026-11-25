use super::ProtocolOp;
pub(super) const OPS: &[ProtocolOp] = &[
    (
        "new",
        &[("max_entries", "u64"), ("max_bytes", "u64")],
        "u64",
    ),
    ("close", &[("table", "u64")], "bool"),
    (
        "get",
        &[("table", "u64"), ("key", "Binary")],
        "Option<Binary>",
    ),
    (
        "get_versioned",
        &[("table", "u64"), ("key", "Binary")],
        "Option<{u64, Binary}>",
    ),
    (
        "put",
        &[("table", "u64"), ("key", "Binary"), ("value", "Binary")],
        "bool",
    ),
    (
        "put_if_absent",
        &[("table", "u64"), ("key", "Binary"), ("value", "Binary")],
        "bool",
    ),
    (
        "compare_exchange",
        &[
            ("table", "u64"),
            ("key", "Binary"),
            ("version", "u64"),
            ("value", "Binary"),
        ],
        "bool",
    ),
    ("remove", &[("table", "u64"), ("key", "Binary")], "bool"),
    (
        "init_counter",
        &[("table", "u64"), ("key", "Binary"), ("initial", "i64")],
        "bool",
    ),
    (
        "get_counter",
        &[("table", "u64"), ("key", "Binary")],
        "Option<i64>",
    ),
    (
        "remove_if_version",
        &[("table", "u64"), ("key", "Binary"), ("version", "u64")],
        "bool",
    ),
    (
        "update_counter",
        &[("table", "u64"), ("key", "Binary"), ("delta", "i64")],
        "i64",
    ),
    (
        "get_many",
        &[("table", "u64"), ("keys", "Vec<Binary>")],
        "Vec<Option<Binary>>",
    ),
    (
        "put_many",
        &[
            ("table", "u64"),
            ("keys", "Vec<Binary>"),
            ("values", "Vec<Binary>"),
        ],
        "u64",
    ),
];
