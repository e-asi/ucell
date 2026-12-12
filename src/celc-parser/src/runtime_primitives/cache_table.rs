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
        "put",
        &[("table", "u64"), ("key", "Binary"), ("value", "Binary")],
        "bool",
    ),
    (
        "put_ex",
        &[
            ("table", "u64"),
            ("key", "Binary"),
            ("value", "Binary"),
            ("ttl_ms", "u64"),
        ],
        "bool",
    ),
    (
        "get",
        &[("table", "u64"), ("key", "Binary")],
        "Option<Binary>",
    ),
    ("ttl", &[("table", "u64"), ("key", "Binary")], "Option<u64>"),
    ("persist", &[("table", "u64"), ("key", "Binary")], "bool"),
    ("touch", &[("table", "u64"), ("key", "Binary")], "bool"),
    ("remove", &[("table", "u64"), ("key", "Binary")], "bool"),
    (
        "evict_expired",
        &[("table", "u64"), ("budget", "u64")],
        "u64",
    ),
    ("stats", &[("table", "u64")], "{u64,u64,u64,u64}"),
];
