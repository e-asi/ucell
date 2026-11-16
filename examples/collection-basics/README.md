# Collection basics

`main.cer` demonstrates removing and clearing Map values, querying an empty
Map, concatenating and slicing Binary values, and extending or clearing a
Binary stored inside an Owned struct in a Vec.

Mutation receivers use stable local, field or index places. The receiver
index is evaluated once. `map_remove` returns `None` for a missing key and
`Some(previous_value)` otherwise; retained Map entries keep their order.
Snapshots made by `clone` remain unchanged. Binary bounds are byte offsets
with an exclusive end; `0 <= start <= end <= len` is required. Concatenation
and extension preserve zero bytes and enforce the existing heap byte quota.

This source example has not been executed or validated in this development
batch.
