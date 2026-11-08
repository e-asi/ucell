# Native async Guest buffer publication contract

The generated LLVM Guest bridge now retains the output buffer descriptors
across all validation passes (no moved Rust array). It first reports required
lengths for all three outputs; it refuses undersized outputs with
BufferTooSmall, then rejects any nonempty output whose destination pointer
is null, BEFORE copying any output bytes.

This preserves the GuestAsyncV1 retry contract: host may retry the same
pure serialized frame with enlarged output buffers, without a partial result
escaping an invalid descriptor. It is not a proof that an arbitrary malicious
native Guest cannot violate the protocol; the signed loader trust boundary
and ABI conformance tests remain necessary.

Regression assertions were added but not executed.
