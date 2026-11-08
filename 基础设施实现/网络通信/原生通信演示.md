# Source-level .cer V1/V2 Actor upgrade and signed message directories

The bootstrap scripts generate two .cer-native guest libraries and
their message-catalog.bin files. The demo signs each DLL/SO together
with its matching catalog as one experimental ARB payload.

The ReleaseManager verifies the ARB signature, checks the embedded
catalog's Actor identity/schema, rejects incompatible prior handler IDs,
and atomically publishes the new catalog directory. The application
obtains a shared Arc through manager.wire_registry(); it does NOT
register unverified schema files itself.

A running client sends old V1 handler messages (ADD, GOLD) using the
wire API. On V2 preparation the shared registry learns V2 messages.
The Host switches CodeImage and state at the same Actor boundary,
and the same TCP connection continues receiving old messages plus
new V2 ENERGY requests.

The demo uses an intentionally insecure public development signing
seed and does not provide production security. The executable has
not been built or run in this source-only development phase.
