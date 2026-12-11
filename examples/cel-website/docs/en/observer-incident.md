# Use Observer to distinguish a mailbox backlog from a worker restart

A teammate reports that requests stop getting replies. What would you inspect next? This lab recreates two situations in a local Cel VM. In the first, a worker is waiting with messages in its mailbox. In the second, a supervised worker exits and a new instance takes over its registered name. The application stays up in both cases. The evidence for recovery differs.

## Connect the terminal and Observer to the same VM

You need a Cel checkout, Node.js 22 or later, and a built `cel` executable. Run this command from the repository root. On Linux, remove the trailing `.exe`.

```sh
node examples/observer-lab/launch.mjs --cel target/debug/cel.exe
```

The terminal displays an `observer>` prompt and a local address. Open the full address in a browser, including the fragment after `#`. The fragment is the credential for this connection. For your incident notes, record the actor ID, registered name, sample time, and observed values. The `load`, `queue`, and `crash` commands below belong to the lab terminal.

```text
load off
status
```

Wait until `status` shows `load=off`. In **Processes**, search for `obs.jobs.worker.0`, open the details, and record its ID and its `handled` state field. The field increments when this worker handles a `Work` message. Pausing background traffic makes the next batch distinguishable from normal traffic.

## Watch the same actor drain its mailbox

Choose a short sampling interval in the details window. In the lab terminal, enter the following command.

```text
queue 10000 120
```

This puts the selected worker in its `Hold` handler. It sends 120 `Work(1)` messages to itself and then waits for 10 seconds. The terminal prints the target ID. During those 10 seconds, inspect that actor for a suspended handler on the stack and pending work in its ordinary mailbox. If the first sample comes too early, wait for the next refresh.

Once the wait ends, check state and mailbox again **on the same actor ID**. In one run with background traffic paused, `handled` went from 1 to 121 and the mailbox emptied. Your starting value may differ. Look for a difference of 120. The mailbox preview is bounded, and a single snapshot might land after the drain. The counter difference and the ID connect the two observations.

You can now describe a particular handler waiting with work queued behind it. The VM-wide CPU chart supplies load context for the same interval. The actor's handler, mailbox, and progress field show where this batch waited.

## Match the old and new instances after a supervised restart

This time, observe `obs.api.worker.0`. In **Applications**, record the lab application's cumulative restart count. Open **Trace Overview**, start tracing, and keep that page visible. Then trigger one controlled failure at the lab prompt.

```text
crash
```

The terminal prints a transition such as `Actor A -> B`. Filter the trace by old ID `A` and event `exit` to verify that the old instance exited. In **Processes**, search for the same registered name, `obs.api.worker.0`. Open the details and verify that its ID is now `B`. Check **Applications** again. This controlled failure should add one to the cumulative restart count.

The registered name takes you to the instance currently accepting work. Keep both IDs in the incident report to associate earlier events with the old instance. The new instance confirms that supervision restored a worker. Confirming an individual business request requires its reply, its saved record, or an application-level counter.

## Record observations someone else can check

| Question | Observations to record | What they establish |
| --- | --- | --- |
| Was the worker waiting? | Same ID, suspended handler, pending mailbox messages | Work was queued behind this actor when sampled |
| Did the backlog drain? | Change in `handled` for that ID, queue after the wait | This worker processed the batch of `Work` messages |
| Did the registered name change owners? | Old ID's `exit`, new ID under the same name, change in restart count | The supervisor replaced the worker that exited |

Tracing retains the most recent 512 events and reports overwrites and contention drops. If the old ID has no visible exit event, check when tracing started, the active filters, and the drop counters. For a fresh reproduction, start another lab round and use the IDs from that round.

Enter `quit` at the terminal to exit normally. To have a teammate verify the mailbox, suspended stack, and supervised restart in an independent VM, run the automated check below. It validates these observations over Observer's real WebSocket connection.

```sh
node examples/observer-lab/smoke.mjs target/debug/cel.exe
```

For the tab fields and sampling rules, see the [Observer reference](../../../../docs/guide/模块加载与Observer.md). The [lab guide](../../../observer-lab/README.md) lists the available commands and other scenarios.
