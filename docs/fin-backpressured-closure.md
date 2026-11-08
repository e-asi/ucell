# FIN drain timeout must include blocked terminal mailbox messages

The prior TCP read reactor avoided closing half-closed sessions if
conn.pending contained a ReadEvent::Closed. If the ReadEvent Actor's
mailbox remained full, pending stayed Some forever and bypassed the
2-second FIN drain cutoff, permanently consuming a TCP session slot.

The terminal sweep now applies the absolute drain deadline even while
the terminal notification is backpressured. A fatal read error also
closes without waiting for delivery. The maintenance poll recognizes
all closing sessions, regardless of pending state.

This is a bounded shutdown safeguard, not a guarantee of delivery of
a Closed event: under persistent mailbox saturation, the event can
still be abandoned on deadline. Application state must independently
detect terminated connections through timeout/ownership fencing.
No tests or compilation run.
