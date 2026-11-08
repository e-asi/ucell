# C ABI async Guest output alias rejection

The generated native LLVM Guest bridge now validates output descriptor
memory and the three output payload regions BEFORE copying output
bytes. It rejects duplicate/overlapping MutableByteSpan descriptors,
a NativeAsyncOutcome descriptor alias, payloads that overlap ABI
descriptors, payloads that overlap one another, and address arithmetic
overflow while computing range endpoints.

The original BufferTooSmall contract is retained: once the distinct
descriptors are valid, required output lengths are published before
capacity checks. Invalid payload aliasing returns GuestStatus::Invalid
without writing any actual output bytes.

The Host remains responsible for providing valid mapped memory,
appropriate alignment, and non-aliasing input ByteSpan allocations;
a signed native Guest cannot safely validate arbitrary invalid pointers
passed by an untrusted native caller. This is structural defense in
depth, not an isolation sandbox. Source assertions are not executed.
