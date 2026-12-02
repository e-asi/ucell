use super::ProtocolOp;
pub(super) const OPS: &[ProtocolOp] = &[
    ("new_unbounded", &[], "u64"),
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
    ("memory_stats", &[], "{u64,u64,u64,u64}"),
    ("owner_id", &[("table", "u64")], "u64"),
    ("set_heir", &[("table", "u64"), ("heir", "u64")], "bool"),
    ("give_away", &[("table", "u64"), ("new_owner", "u64")], "bool"),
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
        "remove_if_version",
        &[("table", "u64"), ("key", "Binary"), ("version", "u64")],
        "bool",
    ),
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
    (
        "scan",
        &[("table", "u64"), ("cursor", "u64"), ("limit", "u64")],
        "{u64, Vec<{Binary, Binary}>}",
    ),
];
