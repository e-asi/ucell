# Per-source-IP TCP admission limit

TcpReadReactor now offers bind_credit_controlled_paused_with_peer_limit
(max_connections, max_connections_per_ip, ...). The Host keeps a map of
source IP to the number of active admitted sockets. An over-quota
socket is closed immediately, without generating a misleading Actor
Accepted event or holding a session slot.

Every close path decrements the corresponding source-IP count and
removes zero-count entries. The default ActorWireServer setting is
64 simultaneous connections per source IP, in addition to the overall
1024-session cap. These are configurable in InboundLimits.

Source-IP quotas are a best-effort protection, not authenticated
identity: NAT, proxies and IPv6 address rotation can change fairness.
The listener currently accepts until WouldBlock or the global session
cap; hostile connection floods still require a bounded accept-turn
budget and operating-system front-door rate limiting.

This implementation and tests are source-only, not compiled or run.
