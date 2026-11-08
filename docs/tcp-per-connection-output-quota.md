# Per-TCP-connection outbound memory quota

The full-duplex Mio listener previously bounded only ALL pending
socket writes (32 MiB). One slow-reading peer could consume the
entire shared budget, preventing unrelated Actors from returning
responses. ReadHandle::send now enforces a separate 4 MiB maximum
outstanding payload per connection.

Reservations are acquired before bounded queue admission and
released on admission rejection, normal completion, socket error,
session close or Reactor shutdown. A lightweight mutex protects the
per-connection count map, while a global atomic still bounds the
entire Reactor. The map removes entries when their count reaches zero.

ReadHandle::connection_queued_bytes(id) exposes the current charge.
The quota controls retained APPLICATION buffers; it does not include
kernel TCP send buffers or implement peer acknowledgment.

These changes are source-only and untested.
