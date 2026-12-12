# The UCT v1 binary format for Term

`term:term_to_binary(value)` serializes one `term::Term` and returns `Result<Binary, String>`. `term:binary_to_term(bytes)` validates the entire input and returns `Result<Term, String>`. UCT is Cel's own format. When exchanging data with another language, both sides must implement the same format version.

`term:binary_to_term_with_atoms(bytes, allowed)` accepts an additional `Vec<atom>`. The default allowed atoms are `'nil'`, `'true'`, `'false'`, `'ok'`, `'error'` and `'undefined'`. The decoder selects names from the permitted set and returns `Err` for a new name. This rule applies to map keys too. The encoder may write any existing atom.

```cer
restore(): Result<term::Term, String> ->
    term = term:put(term:empty_map(), 'route', term:str("/health"))?,
    bytes = term:term_to_binary(term)?,
    allowed: Vec<atom> = vec:new(),
    vec:push(allowed, 'route'),
    term:binary_to_term_with_atoms(bytes, allowed).
```

### Layout

The four-byte header `55 43 54 01` (hexadecimal) precedes exactly one root node. Every node starts with a one-byte tag. All multibyte integers are little-endian. Signed integers use two's complement. The table gives tag values in decimal.

| Tag | Term variant | Payload following the tag |
| --- | --- | --- |
| 0 | Nil | No payload |
| 1 | Bool | One byte, either 0 or 1 |
| 2, 3 | Int, UInt | Eight-byte i64 or u64 |
| 4 | Float | Eight-byte IEEE 754 f64 bit pattern |
| 5, 6 | Atom, Str | Four-byte u32 byte count followed by UTF-8 bytes |
| 7 | Bin | Four-byte u32 byte count followed by raw bytes |
| 8, 9 | List, Tuple | Four-byte u32 element count followed by child nodes in ascending index order |
| 10 | Map | Four-byte u32 pair count followed by alternating Atom key nodes and value nodes in insertion order |
| 11, 12 | I8, U8 | One-byte i8 or u8 |
| 13, 14 | I16, U16 | Two-byte i16 or u16 |
| 15, 16 | I32, U32 | Four-byte i32 or u32 |
| 17, 18 | I128, U128 | Sixteen-byte i128 or u128 |
| 19 | F32 | Four-byte IEEE 754 f32 bit pattern |
| 20 | Char | Four-byte u32 containing a Unicode scalar value |

For example, `List([Nil, Bool(true)])` encodes as `55 43 54 01 08 02 00 00 00 00 01 01`. Floating-point values preserve the bit patterns of signed zero and NaN. Distinct tags preserve integer widths and distinguish List from Tuple and Atom from Str.

Constructing the same integer value with different types changes its tag and encoded length.

| Expression | Complete encoding (hex) |
| --- | --- |
| `term:u8(1)` | `55 43 54 01 0C 01` |
| `term:uint(1)` | `55 43 54 01 03 01 00 00 00 00 00 00 00` |

### Limits and ownership

| Limit | UCT v1 |
| --- | --- |
| Length of each data segment and size of each container | UCT v1 stores lengths and counts as unsigned 32-bit fields. Inputs must also fit the value representation and available runtime resources. |
| Total nodes and nesting depth | Constrained by structural validation, container representation and execution resources. |
| Individual atom name | Up to 255 UTF-8 bytes. |
| Additional permitted atoms | Supplied by the caller. The process atom table and the vector remain subject to their own resource limits. |

The decoder returns `Err(String)` for an unsupported version or tag, an invalid boolean or character, invalid UTF-8, a non-atom map key, a duplicate key, truncated input, trailing data, or a limit violation. Assemble a complete network frame before passing it to the decoder.

The encoder reads `Heap<Term>` children by value and writes repeated references once per occurrence. Its output contains only data. The decoder constructs fresh containers and child nodes in the current executor. The caller owns the resulting value. An actor can store the encoded Binary in a shared table. Temporary nodes and collections used to encode or decode a large structure still count toward the caller's logical memory usage. See the [standard library API](../api/term.md) and [UCT codec](../../src/celc-mir/src/codecs/term_wire.rs).

A List containing 256 `UInt` values occupies 2,313 bytes on the wire. This comprises four bytes for the file header, five for the container header, and 256 nine-byte children. In-memory decoding also requires space for containers, heap values and temporary nodes.

### Calling from the JIT

A Rust host can use the Cranelift JIT to call `binary_to_term`, `binary_to_term_with_atoms` and `term_to_binary` directly. A decoded `Term` can outlive the call because its nested children are held by VM heap values. Subsequent JIT or MIR calls can accept that value. To send it to another process or save it in persistent storage, generate UCT bytes with `term_to_binary`.

If the host only needs the final bytes, complete the round trip in one entry point to keep intermediate heap nodes local to that JIT invocation.

```cer
roundtrip(bytes: Binary): Result<Binary, String> ->
    value = term:binary_to_term(bytes)?,
    term:term_to_binary(value).
```

### Types and upgrades

UCT v1 assigns one tag to each of the 21 Term variants. For example, `term:u8(1)` decodes as `U8(1)`, and `term:uint(1)` decodes as `UInt(1)`. Use width-specific constructors to preserve the original type. If an application first converts a value to u64 and constructs a UInt, it serializes the converted value.

When a public enum gains a variant, source that exhaustively matched an older Term must cover the new case or use a wildcard. UCT reads and writes the tags in this specification independently of process-local handles, enum layout or the target's pointer width. Services that persisted an older actor state or an internal `Heap<Term>` representation must follow their original state schema and migration rules. UCT compatibility applies to UCT bytes written through the public interface.
