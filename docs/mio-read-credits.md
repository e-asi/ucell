# Connection-level explicit read credits

TcpReadReactor now offers an opt-in bind_credit_controlled constructor.
Every successfully delivered Accepted or Data event pauses the socket
until the consuming Actor calls ReadHandle::resume(connection).

This supplies a flow-control boundary for expensive parsing, database
lookups and versioned guest handlers. It prevents the reactor from
generating multiple outstanding read events per connection while the
Actor has yet to process the preceding one.

The default bind mode continues to use automatic mailbox-capacity
backpressure. ReadHandle::pause is available in both modes. Resume
is a bounded nonblocking command, so callers must handle Full by
retrying via a bounded scheduler/timer policy.

WireDecoder::feed now additionally limits each API call to 64 KiB,
matching the maximum reactor chunk size. This bounds output and
allocation work even when a caller provides an unusually large input.

No compilation or runtime checks were executed.
