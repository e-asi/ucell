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
    ("owner_id", &[("table", "u64")], "u64"),
    ("set_heir", &[("table", "u64"), ("heir", "u64")], "bool"),
    ("give_away", &[("table", "u64"), ("new_owner", "u64")], "bool"),
    (
        "insert",
        &[("table", "u64"), ("key", "Binary"), ("value", "Binary")],
        "bool",
    ),
    (
        "lookup",
        &[("table", "u64"), ("key", "Binary")],
        "Vec<Binary>",
    ),
    (
        "contains",
        &[("table", "u64"), ("key", "Binary"), ("value", "Binary")],
        "bool",
    ),
    ("count", &[("table", "u64"), ("key", "Binary")], "u64"),
    ("delete_key", &[("table", "u64"), ("key", "Binary")], "u64"),
    (
        "delete_object",
        &[("table", "u64"), ("key", "Binary"), ("value", "Binary")],
        "u64",
    ),
];
