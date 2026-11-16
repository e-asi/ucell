# LocalDev node manager embedding

This is an embedding guide, not an executed multi-node test. No daemon,
listener or network session was started during this source development batch.
The ucell protocol is not Erlang EPMD or BEAM distribution compatible.

Run a manager only on a dedicated administrative thread or an isolated
blocking pool. It does not create background threads. An independently
managed `ucell-noded` registry is required; the registry only maps node names
to distribution addresses and never forwards Actor messages.

```rust
use std::net::SocketAddr;
use ucell_distributed::discovery::DiscoveryClient;
use ucell_distributed::manager::{Delivery, ManagerConfig, NodeManager};
use ucell_distributed::node::{NodeIdentity, NodeName};

fn beta_admin() -> Result<(), Box<dyn std::error::Error>> {
    let discovery: SocketAddr = "127.0.0.1:45369".parse()?;
    let beta = NodeIdentity::fresh(NodeName::parse("beta@localhost")?)?;
    let alpha = NodeName::parse("alpha@localhost")?;
    let mut driver = NodeManager::bind(
        ManagerConfig::local_dev(beta)?, DiscoveryClient::new(discovery)?,
    )?;

    // Export the actual Actor before receiving messages:
    // driver.router().export(actor_ref, actor_type_id, owner_epoch, registry)?;
    // Send that explicit RemoteActor address to the authorized sender through
    // the embedding application's own configuration/control plane.

    // Alpha's separate administrative loop calls connect(beta_name) while
    // this loop calls accept(alpha_name). Both names must already be registered.
    let report = driver.accept(&alpha);
    for event in report.events { println!("{event:?}"); }
    match report.outcome {
        Ok(peer) => {
            let report = driver.recv_and_route(&alpha, peer.connection_id);
            for event in report.events { println!("{event:?}"); }
            match report.outcome {
                Ok(Delivery::Admitted { request_id, .. }) => {
                    println!("mailbox admitted {request_id}; execution is separate");
                }
                Ok(Delivery::Rejected { rejection, .. }) => {
                    // The complete original message remains in rejection.message.
                    // Choose an explicit bounded retry/discard policy; no auto replay.
                    eprintln!("mailbox rejected frame: {:?}", rejection.reason);
                }
                Err(error) => eprintln!("receive failed: {error}"),
            }
        }
        Err(error) => eprintln!("accept failed: {error}"),
    }

    // Always process shutdown events, including when a preceding call failed.
    let report = driver.shutdown();
    for event in report.events { println!("{event:?}"); }
    report.outcome?;
    Ok(())
}
```

The initiating side uses `driver.connect(&beta_name)` and handles its report
in the same order. It can wrap a typed `WireEnvelope` using
`mailbox::wire_message(driver.identity(), remote_actor, &envelope)` and then
call `driver.send(&beta_name, peer.connection_id, message)`. A send receipt
means local socket writes completed; it does not confirm mailbox admission
or Actor execution. `SendFailure` returns the original message even after a
partial write, which is not permission to replay it.

Use `connected_nodes(false)` for the default visible list, and opt into
hidden sessions with `true`. `disconnect` requires the exact connection ID;
disconnect before reconnecting the same name. Node events describe observed
connection state, never proof that remote Actors have stopped.

All endpoints are loopback, the manager has at most 128 sessions, and reports
have no hidden backlog. An idle receive currently closes at its configured
transport deadline. TLS/mTLS, heartbeat, automatic reconnection, simultaneous
connect deduplication and Reactor integration remain future work.
