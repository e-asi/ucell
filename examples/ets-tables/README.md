# ETS-Style Shared Tables Example

Demonstrates all four Erlang ETS-style shared tables in UCell:

- `std_table` (`set`): sharded KV snapshots, `protected` access control, domain-local `register_name`/`lookup_name`, and automatic `set_heir` ownership transfer when the creator exits.
- `std_ordered_set_table` (`ordered_set`): lexicographically ordered keys with `first`/`last`/`next`/`prev`, `prefix`, and `range` queries.
- `std_bag_table` (`bag`): deduplicated multi-value table per key.
- `std_duplicate_bag_table` (`duplicate_bag`): multi-value table preserving duplicates.

Run:

```bash
ucell run examples/ets-tables/main.cer
```
